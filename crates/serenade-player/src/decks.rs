use std::time::Duration;

use serenade_audio::{Command, Engine, Event, Join};
use serenade_core::{
    VideoId, Volume,
    cuts::Cuts,
    stream::{LoadId, Playable, Stream},
};
use tokio::{sync::mpsc::UnboundedReceiver, task::spawn_blocking};

use crate::backup::{Backup, BackupNews};

pub struct Decks {
    engine: Engine,
    events: UnboundedReceiver<Event>,
    pub backup: Backup,
}

impl Decks {
    pub fn new(engine: Engine, events: UnboundedReceiver<Event>, backup: Backup) -> Self {
        Self {
            engine,
            events,
            backup,
        }
    }

    pub async fn next(&mut self) -> Option<BackupNews> {
        loop {
            let event = tokio::select! {
                event = self.events.recv() => event?,
                news = self.backup.next() => return Some(news),
            };
            let is_about_devices = matches!(event, Event::Device(_) | Event::Devices(_));
            if is_about_devices || !self.backup.is_on_air() {
                return Some(BackupNews::Sound(event));
            }
        }
    }

    pub fn load(
        &mut self,
        load: LoadId,
        song: &VideoId,
        playable: Playable,
        start: Duration,
        play: bool,
    ) {
        match playable {
            Playable::Stream(stream) => {
                self.backup.stop();
                self.engine.send(Command::Load {
                    load,
                    stream,
                    start,
                    play,
                });
            }
            Playable::Official(guise) => {
                self.engine.send(Command::Stop);
                self.backup.load(load, song, start, play, guise);
            }
        }
    }

    pub fn can_prepare(&self) -> bool {
        !self.backup.is_on_air()
    }

    pub fn prepare(&self, load: LoadId, stream: Stream, join: Join) {
        self.engine.send(Command::Prepare { load, stream, join });
    }

    pub fn unprepare(&self) {
        self.engine.send(Command::Unprepare);
    }

    pub fn replace(&self, load: LoadId, stream: Stream) {
        self.engine.send(Command::Replace { load, stream });
    }

    pub fn leave_out(&self, load: LoadId, cuts: Cuts) {
        self.engine.send(Command::Cut { load, cuts });
    }

    pub fn skip(&self) {
        self.engine.send(Command::Skip);
    }

    pub fn play(&mut self) {
        if self.backup.is_on_air() {
            self.backup.play();
        } else {
            self.engine.send(Command::Play);
        }
    }

    pub fn pause(&mut self) {
        self.engine.send(Command::Pause);
        self.backup.pause();
    }

    pub fn seek(&mut self, to: Duration) {
        if self.backup.is_on_air() {
            self.backup.seek(to);
        } else {
            self.engine.send(Command::Seek(to));
        }
    }

    pub fn stop(&mut self) {
        self.engine.send(Command::Stop);
        self.backup.stop();
    }

    pub fn set_volume(&mut self, volume: Volume) {
        self.engine.send(Command::SetVolume(volume));
        self.backup.set_volume(volume);
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub async fn close(self) {
        let Self {
            engine,
            events,
            backup,
        } = self;
        drop(events);
        backup.close().await;
        let _ = spawn_blocking(move || drop(engine)).await;
    }
}
