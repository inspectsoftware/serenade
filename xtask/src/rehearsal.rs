use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use serenade_core::Version;
use serenade_win::{Autostart, ScreenReader, Told, program_of};

use crate::{
    Failure,
    package::{self, installer_of, portable_of, ready, start_over, unzip},
    update_server::UpdateServer,
};

const OLD: &str = "0.9.9";
const NEW: &str = "1.0.0";
/// The name that such a build gives itself, so that it never touches a real copy.
const NAME: &str = "Serenade Rehearsal";
const PROGRAM: &str = "serenade.exe";
const INSIDE_PORTABLE: &str = "Serenade";
const UNINSTALLER: &str = "unins000.exe";
const SONG_KEY: &str = "data/secrets/audio";
const SILENTLY: [&str; 3] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"];
const PATIENCE: Duration = Duration::from_secs(60);
const LOOK_AGAIN_AFTER: Duration = Duration::from_millis(200);
const BESIDE_THE_SONG: &str = "Show cover and lyrics large";
const START_ENTRY: Autostart = Autostart(NAME);

#[derive(Args)]
pub struct Wishes {
    /// Uses the two versions that were built before
    #[arg(long)]
    built: bool,
    /// Goes on when YouTube does not play a song, as it often does not for GitHub's computers
    #[arg(long)]
    maybe_silent: bool,
}

struct Places {
    program: PathBuf,
    data: PathBuf,
    settings: PathBuf,
    shortcut: PathBuf,
}

struct Rehearsal {
    reader: ScreenReader,
    server: UpdateServer,
    places: Places,
}

/// Goes through what a user does with a release, on this PC: installs a version, plays, takes an
/// update and uninstalls it. Nothing of it touches a real copy.
pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let (old, new): (Version, Version) = (OLD.parse()?, NEW.parse()?);
    if !wishes.built {
        package::build(Some(old))?;
        package::build(Some(new))?;
    }
    let rehearsal = Rehearsal {
        reader: ScreenReader::new()?,
        server: UpdateServer::start(&ready(), new)?,
        places: Places::find()?,
    };
    rehearsal.clear_away()?;
    let outcome = rehearsal.go_through(wishes, old, new);
    if outcome.is_err() {
        rehearsal.tell_what_is_shown();
    }
    let cleared = rehearsal.clear_away();
    outcome.and(cleared)
}

impl Places {
    fn find() -> Result<Self, Failure> {
        let own = |variable| Ok::<_, Failure>(PathBuf::from(env::var(variable)?));
        let (local, roaming) = (own("LOCALAPPDATA")?, own("APPDATA")?);
        let shortcut = format!(r"Microsoft\Windows\Start Menu\Programs\{NAME}.lnk");
        Ok(Self {
            program: local.join("Programs").join(NAME),
            data: local.join(NAME),
            settings: roaming.join(NAME),
            shortcut: roaming.join(shortcut),
        })
    }
}

