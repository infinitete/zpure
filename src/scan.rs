//! Read-only discovery and the separate, approval-only path to the recycle bin.
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashSet},
    fs::{self, Metadata},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Bound::{Included, Unbounded},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::{Instant, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};

use crate::state::{MB, ScanSettings, now};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Quick,
    Full,
}

impl Mode {
    pub fn title(self) -> &'static str {
        match self {
            Self::Quick => "快速扫描",
            Self::Full => "全盘体检",
        }
    }
}

#[derive(Default)]
pub struct Progress {
    pub visited: AtomicU64,
    pub cancelled: AtomicBool,
}

impl Progress {
    fn check_cancelled(&self) -> Result<()> {
        ensure!(!self.cancelled.load(Relaxed), "扫描已取消");
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Cache,
    Review,
    Locked,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::Cache => "可重建缓存",
            Self::Review => "需要你决定",
            Self::Locked => "已保护",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    is_dir: bool,
    bytes: u64,
    fingerprint: u64,
    skipped: usize,
    reason: Option<&'static str>,
    modified: Option<SystemTime>,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub path: PathBuf,
    pub title: String,
    pub description: &'static str,
    pub advice: Option<String>,
    pub group: Group,
    pub selected: bool,
    snapshot: Snapshot,
}

impl Item {
    fn classify(
        home: &Path,
        path: PathBuf,
        snapshot: Snapshot,
        settings: &ScanSettings,
        repository: bool,
    ) -> Option<Self> {
        let rule = if snapshot.is_dir {
            let relative = path.strip_prefix(home).ok()?;
            RULES
                .iter()
                .find(|(name, _, _)| relative == Path::new(name))
        } else {
            None
        };
        if snapshot.bytes == 0 || (rule.is_none() && snapshot.bytes < settings.large_mb * MB) {
            return None;
        }
        let (title, description) = match rule {
            Some((_, name, description)) => (name.to_string(), *description),
            None => {
                let name = path_label(Path::new(path.file_name().unwrap_or_default()));
                let description = if snapshot.is_dir {
                    "整个文件夹将被移走，请先查看其中的文件"
                } else {
                    "个人文件，请确认不再使用或已有备份"
                };
                (name, description)
            }
        };
        let reason = protection_reason(&path, &settings.protect, repository).or(snapshot.reason);
        let group = if reason.is_some() {
            Group::Locked
        } else if rule.is_some() {
            Group::Cache
        } else {
            Group::Review
        };
        Some(Self {
            title,
            path,
            group,
            selected: group == Group::Cache,
            description: reason.unwrap_or(description),
            advice: None,
            snapshot,
        })
    }

    pub fn bytes(&self) -> u64 {
        self.snapshot.bytes
    }

    pub fn days(&self) -> Option<u64> {
        self.snapshot
            .modified?
            .elapsed()
            .ok()
            .map(|age| age.as_secs() / 86400)
    }

    pub fn selectable(&self) -> bool {
        self.group != Group::Locked
    }

    fn is_selected(&self) -> bool {
        self.selected && self.selectable()
    }
}

#[derive(Debug)]
pub struct Report {
    pub mode: Mode,
    pub at: i64,
    pub items: Vec<Item>,
    pub usage: Vec<(PathBuf, u64)>,
    pub skipped: usize,
    pub seconds: f32,
}

#[derive(Default, Copy, Clone)]
pub struct Totals {
    pub count: usize,
    pub bytes: u64,
}

impl Totals {
    fn add(&mut self, item: &Item) {
        self.count += 1;
        self.bytes += item.bytes();
    }
}

#[derive(Default)]
pub struct Summary {
    pub cache: Totals,
    pub review: Totals,
    pub locked: Totals,
    pub selected: Totals,
    pub has_unselected_cache: bool,
}

impl Summary {
    pub fn reviewable_bytes(&self) -> u64 {
        self.cache.bytes + self.review.bytes
    }

