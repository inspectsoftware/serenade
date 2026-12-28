use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use serde_json::Value;
use serenade_core::{Volume, settings::Settings};
use serenade_store::{Folders, SettingsFile, Store};

use crate::Failure;

const STARTS: usize = 5;
const PLAYLISTS: usize = 2;
const NEW_SONGS: usize = 12;
const KNOWN_SONGS: usize = 5;
const ROWS_BETWEEN: usize = 3;
const ROW: usize = 56;
const FRAMES_IN_ROLL: f64 = 600.0;
const PATIENCE: Duration = Duration::from_secs(60);
const LISTENED: Duration = Duration::from_millis(1_500);
const WATCHED: Duration = Duration::from_secs(20);
const WATCHED_PAUSED: Duration = Duration::from_secs(10);

#[derive(Args)]
pub struct Wishes {
    /// Uses the app that was built before
    #[arg(long)]
    built: bool,
    /// Measures only the lyrics, with the songs of the run before
    #[arg(long)]
    lyrics: bool,
}

struct App {
    process: Child,
    input: ChildStdin,
    lines: Receiver<(Instant, Value)>,
    events: Vec<(Instant, Value)>,
    started: Instant,
}

struct Use {
    private_mb: f64,
    busy: Duration,
    at: Instant,
}

pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target");
    if !wishes.built {
        build()?;
    }
    let data = target.join("measure");
    let program = target.join("release/serenade.exe");
    if wishes.lyrics {
        return lyrics(&program, &data);
    }
    if data.exists() {
        fs::remove_dir_all(&data)?;
    }
    fs::create_dir_all(&data)?;
    set_up(&data)?;
    App::open(&program, &data)?.quit()?;
    start_times(&program, &data)?;
    frames(&program, &data)?;
    listening(&program, &data)?;
    lyrics(&program, &data)
}

fn build() -> Result<(), Failure> {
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

fn set_up(data: &Path) -> Result<(), Failure> {
    let mut settings = SettingsFile::open(Folders::under(data).settings())?;
    settings.save(&Settings {
        is_set_up: true,
        fetch_fixes: false,
        ..Settings::default()
    })?;
    let runtime = tokio::runtime::Runtime::new()?;
    let (store, _) = Store::open(&Folders::under(data).database())?;
    store.save_volume(Volume::from(0), false);
    runtime.block_on(store.load_player())?;
    Ok(())
}

fn start_times(program: &Path, data: &Path) -> Result<(), Failure> {
    let mut times = Vec::new();
    for _ in 0..STARTS {
        let app = App::open(program, data)?;
        times.push(app.started.elapsed());
        app.quit()?;
    }
    tell("start to Home page (N4: 1000 ms)", &mut times);
    Ok(())
}

fn frames(program: &Path, data: &Path) -> Result<(), Failure> {
    let mut app = App::open(program, data)?;
    app.ask("key ctrl-alt-f5")?;
    app.ask("wait 500")?;
    app.ask("key ctrl-alt-f6")?;
    let (asked, (rolled, _)) = (Instant::now(), app.hear("rolled")?);
    let shown = FRAMES_IN_ROLL / (rolled - asked).as_secs_f64();
    app.ask("key ctrl-alt-f7")?;
    let (_, frames) = app.hear("frames")?;
    println!("5000 songs, scrolled (N5: p95 of 16.7 ms): {shown:.0} frames a second");
    for (name, times) in frames["times"].as_object().into_iter().flatten() {
        println!("  {name}: {times}");
    }
    app.quit()
}

fn listening(program: &Path, data: &Path) -> Result<(), Failure> {
    let mut app = App::open(program, data)?;
    app.ask("wait 2000")?;
    app.ask("click label:Explore nth=0")?;
    let step = ROWS_BETWEEN * ROW;
    let (mut new, mut known) = (Vec::new(), Vec::new());
    for playlist in 0..PLAYLISTS {
        app.ask("click label:Home nth=0")?;
        app.ask("wait 1000")?;
        app.ask(&format!("click id:card-0-{playlist}"))?;
        app.ask("wait 3000")?;
        app.ask(&format!("scroll 700 500 0 -{}", 5 * ROW))?;
        for _ in 0..NEW_SONGS {
            new.push(app.click_to_sound()?);
            app.ask(&format!("scroll 700 500 0 -{step}"))?;
        }
        app.ask(&format!("scroll 700 500 0 {step}"))?;
        for _ in 0..KNOWN_SONGS {
            app.ask(&format!("scroll 700 500 0 {step}"))?;
            known.push(app.click_to_sound()?);
        }
    }
    tell("click to sound (N1: median 400 ms, p95 1200 ms)", &mut new);
    tell("the same songs again (N1: 150 ms)", &mut known);
    app.usage_while("playing (N2: 160 MB, N3: 6 %)", WATCHED)?;
    app.ask("key space")?;
    thread::sleep(Duration::from_secs(2));
    app.usage_while("paused (N3: 0.3 %)", WATCHED_PAUSED)?;
    app.quit()
}

fn lyrics(program: &Path, data: &Path) -> Result<(), Failure> {
    let mut app = App::open(program, data)?;
    app.ask("key f")?;
    app.ask("key space")?;
    app.hear("sound")?;
    app.usage_while("playing with moving lyrics (N3: 6 %)", WATCHED)?;
    app.ask("wait 100")?;
    let seen = |name: &str, value: &str| -> Vec<(Instant, u64)> {
        let events = app.events.iter().filter(|(_, line)| line["event"] == name);
        events
            .filter_map(|(at, line)| Some((*at, line[value].as_u64()?)))
            .collect()
    };
    let positions = seen("position", "at_ms");
    let mut late: Vec<_> = seen("word", "start_ms")
        .into_iter()
        .skip(1)
        .filter_map(|(shown, start)| {
            let (told, position) = *positions.iter().find(|(told, _)| *told > shown)?;
            let since_start = Duration::from_millis(position.checked_sub(start)?);
            let should_show = told.checked_sub(since_start)?;
            let is_early = shown < should_show;
            Some(if is_early {
                should_show - shown
            } else {
                shown - should_show
            })
        })
        .collect();
    tell("words against the song (F23: 50 ms)", &mut late);
    app.quit()
}

fn tell(what: &str, times: &mut [Duration]) {
    times.sort();
    let at = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize].as_millis();
    println!(
        "{what}: median {} ms, p95 {} ms, most {} ms, {} times",
        at(0.5),
        at(0.95),
        at(1.0),
        times.len()
    );
}

