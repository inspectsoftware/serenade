use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use serenade_core::settings::{Settings, WhenClosed};

use crate::{
    Failure,
    app::{App, Use, build, set_up, target},
};

const PROGRAMS: [&str; 2] = ["serenade.exe", "serenade-web.exe"];
const BEHIND: &str = "key ctrl-alt-f9";
const INTO_TRAY: &str = "key ctrl-alt-f10";
const LOOK_EVERY: Duration = Duration::from_mins(1);
const AFTER_LAST_LOOK: Duration = Duration::from_secs(15);
const HOURS_IN_ROUND: f64 = 2.0 / 3.0;
const FEWEST_ROUNDS: u32 = 2;
const LARGEST_GROWTH_MB: f64 = 20.0;

#[derive(Args)]
pub struct Wishes {
    /// How long it plays
    #[arg(long, default_value_t = 12.0)]
    hours: f64,
    /// Uses the app that was built before
    #[arg(long)]
    built: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Window,
    Lyrics,
    Browsing,
    Tray,
}

struct Look {
    part: Part,
    round: u32,
    private_mb: f64,
    percent: f64,
}

struct Soak {
    app: App,
    record: File,
    began: Instant,
    songs: usize,
    looks: Vec<Look>,
}

pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let folder = target().join("soak");
    if !wishes.built {
        build()?;
        copy_programs(&folder)?;
    }
    let data = folder.join("data");
    set_up(
        &data,
        &Settings {
            is_set_up: true,
            when_closed: Some(WhenClosed::Tray),
            ..Settings::default()
        },
    )?;
    let rounds = ((wishes.hours / HOURS_IN_ROUND).round() as u32).max(FEWEST_ROUNDS);
    let time = Duration::from_secs_f64(wishes.hours * 3600.0) / rounds / Part::ALL.len() as u32;
    let program = folder.join(PROGRAMS[0]);
    let mut soak = Soak {
        app: App::open_for_tray(&program, &data, time + AFTER_LAST_LOOK)?,
        record: File::create(folder.join("record.csv"))?,
        began: Instant::now(),
        songs: 0,
        looks: Vec::new(),
    };
    writeln!(
        soak.record,
        "minute,round,part,private_mb,percent_of_a_core,handles,drawing_objects,songs,plays"
    )?;
    soak.begin_music()?;
    for round in 0..rounds {
        for part in Part::ALL {
            soak.live_through(part, round, time)?;
        }
    }
    let summary = summary(&soak.looks, rounds, soak.songs);
    print!("{summary}");
    fs::write(folder.join("summary.txt"), summary)?;
    soak.app.quit()
}

/// Later builds do not disturb the programs in a folder of their own.
fn copy_programs(folder: &Path) -> Result<(), Failure> {
    fs::create_dir_all(folder)?;
    let release: PathBuf = target().join("release");
    for name in PROGRAMS {
        fs::copy(release.join(name), folder.join(name))?;
    }
    Ok(())
}

impl Part {
    const ALL: [Self; 4] = [Self::Window, Self::Lyrics, Self::Browsing, Self::Tray];

    fn begin(self) -> &'static [&'static str] {
        match self {
            Self::Window | Self::Browsing => &[],
            Self::Lyrics => &["key f"],
            Self::Tray => &[INTO_TRAY],
        }
    }

    fn end(self) -> &'static [&'static str] {
        match self {
            Self::Window | Self::Tray => &[],
            Self::Lyrics => &["key f"],
            Self::Browsing => &["click label:Home nth=0"],
        }
    }

    fn limit_mb(self) -> f64 {
        if self == Self::Tray { 120.0 } else { 160.0 }
    }

    fn limit_percent(self) -> Option<f64> {
        match self {
            Self::Window | Self::Lyrics => Some(6.0),
            Self::Browsing => None,
            Self::Tray => Some(2.0),
        }
    }
}

impl Soak {
    fn begin_music(&mut self) -> Result<(), Failure> {
        for command in [
            BEHIND,
            "wait 3000",
            "click id:card-0-0",
            "wait 3000",
            "scroll 700 500 0 -280",
            "click 700 500",
            "wait 3000",
            "click label:Home nth=0",
        ] {
            self.app.ask(command)?;
        }
        Ok(())
    }