    pub fn count(&self, filter: Option<Group>) -> usize {
        match filter {
            Some(Group::Cache) => self.cache.count,
            Some(Group::Review) => self.review.count,
            Some(Group::Locked) => self.locked.count,
            None => self.cache.count + self.review.count + self.locked.count,
        }
    }
}

impl Report {
    pub fn summary(&self) -> Summary {
        let mut summary = Summary::default();
        for item in &self.items {
            match item.group {
                Group::Cache => {
                    summary.cache.add(item);
                    summary.has_unselected_cache |= !item.selected;
                }
                Group::Review => summary.review.add(item),
                Group::Locked => summary.locked.add(item),
            }
            if item.is_selected() {
                summary.selected.add(item);
            }
        }
        summary
    }

    pub fn filtered(&self, group: Option<Group>) -> impl Iterator<Item = (usize, &Item)> {
        self.items
            .iter()
            .enumerate()
            .filter(move |(_, item)| group.is_none_or(|g| g == item.group))
    }

    pub fn selected(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| i.is_selected())
    }
}

// Each rule names a specific, regenerable cache. Never infer safety from a basename.
const RULES: &[(&str, &str, &str)] = &[
    (
        ".npm/_cacache",
        "npm 依赖缓存",
        "安装依赖时会重新下载，离线安装可能受影响",
    ),
    (
        ".cache/pip",
        "pip 下载缓存",
        "下次安装 Python 包时需要重新下载",
    ),
    (
        ".cache/uv",
        "uv 依赖缓存",
        "下次同步 Python 环境时可能重新构建依赖",
    ),
    (".cache/yarn", "Yarn 依赖缓存", "下次安装依赖时需要联网下载"),
    (
        ".cache/thumbnails",
        "文件缩略图",
        "下次打开文件夹时会重新生成预览",
    ),
    (
        ".cache/go-build",
        "Go 编译缓存",
        "下次编译 Go 项目时耗时会增加",
    ),
    (
        ".cache/mesa_shader_cache",
        "Mesa 着色器缓存",
        "图形应用首次运行时可能短暂卡顿",
    ),
    (
        ".cache/google-chrome/Default/Cache",
        "Chrome 网页缓存",
        "请先退出浏览器，网页资源将重新下载",
    ),
    (
        ".cache/chromium/Default/Cache",
        "Chromium 网页缓存",
        "请先退出浏览器，网页资源将重新下载",
    ),
    (
        "Library/Developer/Xcode/DerivedData",
        "Xcode 编译缓存",
        "请先退出 Xcode，下次编译时会重建索引和中间文件",
    ),
    (
        "Library/Caches/pip",
        "pip 下载缓存",
        "下次安装 Python 包时需要重新下载",
    ),
    (
        "Library/Caches/Homebrew/downloads",
        "Homebrew 下载缓存",
        "安装软件时需要重新下载软件包",
    ),
    (
        "Library/Caches/Google/Chrome/Default/Cache",
        "Chrome 网页缓存",
        "请先退出浏览器，网页资源将重新下载",
    ),
    (
        "AppData/Local/pip/Cache",
        "pip 下载缓存",
        "下次安装 Python 包时需要重新下载",
    ),
    (
        "AppData/Local/npm-cache/_cacache",
        "npm 依赖缓存",
        "安装依赖时需要重新下载",
    ),
    (
        "AppData/Local/Google/Chrome/User Data/Default/Cache",
        "Chrome 网页缓存",
        "请先退出浏览器，网页资源将重新下载",
    ),
];

pub fn valid_extra(home: &Path, path: &Path) -> bool {
    path != home
        && path.strip_prefix(home).is_ok_and(|relative| {
            relative.components().all(|part| {
                matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.')
                && !name.eq_ignore_ascii_case("AppData") && !name.eq_ignore_ascii_case("Library"))
            })
        })
}

// Paths in the approval dialog must fit one unambiguous label and round-trip
// through the JSON protection list.
pub fn readable_path(path: &Path) -> bool {
    path.to_str().is_some_and(|s| {
        !s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    })
}

