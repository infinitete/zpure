//! GPUI can request a new activation token, but a tray click belongs to the
//! host. Forward that click's token to the compositor on the existing display.
use gpui_kit::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

struct Activation;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Activation {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
wayland_client::delegate_noop!(Activation: XdgActivationV1);

pub(super) fn activate(window: &Window, token: String) -> Option<()> {
    if token.is_empty() || token.len() > 4096 || token.contains('\0') {
        return None;
    }
    let display = window.display_handle().ok()?;
    let surface = HasWindowHandle::window_handle(window).ok()?;
    let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (display.as_raw(), surface.as_raw())
    else {
        return None;
    };
    // SAFETY: Both handles are borrowed from this live GPUI window on the
    // foreground thread. The guest connection and proxies stay within this
    // call, and neither the display nor GPUI's surface is destroyed here.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }
        .ok()?;
    let conn = Connection::from_backend(backend);
    let surface = WlSurface::from_id(&conn, id).ok()?;
    let (globals, queue) = registry_queue_init::<Activation>(&conn).ok()?;
    let activation = globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ());
    globals.destroy();
    let activation = activation.ok()?;
    activation.activate(token, &surface);
    activation.destroy();
    conn.flush().ok()
}
