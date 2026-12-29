mod answers;
mod guard;

use std::{net::Ipv4Addr, sync::Arc, time::Duration};

use serde::Deserialize;
use serde_json::Value;
use serenade_core::{Volume, broadcast::Broadcast};
use tokio::{
    net::TcpListener,
    runtime::Handle,
    sync::{
        Semaphore,
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    time::timeout,
};

use self::guard::Key;
use crate::steady::steadily;

const MOST_WATCHERS: usize = 16;
const PORTS_TRIED: u16 = 50;
const LONGEST_CLOSING: Duration = Duration::from_secs(2);
const LONGEST_SEEK: f64 = 60.0 * 60.0 * 24.0;

/// Where programs on this computer may ask, and the token they have to know.
#[derive(Clone, PartialEq, Eq)]
pub struct Door {
    pub port: u16,
    pub token: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalState {
    #[default]
    Closed,
    Open {
        port: u16,
    },
    /// Another program uses the port.
    Taken {
        port: u16,
        free: Option<u16>,
    },
}

/// What a program on this computer can ask the player to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocalCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(Duration),
    SetVolume(Volume),
    /// Nothing turns the like around.
    Like(Option<bool>),
}

/// Answers programs on this computer that know the token.
pub struct LocalConnection {
    pub state: watch::Receiver<LocalState>,
    pub commands: UnboundedReceiver<LocalCommand>,
}

#[derive(Clone)]
struct Counter {
    key: Arc<Key>,
    broadcast: watch::Receiver<Broadcast>,
    commands: UnboundedSender<LocalCommand>,
    seats: Arc<Semaphore>,
    closing: watch::Receiver<()>,
}

#[derive(Deserialize)]
struct Asked {
    r#do: Act,
    #[serde(default)]
    value: Option<Value>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Act {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek,
    Volume,
    Like,
}

impl LocalConnection {
    /// Opens and closes with the door.
    pub fn open(
        work: &Handle,
        broadcast: watch::Receiver<Broadcast>,
        door: watch::Receiver<Option<Door>>,
    ) -> Self {
        let (tell, state) = watch::channel(LocalState::default());
        let (commands, asked) = unbounded_channel();
        work.spawn(async move {
            steadily("local connection", || {
                keep(
                    door.clone(),
                    broadcast.clone(),
                    commands.clone(),
                    tell.clone(),
                )
            })
            .await;
        });
        Self {
            state,
            commands: asked,
        }
    }
}

async fn keep(
    mut wanted: watch::Receiver<Option<Door>>,
    broadcast: watch::Receiver<Broadcast>,
    commands: UnboundedSender<LocalCommand>,
    state: watch::Sender<LocalState>,
) {
    loop {
        let door = wanted.borrow_and_update().clone();
        let listener = match &door {
            Some(door) => bind(door.port).await,
            None => None,
        };
        let (Some(door), Some(listener)) = (&door, listener) else {
            state.send_replace(match door {
                Some(Door { port, .. }) => LocalState::Taken {
                    port,
                    free: free_port(port).await,
                },
                None => LocalState::Closed,
            });
            if wanted.changed().await.is_err() {
                return;
            }
            continue;
        };
        let (close, closing) = watch::channel(());
        let counter = Counter {
            key: Arc::new(Key::to(door)),
            broadcast: broadcast.clone(),
            commands: commands.clone(),
            seats: Arc::new(Semaphore::new(MOST_WATCHERS)),
            closing: closing.clone(),
        };
        let server = axum::serve(listener, answers::router(counter))
            .with_graceful_shutdown(until_closed(closing));
        let mut serving = tokio::spawn(server.into_future());
        state.send_replace(LocalState::Open { port: door.port });
        let changed = wanted.changed().await;
        drop(close);
        if timeout(LONGEST_CLOSING, &mut serving).await.is_err() {
            serving.abort();
        }
        if changed.is_err() {
            return;
        }
    }
}

async fn until_closed(mut closing: watch::Receiver<()>) {
    while closing.changed().await.is_ok() {}
}

async fn bind(port: u16) -> Option<TcpListener> {
    let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
    bound
        .inspect_err(|error| tracing::info!(port, %error, "a port cannot be used"))
        .ok()
}

async fn free_port(taken: u16) -> Option<u16> {
    for port in (taken..=u16::MAX).skip(1).take(usize::from(PORTS_TRIED)) {
        if bind(port).await.is_some() {
            return Some(port);
        }
    }
    None
}

impl Asked {
    fn command(&self) -> Option<LocalCommand> {
        let number = || self.value.as_ref()?.as_f64();
        Some(match self.r#do {
            Act::Play => LocalCommand::Play,
            Act::Pause => LocalCommand::Pause,
            Act::Toggle => LocalCommand::Toggle,
            Act::Next => LocalCommand::Next,
            Act::Previous => LocalCommand::Previous,
            Act::Seek => {
                let seconds = number().filter(|at| (0.0..=LONGEST_SEEK).contains(at))?;
                LocalCommand::Seek(Duration::from_secs_f64(seconds))
            }
            Act::Volume => {
                let percent = number().filter(|percent| (0.0..=100.0).contains(percent))?;
                LocalCommand::SetVolume(Volume::from(percent.round() as u8))
            }
            Act::Like => LocalCommand::Like(match &self.value {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_bool()?),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn command(asked: Value) -> Option<LocalCommand> {
        let asked: Asked = serde_json::from_value(asked).ok()?;
        asked.command()
    }

    #[test]
    fn commands_need_a_known_name_and_a_sensible_value() {
        assert_eq!(command(json!({"do": "next"})), Some(LocalCommand::Next));
        assert_eq!(
            command(json!({"do": "seek", "value": 12.5})),
            Some(LocalCommand::Seek(Duration::from_millis(12_500)))
        );
        assert_eq!(
            command(json!({"do": "volume", "value": 40})),
            Some(LocalCommand::SetVolume(Volume::from(40)))
        );
        assert_eq!(
            command(json!({"do": "like"})),
            Some(LocalCommand::Like(None))
        );
        assert_eq!(
            command(json!({"do": "like", "value": false})),
            Some(LocalCommand::Like(Some(false)))
        );
        let wrong = [
            json!({}),
            json!([]),
            json!({"do": "quit"}),
            json!({"do": "seek"}),
            json!({"do": "seek", "value": -1}),
            json!({"do": "seek", "value": 1e300}),
            json!({"do": "seek", "value": "12"}),
            json!({"do": "volume", "value": 101}),
            json!({"do": "volume", "value": null}),
            json!({"do": "like", "value": "yes"}),
        ];
        for asked in wrong {
            assert_eq!(command(asked.clone()), None, "{asked}");
        }
    }
}
