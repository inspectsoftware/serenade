use std::{
    collections::HashSet,
    fmt::Write,
    fs, thread,
    time::{Duration, Instant},
};

use clap::Args;
use serenade_core::settings::Settings;
use serenade_win::{ScreenReader, Told};

use crate::{
    Failure,
    app::{App, build, set_up, target},
};

const MOST_STOPS: usize = 200;
const MOST_LOOKS: usize = 6;
const PATIENCE: Duration = Duration::from_secs(15);
const LOOK_AGAIN_AFTER: Duration = Duration::from_millis(100);
const FOR_TEXT_AND_CONTAINERS: [&str; 10] = [
    "text",
    "group",
    "pane",
    "list",
    "image",
    "document",
    "tab",
    "menu",
    "window",
    "status bar",
];
/// Windows adds these to every window by itself.
const FROM_WINDOWS: [&str; 2] = ["title bar", "menu bar"];
const SYSTEM_MENU: &str = "System";
/// Alt+Space opens the first ones for the keyboard. Ctrl+A and Delete empty a field.
const WITH_ANOTHER_KEY: [&str; 4] = ["Minimize", "Maximize", "Close", "Clear"];
/// The menu of any card in the shelf has this too.
const IN_THE_MENU: &str = "Hide “";

#[derive(Args)]
pub struct Wishes {
    /// Uses the app that was built before
    #[arg(long)]
    built: bool,
}

enum Step {
    /// Presses what has this name, the way a screen reader does.
    Press(&'static str),
    PressFirstItem,
    Do(&'static str),
    /// Waits until a name begins like this.
    See(&'static str),
}

use Step::{Do, Press, PressFirstItem, See};

struct View {
    name: &'static str,
    way: &'static [Step],
    /// The key that leads from one control to the next.
    key: &'static str,
    /// Nothing outside of it can be used while it is open.
    within: Option<Container>,
}

enum Container {
    Menu,
    Dialog,
}

const fn page(name: &'static str, way: &'static [Step]) -> View {
    View {
        name,
        way,
        key: "tab",
        within: None,
    }
}

const fn menu(name: &'static str, way: &'static [Step]) -> View {
    View {
        name,
        way,
        key: "down",
        within: Some(Container::Menu),
    }
}

const FIRST_START: [View; 1] = [page("Welcome", &[See("Continue without account")])];

const VIEWS: [View; 22] = [
    page("Home", &[See("Play “")]),
    page("Explore", &[Press("Explore"), See("Show all of “")]),
    page(
        "Library",
        &[Press("Library"), See("Sign in to see your library")],
    ),
    page(
        "Liked songs",
        &[Press("Liked songs"), See("No liked songs yet")],
    ),
    page("Downloads", &[Press("Downloads"), See("No downloads yet")]),
    page("Settings", &[Press("Settings"), See("Appearance")]),
    menu("Account menu", &[Press("Account"), See("Private mode")]),
    page("Sign in", &[Press("Sign in"), Press("Sign in another way")]),
    page(
        "Search",
        &[
            Do("click id:search"),
            Do("type air moon safari"),
            Do("key enter"),
            See("Best match"),
        ],
    ),
    page(
        "Artist",
        &[
            Press("Artists"),
            Do("wait 2500"),
            PressFirstItem,
            See("Radio"),
        ],
    ),
    page(
        "Album",
        &[
            Press("Back"),
            Press("Albums"),
            Do("wait 2500"),
            PressFirstItem,
            See("Shuffle"),
            Do("wait 1500"),
        ],
    ),
    page(
        "Playing",
        &[Press("Mute"), Press("Play"), See("Pause"), Do("wait 1500")],
    ),
    menu(
        "Song menu",
        &[Do("key down"), Do("key shift-f10"), See("Play next")],
    ),
    page(
        "Queue",
        &[Do("key escape"), Press("Queue"), See("Clear the queue")],
    ),
    page("Lyrics", &[Press("Lyrics"), See("Search other lyrics")]),
    page(
        "Other lyrics",
        &[Press("Search other lyrics"), Do("wait 3000")],
    ),
    page("Sound", &[Press("Sound"), See("Sleep timer")]),
    menu(
        "Sleep timer",
        &[Press("Sleep timer: Off"), See("End of this song")],
    ),
    page(
        "Large player",
        &[
            Do("key escape"),
            Press("Now playing"),
            See("Back to the pages"),
        ],
    ),
    View {
        name: "Close question",
        way: &[
            Press("Back to the pages"),
            Press("Close"),
            See("Keep playing without the window?"),
        ],
        key: "tab",
        within: Some(Container::Dialog),
    },
    page("After the question", &[Do("key escape"), Press("Home")]),
    page(
        "Mini player",
        &[Press("Mini player"), See("Back to the large window")],
    ),
];

struct Visit<'a> {
    app: &'a mut App,
    reader: &'a ScreenReader,
    window: Told,
}

/// Sees every view as a screen reader does. Each control needs a name, a way to press it, and a
/// way for the keyboard to get there.
pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    if !wishes.built {
        build()?;
    }
    fs::create_dir_all(target().join("told"))?;
    let reader = ScreenReader::new()?;
    let findings = look_at(&FIRST_START, false, &reader)? + look_at(&VIEWS, true, &reader)?;
    if findings > 0 {
        return Err(format!("{findings} findings").into());
    }
    println!("every control has a name and can be reached and pressed");
    Ok(())
}

fn look_at(views: &[View], is_set_up: bool, reader: &ScreenReader) -> Result<usize, Failure> {
    let data = target().join("access");
    set_up(
        &data,
        &Settings {
            is_set_up,
            ..Settings::default()
        },
    )?;
    let mut app = App::open(&target().join("release/serenade.exe"), &data)?;
    let mut findings = 0;
    for view in views {
        let mut visit = Visit::new(&mut app, reader)?;
        let looked = visit.go(view.way).and_then(|()| visit.look(view));
        let found = looked.unwrap_or_else(|error| vec![error.to_string()]);
        println!("{}", view.name);
        for finding in &found {
            println!("    {finding}");
        }
        findings += found.len();
    }
    app.quit()?;
    Ok(findings)
}

impl<'a> Visit<'a> {
    fn new(app: &'a mut App, reader: &'a ScreenReader) -> Result<Self, Failure> {
        let mut windows = reader.windows_of(app.number())?.into_iter();
        let window = windows.next().ok_or("the app has no window")?;
        window.believe_in_front()?;
        Ok(Self {
            app,
            reader,
            window,
        })
    }

