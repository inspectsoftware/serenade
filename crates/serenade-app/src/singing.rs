use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, Context, Entity, Task};
use serenade_audio::PlayState;
use serenade_core::{
    VideoId,
    catalogue::Song,
    lyrics::{Lyrics, LyricsText, Shift, Sung},
};
use serenade_player::{Command, Position};
use serenade_services::{LyricsMatch, SongLyrics};

use crate::{
    arrangement::Arrangement,
    catalogue::{Answer, Trouble},
    playing::Playing,
    preferences::Preferences,
    songbook::Songbook,
};

const BEFORE_ASKING: Duration = Duration::from_millis(300);
const CLOCK_NOISE: Duration = Duration::from_millis(80);

pub struct Singing {
    songbook: Box<dyn Songbook>,
    playing: Entity<Playing>,
    preferences: Entity<Preferences>,
    arrangement: Entity<Arrangement>,
    song: Option<VideoId>,
    asked_lrclib: bool,
    words: Words,
    sung: Sung,
    clock: Clock,
    looking: Option<Task<()>>,
    waiting: Option<Task<()>>,
}

#[derive(Clone, Debug)]
pub enum Words {
    Unasked,
    Looking,
    Known(Arc<SongLyrics>),
    Trouble(Trouble),
}

#[derive(Clone, Copy, Debug)]
struct Clock {
    at: Duration,
    seen: Instant,
    rate: f64,
    is_moving: bool,
}

impl Clock {
    fn at(&self, now: Instant) -> Duration {
        if self.is_moving {
            let passed = now.saturating_duration_since(self.seen);
            self.at + passed.mul_f64(self.rate)
        } else {
            self.at
        }
    }

    fn until(&self, at: Duration, now: Instant) -> Duration {
        at.saturating_sub(self.at(now)).div_f64(self.rate)
    }
}

impl Singing {
    pub fn new(
        songbook: Box<dyn Songbook>,
        playing: Entity<Playing>,
        preferences: Entity<Preferences>,
        arrangement: Entity<Arrangement>,
        cx: &mut Context<Self>,
    ) -> Self {
        let position = playing.read(cx).position.clone();
        cx.observe(&playing, |singing, _, cx| singing.follow(cx))
            .detach();
        cx.observe(&position, |singing, position, cx| {
            let at = *position.read(cx);
            singing.set_clock(at, cx);
        })
        .detach();
        cx.observe(&preferences, |singing, _, cx| singing.follow(cx))
            .detach();
        cx.observe(&arrangement, |singing, _, cx| singing.follow(cx))
            .detach();
        Self {
            songbook,
            playing,
            preferences,
            arrangement,
            song: None,
            asked_lrclib: false,
            words: Words::Unasked,
            sung: Sung::default(),
            clock: Clock {
                at: Duration::ZERO,
                seen: Instant::now(),
                rate: Position::default().rate,
                is_moving: false,
            },
            looking: None,
            waiting: None,
        }
    }

    pub fn words(&self) -> &Words {
        &self.words
    }

    pub fn known(&self) -> Option<&Arc<SongLyrics>> {
        match &self.words {
            Words::Known(known) => Some(known),
            _ => None,
        }
    }

    pub fn sung(&self) -> Sung {
        self.sung
    }

    pub fn line_now(&self) -> Option<&str> {
        let LyricsText::Timed(lines) = &self.known()?.lyrics.as_ref()?.text else {
            return None;
        };
        let line = &lines.get(self.sung.line?)?.text;
        (!line.is_empty()).then_some(line)
    }

    pub fn may_ask_lrclib(&self, cx: &App) -> bool {
        self.preferences
            .read(cx)
            .settings()
            .in_force()
            .lrclib_lyrics
    }

    pub fn jump(&self, line: usize, cx: &mut Context<Self>) {
        let Some(known) = self.known() else {
            return;
        };
        if let Some(LyricsText::Timed(lines)) = known.lyrics.as_ref().map(|lyrics| &lyrics.text)
            && let Some(line) = lines.get(line)
        {
            let start = Duration::from_millis(line.start_ms.into());
            let to = known.shift.to_song(start);
            self.playing
                .update(cx, |playing, cx| playing.send(Command::Seek(to), cx));
        }
    }

    pub fn shift_later(&mut self, ms: i32, cx: &mut Context<Self>) {
        self.change_shift(|shift| shift.later(ms), cx);
    }

    pub fn reset_shift(&mut self, cx: &mut Context<Self>) {
        self.change_shift(|_| Shift::default(), cx);
    }

    fn change_shift(&mut self, change: impl FnOnce(Shift) -> Shift, cx: &mut Context<Self>) {
        let (Words::Known(known), Some(song)) = (&mut self.words, &self.song) else {
            return;
        };
        let known = Arc::make_mut(known);
        known.shift = change(known.shift);
        self.songbook.shift(song, known.shift);
        self.sung = Sung::default();
        self.sing(cx);
        cx.notify();
    }