impl Rehearsal {
    fn go_through(&self, wishes: &Wishes, old: Version, new: Version) -> Result<(), Failure> {
        self.install(old)?;
        println!("{old} is installed");

        let mut app = self.start(&self.places.program)?;
        self.press("Continue without account")?;
        self.see("Play “")?;
        println!("the first start leads to Home");
        let song = self.play().or_else(|error| {
            println!("no song plays: {error}");
            wishes.maybe_silent.then_some(None).ok_or(error)
        })?;
        START_ENTRY.set(Some(&format!(r#""{}""#, self.program().display())))?;

        self.server.damage_installer(true);
        self.look_for(new)?;
        self.press("Update now")?;
        self.see("The update was not started.")?;
        println!("a damaged update is not started");
        let before = fs::read(self.program())?;
        self.server.damage_installer(false);
        self.press("Try again")?;
        app.wait()?;
        let window = self.window()?;
        if window.process == app.id() || fs::read(self.program())? == before {
            return Err("the old version is still there".into());
        }
        self.see("Play “")?;
        if let Some(song) = song {
            self.see(&song)?;
        }
        if self.now("Update to").is_some() {
            return Err("the new version offers itself".into());
        }
        self.press("Settings")?;
        self.see(&format!("{NAME} {new}"))?;
        println!("{new} came back with the queue");

        self.uninstall(false)?;
        for (what, place) in self.places.of_program() {
            until(&format!("{what} is gone"), || Ok(!place.exists()))?;
        }
        if START_ENTRY.command().is_some() {
            return Err("the entry that starts it with Windows is still there".into());
        }
        if !self.places.data.exists() || !self.places.settings.exists() {
            return Err("the settings and songs are gone, but nobody asked for that".into());
        }
        println!("uninstalling closes it and keeps the settings and songs");
        self.update_by_itself(old, new)?;
        self.uninstall(true)?;
        for place in [&self.places.data, &self.places.settings] {
            until("the data is gone", || Ok(!place.exists()))?;
        }
        println!("uninstalling removes the settings and songs when asked to");

        self.try_portable(old, new)
    }

    fn update_by_itself(&self, old: Version, new: Version) -> Result<(), Failure> {
        self.install(old)?;
        let folder = &self.places.program;
        let mut app = self.start(folder)?;
        self.see("Restart to update")?;
        quit(folder, &mut app)?;
        self.start(folder)?.wait()?;
        self.see("Play “")?;
        self.press("Settings")?;
        self.see(&format!("{NAME} {new}"))?;
        println!("{new} is downloaded quietly and installed by the next start");
        Ok(())
    }

    fn try_portable(&self, old: Version, new: Version) -> Result<(), Failure> {
        let folder = portable_folder();
        start_over(&folder)?;
        unzip(&ready().join(portable_of(old)), &folder)?;
        let inside = folder.join(INSIDE_PORTABLE);
        let mut app = self.start(&inside)?;
        self.press("Continue without account")?;
        self.look_for(new)?;
        self.see("This copy of")?;
        if self.now("Update now").is_some() {
            return Err("a portable copy wants to replace itself".into());
        }
        quit(&inside, &mut app)?;
        if !inside.join("data").exists() || self.places.data.exists() {
            return Err("the portable copy keeps its data somewhere else".into());
        }
        println!("the portable copy keeps to its folder and only tells about {new}");

        fs::write(inside.join(SONG_KEY), "made on another PC")?;
        let mut app = self.start(&inside)?;
        self.see("This copy of")?;
        self.see("Play “")?;
        quit(&inside, &mut app)?;
        println!("a copy from another PC says so and works");
        Ok(fs::remove_dir_all(&folder)?)
    }

    fn look_for(&self, version: Version) -> Result<(), Failure> {
        self.press("Settings")?;
        self.press("Check now")?;
        self.press(&format!("Update to {version}"))
    }

    fn program(&self) -> PathBuf {
        self.places.program.join(PROGRAM)
    }

    fn install(&self, version: Version) -> Result<(), Failure> {
        done(Command::new(ready().join(installer_of(version))).args(SILENTLY))?;
        for (what, place) in self.places.of_program() {
            if !place.exists() {
                return Err(format!("{what} is missing").into());
            }
        }
        Ok(())
    }

    fn uninstall(&self, with_data: bool) -> Result<(), Failure> {
        let mut uninstaller = Command::new(self.places.program.join(UNINSTALLER));
        uninstaller.args(SILENTLY);
        if with_data {
            uninstaller.arg("/DELETEDATA");
        }
        done(&mut uninstaller)
    }

    fn clear_away(&self) -> Result<(), Failure> {
        if self.places.program.join(UNINSTALLER).exists() {
            self.uninstall(true)?;
            let folder = &self.places.program;
            until("the old rehearsal is gone", || Ok(!folder.exists()))?;
        }
        START_ENTRY.set(None)?;
        for folder in [&self.places.data, &self.places.settings] {
            if folder.exists() {
                fs::remove_dir_all(folder)?;
            }
        }
        Ok(())
    }

    fn start(&self, folder: &Path) -> Result<Child, Failure> {
        let mut app = Command::new(folder.join(PROGRAM));
        self.server.tell(&mut app);
        Ok(app.spawn()?)
    }

    /// Plays the first song of Home, muted, and gives the label that its heart has below.
    fn play(&self) -> Result<Option<String>, Failure> {
        self.press("Mute")?;
        self.press("Play “")?;
        self.see("Pause")?;
        let all = self.shown()?;
        let below = all.iter().skip_while(|told| told.name != BESIDE_THE_SONG);
        let mut hearts = below.filter(|told| told.name.starts_with("Like “"));
        println!("a song plays");
        Ok(hearts.next().map(|heart| heart.name.clone()))
    }

    /// Their titles name the song that plays, so the program tells whose they are.
    fn windows(&self) -> Result<Vec<Told>, Failure> {
        let own: Vec<_> = [
            &self.places.program,
            &portable_folder().join(INSIDE_PORTABLE),
        ]
        .into_iter()
        .filter_map(|folder| fs::canonicalize(folder.join(PROGRAM)).ok())
        .collect();
        let is_own = |window: &Told| {
            let program = program_of(window.process).ok();
            let program = program.and_then(|program| fs::canonicalize(program).ok());
            program.is_some_and(|program| own.contains(&program))
        };
        let mut windows = self.reader.all_windows()?;
        windows.retain(is_own);
        Ok(windows)
    }

    fn window(&self) -> Result<Told, Failure> {
        let mut window = None;
        until("a window", || {
            window = self.windows()?.into_iter().next();
            Ok(window.is_some())
        })?;
        window.ok_or_else(|| "the window is gone".into())
    }

    fn shown(&self) -> Result<Vec<Told>, Failure> {
        let mut all = Vec::new();
        for window in self.windows()? {
            all.extend(self.reader.everything_in(&window).unwrap_or_default());
        }
        Ok(all)
    }

    fn now(&self, start: &str) -> Option<Told> {
        let mut all = self.shown().ok()?.into_iter();
        all.find(|told| told.name.starts_with(start))
    }

    fn see(&self, start: &str) -> Result<Told, Failure> {
        let mut seen = None;
        until(start, || {
            seen = self.now(start);
            Ok(seen.is_some())
        })?;
        seen.ok_or_else(|| format!("{start:?} is gone").into())
    }

    fn press(&self, start: &str) -> Result<(), Failure> {
        until(start, || {
            let all = self.shown()?;
            let is_wanted =
                |told: &&Told| told.name.starts_with(start) && told.is_enabled && told.can_be_used;
            let wanted = all.iter().find(is_wanted);
            Ok(wanted.is_some_and(|told| told.press().is_ok()))
        })
    }

    fn tell_what_is_shown(&self) {
        for told in self.shown().unwrap_or_default() {
            println!("    {} {:?}", told.kind, told.name);
        }
    }
}

impl Places {
    fn of_program(&self) -> [(&'static str, &PathBuf); 2] {
        [
            ("the program's folder", &self.program),
            ("the entry in the start menu", &self.shortcut),
        ]
    }
}

fn portable_folder() -> PathBuf {
    ready().with_file_name("moved")
}

fn until(what: &str, mut is_so: impl FnMut() -> Result<bool, Failure>) -> Result<(), Failure> {
    let end = Instant::now() + PATIENCE;
    loop {
        // Windows gives errors for a window whose program is just closing or starting.
        let trouble = match is_so() {
            Ok(true) => return Ok(()),
            Ok(false) => String::new(),
            Err(error) => format!(" ({error})"),
        };
        if Instant::now() > end {
            return Err(format!("waited in vain for: {what}{trouble}").into());
        }
        thread::sleep(LOOK_AGAIN_AFTER);
    }
}

fn quit(folder: &Path, app: &mut Child) -> Result<(), Failure> {
    done(Command::new(folder.join(PROGRAM)).arg("--quit"))?;
    app.wait()?;
    Ok(())
}

fn done(command: &mut Command) -> Result<(), Failure> {
    let ended = command.status()?;
    if ended.success() {
        Ok(())
    } else {
        Err(format!("{command:?} ended with {ended}").into())
    }
}