pub fn path_label(path: &Path) -> String {
    if readable_path(path) {
        path.display().to_string()
    } else {
        format!("{path:?}")
    }
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn children<'a>(
    path: &Path,
    skipped: &'a mut usize,
    progress: &'a Progress,
) -> impl Iterator<Item = PathBuf> + use<'a> {
    fs::read_dir(path)
        .inspect_err(|_| *skipped += 1)
        .into_iter()
        .flatten()
        .take_while(|_| !progress.cancelled.load(Relaxed))
        .filter_map(move |entry| match entry {
            Ok(entry) => Some(entry.path()),
            Err(_) => {
                *skipped += 1;
                None
            }
        })
}

fn direct_metadata(path: &Path) -> Option<Metadata> {
    // Reject symlinks, including substituted ancestors.
    if path.canonicalize().ok()? != path {
        return None;
    }
    path.symlink_metadata().ok().filter(|m| !is_link(m))
}

fn is_link(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    m.is_symlink()
}

fn device(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.dev()
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0
    }
}

const REPOSITORY_MARKERS: [&str; 3] = [".git", ".svn", ".hg"];

fn in_repository(home: &Path, parent: &Path) -> bool {
    parent
        .ancestors()
        .take_while(|p| p.starts_with(home))
        .any(|dir| {
            REPOSITORY_MARKERS
                .iter()
                .any(|name| dir.join(name).try_exists().unwrap_or(true))
        })
}

struct Walk<'a> {
    progress: &'a Progress,
    dev: u64,
    skipped: usize,
    digest: DefaultHasher,
    reason: Option<&'static str>,
    latest: Option<SystemTime>,
}

impl<'a> Walk<'a> {
    fn new(progress: &'a Progress, dev: u64) -> Self {
        Self {
            progress,
            dev,
            skipped: 0,
            digest: DefaultHasher::new(),
            reason: None,
            latest: None,
        }
    }

    fn visit(&mut self, path: &Path, depth: usize, inspect: bool) -> u64 {
        if self.progress.cancelled.load(Relaxed) {
            return 0;
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            self.skipped += 1;
            return 0;
        };
        self.measure(path, &meta, depth, inspect)
    }

    fn measure(&mut self, path: &Path, meta: &Metadata, depth: usize, inspect: bool) -> u64 {
        self.progress.visited.fetch_add(1, Relaxed);
        if is_link(meta)
            || device(meta) != self.dev
            || depth > 128
            || (!meta.is_file() && !meta.is_dir())
        {
            self.reason = Some("包含链接、挂载点或特殊文件");
            self.skipped += 1;
            return 0;
        }
        if inspect {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| REPOSITORY_MARKERS.contains(&name))
            {
                self.reason = Some("版本库内容受保护");
            }
            path.hash(&mut self.digest);
            meta.len().hash(&mut self.digest);
            meta.file_type().hash(&mut self.digest);
            if let Ok(modified) = meta.modified() {
                modified.hash(&mut self.digest);
                self.latest = self.latest.max(Some(modified));
            } else {
                self.skipped += 1;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()).hash(&mut self.digest);
                if meta.is_file() && meta.nlink() > 1 {
                    self.reason = Some("包含硬链接，无法确定可释放空间");
                }
            }
        }
        if meta.is_file() {
            return meta.len();
        }
        // Usage totals can stream entries. Fingerprints require stable order.
        let mut skipped = 0;
        let entries = children(path, &mut skipped, self.progress);
        if !inspect {
            let total = self.sum_children(entries, depth, false);
            self.skipped += skipped;
            return total;
        }
        let mut entries: Vec<_> = entries.collect();
        self.skipped += skipped;
        if self.progress.cancelled.load(Relaxed) {
            return 0;
        }
        entries.sort_unstable_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
        self.sum_children(entries, depth, true)
    }

    fn sum_children(
        &mut self,
        entries: impl IntoIterator<Item = PathBuf>,
        depth: usize,
        inspect: bool,
    ) -> u64 {
        let mut total = 0u64;
        for entry in entries {
            if self.progress.cancelled.load(Relaxed) {
                break;
            }
            total = total.saturating_add(self.visit(&entry, depth + 1, inspect));
        }
        total
    }
}

