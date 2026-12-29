use std::collections::BTreeMap;

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui_kit::{App, Context, Keystroke, SharedString, Subscription, Task};
use serenade_core::settings::Shortcut;
use tokio::sync::mpsc::unbounded_channel;

use super::Request;
use crate::{desk::Desk, texts};

const WINDOWS_KEY: &str = "Win+";
const WINDOWS_KEY_IN_CRATE: &str = "Super+";
const NAMED_KEYS: [&str; 11] = [
    "Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown", "Insert", "Delete", "Space",
];
const SIGNS: [&str; 3] = [",", ".", "-"];

/// Combinations of keys that work while another program is in use.
#[derive(Default)]
pub struct Shortcuts {
    keyboard: Option<Box<dyn Keyboard>>,
    held: BTreeMap<Shortcut, HotKey>,
    trouble: Option<(Shortcut, Trouble)>,
    asking: Option<(Shortcut, Subscription)>,
    listening: Option<Task<()>>,
}

pub trait Keyboard {
    /// Fails when another app holds these keys.
    fn hold(&self, keys: HotKey) -> bool;
    fn let_go(&self, keys: HotKey);
}

pub struct WindowsKeyboard(GlobalHotKeyManager);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    InUse,
    OfWindows,
    NeedsModifier,
    Unusable,
    Own(Shortcut),
}

impl WindowsKeyboard {
    pub fn new() -> Result<Self, global_hotkey::Error> {
        GlobalHotKeyManager::new().map(Self)
    }
}

impl Keyboard for WindowsKeyboard {
    fn hold(&self, keys: HotKey) -> bool {
        self.0.register(keys).is_ok()
    }

    fn let_go(&self, keys: HotKey) {
        if let Err(error) = self.0.unregister(keys) {
            tracing::warn!(%error, "a shortcut stays taken");
        }
    }
}

impl Shortcuts {
    pub fn listen(&mut self, cx: &mut Context<Self>) {
        let (tell, mut told) = unbounded_channel();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                let _ = tell.send(event.id());
            }
        }));
        self.listening = Some(cx.spawn(async move |shortcuts, cx| {
            while let Some(id) = told.recv().await {
                let pressed = shortcuts.update(cx, |shortcuts, cx| shortcuts.pressed(id, cx));
                match pressed {
                    Ok(Some(shortcut)) => cx.update(|cx| Request::from(shortcut).obey(cx)),
                    Ok(None) => {}
                    Err(_) => return,
                }
            }
        }));
    }

    pub fn start(&mut self, keyboard: Box<dyn Keyboard>, cx: &mut Context<Self>) {
        let wanted = &Desk::of(cx).preferences.read(cx).settings().shortcuts;
        self.held = wanted
            .iter()
            .filter_map(|(shortcut, label)| {
                let keys = hot_key(*shortcut, label).ok()?;
                keyboard.hold(keys).then_some((*shortcut, keys))
            })
            .collect();
        self.keyboard = Some(keyboard);
        cx.notify();
    }

    pub fn is_asking(&self, shortcut: Shortcut) -> bool {
        matches!(&self.asking, Some((asked, _)) if *asked == shortcut)
    }

    pub fn trouble(&self, shortcut: Shortcut, cx: &App) -> Option<Trouble> {
        let last = self.trouble.as_ref();
        if let Some((_, trouble)) = last.filter(|(of, _)| *of == shortcut) {
            return Some(trouble.clone());
        }
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let is_wanted = settings.shortcuts.contains_key(&shortcut);
        (is_wanted && !self.held.contains_key(&shortcut)).then_some(Trouble::InUse)
    }

    pub fn ask(&mut self, shortcut: Shortcut, cx: &mut Context<Self>) {
        let shortcuts = cx.weak_entity();
        let hearing = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let keystroke = event.keystroke.clone();
            let _ = shortcuts.update(cx, |shortcuts, cx| {
                shortcuts.answer(shortcut, &keystroke, cx);
            });
        });
        self.trouble = None;
        self.asking = Some((shortcut, hearing));
        cx.notify();
    }

    pub fn stop_asking(&mut self, cx: &mut Context<Self>) {
        if self.asking.take().is_some() {
            cx.notify();
        }
    }

    pub fn clear(&mut self, shortcut: Shortcut, cx: &mut Context<Self>) {
        self.trouble = None;
        self.let_go(shortcut);
        cx.defer(move |cx| {
            Desk::change_settings(cx, |settings| {
                settings.shortcuts.remove(&shortcut);
            });
        });
        cx.notify();
    }

    fn answer(&mut self, shortcut: Shortcut, pressed: &Keystroke, cx: &mut Context<Self>) {
        let is_plain = !pressed.modifiers.modified();
        self.stop_asking(cx);
        if is_plain && pressed.key == "escape" {
            return;
        }
        let taken = label(pressed).and_then(|label| {
            let keys = hot_key(shortcut, &label)?;
            self.take(shortcut, keys).map(|()| label)
        });
        match taken {
            Ok(label) => cx.defer(move |cx| {
                Desk::change_settings(cx, |settings| {
                    settings.shortcuts.insert(shortcut, label);
                });
            }),
            Err(trouble) => self.trouble = Some((shortcut, trouble)),
        }
    }

    fn take(&mut self, shortcut: Shortcut, keys: HotKey) -> Result<(), Trouble> {
        let mut held = self.held.iter();
        if let Some((owner, _)) = held.find(|(_, held)| held.id() == keys.id()) {
            return if *owner == shortcut {
                Ok(())
            } else {
                Err(Trouble::Own(*owner))
            };
        }
        let keyboard = self.keyboard.as_ref();
        if !keyboard.is_some_and(|keyboard| keyboard.hold(keys)) {
            return Err(Trouble::InUse);
        }
        self.let_go(shortcut);
        self.held.insert(shortcut, keys);
        Ok(())
    }

    fn let_go(&mut self, shortcut: Shortcut) {
        if let (Some(keys), Some(keyboard)) = (self.held.remove(&shortcut), &self.keyboard) {
            keyboard.let_go(keys);
        }
    }

    // Windows never sends held keys to a window, also not to one that asks for keys.
    fn pressed(&mut self, id: u32, cx: &mut Context<Self>) -> Option<Shortcut> {
        let mut held = self.held.iter();
        let (shortcut, _) = held.find(|(_, keys)| keys.id() == id)?;
        let shortcut = *shortcut;
        let Some((asked, _)) = self.asking.take() else {
            return Some(shortcut);
        };
        if asked != shortcut {
            self.trouble = Some((asked, Trouble::Own(shortcut)));
        }
        cx.notify();
        None
    }
}

