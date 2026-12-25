//! The GUI owns the state lock while open. A standalone watcher only holds it
//! for the duration of a check, so two processes never overwrite each other.
use std::{
    fs::{self, File, TryLockError},
    path::Path,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use notify_rust::Notification;

use crate::{
    monitor::Disk,
    state::{State, now},
};

pub struct StateLock(File);

impl Drop for StateLock {
    fn drop(&mut self) {
        // A concurrent fork can retain the same open file description until
        // exec. Release the lock explicitly even when another fd still exists.
        let _ = self.0.unlock();
    }
}

fn lock_state(config: &Path) -> Result<Option<StateLock>> {
    fs::create_dir_all(config.parent().context("无法确定配置目录")?)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(config.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(StateLock(lock))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub fn acquire_for_window(config: &Path) -> Result<StateLock> {
    for _ in 0..10 {
        if let Some(lock) = lock_state(config)? {
            return Ok(lock);
        }
        thread::sleep(Duration::from_millis(100));
    }
    bail!("Zpurge 正在运行，请切换到已打开的窗口")
}

pub fn notify(body: &str) -> Result<()> {
    Notification::new()
        .appname("Zpurge")
        .summary("Zpurge · 磁盘空间不足")
        .body(body)
        .show()?;
    Ok(())
}

#[derive(Default)]
struct Watcher {
    last_check: Option<i64>,
    last_alert: Option<i64>,
}

impl Watcher {
    fn check(
        &mut self,
        config: &Path,
        read_free: impl FnOnce() -> Result<u64>,
        send: impl FnOnce(&str) -> Result<()>,
    ) -> Result<()> {
        let Some(_lock) = lock_state(config)? else {
            return Ok(());
        };
        let mut state = State::load(config)?;
        let at = now();
        let recent = |timestamp: &i64| *timestamp <= at;
        let checked = state
            .last_check
            .filter(recent)
            .max(self.last_check.filter(recent));
        if !state.guard
            || checked.is_some_and(|last| at.saturating_sub(last) < state.interval_seconds())
        {
            return Ok(());
        }
        state.last_alert = state
            .last_alert
            .filter(recent)
            .max(self.last_alert.filter(recent));
        let free = read_free()?;
        state.record_check(free);
        if state.should_alert(free, now()) {
            let sent = send(&state.alert_body(free));
            if let Err(e) = state.record_alert(sent) {
                eprintln!("{e:#}");
            }
        }
        // A full disk can prevent saving precisely when a notification is due.
        self.last_check = state.last_check;
        self.last_alert = state.last_alert;
        state.save(config)
    }
}

pub fn run(home: &Path, config: &Path) -> Result<()> {
    let instance = lock_state(&config.with_file_name("guard.json"))?;
    if instance.is_none() {
        bail!("独立守护进程已在运行");
    }
    let mut watcher = Watcher::default();
    let free = || Ok(Disk::read(home).context("无法读取磁盘容量")?.free);
    loop {
        if let Err(error) = watcher.check(config, free, notify) {
            eprintln!("空间检查失败 · {error:#}");
        }
        thread::sleep(Duration::from_secs(15));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn releasing_lock_allows_reacquisition_while_a_duplicate_fd_exists() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("state.json");
        let lock = acquire_for_window(&config).unwrap();
        let _duplicate = lock.0.try_clone().unwrap();
        assert!(lock_state(&config).unwrap().is_none());
        drop(lock);
        assert!(lock_state(&config).unwrap().is_some());
    }

    #[test]
    fn guard_respects_the_window_lock_and_pause() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("state.json");
        let mut watcher = Watcher::default();
        let lock = acquire_for_window(&config).unwrap();
        watcher
            .check(&config, || panic!("locked"), |_| panic!())
            .unwrap();
        assert!(!config.exists());
        drop(lock);
        State {
            guard: false,
            ..State::default()
        }
        .save(&config)
        .unwrap();
        watcher
            .check(&config, || panic!("paused"), |_| panic!())
            .unwrap();
        assert!(State::load(&config).unwrap().events.is_empty());
    }

    #[test]
    fn failed_notification_can_retry_at_the_next_check() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("state.json");
        let mut watcher = Watcher::default();
        watcher
            .check(&config, || Ok(0), |_| bail!("offline"))
            .unwrap();
        let mut state = State::load(&config).unwrap();
        assert!(state.last_alert.is_none());
        assert!(state.should_alert(0, now()));
        state.last_check = None;
        state.save(&config).unwrap();
        watcher.last_check = None;
        watcher.check(&config, || Ok(0), |_| Ok(())).unwrap();
        let state = State::load(&config).unwrap();
        assert!(state.last_alert.is_some());
        assert!(!state.should_alert(0, now()));
    }

    #[test]
    fn saving_failure_keeps_schedule_and_cooldown_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("state.json");
        let mut watcher = Watcher::default();
        // Block the atomic rename after the notification has succeeded.
        let result = watcher.check(
            &config,
            || Ok(0),
            |_| {
                fs::create_dir(&config)?;
                Ok(())
            },
        );
        assert!(result.is_err());
        fs::remove_dir(&config).unwrap();
        watcher
            .check(&config, || panic!("checked too early"), |_| panic!())
            .unwrap();
        watcher.last_check = None;
        watcher
            .check(&config, || Ok(0), |_| panic!("duplicate notification"))
            .unwrap();
        let saved = State::load(&config).unwrap();
        assert!(saved.last_alert.is_some());
        assert!(!saved.should_alert(0, now()));
    }
}
