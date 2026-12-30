#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod environment;
mod links;
mod looks;
mod player;
mod profile;
mod room;
mod sign_in;
mod video;
mod windows;

use std::{
    io::{BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use serenade_core::{
    helper::{FromHelper, PROTOCOL, ToHelper, VideoPlace, from_line, to_line},
    stream::LoadId,
};
use tao::{
    event::Event,
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy},
    platform::run_return::EventLoopExtRunReturn,
};
use url::Url;

use crate::{environment::StoredCookies, player::FromPage, video::FromVideo, windows::Windows};

pub enum News {
    Message(ToHelper),
    ParentGone,
    Cookies(StoredCookies),
    AccountCookies(StoredCookies),
    PlayerPageLeft,
    PlayerPageAt(String),
    FromPlayerPage(FromPage),
    FromVideoPage(FromVideo),
    VideoFillsScreen(bool),
    PlaceVideo(NewestPlace),
    OpenLink(Url),
}

/// The place the app last wished for. Wishes that were not fulfilled yet are left out.
#[derive(Clone, Default)]
pub struct NewestPlace(Arc<Mutex<Option<(LoadId, VideoPlace)>>>);

impl NewestPlace {
    pub fn take(&self) -> Option<(LoadId, VideoPlace)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn put(&self, load: LoadId, place: VideoPlace) -> bool {
        let mut newest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        newest.replace((load, place)).is_none()
    }
}

fn main() -> ExitCode {
    let data = std::env::args_os().nth(1);
    let Some(data) = data.and_then(|data| std::path::absolute(data).ok()) else {
        eprintln!("serenade-web needs its data folder as the first argument");
        return ExitCode::FAILURE;
    };
    let mut events = EventLoopBuilder::<News>::with_user_event().build();
    listen(events.create_proxy());
    say(&FromHelper::Hello(PROTOCOL));
    run(&mut events, data)
}

fn listen(news: EventLoopProxy<News>) {
    thread::spawn(move || {
        let newest = NewestPlace::default();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match from_line(&line) {
                Ok(ToHelper::PlaceVideo { load, place }) => {
                    if newest.put(load, place) {
                        let _ = news.send_event(News::PlaceVideo(newest.clone()));
                    }
                }
                Ok(message) => drop(news.send_event(News::Message(message))),
                Err(error) => eprintln!("{error}"),
            }
        }
        let _ = news.send_event(News::ParentGone);
    });
}

pub fn say(message: &FromHelper) {
    let mut out = std::io::stdout().lock();
    if let Err(error) = out
        .write_all(to_line(message).as_bytes())
        .and_then(|()| out.flush())
    {
        eprintln!("the app does not listen any more: {error}");
    }
}

fn run(events: &mut EventLoop<News>, data: PathBuf) -> ExitCode {
    let mut windows = Windows::new(data, events.create_proxy());
    let mut outcome = ExitCode::SUCCESS;
    events.run_return(|event, target, flow| {
        let step = match event {
            Event::UserEvent(news) => windows.take(news, target),
            Event::WindowEvent {
                window_id, event, ..
            } => {
                windows.window_event(window_id, &event);
                Ok(ControlFlow::Wait)
            }
            Event::NewEvents(_) => Ok(windows.look()),
            _ => Ok(ControlFlow::Wait),
        };
        *flow = match step {
            Ok(ControlFlow::Wait) => windows.next_look(),
            Ok(flow) => flow,
            Err(error) => {
                eprintln!("{error}");
                outcome = ExitCode::FAILURE;
                ControlFlow::Exit
            }
        };
    });
    drop(windows);
    outcome
}
