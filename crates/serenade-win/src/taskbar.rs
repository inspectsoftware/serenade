use std::{cell::RefCell, rc::Rc};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::Com::{CLSCTX_ALL, CoCreateInstance},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass,
                TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, THB_FLAGS, THB_ICON, THB_TOOLTIP,
                THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THUMBBUTTON, TaskbarList,
            },
            WindowsAndMessaging::{
                CreateIcon, DestroyIcon, HICON, RegisterWindowMessageW, SM_CXSMICON, WM_COMMAND,
                WM_NCDESTROY, WM_SETTINGCHANGE,
            },
        },
    },
    core::{Error, Result, w},
};

use crate::{WindowId, glyph::Glyph, registry::UserKey};

const PERSONALIZE: UserKey =
    UserKey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const SUBCLASS: usize = 0x5e4e;
const FIRST_BUTTON: u16 = 0x5e0;
const STEPS: f32 = 1_000.0;
const BUTTONS: [TaskbarButton; 3] = [
    TaskbarButton::Previous,
    TaskbarButton::Toggle,
    TaskbarButton::Next,
];

/// The buttons in the preview above the taskbar, and the progress on the taskbar button.
pub struct Taskbar {
    window: HWND,
    state: Rc<State>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarButton {
    Previous,
    Toggle,
    Next,
}

/// The buttons as Windows shows and reads them out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskbarButtons {
    pub previous: String,
    pub toggle: String,
    pub next: String,
    pub is_playing: bool,
    pub can_press: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TaskbarProgress {
    #[default]
    Hidden,
    Playing(f32),
    Paused(f32),
}

struct State {
    list: ITaskbarList3,
    button_was_created: u32,
    shown: RefCell<Shown>,
    hear: Box<dyn Fn(TaskbarButton)>,
}

struct Shown {
    buttons: TaskbarButtons,
    progress: TaskbarProgress,
    has_buttons: bool,
}

impl Taskbar {
    /// Call this on the thread of the window. `hear` runs there as well, between two messages.
    pub fn new(
        window: WindowId,
        buttons: TaskbarButtons,
        hear: impl Fn(TaskbarButton) + 'static,
    ) -> Result<Self> {
        let window = window.handle();
        let state = unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_ALL)?;
            list.HrInit()?;
            Rc::new(State {
                list,
                button_was_created: RegisterWindowMessageW(w!("TaskbarButtonCreated")),
                shown: RefCell::new(Shown {
                    buttons,
                    progress: TaskbarProgress::Hidden,
                    has_buttons: false,
                }),
                hear: Box::new(hear),
            })
        };
        let given = Rc::into_raw(state.clone());
        let hook = unsafe { SetWindowSubclass(window, Some(hook), SUBCLASS, given as usize) };
        if !hook.as_bool() {
            drop(unsafe { Rc::from_raw(given) });
            return Err(Error::from_thread());
        }
        state.add_buttons(window);
        Ok(Self { window, state })
    }

    pub fn show_buttons(&self, buttons: TaskbarButtons) {
        self.state.shown.borrow_mut().buttons = buttons;
        self.state.update_buttons(self.window);
    }

    pub fn show_progress(&self, progress: TaskbarProgress) {
        self.state.shown.borrow_mut().progress = progress;
        self.state.update_progress(self.window);
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        let given = Rc::as_ptr(&self.state);
        let was_there = unsafe { RemoveWindowSubclass(self.window, Some(hook), SUBCLASS) };
        if was_there.as_bool() {
            drop(unsafe { Rc::from_raw(given) });
        }
    }
}

impl State {
    fn add_buttons(&self, window: HWND) {
        let was_added = self.with_buttons(window, |buttons| unsafe {
            self.list.ThumbBarAddButtons(window, buttons)
        });
        self.shown.borrow_mut().has_buttons |= was_added.is_ok();
        self.update_progress(window);
    }

    fn update_buttons(&self, window: HWND) {
        if self.shown.borrow().has_buttons {
            let _ = self.with_buttons(window, |buttons| unsafe {
                self.list.ThumbBarUpdateButtons(window, buttons)
            });
        }
    }

    fn update_progress(&self, window: HWND) {
        let (kind, part) = match self.shown.borrow().progress {
            TaskbarProgress::Hidden => (TBPF_NOPROGRESS, None),
            TaskbarProgress::Playing(part) => (TBPF_NORMAL, Some(part)),
            TaskbarProgress::Paused(part) => (TBPF_PAUSED, Some(part)),
        };
        unsafe {
            let _ = self.list.SetProgressState(window, kind);
            if let Some(part) = part {
                let done = (part.clamp(0.0, 1.0) * STEPS).round() as u64;
                let _ = self.list.SetProgressValue(window, done, STEPS as u64);
            }
        }
    }

    fn with_buttons(
        &self,
        window: HWND,
        give: impl FnOnce(&[THUMBBUTTON]) -> Result<()>,
    ) -> Result<()> {
        let shown = self.shown.borrow();
        let icons = Icons::for_window(window);
        let texts = &shown.buttons;
        let toggle = if texts.is_playing {
            Glyph::Pause
        } else {
            Glyph::Play
        };
        let looks = [
            (&texts.previous, Glyph::Previous),
            (&texts.toggle, toggle),
            (&texts.next, Glyph::Next),
        ];
        let drawn: Vec<_> = looks
            .into_iter()
            .zip(FIRST_BUTTON..)
            .map(|((name, glyph), id)| (icons.icon(glyph), name, id))
            .collect();
        let buttons: Vec<_> = drawn
            .iter()
            .map(|(icon, name, id)| THUMBBUTTON {
                dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                iId: u32::from(*id),
                hIcon: icon.0,
                szTip: tip(name),
                dwFlags: if texts.can_press {
                    THBF_ENABLED
                } else {
                    THBF_DISABLED
                },
                ..THUMBBUTTON::default()
            })
            .collect();
        give(&buttons)
    }

