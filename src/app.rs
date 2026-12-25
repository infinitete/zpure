pub mod desktop;
mod view;

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

use gpui_kit::{
    AppContext as _, Context, PathPromptOptions, Window,
    component::{Theme, ThemeMode, WindowExt as _},
    px, rgb,
};

use crate::{
    ai::{self, Engine},
    guard,
    monitor::{Disk, Monitor, Stats},
    scan::{self, Group, Mode, Progress, Report},
    state::{Appearance, State, bytes, now},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Home,
    Review,
    Guard,
    Performance,
    Engines,
    Settings,
}

impl Page {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Home => "概览",
            Self::Review => "清理审查",
            Self::Guard => "空间守护",
            Self::Performance => "性能与网速",
            Self::Engines => "AI 引擎",
            Self::Settings => "设置",
        }
    }
}

enum Job {
    Scan(Mode, Arc<Progress>),
    Analyze,
    Clean { quit_on_finish: bool },
}

struct Workspace {
    home: PathBuf,
    config: PathBuf,
    state: State,
    page: Page,
    disk: Option<Disk>,
    checking: bool,
    tray_available: bool,
    next_check: i64,
    report: Option<Report>,
    filter: Option<Group>,
    page_num: usize,
    job: Option<Job>,
    message: Option<String>,
    failures: Vec<String>,
    stats: Option<Stats>,
    engines: Vec<Engine>,
}