fn snapshot(home: &Path, path: &Path, dev: u64, progress: &Progress) -> Result<Snapshot> {
    ensure!(path != home && path.starts_with(home), "路径超出扫描范围");
    let meta = direct_metadata(path).context("路径消失或指向已改变")?;
    let mut walk = Walk::new(progress, dev);
    let bytes = walk.measure(path, &meta, 0, true);
    progress.check_cancelled()?;
    if walk.skipped > 0 && walk.reason.is_none() {
        walk.reason = Some("无法读取完整目录");
    }
    Ok(Snapshot {
        is_dir: meta.is_dir(),
        bytes,
        fingerprint: walk.digest.finish(),
        skipped: walk.skipped,
        reason: walk.reason,
        modified: walk.latest,
    })
}

fn protection_reason(path: &Path, protected: &[PathBuf], repository: bool) -> Option<&'static str> {
    if !readable_path(path) {
        return Some("路径含无法安全显示的字符，已锁定");
    }
    if protected.iter().any(|p| overlaps(path, p)) {
        return Some("位于保护名单中或包含受保护项目");
    }
    repository.then_some("版本库内容受保护")
}

fn contains_root(roots: &BTreeSet<PathBuf>, path: &Path) -> bool {
    // Path ordering groups descendants immediately after their parent.
    roots
        .range::<Path, _>((Included(path), Unbounded))
        .next()
        .is_some_and(|root| root.starts_with(path))
}

fn visit_candidates(
    home: &Path,
    extra: &[PathBuf],
    mode: Mode,
    progress: &Progress,
    mut visit: impl FnMut(PathBuf, bool),
) -> Result<usize> {
    let mut skipped = 0;
    let mut known = BTreeSet::new();
    for (relative, _, _) in RULES {
        progress.check_cancelled()?;
        if (!cfg!(target_os = "macos") && relative.starts_with("Library/"))
            || (!cfg!(windows) && relative.starts_with("AppData/"))
        {
            continue;
        }
        let path = home.join(relative);
        if direct_metadata(&path).is_some_and(|m| m.is_dir()) {
            let parent = path.parent().context("无法确定上级目录")?;
            let repository = in_repository(home, parent);
            known.insert(path.clone());
            visit(path, repository);
        }
    }
    let cache = home.join(if cfg!(target_os = "macos") {
        "Library/Caches"
    } else {
        ".cache"
    });
    if direct_metadata(&cache).is_some_and(|m| m.is_dir()) {
        let repository = in_repository(home, &cache);
        for p in children(&cache, &mut skipped, progress) {
            if !contains_root(&known, &p) {
                visit(p, repository);
            }
        }
    }
    let mut roots: BTreeSet<_> = ["Downloads", "Desktop", "Documents", "Videos", "Movies"]
        .iter()
        .map(|name| home.join(name))
        .collect();
    for path in [
        dirs::download_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::video_dir(),
    ]
    .into_iter()
    .flatten()
    .chain(extra.iter().cloned())
    {
        if valid_extra(home, &path) {
            roots.insert(path);
        }
    }
    if mode == Mode::Full {
        let repository = in_repository(home, home);
        for path in children(home, &mut skipped, progress) {
            if !valid_extra(home, &path) {
                continue;
            }
            let Some(meta) = direct_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                roots.insert(path);
            } else {
                visit(path, repository);
            }
        }
    }
    for root in &roots {
        progress.check_cancelled()?;
        if !direct_metadata(root).is_some_and(|m| m.is_dir()) {
            continue;
        }
        // Siblings share ancestor checks during discovery only. Cleaning
        // checks for new repository markers again before every move.
        let repository = in_repository(home, root);
        for entry in children(root, &mut skipped, progress) {
            // An extra scan root is a container, never a cleanup target itself.
            if valid_extra(home, &entry) && !contains_root(&roots, &entry) {
                visit(entry, repository);
            }
        }
    }
    Ok(skipped)
}

