//! The workspace outlives its window so checks, scans and selections survive a tray round trip.
#[cfg(target_os = "linux")]
mod wayland;

use gpui_kit::{
    AnyWindowHandle, App, AsyncApp, Entity, QuitMode, WindowBounds, WindowOptions,
    component::TitleBar, size,
};
use smol::channel;

use super::*;
use crate::tray::{self, Action, Activity, Status};

pub fn run(home: PathBuf, config: PathBuf, state: State) {
    let (actions, commands) = channel::unbounded();
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    let reopen = actions.clone();
    app.on_reopen(move |_| {
        let _ = reopen.try_send((Action::Show, None));
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::component::set_locale("zh-CN");
        let opening = gpui_kit::open_window(options(cx), cx, move |window, cx| {
            cx.new(|cx| Workspace::new(home, config, state, window, cx))
        });
        cx.spawn(async move |cx| {
            let view = match opening.await {
                Ok((_, view)) => view,
                Err(error) => {
                    eprintln!("无法打开主窗口 · {error:#}");
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            cx.update(|cx| connect_tray(&view, actions, cx));
            while let Ok(action) = commands.recv().await {
                // Serialize window creation even on repeated clicks.
                if let Err(error) = dispatch(&view, action, cx).await {
                    eprintln!("无法恢复主窗口 · {error:#}");
                    view.update(cx, |this, cx| {
                        if !this.tray_available && cx.windows().is_empty() {
                            this.request_exit(cx, App::quit);
                        }
                    });
                }
            }
        })
        .detach();
    });
}

pub(super) fn observe_close(view: &Entity<Workspace>, cx: &mut App, quit: impl Fn(&App) + 'static) {
    cx.set_quit_mode(QuitMode::Explicit);
    let owner = view.clone();
    cx.on_window_closed(move |cx, _| {
        if !cx.windows().is_empty() {
            return;
        }
        owner.update(cx, |this, cx| {
            this.stats = None;
            if !this.stay_in_tray() {
                this.request_exit(cx, &quit);
            }
        });
    })
    .detach();
}

fn connect_tray(view: &Entity<Workspace>, actions: channel::Sender<tray::Command>, cx: &mut App) {
    cx.activate(true);
    observe_close(view, cx, App::quit);
    let config = view.read(cx).config.clone();
    let reopen = actions.clone();
    cx.background_spawn(async move {
        while !reopen.is_closed() {
            smol::Timer::after(Duration::from_secs(1)).await;
            if guard::take_reopen_request(&config) {
                let _ = reopen.try_send((Action::Show, None));
            }
        }
    })
    .detach();

    // Each snapshot fully replaces the previous one. Commands use a separate queue.
    let (changes, updates) = channel::bounded(1);
    let initial = view.read(cx).tray_status();
    let mut last = initial;
    cx.observe(view, move |view, cx| {
        let status = view.read(cx).tray_status();
        if last != status {
            last = status;
            let _ = changes.force_send(status);
        }
    })
    .detach();
    cx.spawn(async move |_| tray::run(actions, initial, updates).await)
        .detach();
}

fn options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(776.)), cx)),
        window_min_size: Some(size(px(920.), px(610.))),
        app_id: Some("zpurge".into()),
        ..TitleBar::window_options()
    }
}

pub(super) async fn dispatch(
    view: &Entity<Workspace>,
    (action, token): tray::Command,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    match action {
        Action::Available(available) => {
            let restore = view.update(cx, |this, cx| {
                let lost_host = this.tray_available && !available;
                this.tray_available = available;
                cx.notify();
                lost_host && cx.windows().is_empty()
            });
            if !restore {
                return Ok(());
            }
        }
        Action::Check => {
            view.update(cx, |this, cx| this.check(true, cx));
            return Ok(());
        }
        Action::ToggleGuard => {
            view.update(cx, Workspace::toggle_guard);
            return Ok(());
        }
        Action::Quit => {
            view.update(cx, |this, cx| {
                if !matches!(this.job, Some(Job::Clean { .. })) {
                    this.cancel_scan();
                    cx.quit();
                }
            });
            return Ok(());
        }
        Action::Show | Action::Open(_) | Action::Scan(_) => {}
    }

    let window = restore_window(view, cx).await?;
    window.update(cx, |_, window, cx| {
        activate(window, token, cx);
        // Do not replace a report under an outstanding cleanup confirmation.
        if !window.has_active_dialog(cx) {
            view.update(cx, |this, cx| match action {
                Action::Open(page) => this.navigate(page, cx),
                Action::Scan(mode) => this.start_scan(mode, cx),
                _ => {}
            });
        }
    })
}

async fn restore_window(
    view: &Entity<Workspace>,
    cx: &mut AsyncApp,
) -> anyhow::Result<AnyWindowHandle> {
    if let Some(window) = cx.update(|cx| cx.windows().first().copied()) {
        return Ok(window);
    }

    let owner = view.clone();
    let (window, _) = cx
        .update(|cx| {
            gpui_kit::open_window(options(cx), cx, move |window, cx| {
                owner.update(cx, |this, cx| this.attach_window(window, cx));
                owner
            })
        })
        .await?;
    Ok(window)
}

fn activate(window: &mut Window, _token: Option<String>, cx: &mut App) {
    cx.activate(true);
    if window.is_window_active() {
        return;
    }
    #[cfg(target_os = "linux")]
    if _token
        .and_then(|token| wayland::activate(window, token))
        .is_some()
    {
        return;
    }
    window.activate_window();
}

impl Workspace {
    fn request_exit(&mut self, cx: &App, quit: impl FnOnce(&App)) {
        // Finish moving the approved files and save the result before exiting.
        if let Some(Job::Clean { quit_on_finish }) = &mut self.job {
            *quit_on_finish = true;
        } else {
            self.cancel_scan();
            quit(cx);
        }
    }

    pub(super) fn tray_status(&self) -> Status {
        let free = self.disk.as_ref().map(|d| d.free);
        Status {
            free,
            low: free.is_some_and(|n| self.state.is_low_space(n)),
            threshold_gb: self.state.threshold_gb,
            guard: self.state.guard,
            checking: self.checking,
            activity: match self.job {
                None => Activity::Idle,
                Some(Job::Clean { .. }) => Activity::Cleaning,
                Some(_) => Activity::Busy,
            },
        }
    }
}
