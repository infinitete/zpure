#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod app;
mod guard;
mod monitor;
mod scan;
mod state;

use anyhow::{Context, Result};
use gpui_kit::{
    AppContext as _, TaskExt as _, WindowBounds, WindowOptions, component::TitleBar, px, size,
};

fn main() -> Result<()> {
    let guard_only = match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|s| s.to_str())
    {
        Some("--guard") => true,
        Some("--version" | "-V") => {
            println!("zpurge {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!(
                "zpurge            打开桌面应用\nzpurge --guard    仅运行空间守护\nzpurge --version  显示版本"
            );
            return Ok(());
        }
        Some(other) => anyhow::bail!("未知参数 {other}"),
        None => false,
    };
    let home = dirs::home_dir().context("无法定位主目录")?.canonicalize()?;
    let config = dirs::config_dir()
        .context("无法定位配置目录")?
        .join("zpurge/state.json");
    if guard_only {
        return guard::run(&home, &config);
    }
    let _lock = guard::acquire_for_window(&config)?;
    let state = state::State::load(&config)
        .with_context(|| format!("无法读取 {}，为保留保护名单，已停止启动", config.display()))?;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale("zh-CN");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1100.), px(776.)), cx)),
                window_min_size: Some(size(px(920.), px(610.))),
                app_id: Some("zpurge".into()),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Zpurge");
                cx.new(|cx| app::Workspace::new(home, config, state, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