    pub fn choose(&mut self, lyrics: Lyrics, cx: &mut Context<Self>) {
        let Some(song) = &self.song else {
            return;
        };
        self.songbook.choose(song, &lyrics);
        self.looking = None;
        let chosen = SongLyrics {
            lyrics: Some(lyrics),
            shift: Shift::default(),
            is_chosen: true,
        };
        self.know(chosen, cx);
    }

    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        if let Some(song) = &self.song {
            self.songbook.start_over(song);
        }
        self.look_again(cx);
    }

    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        self.song = None;
        self.follow(cx);
    }

    pub fn search(&self, text: &str) -> Answer<Vec<LyricsMatch>> {
        self.songbook.search(text)
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.arrangement.read(cx).shows_lyrics() {
            self.waiting = None;
            return;
        }
        let playing = self.playing.read(cx);
        let is_moving = playing.now().state == PlayState::Playing;
        let length = playing.now().duration;
        let song = playing.song().cloned();
        let at = *playing.position.read(cx);
        self.look_for(song, length, cx);
        if self.clock.is_moving != is_moving {
            self.clock.is_moving = is_moving;
            self.set_clock(at, cx);
        }
        self.sing(cx);
    }

    fn look_for(
        &mut self,
        song: Option<Arc<Song>>,
        length: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let may_ask_lrclib = self.may_ask_lrclib(cx);
        let is_same = self.song.as_ref() == song.as_ref().map(|song| &song.id);
        let has_times = self
            .known()
            .and_then(|known| known.lyrics.as_ref())
            .is_some_and(|lyrics| lyrics.text.is_timed());
        let may_find_more = may_ask_lrclib && !self.asked_lrclib && !has_times;
        if is_same && !may_find_more {
            return;
        }
        self.asked_lrclib = may_ask_lrclib;
        self.song = song.as_ref().map(|song| song.id.clone());
        self.sung = Sung::default();
        cx.notify();
        let Some(song) = song else {
            self.words = Words::Unasked;
            self.looking = None;
            return;
        };
        self.words = Words::Looking;
        self.looking = Some(cx.spawn(async move |singing, cx| {
            cx.background_executor().timer(BEFORE_ASKING).await;
            let Ok(answer) = singing.update(cx, |singing, _| {
                singing.songbook.find(&song, length, may_ask_lrclib)
            }) else {
                return;
            };
            let answer = answer.await;
            let _ = singing.update(cx, |singing, cx| match answer {
                Ok(known) => singing.know(known, cx),
                Err(trouble) => {
                    singing.words = Words::Trouble(trouble);
                    cx.notify();
                }
            });
        }));
    }

    fn know(&mut self, known: SongLyrics, cx: &mut Context<Self>) {
        self.words = Words::Known(Arc::new(known));
        self.sung = Sung::default();
        self.sing(cx);
        cx.notify();
    }

    fn set_clock(&mut self, position: Position, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let expected = self.clock.at(now);
        self.clock.at = position.at;
        self.clock.seen = now;
        self.clock.rate = position.rate;
        let noise = CLOCK_NOISE.mul_f64(position.rate);
        let is_noise = position.at < expected && expected - position.at < noise;
        if !self.arrangement.read(cx).shows_lyrics() {
            return;
        }
        if is_noise && self.clock.is_moving {
            self.wait_for_change(expected, cx);
        } else {
            self.sing(cx);
        }
    }

    fn sing(&mut self, cx: &mut Context<Self>) {
        let at = self.clock.at(cx.background_executor().now());
        let Some(known) = self.known() else {
            self.waiting = None;
            return;
        };
        let Some(lyrics) = &known.lyrics else {
            self.waiting = None;
            return;
        };
        let sung = lyrics.text.sung_at(known.shift.to_lyrics(at));
        if sung != self.sung {
            self.sung = sung;
            cx.notify();
        }
        self.wait_for_change(at, cx);
    }

    fn wait_for_change(&mut self, at: Duration, cx: &mut Context<Self>) {
        self.waiting = None;
        if !self.clock.is_moving {
            return;
        }
        let next = self.known().and_then(|known| {
            let text = &known.lyrics.as_ref()?.text;
            let next = text.next_change_after(known.shift.to_lyrics(at))?;
            Some(known.shift.to_song(next))
        });
        if let Some(next) = next {
            let wait = self.clock.until(next, cx.background_executor().now());
            self.waiting = Some(cx.spawn(async move |singing, cx| {
                cx.background_executor().timer(wait).await;
                let _ = singing.update(cx, |singing, cx| singing.sing(cx));
            }));
        }
    }
}
