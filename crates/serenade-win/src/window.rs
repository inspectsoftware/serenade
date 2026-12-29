use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, WINDOW_EX_STYLE,
            WS_POPUP,
        },
    },
    core::{Result, w},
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

    /// Shows the window behind all others, and leaves the keyboard where it is.
    pub fn show_behind(self) {
        let only_the_order = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let place = Some(HWND_BOTTOM);
        let _ = unsafe { SetWindowPos(self.handle(), place, 0, 0, 0, 0, only_the_order) };
    }

    pub fn keep_on_top(self, is_on_top: bool) -> Result<()> {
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

/// A window nobody ever sees, for the parts of Windows that ask for one.
pub(crate) struct UnseenWindow(HWND);

impl UnseenWindow {
    pub(crate) fn new() -> Result<Self> {
        let kind = w!("STATIC");
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                kind,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )?
        };
        Ok(Self(window))
    }

    pub(crate) fn handle(&self) -> HWND {
        self.0
    }
}

impl Drop for UnseenWindow {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
