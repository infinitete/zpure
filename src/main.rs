#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod app;
mod guard;
mod monitor;
mod scan;
mod state;
mod tray;

use anyhow::{Context, Result};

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
    let Some(_lock) = guard::acquire_for_window(&config)? else {
        return Ok(());
    };
    let state = state::State::load(&config)
        .with_context(|| format!("无法读取 {}，为保留保护名单，已停止启动", config.display()))?;

    app::desktop::run(home, config, state);
    Ok(())
}
