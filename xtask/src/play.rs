use std::{
    io::BufRead,
    thread,
    time::{Duration, Instant},
};

use clap::Args;
use osmia_audio::{Command, Engine, Event, Join, PlayState, WindowsDevices};
use osmia_core::{
    VideoId, Volume,
    stream::{LoadId, Stream},
};
use osmia_innertube::{Place, Tube};
use osmia_net::{Net, Purpose};
use tokio::{
    runtime::Runtime,
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
};

use crate::Failure;

#[derive(Args)]
pub struct Songs {
    /// Video ids, played one after another
    #[arg(required = true)]
    songs: Vec<String>,
    /// Uses the live-style segments instead of the file
    #[arg(long)]
    hls: bool,
    /// Loudness in percent
    #[arg(long, default_value_t = 40)]
    volume: u8,
}

const REPLACEMENTS: u32 = 3;

struct Player {
    tube: Tube,
    songs: Vec<VideoId>,
    hls: bool,
    engine: Engine,
    is_playing: bool,
    replaced: u32,
    started: Instant,
}

pub fn run(songs: Songs) -> Result<(), Failure> {
    let ids: Option<Vec<_>> = songs.songs.iter().map(|id| VideoId::parse(id)).collect();
    let runtime = Runtime::new()?;
    let net = Net::new()?;
    let (engine, events) = Engine::start(net.clone(), runtime.handle().clone(), |notice| {
        WindowsDevices::new(notice).expect("Windows lists its sound devices")
    })?;
    engine.send(Command::SetVolume(Volume::from(songs.volume)));
    let player = Player {
        tube: Tube::new(net, Place::default(), None),
        songs: ids.ok_or("a video id is wrong")?,
        hls: songs.hls,
        engine,
        is_playing: true,
        replaced: 0,
        started: Instant::now(),
    };
    runtime.block_on(player.play(events))
}

fn typed_lines() -> UnboundedReceiver<String> {
    let (send, lines) = unbounded_channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

impl Player {
    async fn play(mut self, mut events: UnboundedReceiver<Event>) -> Result<(), Failure> {
        let mut lines = typed_lines();
        let mut has_keyboard = true;
        self.started = Instant::now();
        let (load, stream) = (LoadId(0), self.stream(0).await?);
        let sound = describe(&stream);
        self.say(&format!("found song 1: {sound}"));
        self.engine.send(Command::Load {
            load,
            stream,
            start: Duration::ZERO,
            play: true,
        });
        loop {
            tokio::select! {
                event = events.recv() => {
                    let event = event.ok_or("the engine stopped")?;
                    let is_last = event == Event::Ended(LoadId(self.songs.len() as u64 - 1));
                    self.follow(event).await?;
                    if is_last {
                        return Ok(());
                    }
                }
                line = lines.recv(), if has_keyboard => match line.as_deref().map(str::trim) {
                    Some("q") => return Ok(()),
                    Some(line) => self.obey(line),
                    None => has_keyboard = false,
                },
            }
        }
    }

    async fn follow(&mut self, event: Event) -> Result<(), Failure> {
        match &event {
            Event::Position { .. } => return Ok(()),
            Event::NearEnd(LoadId(at)) => {
                let next = at + 1;
                if (next as usize) < self.songs.len() {
                    let stream = self.stream(next as usize).await?;
                    self.engine.send(Command::Prepare {
                        load: LoadId(next),
                        stream,
                        join: Join::Album,
                    });
                }
            }
            Event::NeedStream { load, why } => {
                self.replaced += 1;
                if self.replaced > REPLACEMENTS {
                    return Err(format!("the stream failed too often, last: {why:?}").into());
                }
                match self.replaced {
                    1 => self.tube.change_listener().await?,
                    _ => self.hls = true,
                }
                let stream = self.stream(load.0 as usize).await?;
                self.engine.send(Command::Replace {
                    load: *load,
                    stream,
                });
            }
            Event::State(state) => self.is_playing = *state != PlayState::Paused,
            _ => {}
        }
        self.say(&format!("{event:?}"));
        Ok(())
    }

    fn obey(&self, line: &str) {
        let command = match line {
            "p" if self.is_playing => Command::Pause,
            "p" => Command::Play,
            "n" => Command::Skip,
            "d" => Command::ListDevices,
            other => match (
                other.parse(),
                other.strip_prefix("v ").and_then(Volume::typed),
            ) {
                (Ok(seconds), _) => Command::Seek(Duration::from_secs(seconds)),
                (_, Some(volume)) => Command::SetVolume(volume),
                _ => return self.say("keys: p, n, a second to seek to, v 40, d, q"),
            },
        };
        self.say(&format!("> {line}"));
        self.engine.send(command);
    }

    async fn stream(&self, at: usize) -> Result<Stream, Failure> {
        let song = self.songs.get(at).ok_or("no such song")?;
        let answer = self.tube.guest_player(song, Purpose::Play).await?;
        let stream = if self.hls {
            answer.guest_hls()
        } else {
            answer.guest_file()
        };
        let problem = answer.reason.unwrap_or(answer.status);
        stream.ok_or_else(|| format!("no stream for {}: {problem}", song.as_str()).into())
    }

    fn say(&self, text: &str) {
        println!("{:8.3} {text}", self.started.elapsed().as_secs_f32());
    }
}

fn describe(stream: &Stream) -> String {
    format!(
        "itag {}, {:?}, {:.1} s, loudness {:?} dB",
        stream.itag,
        stream.codec,
        stream.duration.as_secs_f32(),
        stream.loudness_db
    )
}
