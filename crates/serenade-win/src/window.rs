use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HGDIOBJ,
            MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RGN_DIFF, SetWindowRgn,
        },
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GA_PARENT, GWL_STYLE, GetAncestor,
                GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HWND_BOTTOM, HWND_NOTOPMOST,
                HWND_TOP, HWND_TOPMOST, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetParent, SetWindowLongPtrW,
                SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WS_CHILD, WS_CLIPCHILDREN,
                WS_CLIPSIBLINGS, WS_POPUP,
            },
        },
    },
    core::{Result, w},
};

/// The left, top, right and bottom edge in real pixels.
pub type Edges = [i32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(isize);

/// The frame and the place of a window that stands alone.
#[derive(Clone, Copy, Debug)]
pub struct OwnLook {
    style: isize,
    at: Edges,
}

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

    /// The same window in another process.
    pub fn from_number(number: isize) -> Self {
        Self(number)
    }

    pub fn number(self) -> isize {
        self.0
    }

    pub fn own_look(self) -> Result<OwnLook> {
        Ok(OwnLook {
            style: self.style(),
            at: self.edges()?,
        })
    }

    /// The same look in the middle of the screen that shows `beside`.
    pub fn centred_on_screen_of(look: OwnLook, beside: Self) -> OwnLook {
        let [left, top, right, bottom] = beside.screen();
        let [width, height] = size(look.at);
        let x = left + (right - left - width) / 2;
        let y = top + (bottom - top - height) / 2;
        OwnLook {
            at: [x, y, x + width, y + height],
            ..look
        }
    }

    /// Shows this window as a part of `parent`, which may belong to another process. Whatever
    /// `parent` draws in the `holes` stays visible.
    pub fn live_in(self, parent: Self, at: Edges, holes: &[Edges]) -> Result<()> {
        let [width, height] = size(at);
        let had_keyboard = unsafe { GetForegroundWindow() } == self.handle();
        let is_new = self.parent() != Some(parent);
        if is_new {
            self.set_style((WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize);
            unsafe { SetParent(self.handle(), Some(parent.handle()))? };
        }
        if is_covered(at, holes) {
            self.hide();
            return Ok(());
        }
        let mut how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if is_new {
            how |= SWP_FRAMECHANGED;
        }
        let top = Some(HWND_TOP);
        unsafe { SetWindowPos(self.handle(), top, at[0], at[1], width, height, how)? };
        self.cut_out(at, holes);
        if is_new && had_keyboard {
            let _ = unsafe { SetForegroundWindow(parent.handle()) };
        }
        Ok(())
    }

    /// Takes the window out of another one and gives it back its frame.
    pub fn stand_alone(self, look: OwnLook) -> Result<()> {
        self.leave_parent(look.style)?;
        let ([x, y, ..], [width, height]) = (look.at, size(look.at));
        let how = SWP_FRAMECHANGED | SWP_SHOWWINDOW;
        unsafe { SetWindowPos(self.handle(), Some(HWND_TOP), x, y, width, height, how)? };
        let _ = unsafe { SetForegroundWindow(self.handle()) };
        Ok(())
    }

    /// Covers the whole screen on which the window is.
    pub fn fill_screen(self) -> Result<()> {
        let screen = self.screen();
        self.leave_parent((WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize)?;
        let ([x, y, ..], [width, height]) = (screen, size(screen));
        let how = SWP_FRAMECHANGED | SWP_SHOWWINDOW;
        unsafe { SetWindowPos(self.handle(), Some(HWND_TOP), x, y, width, height, how)? };
        let _ = unsafe { SetForegroundWindow(self.handle()) };
        Ok(())
    }

    pub fn hide(self) {
        self.give_keyboard_to_parent();
        let _ = unsafe { ShowWindow(self.handle(), SW_HIDE) };
    }

    /// Lets the window around this one hear the keys again.
    pub fn give_keyboard_to_parent(self) {
        if let Some(parent) = self.parent() {
            let _ = unsafe { SetFocus(Some(parent.handle())) };
        }
    }

    /// The window this one is a part of.
    pub fn parent(self) -> Option<Self> {
        let is_part = self.style() & WS_CHILD.0 as isize != 0;
        let parent = unsafe { GetAncestor(self.handle(), GA_PARENT) };
        (is_part && !parent.is_invalid()).then_some(Self(parent.0 as isize))
    }

    fn leave_parent(self, style: isize) -> Result<()> {
        unsafe {
            SetWindowRgn(self.handle(), None, true);
            if self.parent().is_some() {
                SetParent(self.handle(), None)?;
            }
        }
        self.set_style(style);
        Ok(())
    }

    fn cut_out(self, at: Edges, holes: &[Edges]) {
        if holes.is_empty() {
            unsafe { SetWindowRgn(self.handle(), None, true) };
            return;
        }
        let [width, height] = size(at);
        unsafe {
            let shape = CreateRectRgn(0, 0, width, height);
            for [left, top, right, bottom] in holes {
                let [x, y, ..] = at;
                let hole = CreateRectRgn(left - x, top - y, right - x, bottom - y);
                CombineRgn(Some(shape), Some(shape), Some(hole), RGN_DIFF);
                let _ = DeleteObject(HGDIOBJ(hole.0));
            }
            SetWindowRgn(self.handle(), Some(shape), true);
        }
    }

    fn style(self) -> isize {
        unsafe { GetWindowLongPtrW(self.handle(), GWL_STYLE) }
    }

    fn set_style(self, style: isize) {
        unsafe { SetWindowLongPtrW(self.handle(), GWL_STYLE, style) };
    }

    fn edges(self) -> Result<Edges> {
        let mut at = RECT::default();
        unsafe { GetWindowRect(self.handle(), &mut at)? };
        Ok(edges(at))
    }

    fn screen(self) -> Edges {
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        let _ = unsafe {
            let monitor = MonitorFromWindow(self.handle(), MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut screen)
        };
        edges(screen.rcMonitor)
    }

    #[cfg(test)]
    pub(crate) fn from_handle(handle: HWND) -> Self {
        Self(handle.0 as isize)
    }

    pub(crate) fn handle(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }
}

fn edges(at: RECT) -> Edges {
    [at.left, at.top, at.right, at.bottom]
}

fn is_covered([left, top, right, bottom]: Edges, holes: &[Edges]) -> bool {
    let covers =
        |hole: &Edges| hole[0] <= left && hole[1] <= top && hole[2] >= right && hole[3] >= bottom;
    holes.iter().any(covers)
}

fn size([left, top, right, bottom]: Edges) -> [i32; 2] {
    [right - left, bottom - top]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_moves_into_another_one_and_out_again() {
        let (around, window) = (UnseenWindow::new().unwrap(), UnseenWindow::new().unwrap());
        let around = WindowId::from_handle(around.handle());
        let window = WindowId::from_handle(window.handle());
        let own = OwnLook {
            at: [40, 50, 360, 230],
            ..window.own_look().unwrap()
        };
        assert_eq!(window.parent(), None);
        window
            .live_in(around, [10, 20, 330, 200], &[[0, 0, 60, 60]])
            .unwrap();
        assert_eq!(window.parent(), Some(around));
        assert_eq!(size(window.edges().unwrap()), [320, 180]);
        window.stand_alone(own).unwrap();
        assert_eq!(window.parent(), None);
        assert_eq!(window.edges().unwrap(), own.at);
        window.hide();
    }

    #[test]
    fn a_window_is_covered_only_by_a_hole_around_all_of_it() {
        let at = [10, 10, 110, 60];
        assert!(is_covered(at, &[[0, 0, 200, 200]]));
        assert!(!is_covered(at, &[]));
        assert!(!is_covered(at, &[[0, 0, 100, 200], [100, 0, 200, 200]]));
    }
}