pub fn scan(
    home: &Path,
    mount: Option<&Path>,
    settings: &ScanSettings,
    mode: Mode,
    progress: &Progress,
) -> Result<Report> {
    let started = Instant::now();
    progress.check_cancelled()?;
    let home_meta = direct_metadata(home)
        .filter(|m| m.is_dir() && home.parent().is_some())
        .context("主目录不可用")?;
    let dev = device(&home_meta);
    let usage_root = if mode == Mode::Full {
        let root = mount.context("无法确定磁盘挂载点，请刷新后重试")?;
        ensure!(
            home.starts_with(root) && device(&fs::metadata(root)?) == dev,
            "主目录所在磁盘已改变，请刷新后重试"
        );
        Some(root)
    } else {
        None
    };
    let mut skipped = 0;
    let mut items = vec![];
    let unreadable =
        visit_candidates(home, &settings.extra, mode, progress, |path, repository| {
            let Ok(snapshot) = snapshot(home, &path, dev, progress) else {
                skipped += 1;
                return;
            };
            skipped += snapshot.skipped;
            if let Some(item) = Item::classify(home, path, snapshot, settings, repository) {
                items.push(item);
            }
        })?;
    skipped += unreadable;
    progress.check_cancelled()?;
    items.sort_unstable_by(|a, b| b.bytes().cmp(&a.bytes()).then_with(|| a.path.cmp(&b.path)));
    let mut usage = vec![];
    if let Some(root) = usage_root {
        let mut walk = Walk::new(progress, dev);
        for entry in children(root, &mut skipped, progress) {
            progress.check_cancelled()?;
            let size = walk.visit(&entry, 0, false);
            if size > 0 {
                usage.push((entry, size));
            }
        }
        skipped += walk.skipped;
        usage.sort_by_key(|entry| Reverse(entry.1));
    }
    progress.check_cancelled()?;
    Ok(Report {
        mode,
        at: now(),
        items,
        usage,
        skipped,
        seconds: started.elapsed().as_secs_f32(),
    })
}

#[derive(Default)]
pub struct Outcome {
    pub moved: HashSet<PathBuf>,
    pub bytes: u64,
    pub failures: Vec<String>,
}

pub fn clean(home: &Path, protected: &[PathBuf], approved: &[Item]) -> Outcome {
    apply(home, protected, approved, |path| Ok(trash::delete(path)?))
}

