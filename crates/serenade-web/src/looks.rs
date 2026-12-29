use tao::{
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, WindowBuilder},
};

const APP_ICON: u16 = 1;

/// A window with the app's icon in its title bar and on the taskbar.
pub fn window() -> WindowBuilder {
    let icon = Icon::from_resource(APP_ICON, None).ok();
    WindowBuilder::new()
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
}
