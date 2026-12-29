use std::{sync::Arc, time::Duration, time::Instant};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use serenade_core::{
    broadcast::{Broadcast, Colours, Place},
    catalogue::Song,
    link,
};
use tokio::{sync::OwnedSemaphorePermit, time::timeout};

use super::{Asked, Counter, guard::guard, until_closed};

const LARGEST_QUESTION: usize = 4 * 1024;
const LONGEST_SEND: Duration = Duration::from_secs(5);
const OVERLAY: &str = include_str!("overlay.html");

/// Everything a program is told of what plays, besides the next songs.
#[derive(PartialEq)]
struct Shown {
    song: Option<Arc<Song>>,
    has_cover: bool,
    length: Option<Duration>,
    place: Place,
    is_playing: bool,
    is_private: bool,
    is_liked: bool,
    is_muted: bool,
    volume: u8,
    colours: Colours,
}

pub fn router(counter: Counter) -> Router {
    Router::new()
        .route("/v1/state", get(state))
        .route("/v1/queue", get(queue))
        .route("/v1/cover", get(cover))
        .route("/v1/command", post(command))
        .route("/v1/events", get(events))
        .route("/overlay", get(|| async { Html(OVERLAY) }))
        .layer(DefaultBodyLimit::max(LARGEST_QUESTION))
        .layer(middleware::from_fn_with_state(counter.clone(), guard))
        .with_state(counter)
}

async fn state(State(counter): State<Counter>) -> Json<Value> {
    Json(Shown::of(&counter.broadcast.borrow()).to_json())
}

async fn queue(State(counter): State<Counter>) -> Json<Value> {
    let broadcast = counter.broadcast.borrow();
    let next = broadcast.next.iter().filter(|_| !broadcast.is_private);
    Json(json!({ "songs": next.map(|song| describe(song)).collect::<Vec<_>>() }))
}

async fn cover(State(counter): State<Counter>) -> Response {
    let broadcast = counter.broadcast.borrow();
    let cover = broadcast.cover.as_ref().filter(|_| !broadcast.is_private);
    match cover {
        Some(cover) => {
            let kind = [(header::CONTENT_TYPE, "image/png")];
            (kind, cover.to_vec()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn command(State(counter): State<Counter>, body: Bytes) -> StatusCode {
    let asked: Option<Asked> = serde_json::from_slice(&body).ok();
    let Some(command) = asked.and_then(|asked| asked.command()) else {
        return StatusCode::BAD_REQUEST;
    };
    match counter.commands.send(command) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

async fn events(State(counter): State<Counter>, upgrade: WebSocketUpgrade) -> Response {
    let Ok(seat) = counter.seats.clone().try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    upgrade
        .max_message_size(LARGEST_QUESTION)
        .on_upgrade(move |socket| tell_changes(socket, counter, seat))
}

async fn tell_changes(mut socket: WebSocket, counter: Counter, _seat: OwnedSemaphorePermit) {
    let Counter {
        mut broadcast,
        closing,
        ..
    } = counter;
    let closed = until_closed(closing);
    tokio::pin!(closed);
    let mut told = None;
    loop {
        let now = Shown::of(&broadcast.borrow_and_update());
        if told.as_ref() != Some(&now) {
            let text = Message::Text(now.to_json().to_string().into());
            let sent = timeout(LONGEST_SEND, socket.send(text)).await;
            if !matches!(sent, Ok(Ok(()))) {
                return;
            }
            told = Some(now);
        }
        tokio::select! {
            changed = broadcast.changed() => if changed.is_err() {
                return;
            },
            () = &mut closed => return,
            said = socket.recv() => if !matches!(said, Some(Ok(_))) {
                return;
            },
        }
    }
}

impl Shown {
    fn of(broadcast: &Broadcast) -> Self {
        Self {
            song: broadcast.song.clone(),
            has_cover: broadcast.cover.is_some(),
            length: broadcast.length,
            place: broadcast.place,
            is_playing: broadcast.is_playing,
            is_private: broadcast.is_private,
            is_liked: broadcast.is_liked,
            is_muted: broadcast.is_muted,
            volume: broadcast.volume.percent(),
            colours: broadcast.colours.clone(),
        }
    }

    fn to_json(&self) -> Value {
        if self.is_private {
            return json!({ "private": true, "playing": self.is_playing });
        }
        let at = self.place.on(Instant::now());
        let at = self.length.map_or(at, |length| at.min(length));
        let song = self.song.as_ref().map(|song| {
            let mut about = describe(song);
            let cover = format!("/v1/cover?song={}", song.id);
            about["cover"] = self.has_cover.then_some(cover).into();
            about
        });
        json!({
            "private": false,
            "playing": self.is_playing,
            "song": song,
            "position": seconds(at),
            "duration": self.length.map(seconds),
            "rate": self.place.rate,
            "volume": self.volume,
            "muted": self.is_muted,
            "liked": self.is_liked,
            "colours": {
                "background": self.colours.background,
                "text": self.colours.text,
                "accent": self.colours.accent,
            },
        })
    }
}

fn describe(song: &Song) -> Value {
    let artists: Vec<_> = song.artists.iter().map(|artist| &artist.name).collect();
    json!({
        "id": song.id.as_str(),
        "title": song.title,
        "artists": artists,
        "album": song.album.as_ref().map(|album| &album.name),
        "duration": song.duration.map(seconds),
        "link": link::to_song(&song.id),
    })
}

fn seconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 1_000.0).round() / 1_000.0
}