fn apply(
    home: &Path,
    protected: &[PathBuf],
    approved: &[Item],
    mut recycle: impl FnMut(&Path) -> Result<()>,
) -> Outcome {
    let mut result = Outcome::default();
    for item in approved {
        let mut attempt = || -> Result<()> {
            ensure!(item.is_selected(), "未授权");
            let dev = device(&fs::metadata(home)?);
            let check = snapshot(home, &item.path, dev, &Progress::default())?;
            let parent = item.path.parent().context("无法确定上级目录")?;
            if let Some(reason) =
                protection_reason(&item.path, protected, in_repository(home, parent))
                    .or(check.reason)
            {
                bail!(reason);
            }
            ensure!(
                check == item.snapshot && direct_metadata(&item.path).is_some(),
                "扫描后已发生变化，请重新扫描"
            );
            recycle(&item.path).context("回收站操作失败")
        };
        match attempt() {
            Ok(()) => {
                result.bytes += item.bytes();
                result.moved.insert(item.path.clone());
            }
            Err(e) => result.failures.push(format!("{} · {e:#}", item.title)),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let cache = home.join(".cache/pip/wheels");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("data"), "abc").unwrap();
        fs::create_dir(home.join("Downloads")).unwrap();
        fs::File::create(home.join("Downloads/my-secret.zip"))
            .unwrap()
            .set_len(2 * MB)
            .unwrap();
        (dir, home)
    }

    fn quick(home: &Path) -> Report {
        let s = ScanSettings {
            large_mb: 1,
            ..ScanSettings::default()
        };
        scan(home, None, &s, Mode::Quick, &Progress::default()).unwrap()
    }

    #[test]
    fn only_whitelisted_caches_are_preselected_and_model_data_is_anonymous() {
        let (_dir, home) = fixture();
        let report = quick(&home);
        assert_eq!(report.items.len(), 2);
        assert_eq!(
            report.selected().next().unwrap().path,
            home.join(".cache/pip")
        );
        assert_eq!(report.selected().count(), 1);
        assert_eq!(report.summary().review.bytes, 2 * MB);
        let text = crate::ai::request(&report).unwrap().prompt;
        assert!(!text.contains("secret"));
        assert!(!text.contains(&home.display().to_string()));
    }

    #[test]
    fn a_regular_file_at_a_cache_path_is_not_preselected() {
        let (_dir, home) = fixture();
        fs::File::create(home.join(".cache/yarn"))
            .unwrap()
            .set_len(2 * MB)
            .unwrap();
        let report = quick(&home);
        let summary = report.summary();
        assert_eq!(summary.cache.bytes, 3);
        assert_eq!(summary.review.bytes, 4 * MB);
    }

    #[test]
    fn recheck_rejects_nested_edits_and_unapproved_items() {
        let (_dir, home) = fixture();
        let report = quick(&home);
        fs::write(home.join(".cache/pip/wheels/data"), "changed").unwrap();
        let out = apply(&home, &[], &report.items, |_| panic!("must skip"));
        assert_eq!(out.failures.len(), 2);
    }

    #[test]
    fn late_protection_prevents_moving_a_parent_directory() {
        let (_dir, home) = fixture();
        let report = quick(&home);
        let state = ScanSettings {
            protect: vec![home.join(".cache/pip/wheels/data")],
            ..ScanSettings::default()
        };
        let out = apply(&home, &state.protect, &report.items, |_| {
            panic!("must skip")
        });
        assert!(out.moved.is_empty());
        let report = scan(&home, None, &state, Mode::Quick, &Progress::default()).unwrap();
        assert_eq!(report.items[0].group, Group::Locked);
    }

    #[test]
    fn new_repository_marker_overrides_scan_time_checks() {
        let (_dir, home) = fixture();
        let report = quick(&home);
        fs::write(home.join(".cache/.git"), "gitdir: elsewhere").unwrap();
        let out = apply(&home, &[], &report.items, |_| panic!("must skip"));
        assert!(out.failures.iter().any(|s| s.contains("版本库")));
        assert_eq!(quick(&home).selected().count(), 0);
    }

    #[test]
    fn protects_repositories_and_deduplicates_extra_roots() {
        let (_dir, home) = fixture();
        let inner = home.join("Downloads/proj");
        fs::create_dir_all(inner.join(".git")).unwrap();
        fs::File::create(inner.join("asset"))
            .unwrap()
            .set_len(3 * MB)
            .unwrap();
        let s = ScanSettings {
            extra: vec![inner.clone(), inner, home.clone()],
            large_mb: 1,
            ..ScanSettings::default()
        };
        let report = scan(&home, Some(&home), &s, Mode::Full, &Progress::default()).unwrap();
        assert_eq!(report.summary().locked.bytes, 3 * MB);
        assert_eq!(report.usage[0], (home.join("Downloads"), 5 * MB));
        assert_eq!(report.items.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn full_scan_streams_deep_usage_without_following_links() {
        let (_dir, home) = fixture();
        let downloads = home.join("Downloads");
        let deep = downloads.join("tree").join("d/".repeat(32));
        fs::create_dir_all(&deep).unwrap();
        fs::File::create(deep.join("first"))
            .unwrap()
            .set_len(2 * MB)
            .unwrap();
        fs::write(deep.join("second"), "data").unwrap();
        std::os::unix::fs::symlink(&downloads, deep.join("loop")).unwrap();
        let settings = ScanSettings {
            large_mb: 1,
            ..ScanSettings::default()
        };
        let report = scan(
            &home,
            Some(&home),
            &settings,
            Mode::Full,
            &Progress::default(),
        )
        .unwrap();
        assert_eq!(report.usage[0], (downloads, 4 * MB + 4));
        let summary = report.summary();
        assert_eq!(summary.locked.bytes, 2 * MB + 4);
        assert_eq!(summary.reviewable_bytes(), 2 * MB + 3);
        assert_eq!(summary.selected.bytes, 3);
        assert_eq!(report.skipped, 2);
    }

    #[cfg(unix)]
    #[test]
    fn substituted_parent_and_symlink_loops_are_never_followed() {
        let (_dir, home) = fixture();
        let report = quick(&home);
        fs::rename(home.join(".cache"), home.join("other")).unwrap();
        std::os::unix::fs::symlink(home.join("other"), home.join(".cache")).unwrap();
        apply(&home, &[], &report.items, |_| panic!("must skip"));
        std::os::unix::fs::symlink(&home, home.join("Downloads/loop")).unwrap();
        assert_eq!(quick(&home).items.len(), 1);
    }

    #[test]
    fn full_scan_rejects_missing_mount_before_walking() {
        let (_dir, home) = fixture();
        let progress = Progress::default();
        assert!(scan(&home, None, &ScanSettings::default(), Mode::Full, &progress).is_err());
        assert_eq!(progress.visited.load(Relaxed), 0);
    }

    #[cfg(unix)]
    #[test]
    fn ambiguous_paths_cannot_be_selected_or_break_saved_protections() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let (_dir, home) = fixture();
        let invalid = home.join("Downloads").join(OsStr::from_bytes(b"file\xff"));
        let multiline = home.join("Downloads/name\nother");
        for path in [&invalid, &multiline] {
            fs::File::create(path).unwrap().set_len(2 * MB).unwrap();
        }
        let report = quick(&home);
        let mut state = crate::state::State::default();
        for item in &report.items {
            if item.selectable() {
                state.scan.protect.push(item.path.clone());
            }
        }
        state.save(&home.join("state.json")).unwrap();
        for path in [invalid, multiline] {
            let item = report.items.iter().find(|item| item.path == path).unwrap();
            assert!(!item.selectable());
            assert!(!item.title.contains('\n'));
        }
    }

    #[test]
    fn directory_enumeration_stops_between_entries() {
        let (_dir, home) = fixture();
        let progress = Progress::default();
        let mut skipped = 0;
        let mut entries = children(&home, &mut skipped, &progress);
        assert!(entries.next().is_some());
        progress.cancelled.store(true, Relaxed);
        assert!(entries.next().is_none());
    }

    #[test]
    fn cancellation_returns_no_partial_approvals() {
        let (_dir, home) = fixture();
        let progress = Progress::default();
        progress.cancelled.store(true, Relaxed);
        let err = scan(
            &home,
            Some(&home),
            &ScanSettings::default(),
            Mode::Full,
            &progress,
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "扫描已取消");
        assert_eq!(progress.visited.load(Relaxed), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn real_trash_moves_only_the_approved_fixture() {
        // Scope the freedesktop trash directory to a child process, without
        // changing environment variables under other test threads.
        if std::env::var_os("ZPURGE_TRASH_CHILD").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "scan::tests::real_trash_moves_only_the_approved_fixture",
                ])
                .env("ZPURGE_TRASH_CHILD", "1")
                .env("XDG_DATA_HOME", dir.path())
                .status()
                .unwrap();
            assert!(status.success());
            assert!(dir.path().join("Trash/files/pip/wheels/data").is_file());
            return;
        }
        let (_dir, home) = fixture();
        let report = quick(&home);
        let out = clean(&home, &[], &report.selected().cloned().collect::<Vec<_>>());
        assert!(out.failures.is_empty(), "{:?}", out.failures);
        assert_eq!(out.bytes, 3);
        assert!(!home.join(".cache/pip").exists());
        assert!(home.join("Downloads/my-secret.zip").exists());
    }
}