    /// Goes on after a command that does not work, because the network may be away for a while.
    fn try_all(&mut self, commands: &[&str]) {
        for command in commands {
            if let Err(error) = self.app.ask(command) {
                println!("{command}: {error}");
            }
        }
    }

    fn live_through(&mut self, part: Part, round: u32, time: Duration) -> Result<(), Failure> {
        self.try_all(part.begin());
        thread::sleep(time.min(LOOK_EVERY) / 10);
        let end = Instant::now() + time;
        let mut before = self.app.usage()?;
        let mut turn = round as usize;
        loop {
            if part == Part::Browsing {
                self.browse(turn);
                turn += 1;
            }
            let left = end.saturating_duration_since(Instant::now());
            thread::sleep(left.min(LOOK_EVERY));
            if self.app.has_ended() {
                return Err("the app ended".into());
            }
            before = self.look(part, round, &before)?;
            if left <= LOOK_EVERY {
                break;
            }
        }
        if part == Part::Tray {
            self.app.hear("ready")?;
        }
        self.try_all(part.end());
        Ok(())
    }

    fn browse(&mut self, turn: usize) {
        let place = if turn.is_multiple_of(2) {
            "Home"
        } else {
            "Explore"
        };
        let (page, card) = (
            format!("click label:{place} nth=0"),
            format!("click id:card-{}-{}", turn % 2, turn % 5),
        );
        let commands = [&page, "wait 3000", &card, "wait 3000"];
        self.try_all(&commands);
        for _ in 0..20 {
            self.try_all(&["scroll 700 500 0 -400", "wait 150"]);
        }
        self.try_all(&[&page, "wait 2000"]);
        for _ in 0..10 {
            self.try_all(&["scroll 700 500 0 -600", "wait 300"]);
        }
    }

    fn look(&mut self, part: Part, round: u32, before: &Use) -> Result<Use, Failure> {
        let events = self.app.new_events();
        let count = |name: &str| {
            events
                .iter()
                .filter(|(_, line)| line["event"] == name)
                .count()
        };
        self.songs += count("sound");
        let plays = count("position") > 0;
        let now = self.app.usage()?;
        let look = Look {
            part,
            round,
            private_mb: now.private_mb(),
            percent: now.percent_since(before),
        };
        writeln!(
            self.record,
            "{:.1},{round},{part:?},{:.1},{:.2},{},{},{},{plays}",
            self.began.elapsed().as_secs_f64() / 60.0,
            look.private_mb,
            look.percent,
            now.process.handles,
            now.process.drawing_objects,
            self.songs,
        )?;
        self.looks.push(look);
        if !plays && part != Part::Tray {
            println!("nothing plays, so it is started again");
            self.try_all(&["click id:toggle-play"]);
        }
        Ok(now)
    }
}

fn summary(looks: &[Look], rounds: u32, songs: usize) -> String {
    let mut text = format!("{songs} songs began\n");
    for part in Part::ALL {
        let of = |wanted: Option<u32>, value: fn(&Look) -> f64| {
            let looks = looks.iter().filter(|look| look.part == part);
            let looks = looks.filter(|look| wanted.is_none_or(|round| look.round == round));
            median(looks.map(value).collect())
        };
        let first = u32::from(rounds > FEWEST_ROUNDS);
        let growth =
            of(Some(rounds - 1), |look| look.private_mb) - of(Some(first), |look| look.private_mb);
        let limit = part.limit_percent();
        let limit = limit.map_or("none".to_owned(), |percent| format!("{percent} %"));
        text += &format!(
            "{part:?}: {:.0} MB (N2: {} MB), {growth:+.0} MB from round {} to {rounds} \
             (N2: {LARGEST_GROWTH_MB} MB), {:.2} % of a core (N3: {limit})\n",
            of(None, |look| look.private_mb),
            part.limit_mb(),
            first + 1,
            of(None, |look| look.percent),
        );
    }
    text
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
}
