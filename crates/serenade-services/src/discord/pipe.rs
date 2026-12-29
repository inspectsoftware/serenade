use std::io;

use bytes::{Buf, BufMut, BytesMut};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
};

const PIPES: u8 = 10;
const PROTOCOL: u8 = 1;
const HEADER: usize = 8;
const LARGEST_FRAME: usize = 64 * 1024;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// The way to the Discord that runs on this computer.
pub struct Pipe {
    pipe: NamedPipeClient,
    unread: BytesMut,
    number: u64,
}

#[derive(Debug, Deserialize)]
pub struct Said {
    #[serde(default)]
    pub evt: Option<String>,
    #[serde(default)]
    pub data: Value,
}

impl Pipe {
    /// Finds Discord and says which app this is.
    pub async fn open(name: &str, application: &str) -> io::Result<Self> {
        let mut found = (0..PIPES).filter_map(|number| {
            let name = format!("{name}{number}");
            ClientOptions::new().open(name).ok()
        });
        let mut pipe = Self {
            pipe: found.next().ok_or(io::ErrorKind::NotFound)?,
            unread: BytesMut::new(),
            number: 0,
        };
        let who = json!({ "v": PROTOCOL, "client_id": application });
        pipe.send(HANDSHAKE, who.to_string().as_bytes()).await?;
        loop {
            let said = pipe.hear().await?;
            if said.evt.as_deref() == Some("READY") {
                return Ok(pipe);
            }
        }
    }

    pub async fn show(&mut self, activity: Option<Value>) -> io::Result<()> {
        self.number += 1;
        let order = json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id(), "activity": activity },
            "nonce": self.number.to_string(),
        });
        self.send(FRAME, order.to_string().as_bytes()).await
    }

    /// Waits for the next answer. Nothing is lost when the wait is given up.
    pub async fn hear(&mut self) -> io::Result<Said> {
        loop {
            while let Some((kind, body)) = self.next_frame()? {
                match kind {
                    PING => self.send(PONG, &body).await?,
                    CLOSE => {
                        tracing::info!(why = %String::from_utf8_lossy(&body), "Discord hangs up");
                        return Err(io::ErrorKind::ConnectionAborted.into());
                    }
                    FRAME => return Ok(serde_json::from_slice(&body)?),
                    _ => {}
                }
            }
            if self.pipe.read_buf(&mut self.unread).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    fn next_frame(&mut self) -> io::Result<Option<(u32, BytesMut)>> {
        let Some((mut header, _)) = self.unread.split_at_checked(HEADER) else {
            return Ok(None);
        };
        let (kind, length) = (header.get_u32_le(), header.get_u32_le() as usize);
        if length > LARGEST_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.unread.len() < HEADER + length {
            return Ok(None);
        }
        self.unread.advance(HEADER);
        Ok(Some((kind, self.unread.split_to(length))))
    }

    async fn send(&mut self, kind: u32, body: &[u8]) -> io::Result<()> {
        let mut frame = BytesMut::with_capacity(HEADER + body.len());
        frame.put_u32_le(kind);
        frame.put_u32_le(body.len() as u32);
        frame.put_slice(body);
        self.pipe.write_all(&frame).await?;
        self.pipe.flush().await
    }
}
