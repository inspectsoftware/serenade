#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod environment;
mod profile;
mod sign_in;

use std::{
    io::{BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use osmia_core::helper::{FromHelper, PROTOCOL, ToHelper, from_line, to_line};
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy},
    platform::run_return::EventLoopExtRunReturn,
};

use crate::{
    environment::{OpenError, StoredCookies},
    sign_in::{Progress, SignInWindow},
};

const CHECK_EVERY: Duration = Duration::from_millis(500);

pub enum News {
    Message(ToHelper),
    ParentGone,
    Cookies(StoredCookies),
}

fn main() -> ExitCode {
    let Some(data) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("osmia-web needs its data folder as the first argument");
        return ExitCode::FAILURE;
    };
    let mut events = EventLoopBuilder::<News>::with_user_event().build();
    listen(events.create_proxy());
    say(&FromHelper::Hello(PROTOCOL));
    run(&mut events, &data)
}

fn listen(news: EventLoopProxy<News>) {
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match from_line(&line) {
                Ok(message) => drop(news.send_event(News::Message(message))),
                Err(error) => eprintln!("{error}"),
            }
        }
        let _ = news.send_event(News::ParentGone);
    });
}

fn say(message: &FromHelper) {
    let mut out = std::io::stdout().lock();
    if let Err(error) = out
        .write_all(to_line(message).as_bytes())
        .and_then(|()| out.flush())
    {
        eprintln!("the app does not listen any more: {error}");
    }
}

fn run(events: &mut EventLoop<News>, data: &std::path::Path) -> ExitCode {
    let proxy = events.create_proxy();
    let mut sign_in: Option<SignInWindow> = None;
    let mut outcome = ExitCode::SUCCESS;
    events.run_return(|event, target, flow| {
        *flow = match sign_in {
            Some(_) => ControlFlow::WaitUntil(Instant::now() + CHECK_EVERY),
            None => ControlFlow::Wait,
        };
        match event {
            Event::UserEvent(News::Message(ToHelper::Hello(PROTOCOL))) => {}
            Event::UserEvent(News::Message(ToHelper::Hello(other))) => {
                eprintln!("the app speaks version {other} of the helper messages, not {PROTOCOL}");
                outcome = ExitCode::FAILURE;
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(News::Message(ToHelper::SignIn { title })) if sign_in.is_none() => {
                match SignInWindow::open(target, data, title) {
                    Ok(window) => {
                        sign_in = Some(window);
                        *flow = ControlFlow::Poll;
                    }
                    Err(OpenError::MissingWebview) => say(&FromHelper::MissingWebview),
                    Err(error) => {
                        eprintln!("the sign-in window did not open: {error}");
                        outcome = ExitCode::FAILURE;
                        *flow = ControlFlow::Exit;
                    }
                }
            }
            Event::UserEvent(News::Message(ToHelper::SignIn { .. })) => {}
            Event::UserEvent(News::Message(ToHelper::Quit) | News::ParentGone) => {
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(News::Cookies(cookies)) => {
                if let Some(cookies) = sign_in.as_mut().and_then(|window| window.finish(cookies)) {
                    say(&FromHelper::SignedIn { cookies });
                    sign_in = None;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                sign_in = None;
                say(&FromHelper::SignInClosed);
            }
            Event::NewEvents(_) => {
                if let Some(Progress::Refused) =
                    sign_in.as_mut().and_then(|window| window.check(&proxy))
                {
                    say(&FromHelper::SignInRefused);
                }
            }
            _ => {}
        }
    });
    drop(sign_in);
    outcome
}