    fn hears(&self, window: HWND, message: u32, word: WPARAM) -> bool {
        if message == self.button_was_created {
            self.add_buttons(window);
        }
        if message == WM_SETTINGCHANGE {
            self.update_buttons(window);
        }
        let [low, high] = [word.0 as u16, (word.0 >> 16) as u16];
        let button = usize::from(low.wrapping_sub(FIRST_BUTTON));
        if message == WM_COMMAND
            && u32::from(high) == THBN_CLICKED
            && let Some(button) = BUTTONS.get(button)
        {
            (self.hear)(*button);
            return true;
        }
        false
    }
}

struct Icons {
    side: u32,
    light: u8,
}

struct Icon(HICON);

impl Icons {
    fn for_window(window: HWND) -> Self {
        let side = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(window).max(96)) };
        let is_taskbar_light = PERSONALIZE.number("SystemUsesLightTheme") == Some(1);
        Self {
            side: side.unsigned_abs().max(16),
            light: if is_taskbar_light { 0 } else { 255 },
        }
    }

    fn icon(&self, glyph: Glyph) -> Icon {
        let covered = glyph.drawn(self.side);
        let colours: Vec<u8> = covered
            .iter()
            .flat_map(|covered| [self.light, self.light, self.light, *covered])
            .collect();
        let row = self.side.div_ceil(16) * 2;
        let see_through = vec![0; (row * self.side) as usize];
        let side = self.side.cast_signed();
        let icon = unsafe {
            CreateIcon(
                None,
                side,
                side,
                1,
                32,
                see_through.as_ptr(),
                colours.as_ptr(),
            )
        };
        Icon(icon.unwrap_or_default())
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn tip<const ROOM: usize>(name: &str) -> [u16; ROOM] {
    let mut tip = [0; ROOM];
    let letters = name.encode_utf16().take(ROOM - 1);
    tip.iter_mut()
        .zip(letters)
        .for_each(|(to, from)| *to = from);
    tip
}

unsafe extern "system" fn hook(
    window: HWND,
    message: u32,
    word: WPARAM,
    long: LPARAM,
    _: usize,
    given: usize,
) -> LRESULT {
    let state = given as *const State;
    unsafe {
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(window, Some(hook), SUBCLASS);
            drop(Rc::from_raw(state));
        } else {
            Rc::increment_strong_count(state);
            let state = Rc::from_raw(state);
            if state.hears(window, message, word) {
                return LRESULT(0);
            }
        }
        DefSubclassProc(window, message, word, long)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE,
    };

    use super::*;

    fn window() -> HWND {
        let (extra, style) = (WINDOW_EX_STYLE::default(), WINDOW_STYLE::default());
        unsafe {
            CreateWindowExW(
                extra,
                w!("STATIC"),
                None,
                style,
                0,
                0,
                9,
                9,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    fn buttons() -> TaskbarButtons {
        TaskbarButtons {
            previous: "Previous".into(),
            toggle: "Play".into(),
            next: "Next".into(),
            is_playing: false,
            can_press: true,
        }
    }

    fn taskbar(window: HWND) -> (Taskbar, Rc<RefCell<Vec<TaskbarButton>>>) {
        crate::use_com_on_this_thread().unwrap();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hear = {
            let heard = heard.clone();
            move |button| heard.borrow_mut().push(button)
        };
        let window = WindowId::from_handle(window);
        (Taskbar::new(window, buttons(), hear).unwrap(), heard)
    }

    fn click(window: HWND, id: u16) {
        let word = WPARAM(usize::from(id) | (THBN_CLICKED as usize) << 16);
        unsafe { SendMessageW(window, WM_COMMAND, Some(word), None) };
    }

    #[test]
    fn clicks_are_heard_until_the_taskbar_is_dropped() {
        let window = window();
        let (taskbar, heard) = taskbar(window);
        for id in [FIRST_BUTTON, FIRST_BUTTON + 1, FIRST_BUTTON + 2, 7] {
            click(window, id);
        }
        assert_eq!(*heard.borrow(), BUTTONS);
        taskbar.show_buttons(TaskbarButtons {
            is_playing: true,
            ..buttons()
        });
        taskbar.show_progress(TaskbarProgress::Playing(0.5));
        drop(taskbar);
        click(window, FIRST_BUTTON);
        assert_eq!(heard.borrow().len(), 3);
        assert_eq!(Rc::strong_count(&heard), 1);
        unsafe { DestroyWindow(window) }.unwrap();
    }

    #[test]
    fn a_window_may_go_first() {
        let window = window();
        let (taskbar, heard) = taskbar(window);
        unsafe { DestroyWindow(window) }.unwrap();
        assert_eq!(Rc::strong_count(&taskbar.state), 1);
        taskbar.show_progress(TaskbarProgress::Paused(0.2));
        drop(taskbar);
        assert_eq!(Rc::strong_count(&heard), 1);
    }

    #[test]
    fn long_names_are_cut() {
        let cut: [u16; 4] = tip("Next song");
        assert_eq!(cut, [u16::from(b'N'), u16::from(b'e'), u16::from(b'x'), 0]);
    }
}
