use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use sysinfo::{MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Default, Clone)]
pub struct Disk {
    pub mount: PathBuf,
    pub total: u64,
    pub free: u64,
}

impl Disk {
    #[cfg(unix)]
    pub fn read(home: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;

        // sysinfo omits some mounts (including tmpfs and NFS). Query the
        // filesystem containing home directly instead of guessing by prefix.
        let stats = rustix::fs::statvfs(home).ok()?;
        let total = stats.f_blocks.checked_mul(stats.f_frsize)?;
        let free = stats.f_bavail.checked_mul(stats.f_frsize)?;
        if total == 0 || free > total {
            return None;
        }
        let dev = home.metadata().ok()?.dev();
        let mut mount = home;
        while let Some(parent) = mount.parent() {
            if parent.metadata().ok()?.dev() != dev {
                break;
            }
            mount = parent;
        }
        Some(Self {
            mount: mount.into(),
            total,
            free,
        })
    }

    #[cfg(not(unix))]
    pub fn read(home: &Path) -> Option<Self> {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        disks
            .iter()
            .filter(|d| {
                #[cfg(windows)]
                let mount = d
                    .mount_point()
                    .canonicalize()
                    .unwrap_or_else(|_| d.mount_point().into());
                #[cfg(not(windows))]
                let mount = d.mount_point();
                home.starts_with(mount) && d.total_space() > 0
            })
            .max_by_key(|d| d.mount_point().components().count())
            .map(|d| Self {
                mount: d
                    .mount_point()
                    .canonicalize()
                    .unwrap_or_else(|_| d.mount_point().into()),
                total: d.total_space(),
                free: d.available_space(),
            })
    }

    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

#[cfg(all(test, unix))]
#[test]
fn disk_matches_the_home_filesystem() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let disk = Disk::read(&home).unwrap();
    assert!(home.starts_with(&disk.mount));
    assert_eq!(
        disk.mount.metadata().unwrap().dev(),
        home.metadata().unwrap().dev()
    );
    assert!(disk.free <= disk.total && disk.total > 0);
}

#[derive(Default, Clone)]
pub struct Stats {
    pub cpu: f32,
    pub ram: u64,
    pub total: u64,
    pub upload: u64,
    pub download: u64,
    pub apps: Vec<(String, u64, f32)>,
}

pub struct Monitor {
    system: System,
    networks: Networks,
    at: Instant,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            system: System::new(),
            networks: Networks::new(),
            at: Instant::now(),
        }
    }
}

impl Monitor {
    pub fn sample(&mut self) -> Stats {
        self.system.refresh_cpu_usage();
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::new().with_ram());
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            ProcessRefreshKind::new().with_memory().with_cpu(),
        );
        self.networks.refresh_list();
        let seconds = self.at.elapsed().as_secs_f64().max(0.1);
        self.at = Instant::now();
        let mut stats = Stats {
            cpu: self.system.global_cpu_usage(),
            ram: self.system.used_memory(),
            total: self.system.total_memory(),
            ..Stats::default()
        };
        for (name, data) in &self.networks {
            if name != "lo" && name != "lo0" {
                stats.download += (data.received() as f64 / seconds) as u64;
                stats.upload += (data.transmitted() as f64 / seconds) as u64;
            }
        }
        let cores = self.system.cpus().len().max(1) as f32;
        let mut groups = std::collections::HashMap::new();
        for p in self.system.processes().values() {
            let entry = groups.entry(p.name().to_string_lossy()).or_insert((0, 0.0));
            entry.0 += p.memory();
            entry.1 += p.cpu_usage() / cores;
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        const LIMIT: usize = 15;
        if groups.len() > LIMIT {
            groups.select_nth_unstable_by_key(LIMIT, |(_, (ram, _))| std::cmp::Reverse(*ram));
            groups.truncate(LIMIT);
        }
        groups.sort_unstable_by_key(|(_, (ram, _))| std::cmp::Reverse(*ram));
        stats.apps = groups
            .into_iter()
            .map(|(name, (ram, cpu))| (name.into_owned(), ram, cpu))
            .collect();
        stats
    }
}
