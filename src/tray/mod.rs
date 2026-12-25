//! Platform callbacks enqueue commands. Only GPUI's foreground task touches the workspace.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "macos"))]
mod native;

use smol::channel::{Receiver, Sender};

use crate::{app::Page, guard, scan::Mode};

/// Wayland uses a one-shot activation token supplied with the input event.
pub type Command = (Action, Option<String>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Show,
    Open(Page),
    Scan(Mode),
    Check,
    ToggleGuard,
    Quit,
    Available(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Busy,
    Cleaning,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub free: Option<u64>,
    pub low: bool,
    pub threshold_gb: u64,
    pub guard: bool,
    pub checking: bool,
    pub activity: Activity,
}

enum Entry {
    Separator,
    Item {
        label: String,
        action: Action,
        enabled: bool,
    },
}

impl Status {
    fn space(&self) -> String {
        match self.free {
            Some(free) => {
                let label = if self.low {
                    "空间不足"
                } else {
                    "主磁盘"
                };
                format!("{label} · 剩余 {}", crate::state::bytes(free))
            }
            None if self.checking => "正在读取磁盘容量…".into(),
            None => "无法读取磁盘容量".into(),
        }
    }

    fn tooltip(&self) -> String {
        let guard = guard::status_label(self.guard);
        format!("Zpurge · {} · {guard}", self.space())
    }

    fn menu(&self) -> Vec<Entry> {
        use Action::*;
        use Entry::{Item, Separator};

        let item = |label: &str, action| Item {
            label: label.into(),
            action,
            enabled: match action {
                Scan(_) => self.activity == Activity::Idle,
                Check => !self.checking,
                Quit => self.activity != Activity::Cleaning,
                _ => true,
            },
        };
        let open = |page: Page| item(page.title(), Open(page));
        vec![
            item("显示主窗口", Show),
            item(&self.space(), Open(Page::Home)),
            Separator,
            item(Mode::Quick.title(), Scan(Mode::Quick)),
            item(Mode::Full.title(), Scan(Mode::Full)),
            open(Page::Review),
            Separator,
            item(
                &format!("{} · 提醒线 {} GB", Page::Guard.title(), self.threshold_gb),
                Open(Page::Guard),
            ),
            item(
                if self.checking {
                    "正在检查…"
                } else {
                    "立即检查"
                },
                Check,
            ),
            item(guard::toggle_label(self.guard), ToggleGuard),
            Separator,
            open(Page::Performance),
            open(Page::Engines),
            open(Page::Settings),
            Separator,
            item("退出 Zpurge", Quit),
        ]
    }
}

async fn icon() -> image::ImageResult<image::RgbaImage> {
    smol::unblock(|| {
        let png = include_bytes!("../../packaging/zpurge.png");
        Ok(image::load_from_memory(png)?.thumbnail(32, 32).into_rgba8())
    })
    .await
}

// Keep checking the tray host even when a paused guard sends no new status.
async fn next_status(updates: &Receiver<Status>, current: Status) -> Option<Status> {
    if cfg!(target_os = "macos") {
        return updates.recv().await.ok();
    }
    smol::future::or(async { updates.recv().await.ok() }, async {
        smol::Timer::after(std::time::Duration::from_secs(15)).await;
        Some(current)
    })
    .await
}

pub async fn run(actions: Sender<Command>, initial: Status, updates: Receiver<Status>) {
    #[cfg(target_os = "linux")]
    use linux as platform;
    #[cfg(any(windows, target_os = "macos"))]
    use native as platform;

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    if let Err(error) = platform::run(actions.clone(), initial, updates).await {
        eprintln!("系统托盘不可用 · {error:#}");
        let _ = actions.try_send((Action::Available(false), None));
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (initial, updates);
        let _ = actions.try_send((Action::Available(false), None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tracks_space_guard_and_in_progress_actions() {
        let mut status = Status {
            free: Some(5 * crate::state::GB),
            low: true,
            threshold_gb: 5,
            guard: true,
            activity: Activity::Cleaning,
            checking: true,
        };
        let button = |status: &Status, key| {
            status
                .menu()
                .into_iter()
                .find_map(|entry| match entry {
                    Entry::Item {
                        action,
                        enabled,
                        label,
                    } if action == key => Some((enabled, label)),
                    _ => None,
                })
                .unwrap()
        };
        assert!(status.tooltip().contains("空间不足"));
        assert!(
            button(&status, Action::Open(Page::Guard))
                .1
                .contains("5 GB")
        );
        assert!(!button(&status, Action::Scan(Mode::Full)).0);
        assert!(!button(&status, Action::Check).0);
        assert!(!button(&status, Action::Quit).0);
        assert_eq!(button(&status, Action::ToggleGuard).1, "暂停守护");
        status.activity = Activity::Busy;
        assert!(!button(&status, Action::Scan(Mode::Quick)).0);
        assert!(button(&status, Action::Quit).0);
        status.activity = Activity::Idle;
        assert!(button(&status, Action::Scan(Mode::Quick)).0);
        status.guard = false;
        status.checking = false;
        assert!(status.tooltip().contains("守护已暂停"));
        assert!(button(&status, Action::Check).0);
        assert_eq!(button(&status, Action::ToggleGuard).1, "开启守护");
    }
}