pub fn act_label(shortcut: Shortcut) -> SharedString {
    match shortcut {
        Shortcut::Toggle => texts::play_or_pause(),
        Shortcut::Next => texts::next(),
        Shortcut::Previous => texts::previous(),
        Shortcut::Louder => texts::louder(),
        Shortcut::Quieter => texts::quieter(),
        Shortcut::Like => texts::like(),
        Shortcut::Mini => texts::mini_player(),
        Shortcut::Show => texts::show_the_window(),
    }
}

fn label(pressed: &Keystroke) -> Result<String, Trouble> {
    let key = key_name(&pressed.key).ok_or(Trouble::Unusable)?;
    let modifiers = &pressed.modifiers;
    let held = [
        ("Ctrl", modifiers.control),
        ("Alt", modifiers.alt),
        ("Shift", modifiers.shift),
        ("Win", modifiers.platform),
    ];
    let held = held.into_iter().filter(|(_, is_held)| *is_held);
    let mut names: Vec<&str> = held.map(|(name, _)| name).collect();
    names.push(&key);
    Ok(names.join("+"))
}

fn key_name(key: &str) -> Option<String> {
    let named = NAMED_KEYS
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(key));
    if let Some(name) = named {
        return Some(name.to_owned());
    }
    let mut letters = key.chars();
    let is_letter_or_digit = letters
        .next()
        .is_some_and(|key| key.is_ascii_alphanumeric())
        && letters.next().is_none();
    (is_letter_or_digit || is_function_key(key) || SIGNS.contains(&key))
        .then(|| key.to_ascii_uppercase())
}

fn is_function_key(key: &str) -> bool {
    let number = key.strip_prefix(['f', 'F']);
    let number = number.and_then(|number| number.parse::<u8>().ok());
    number.is_some_and(|number| (1..=24).contains(&number))
}

fn hot_key(shortcut: Shortcut, label: &str) -> Result<HotKey, Trouble> {
    let keys: HotKey = label
        .replace(WINDOWS_KEY, WINDOWS_KEY_IN_CRATE)
        .parse()
        .map_err(|_| Trouble::Unusable)?;
    if keys.key == Code::F12 {
        return Err(Trouble::OfWindows);
    }
    let key = label.rsplit('+').next().unwrap_or_default();
    let is_free_to_type = keys.mods.difference(Modifiers::SHIFT).is_empty();
    if is_free_to_type && !is_function_key(key) {
        return Err(Trouble::NeedsModifier);
    }
    let repeats = matches!(shortcut, Shortcut::Louder | Shortcut::Quieter);
    Ok(HotKey::new_with_repeat(Some(keys.mods), keys.key, repeats))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(pressed: &'static str) -> Result<String, Trouble> {
        let label = label(&Keystroke::parse(pressed).unwrap())?;
        hot_key(Shortcut::Toggle, &label).map(|_| label)
    }

    #[test]
    fn keys_are_written_like_on_the_keyboard() {
        for (pressed, written) in [
            ("ctrl-alt-p", "Ctrl+Alt+P"),
            ("ctrl-shift-pageup", "Ctrl+Shift+PageUp"),
            ("alt-space", "Alt+Space"),
            ("win-alt-5", "Alt+Win+5"),
            ("ctrl-,", "Ctrl+,"),
            ("ctrl--", "Ctrl+-"),
            ("f9", "F9"),
            ("shift-f24", "Shift+F24"),
        ] {
            assert_eq!(read(pressed).as_deref(), Ok(written), "{pressed}");
        }
    }

    #[test]
    fn some_keys_are_refused() {
        assert_eq!(read("f12"), Err(Trouble::OfWindows));
        assert_eq!(read("ctrl-f12"), Err(Trouble::OfWindows));
        assert_eq!(read("p"), Err(Trouble::NeedsModifier));
        assert_eq!(read("shift-p"), Err(Trouble::NeedsModifier));
        assert_eq!(read("ctrl-ü"), Err(Trouble::Unusable));
        assert_eq!(read("ctrl-enter"), Err(Trouble::Unusable));
        assert_eq!(hot_key(Shortcut::Next, "Ctrl+Fish"), Err(Trouble::Unusable));
        assert_eq!(hot_key(Shortcut::Next, ""), Err(Trouble::Unusable));
    }
}