impl Workspace {
    fn new(
        home: PathBuf,
        config: PathBuf,
        state: State,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            home,
            config,
            state,
            page: Page::Home,
            disk: None,
            checking: false,
            tray_available: false,
            next_check: 0,
            report: None,
            filter: None,
            page_num: 0,
            job: None,
            message: None,
            failures: vec![],
            stats: None,
            engines: Vec::new(),
        };
        this.attach_window(window, cx);
        cx.on_release(|this, _| this.cancel_scan()).detach();
        this.check(false, cx);
        Self::start_timer(cx);
        this
    }

    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Job::Clean { quit_on_finish }) = &mut self.job {
            *quit_on_finish = false;
        }
        window.set_window_title("Zpurge");
        self.apply_theme(window, cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            if this.state.appearance == Appearance::System {
                this.apply_theme(window, cx);
            }
        })
        .detach();
    }

    fn apply_theme(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state.appearance {
            Appearance::System => Theme::sync_system_appearance(Some(window), cx),
            Appearance::Light => Theme::change(ThemeMode::Light, Some(window), cx),
            Appearance::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        }
        Theme::update(cx, |theme| {
            theme.primary = rgb(0xe96b28).into();
            theme.primary_hover = rgb(0xd45b1c).into();
            theme.primary_active = rgb(0xb74e18).into();
            theme.primary_foreground = rgb(0xffffff).into();
            theme.button_primary = theme.primary;
            theme.button_primary_hover = theme.primary_hover;
            theme.button_primary_active = theme.primary_active;
            theme.button_primary_foreground = theme.primary_foreground;
            theme.radius = px(8.);
        });
    }

    fn start_timer(cx: &mut Context<Self>) {
        cx.spawn(async move |owner, cx| {
            let mut monitor: Option<Monitor> = None;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(perf) = owner.update(cx, |this, cx| {
                    if this.state.guard && now() >= this.next_check {
                        this.check(true, cx);
                    }
                    if cx.windows().is_empty() {
                        return false;
                    }
                    if (this.page == Page::Guard && this.state.guard)
                        || matches!(this.job, Some(Job::Scan(..)))
                    {
                        cx.notify();
                    }
                    this.page == Page::Performance
                }) else {
                    break;
                };
                if !perf {
                    monitor = None;
                    continue;
                }
                let (next, stats) = cx
                    .background_spawn(async move {
                        let mut monitor = monitor.unwrap_or_default();
                        let sample = monitor.sample();
                        (monitor, sample)
                    })
                    .await;
                monitor = Some(next);
                let _ = owner.update(cx, |this, cx| {
                    if this.page == Page::Performance && !cx.windows().is_empty() {
                        this.stats = Some(stats);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.state.save(&self.config) {
            self.message = Some(format!("配置未保存 · {e}"));
        }
        cx.notify();
    }

    fn cancel_scan(&self) {
        if let Some(Job::Scan(_, progress)) = &self.job {
            progress.cancelled.store(true, Relaxed);
        }
    }

    fn toggle_guard(&mut self, cx: &mut Context<Self>) {
        self.state.guard = !self.state.guard;
        if self.state.guard {
            self.check(true, cx);
        }
        self.save(cx);
    }

    fn stay_in_tray(&self) -> bool {
        self.tray_available && self.state.close_to_tray
    }

    fn check(&mut self, log: bool, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.next_check = now() + self.state.interval_seconds();
        let home = self.home.clone();
        cx.spawn(async move |owner, cx| {
            let disk = cx.background_spawn(async move { Disk::read(&home) }).await;
            let alert = owner.update(cx, |this, cx| {
                this.disk = disk;
                cx.notify();
                if let Some(d) = &this.disk {
                    let free = d.free;
                    let alert = this.state.should_alert(free, now());
                    if log || alert {
                        this.state.record_check(free);
                        if alert {
                            return Some(this.state.alert_body(free));
                        }
                        this.save(cx);
                    }
                } else {
                    this.message = Some("无法读取主目录所在磁盘的容量".into());
                }
                this.checking = false;
                None
            });
            if let Ok(Some(body)) = alert {
                let sent = cx
                    .background_spawn(async move { guard::notify(&body) })
                    .await;
                let _ = owner.update(cx, |this, cx| {
                    this.checking = false;
                    if let Err(e) = this.state.record_alert(sent) {
                        this.message = Some(format!("{e:#}"));
                    }
                    this.save(cx);
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Engines && self.engines.is_empty() {
            self.detect_engines(cx);
        }
        if page != Page::Performance {
            self.stats = None;
        }
        self.page = page;
        cx.notify();
    }

    fn detect_engines(&mut self, cx: &mut Context<Self>) {
        self.engines.clear();
        cx.spawn(async move |owner, cx| {
            let engines = cx
                .background_spawn(async { Engine::detect_installed() })
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.engines = engines;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn start_scan(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let progress = Arc::new(Progress::default());
        self.job = Some(Job::Scan(mode, progress.clone()));
        self.message = None;
        let home = self.home.clone();
        let settings = self.state.scan.clone();
        self.navigate(Page::Review, cx);
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_spawn(async move {
                    let mount = if mode == Mode::Full {
                        Disk::read(&home).map(|d| d.mount)
                    } else {
                        None
                    };
                    scan::scan(&home, mount.as_deref(), &settings, mode, &progress)
                })
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.job = None;
                match result {
                    Ok(report) => {
                        let size = report.summary().reviewable_bytes();
                        this.state.record(
                            mode.title(),
                            format!("共 {} 项 · 可审查 {}", report.items.len(), bytes(size)),
                        );
                        this.report = Some(report);
                        this.failures.clear();
                        this.filter = None;
                        this.page_num = 0;
                        this.save(cx);
                    }
                    Err(e) => this.message = Some(e.to_string()),
                }
                this.check(false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_advice(&mut self) {
        if let Some(report) = &mut self.report {
            for item in &mut report.items {
                item.advice = None;
            }
        }
    }

    fn analyze(&mut self, cx: &mut Context<Self>) {
        let engine = self.state.engine;
        if self.job.is_some() {
            return;
        }
        if engine == Engine::Local {
            self.navigate(Page::Engines, cx);
            return;
        }
        self.clear_advice();
        let Some(request) = self.report.as_ref().and_then(ai::request) else {
            self.message = Some("暂无可分析项目".into());
            cx.notify();
            return;
        };
        self.job = Some(Job::Analyze);
        self.message = None;
        cx.spawn(async move |owner, cx| {
            let result = cx
                .background_spawn(async move { ai::analyze(engine, request).await })
                .await;
            let _ = owner.update(cx, |this, cx| {
                this.job = None;
                match result {
                    Ok(notes) => {
                        let mut count = 0;
                        if let Some(report) = &mut this.report {
                            for note in notes {
                                if let Some(item) =
                                    report.items.get_mut(note.id).filter(|i| i.selectable())
                                {
                                    item.advice = Some(note.advice);
                                    count += 1;
                                }
                            }
                        }
                        this.message = Some(format!(
                            "{} 返回了 {count} 条建议，勾选状态保持不变",
                            engine.name()
                        ));
                    }
                    Err(e) => this.message = Some(format!("{e} · 继续使用本地规则")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let Some(report) = &self.report else { return };
        let approved: Vec<_> = report.selected().cloned().collect();
        if approved.is_empty() {
            return;
        }
        let length = bytes(approved.iter().map(scan::Item::bytes).sum());
        let owner = cx.weak_entity();
        let approved = Arc::new(approved);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            use gpui_kit::{
                InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
                Styled as _, div,
            };
            let items = approved.clone();
            let owner = owner.clone();
            dialog
                .confirm()
                .width(px(530.))
                .title(format!("将 {} 项移至回收站？", items.len()))
                .description(format!(
                    "合计 {length}，含所有筛选下的勾选项。清空系统回收站后才会释放空间。"
                ))
                .child(
                    div()
                        .id("approval-list")
                        .max_h(px(206.))
                        .overflow_y_scroll()
                        .children(
                            items
                                .iter()
                                .map(|i| div().py_1().text_sm().child(scan::path_label(&i.path))),
                        ),
                )
                .cancel_text("取消")
                .ok_text("确认移入回收站")
                .on_ok(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| this.clean(items.clone(), cx));
                    true
                })
        });
    }

    fn clean(&mut self, approved: Arc<Vec<scan::Item>>, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        self.job = Some(Job::Clean {
            quit_on_finish: false,
        });
        self.message = None;
        let home = self.home.clone();
        let protected = self.state.scan.protect.clone();
        cx.spawn(async move |owner, cx| {
            let out = cx
                .background_spawn(async move { scan::clean(&home, &protected, &approved) })
                .await;
            let _ = owner.update(cx, |this, cx| {
                let quit = matches!(
                    this.job.take(),
                    Some(Job::Clean {
                        quit_on_finish: true
                    })
                );
                if let Some(report) = &mut this.report {
                    report.items.retain(|i| !out.moved.contains(&i.path));
                    for item in &mut report.items {
                        item.selected = false;
                    }
                }
                this.filter = None;
                this.page_num = 0;
                this.state.moved += out.bytes;
                let summary = format!(
                    "已移入回收站 {} 项 · {}，跳过 {} 项",
                    out.moved.len(),
                    bytes(out.bytes),
                    out.failures.len()
                );
                this.failures = out.failures;
                this.state.record("清理", summary.clone());
                this.message = Some(summary);
                this.save(cx);
                if quit {
                    cx.quit();
                } else {
                    this.check(false, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn protect(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let Some(item) = self.report.as_mut().and_then(|r| r.items.get_mut(index)) else {
            return;
        };
        if !item.selectable() {
            return;
        }
        self.state.scan.protect.push(item.path.clone());
        item.selected = false;
        item.group = Group::Locked;
        item.advice = None;
        item.description = "已加入保护名单，可在设置中移除";
        self.page_num = 0;
        self.message = Some("已加入保护名单".into());
        self.save(cx);
    }

    fn change_scope(&mut self, cx: &mut Context<Self>) {
        self.report = None;
        self.failures.clear();
        self.message = Some("扫描范围已更新，请重新扫描".into());
        self.save(cx);
    }

    fn choose_directory(&mut self, protect: bool, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择文件夹".into()),
        });
        cx.spawn(async move |owner, cx| {
            let selected = match prompt.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_spawn(async move {
                        path.canonicalize()
                            .map_err(|e| format!("无法读取所选目录 · {e}"))
                    })
                    .await
                }
                Ok(Ok(None)) => return,
                _ => Err("无法打开系统文件选择器".into()),
            };
            let _ = owner.update(cx, |this, cx| {
                if this.job.is_some() {
                    return;
                }
                match selected {
                    Ok(path) => this.add_directory(path, protect, cx),
                    Err(message) => this.message = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_directory(&mut self, path: PathBuf, protect: bool, cx: &mut Context<Self>) {
        if !scan::readable_path(&path) {
            self.message = Some("路径含无法安全显示或保存的字符，请选择其他目录".into());
            return;
        }
        if !protect && !scan::valid_extra(&self.home, &path) {
            self.message =
                Some("额外目录限主目录内的普通子文件夹，请避开隐藏目录和系统数据".into());
            return;
        }
        let dirs = if protect {
            &mut self.state.scan.protect
        } else {
            &mut self.state.scan.extra
        };
        if !dirs.contains(&path) {
            dirs.push(path);
            self.change_scope(cx);
        }
    }
}

#[cfg(test)]
mod tests;