impl App {
    fn open(program: &Path, data: &Path) -> Result<Self, Failure> {
        let started = Instant::now();
        let mut process = Command::new(program)
            .env("SERENADE_DATA", data)
            .env("SERENADE_TEST_LYRICS", "1")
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

    fn ask(&mut self, command: &str) -> Result<Instant, Failure> {
        writeln!(self.input, "{command}")?;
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

    fn hear(&mut self, event: &str) -> Result<(Instant, Value), Failure> {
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

    fn click_to_sound(&mut self) -> Result<Duration, Failure> {
        self.events.clear();
        let clicked = Instant::now();
        writeln!(self.input, "click 700 500")?;
        let (heard, _) = self.hear("sound")?;
        thread::sleep(LISTENED);
        while self.lines.try_recv().is_ok() {}
        Ok(heard - clicked)
    }

    fn usage(&self) -> Result<Use, Failure> {
        let question = format!(
            "$p = Get-Process -Id {}; \"$($p.PrivateMemorySize64) $($p.TotalProcessorTime.Ticks)\"",
            self.process.id()
        );
        let answer = Command::new("powershell")
            .args(["-NoProfile", "-Command", &question])
            .output()?;
        let answer = String::from_utf8(answer.stdout)?;
        let (bytes, ticks) = answer.trim().split_once(' ').ok_or("no process numbers")?;
        Ok(Use {
            private_mb: bytes.parse::<f64>()? / f64::from(1 << 20),
            busy: Duration::from_nanos(ticks.parse::<u64>()? * 100),
            at: Instant::now(),
        })
    }

    fn usage_while(&self, what: &str, time: Duration) -> Result<(), Failure> {
        let before = self.usage()?;
        thread::sleep(time);
        let after = self.usage()?;
        let busy = (after.busy - before.busy).as_secs_f64() / (after.at - before.at).as_secs_f64();
        println!(
            "{what}: {:.0} MB private, {:.2} % of one core",
            after.private_mb,
            busy * 100.0
        );
        Ok(())
    }

    fn quit(mut self) -> Result<(), Failure> {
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
