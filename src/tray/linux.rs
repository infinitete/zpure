use std::cell::Cell;

use anyhow::Context as _;
use ksni::{Tray, TrayMethods as _, menu::StandardItem};

use super::*;

struct Indicator {
    actions: Sender<Command>,
    status: Status,
    icon: ksni::Icon,
    available: Cell<bool>,
}

impl Tray for Indicator {
    fn id(&self) -> String {
        "zpurge".into()
    }

    fn title(&self) -> String {
        "Zpurge".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.status.tooltip(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _: i32, _: i32, token: Option<String>) {
        let _ = self.actions.try_send((Action::Show, token));
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.status
            .menu()
            .into_iter()
            .map(|entry| match entry {
                Entry::Separator => ksni::MenuItem::Separator,
                Entry::Item {
                    label,
                    action,
                    enabled,
                } => StandardItem {
                    label,
                    enabled,
                    activate: Box::new(move |tray: &mut Self, token| {
                        let _ = tray.actions.try_send((action, token));
                    }),
                    ..Default::default()
                }
                .into(),
            })
            .collect()
    }

    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        self.available.set(false);
        self.actions
            .try_send((Action::Available(false), None))
            .is_ok()
    }

    fn tray_available(&self) {
        self.available.set(true);
        let _ = self.actions.try_send((Action::Available(true), None));
    }
}

pub(super) async fn run(
    actions: Sender<Command>,
    status: Status,
    updates: Receiver<Status>,
) -> anyhow::Result<()> {
    let mut image = icon().await?;
    for pixel in image.pixels_mut() {
        // StatusNotifierItem uses network-order ARGB.
        pixel.0.rotate_right(1);
    }
    let indicator = Indicator {
        actions,
        status,
        available: Cell::new(true),
        icon: ksni::Icon {
            width: image.width() as i32,
            height: image.height() as i32,
            data: image.into_raw(),
        },
    };
    // The host can start after us. A running D-Bus service alone does not
    // mean a user can actually see the icon and restore a hidden window.
    let handle = indicator.assume_sni_available(true).spawn().await?;
    handle
        .update(|tray| {
            let _ = tray
                .actions
                .try_send((Action::Available(tray.available.get()), None));
        })
        .await
        .context("托盘服务已停止")?;
    let mut current = status;
    while let Some(next) = next_status(&updates, current).await {
        if handle.is_stopped() {
            anyhow::bail!("托盘服务已停止");
        }
        if next != current {
            handle
                .update(|tray| tray.status = next)
                .await
                .context("托盘服务已停止")?;
            current = next;
        }
    }
    handle.shutdown().await;
    Ok(())
}