    fn go(&mut self, way: &[Step]) -> Result<(), Failure> {
        for step in way {
            match step {
                Do(command) => drop(self.app.ask(command)?),
                See(start) => {
                    self.wait_for(start, |told| told.name.starts_with(start))?;
                }
                Press(name) => self
                    .wait_for(name, |told| {
                        told.name == *name && told.is_enabled && told.can_be_used
                    })?
                    .press()?,
                PressFirstItem => self
                    .wait_for("an item", |told| told.kind == "list item")?
                    .press()?,
            }
            self.app.ask("wait 300")?;
        }
        Ok(self.window.believe_in_front()?)
    }

    /// Looks into every window, because the mini player has its own.
    fn wait_for(&mut self, what: &str, is_wanted: impl Fn(&Told) -> bool) -> Result<Told, Failure> {
        let end = Instant::now() + PATIENCE;
        loop {
            for window in self.reader.windows_of(self.app.number())? {
                let mut all = self.reader.everything_in(&window)?.into_iter();
                if let Some(told) = all.find(&is_wanted) {
                    self.window = window;
                    return Ok(told);
                }
            }
            if Instant::now() > end {
                self.write_down(
                    "Where it stopped",
                    &self.reader.everything_in(&self.window)?,
                )?;
                return Err(format!("there is no {what:?}").into());
            }
            thread::sleep(LOOK_AGAIN_AFTER);
        }
    }

    /// Looks again when the controls changed meanwhile. YouTube often plays nothing for GitHub's
    /// computers, and then one song after the other is skipped.
    fn look(&mut self, view: &View) -> Result<Vec<String>, Failure> {
        let mut findings = Vec::new();
        for _ in 0..MOST_LOOKS {
            let before = self.reader.everything_in(&self.window)?;
            self.write_down(view.name, &before)?;
            findings = self.look_once(view, &before)?;
            let after = self.reader.everything_in(&self.window)?;
            if findings.is_empty() || controls(&before) == controls(&after) {
                break;
            }
        }
        Ok(findings)
    }

