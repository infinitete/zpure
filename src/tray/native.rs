use std::{collections::HashMap, sync::Arc};

use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use super::*;

// AppKit status items and Win32 menus must stay on the thread running the event loop.
pub(super) async fn run(
    actions: Sender<Command>,
    status: Status,
    updates: Receiver<Status>,
) -> anyhow::Result<()> {
    let image = icon().await?;
    let (width, height) = image.dimensions();
    let icon = Icon::from_rgba(image.into_raw(), width, height)?;
    let menu = Menu::new();
    let mut items = Vec::new();
    let mut commands = HashMap::new();
    for entry in status.menu() {
        match entry {
            Entry::Separator => menu.append(&PredefinedMenuItem::separator())?,
            Entry::Item {
                label,
                enabled,
                action,
            } => {
                let item = MenuItem::new(&label, enabled, None);
                commands.insert(item.id().clone(), action);
                menu.append(&item)?;
                items.push((item, label, enabled));
            }
        }
    }
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_tooltip(status.tooltip())
        .build()?;
    let sender = actions.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if let Some(action) = commands.get(event.id()) {
            let _ = sender.try_send((*action, None));
        }
    })));
    let sender = actions.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if cfg!(windows)
            && matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            )
        {
            let _ = sender.try_send((Action::Show, None));
        }
    }));
    // On Windows build() can succeed before Explorer registers our icon.
    // Keep the handle alive for TaskbarCreated and verify that the shell
    // accepts updates, even while the guard is paused.
    let mut current = status;
    let mut available = None;
    loop {
        let registered = match tray.set_tooltip(Some(current.tooltip())) {
            Ok(()) => true,
            Err(_) if cfg!(windows) => false,
            Err(error) => return Err(error.into()),
        };
        if available != Some(registered) {
            available = Some(registered);
            let _ = actions.try_send((Action::Available(registered), None));
        }
        let Some(status) = next_status(&updates, current).await else {
            break;
        };
        if status == current {
            continue;
        }
        current = status;
        let mut buttons = items.iter_mut();
        for entry in status.menu() {
            if let Entry::Item { label, enabled, .. } = entry
                && let Some((button, old_label, old_enabled)) = buttons.next()
            {
                if *old_label != label {
                    button.set_text(&label);
                    *old_label = label;
                }
                if *old_enabled != enabled {
                    button.set_enabled(enabled);
                    *old_enabled = enabled;
                }
            }
        }
    }
    Ok(())
}
