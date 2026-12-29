use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        LazyLock,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use serenade_core::{Volume, settings::Settings};
use serenade_store::{Folders, SettingsFile, Store};
use serenade_win::{ProcessUse, cycles_per_second, mouse_is_over};

use crate::Failure;

const PATIENCE: Duration = Duration::from_secs(60);

/// The real app, driven by commands and muted.
pub struct App {
    process: Child,
    input: ChildStdin,
    lines: Receiver<(Instant, Value)>,
    pub events: Vec<(Instant, Value)>,
    pub started: Instant,
}

pub struct Use {
    pub process: ProcessUse,
    at: Instant,
}

pub fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The text that a program prints, without the last line end.
pub fn answer(command: &mut Command) -> Result<String, Failure> {
    let output = command.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        let program = command.get_program().display().to_string();
        return Err(format!("{program} ended with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
}

pub fn target() -> PathBuf {
    repository().join("target")
}

pub fn build() -> Result<(), Failure> {
    let built = Command::new("cargo")
        .args(["build", "--release"])
        .args(["--package", "serenade-app", "--package", "serenade-web"])
        .args(["--features", "workbench"])
        .status()?;
    if built.success() {
        Ok(())
    } else {
        Err("the app did not build".into())
    }
}

/// Begins with nothing but these settings, and with no sound.
pub fn set_up(data: &Path, settings: &Settings) -> Result<(), Failure> {
    if data.exists() {
        fs::remove_dir_all(data)?;
    }
    fs::create_dir_all(data)?;
    SettingsFile::open(Folders::under(data).settings())?.save(&Settings {
        fetch_fixes: false,
        ..settings.clone()
    })?;
    let runtime = tokio::runtime::Runtime::new()?;
    let (store, _) = Store::open(&Folders::under(data).database())?;
    store.save_volume(Volume::from(0), false);
    runtime.block_on(store.load_player())?;
    Ok(())
}

impl App {
    pub fn open(program: &Path, data: &Path) -> Result<Self, Failure> {
        Self::open_for_tray(program, data, Duration::ZERO)
    }

    /// After this time next to the clock its window comes back, because no command reaches an app
    /// without a window.
    pub fn open_for_tray(
        program: &Path,
        data: &Path,
        time_in_tray: Duration,
    ) -> Result<Self, Failure> {
        let started = Instant::now();
        let mut process = Command::new(program)
            .env("SERENADE_DATA", data)
            .env("SERENADE_TEST_LYRICS", "1")
            .env("SERENADE_IN_TRAY", time_in_tray.as_secs().to_string())
            .env("SERENADE_NO_MEDIA_KEYS", "1")
            .env("GPUI_KIT_DRIVER", "stdin")
            .env("GPUI_KIT_DRIVER_SIZE", "1200x800")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = process.stdin.take().ok_or("the app has no input")?;
        let output = process.stdout.take().ok_or("the app has no output")?;
        let (tell, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let at = Instant::now();
                if let Ok(value) = serde_json::from_str(&line)
                    && tell.send((at, value)).is_err()
                {
                    return;
                }
            }
        });
        let mut app = Self {
            process,
            input,
            lines,
            events: Vec::new(),
            started,
        };
        app.hear("ready")?;
        Ok(app)
    }

    pub fn ask(&mut self, command: &str) -> Result<Instant, Failure> {
        self.say(command)?;
        let end = Instant::now() + PATIENCE;
        loop {
            let (at, line) = self.lines.recv_timeout(end - Instant::now())?;
            match line["ok"].as_bool() {
                Some(true) => return Ok(at),
                Some(false) => return Err(format!("{command}: {}", line["error"]).into()),
                None => self.events.push((at, line)),
            }
        }
    }

    pub fn hear(&mut self, event: &str) -> Result<(Instant, Value), Failure> {
        let is_wanted = |line: &Value| line["event"] == event;
        if let Some(place) = self.events.iter().position(|(_, line)| is_wanted(line)) {
            return Ok(self.events.remove(place));
        }
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let (at, line) = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("the app never said {event:?}"))?;
            if is_wanted(&line) {
                return Ok((at, line));
            }
        }
    }

    pub fn usage(&self) -> Result<Use, Failure> {
        Ok(Use {
            process: ProcessUse::of(self.process.as_raw_handle())?,
            at: Instant::now(),
        })
    }

    pub fn number(&self) -> u32 {
        self.process.id()
    }

    pub fn is_under_the_mouse(&self) -> bool {
        mouse_is_over(self.number())
    }

    pub fn has_ended(&mut self) -> bool {
        !matches!(self.process.try_wait(), Ok(None))
    }

    pub fn say(&mut self, command: &str) -> Result<(), Failure> {
        Ok(writeln!(self.input, "{command}")?)
    }

    /// Everything that happened since the last look.
    pub fn new_events(&mut self) -> Vec<(Instant, Value)> {
        self.events.extend(self.lines.try_iter());
        std::mem::take(&mut self.events)
    }

    pub fn forget_events(&mut self) {
        drop(self.new_events());
    }

    pub fn quit(mut self) -> Result<(), Failure> {
        self.ask("quit")?;
        self.process.wait()?;
        Ok(())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
    }
}

impl Use {
    pub fn private_mb(&self) -> f64 {
        self.process.private_bytes as f64 / f64::from(1 << 20)
    }

    /// The share of one core that was busy since then.
    pub fn percent_since(&self, before: &Self) -> f64 {
        static SPEED: LazyLock<f64> = LazyLock::new(cycles_per_second);
        let cycles = self.process.cycles - before.process.cycles;
        let seconds = (self.at - before.at).as_secs_f64();
        cycles as f64 / *SPEED / seconds * 100.0
    }
}
