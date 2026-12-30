use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use serenade_core::settings::Settings;

use crate::{
    Failure,
    app::{App, build, set_up, target},
};

const STARTS: usize = 5;
const PLAYLISTS: usize = 2;
const SECTIONS_IN_VIEW: usize = 3;
const FREE_GROUND_IN_ROW: &str = "click 640 500";
const NEW_SONGS: usize = 12;
const KNOWN_SONGS: usize = 5;
const ROWS_BETWEEN: usize = 3;
const ROW: usize = 56;
const FRAMES_IN_ROLL: f64 = 600.0;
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
    /// Plays music videos as they are, without looking for their album version first
    #[arg(long)]
    videos: bool,
}

pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let target = target();
    if !wishes.built {
        build()?;
    }
    let data = target.join("measure");
    let program = target.join("release/serenade.exe");
    if wishes.lyrics {
        return lyrics(&program, &data);
    }
    let settings = Settings {
        is_set_up: true,
        prefer_album_version: !wishes.videos,
        ..Settings::default()
    };
    set_up(&data, &settings)?;
    App::open(&program, &data)?.quit()?;
    start_times(&program, &data)?;
    frames(&program, &data)?;
    listening(&program, &data)?;
    lyrics(&program, &data)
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
        open_playlist(&mut app, playlist)?;
        app.ask("wait 3000")?;
        app.ask(&format!("scroll 700 500 0 -{}", 5 * ROW))?;
        for _ in 0..NEW_SONGS {
            new.push(click_to_sound(&mut app)?);
            app.ask(&format!("scroll 700 500 0 -{step}"))?;
        }
        app.ask(&format!("scroll 700 500 0 {step}"))?;
        for _ in 0..KNOWN_SONGS {
            app.ask(&format!("scroll 700 500 0 {step}"))?;
            known.push(click_to_sound(&mut app)?);
        }
    }
    tell("click to sound (N1: median 400 ms, p95 1200 ms)", &mut new);
    tell("the same songs again (N1: 150 ms)", &mut known);
    tell_use(&app, "playing (N2: 160 MB, N3: 6 %)", WATCHED)?;
    app.ask("key space")?;
    thread::sleep(Duration::from_secs(2));
    tell_use(&app, "paused (N3: 0.3 %)", WATCHED_PAUSED)?;
    app.quit()
}

/// Home begins with cards or with a list of songs, as YouTube likes.
fn open_playlist(app: &mut App, playlist: usize) -> Result<(), Failure> {
    let has_opened = |section| {
        app.ask(&format!("click id:card-{section}-{playlist}"))
            .is_ok()
    };
    if (0..SECTIONS_IN_VIEW).any(has_opened) {
        Ok(())
    } else {
        Err("Home shows no playlists".into())
    }
}

fn lyrics(program: &Path, data: &Path) -> Result<(), Failure> {
    let mut app = App::open(program, data)?;
    app.ask("key f")?;
    app.ask("key space")?;
    app.hear("sound")?;
    tell_use(&app, "playing with moving lyrics (N3: 6 %)", WATCHED)?;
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

fn click_to_sound(app: &mut App) -> Result<Duration, Failure> {
    app.forget_events();
    let clicked = Instant::now();
    app.say(FREE_GROUND_IN_ROW)?;
    let (heard, _) = app.hear("sound")?;
    thread::sleep(LISTENED);
    app.forget_events();
    Ok(heard - clicked)
}

fn tell_use(app: &App, what: &str, time: Duration) -> Result<(), Failure> {
    let before = app.usage()?;
    thread::sleep(time);
    let after = app.usage()?;
    let mouse = if app.is_under_the_mouse() {
        ", with the mouse over the window"
    } else {
        ""
    };
    println!(
        "{what}: {:.0} MB private, {:.2} % of one core{mouse}",
        after.private_mb(),
        after.percent_since(&before)
    );
    Ok(())
}