    fn look_once(&mut self, view: &View, all: &[Told]) -> Result<Vec<String>, Failure> {
        let dialog = all.iter().position(|told| told.kind == "window");
        let dialog = dialog.map_or(&[][..], |place| &all[place..]);
        let is_inside = |told: &&Told| match view.within {
            None => true,
            Some(Container::Menu) => told.kind.starts_with("menu"),
            Some(Container::Dialog) => dialog
                .iter()
                .any(|inside| inside.id == told.id && lies_in(told.place, dialog[0].place)),
        };
        let (reached, mut findings) = self.walk(view.key)?;
        let rows: Vec<_> = all.iter().filter(|told| told.kind == "list item").collect();
        let is_ours = |told: &&Told| {
            let has_a_place = told.place[2] > told.place[0];
            !FROM_WINDOWS.contains(&told.kind) && told.name != SYSTEM_MENU && has_a_place
        };
        for told in all.iter().filter(is_inside).filter(is_ours) {
            let what = format!("{} {:?} at {:?}", told.kind, told.name, told.place);
            let is_control = !FOR_TEXT_AND_CONTAINERS.contains(&told.kind);
            if (is_control || told.takes_keys) && told.name.trim().is_empty() {
                findings.push(format!("has no name: {what}"));
            }
            let is_typed_in = told.kind == "edit" && told.takes_keys;
            if is_control && told.is_enabled && !told.can_be_used && !is_typed_in {
                findings.push(format!("cannot be pressed: {what}"));
            }
            let is_told_elsewhere = WITH_ANOTHER_KEY.contains(&told.name.as_str())
                || told.name.starts_with(IN_THE_MENU)
                || rows.iter().any(|row| lies_in(told.place, row.place));
            let is_wanted = told.can_be_used && told.is_enabled && !is_told_elsewhere;
            if is_wanted && !reached.contains(&told.id) {
                findings.push(format!("the keyboard does not get to: {what}"));
            }
        }
        Ok(findings)
    }

    /// Goes from control to control until it comes back to one.
    fn walk(&mut self, key: &str) -> Result<(HashSet<Vec<i32>>, Vec<String>), Failure> {
        let mut reached = HashSet::new();
        let mut findings = Vec::new();
        let mut before = String::from("the start");
        for _ in 0..MOST_STOPS {
            self.app.ask(&format!("key {key}"))?;
            self.app.ask("wait 40")?;
            let all = self.reader.everything_in(&self.window)?;
            let Some(focused) = all.into_iter().rfind(|told| told.has_keys) else {
                findings.push(format!("nothing has the keys after {before:?}"));
                continue;
            };
            if !lies_in(focused.place, self.window.place) {
                let (name, place) = (&focused.name, focused.place);
                findings.push(format!("the focus is out of sight: {name:?} at {place:?}"));
            }
            before = focused.name;
            if !reached.insert(focused.id) {
                return Ok((reached, findings));
            }
        }
        findings.push(format!("{MOST_STOPS} times {key} lead to no end"));
        Ok((reached, findings))
    }

    fn write_down(&self, view: &str, all: &[Told]) -> Result<(), Failure> {
        let mut text = String::new();
        for told in all {
            let states = [
                (!told.is_enabled, "off"),
                (!told.is_on_screen, "not on screen"),
                (told.takes_keys, "takes keys"),
                (told.has_keys, "has keys"),
                (told.can_be_used, "can be used"),
            ];
            let states = states.into_iter().filter(|(is, _)| *is);
            let states: Vec<_> = states.map(|(_, state)| state).collect();
            let (kind, name, place) = (told.kind, &told.name, told.place);
            writeln!(text, "{kind:12} {name:?} {place:?} {}", states.join(", "))?;
        }
        Ok(fs::write(
            target().join("told").join(format!("{view}.txt")),
            text,
        )?)
    }
}

fn controls(all: &[Told]) -> HashSet<(&[i32], &str)> {
    let controls = all.iter().filter(|told| told.can_be_used);
    controls
        .map(|told| (told.id.as_slice(), told.name.as_str()))
        .collect()
}

fn lies_in(place: [i32; 4], room: [i32; 4]) -> bool {
    place[0] >= room[0] && place[1] >= room[1] && place[2] <= room[2] && place[3] <= room[3]
}
