use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetWindowPos, ShowWindowAsync,
    },
};

#[derive(Clone, Copy, Debug)]
pub struct WindowId(isize);

impl WindowId {
    pub fn of(window: &impl HasWindowHandle) -> Option<Self> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(Self(handle.hwnd.get())),
            _ => None,
        }
    }

    pub fn hide(self) {
        let _ = unsafe { ShowWindowAsync(self.handle(), SW_HIDE) };
    }

    pub fn show(self) {
        let _ = unsafe { ShowWindowAsync(self.handle(), SW_SHOW) };
    }

    pub fn keep_on_top(self, is_on_top: bool) -> windows::core::Result<()> {
        let place = if is_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let only_the_order = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe { SetWindowPos(self.handle(), Some(place), 0, 0, 0, 0, only_the_order) }
    }

    #[cfg(test)]
    pub(crate) fn from_handle(handle: HWND) -> Self {
        Self(handle.0 as isize)
    }

    pub(crate) fn handle(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }
}
