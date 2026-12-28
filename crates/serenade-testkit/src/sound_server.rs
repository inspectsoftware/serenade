use std::{
    collections::HashMap,
    fmt::Write as _,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serenade_core::{
    SecretUrl,
    stream::{Codec, Form, Stream, StreamSource, WayId},
};
use serenade_store::{Folders, SongStore, Store};
use tokio::runtime::{Handle, Runtime};
use url::Url;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers::any};

use crate::{TemporaryStore, tone};

const HOST: &str = "r1.googlevideo.com";
const LISTS: &str = "manifest.googlevideo.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Status(u16),
    StatusFrom(u64, u16),
    HalfOfThePiece,
    Slow(Duration),
}

#[derive(Default)]
struct Shelf {
    files: HashMap<String, Vec<u8>>,
    troubles: HashMap<String, Trouble>,
    asked: Vec<String>,
    bodies: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Shelf>>);

pub struct SoundServer {
    runtime: Runtime,
    server: MockServer,
    shelf: Shared,
    store: Store,
    songs: SongStore,
    folder: TemporaryStore,
}

impl SoundServer {
    pub fn start() -> Self {
        let runtime = Runtime::new().expect("a runtime starts");
        let shelf = Shared::default();
        let server = runtime.block_on(async {
            let server = MockServer::start().await;
            let mock = Mock::given(any()).respond_with(shelf.clone());
            mock.mount(&server).await;
            server
        });
        let folder = TemporaryStore::create();
        let (store, songs) = folder.open();
        Self {
            runtime,
            server,
            shelf,
            store,
            songs,
            folder,
        }
    }

    pub fn address(&self) -> SocketAddr {
        *self.server.address()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn songs(&self) -> &SongStore {
        &self.songs
    }

    pub fn runtime(&self) -> &Handle {
        self.runtime.handle()
    }

    pub fn tone(&self, file: &str) -> Stream {
        self.file(file, tone(file))
    }

    pub fn file(&self, name: &str, bytes: Vec<u8>) -> Stream {
        let source = StreamSource::File {
            url: address(HOST, &format!("videoplayback/{name}?expire=1")),
            length: bytes.len() as u64,
        };
        self.shelf.lock().files.insert(name.to_owned(), bytes);
        let is_webm = name.ends_with(".webm");
        stream(source, if is_webm { Codec::Opus } else { Codec::Aac })
    }

    pub fn segments(&self, files: &[(&str, f64)]) -> Stream {
        let overview = format!(
            "#EXTM3U\n#EXT-X-MEDIA:URI=\"https://{LISTS}/list.m3u8\",TYPE=AUDIO,GROUP-ID=\"234\"\n"
        );
        let mut list = "#EXTM3U\n".to_owned();
        let mut shelf = self.shelf.lock();
        for (file, seconds) in files {
            let _ = writeln!(list, "#EXTINF:{seconds},\nhttps://{HOST}/segment/{file}");
            let tag = [b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 3, 0, 0, 0];
            let bytes = [&tag[..], &tone(file)].concat();
            shelf.files.insert((*file).to_owned(), bytes);
        }
        let lists = [("overview.m3u8", overview), ("list.m3u8", list)];
        for (name, text) in lists {
            shelf.files.insert(name.to_owned(), text.into_bytes());
        }
        stream(
            StreamSource::Hls(address(LISTS, "overview.m3u8")),
            Codec::Aac,
        )
    }

    pub fn trouble(&self, file: &str, trouble: Trouble) {
        self.shelf.lock().troubles.insert(file.to_owned(), trouble);
    }

    pub fn no_trouble(&self, file: &str) {
        self.shelf.lock().troubles.remove(file);
    }

    pub fn bodies_sent_to(&self, name: &str) -> Vec<String> {
        let shelf = self.shelf.lock();
        let sent = shelf.bodies.iter().filter(|(to, _)| to == name);
        sent.map(|(_, body)| body.clone()).collect()
    }

    pub fn folders(&self) -> Folders {
        self.folder.folders()
    }

    pub fn asked(&self) -> Vec<String> {
        self.shelf.lock().asked.clone()
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Shelf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Respond for Shared {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let range = request
            .url
            .query_pairs()
            .find_map(|(key, value)| (key == "range").then(|| value.into_owned()));
        let mut shelf = self.lock();
        let mut path = request.url.path_segments().into_iter().flatten();
        let host = path.next().unwrap_or_default();
        let last = path.next_back().unwrap_or(host);
        let full = format!("{host}/{last}");
        let is_special = shelf.files.contains_key(&full);
        let name = if is_special { full } else { last.to_owned() };
        shelf
            .asked
            .push(format!("{name} {}", range.as_deref().unwrap_or("all")));
        let body = String::from_utf8_lossy(&request.body).into_owned();
        shelf.bodies.push((name.clone(), body));
        let Some(file) = shelf.files.get(&name) else {
            return ResponseTemplate::new(404);
        };
        let (from, to) = bounds(range.as_deref(), file.len());
        let piece = file[from..to].to_vec();
        match shelf.troubles.get(&name) {
            Some(Trouble::Status(status)) => ResponseTemplate::new(*status),
            Some(Trouble::StatusFrom(byte, status)) if to as u64 > *byte => {
                ResponseTemplate::new(*status)
            }
            Some(Trouble::HalfOfThePiece) => {
                ResponseTemplate::new(200).set_body_bytes(&piece[..piece.len() / 2])
            }
            Some(Trouble::Slow(wait)) => ResponseTemplate::new(200)
                .set_body_bytes(piece)
                .set_delay(*wait),
            _ => ResponseTemplate::new(200).set_body_bytes(piece),
        }
    }
}

fn bounds(range: Option<&str>, length: usize) -> (usize, usize) {
    let numbers = range.and_then(|range| range.split_once('-'));
    let parsed = numbers.and_then(|(from, last)| {
        let (from, last): (usize, usize) = (from.parse().ok()?, last.parse().ok()?);
        Some((from.min(length), (last + 1).min(length)))
    });
    parsed.unwrap_or((0, length))
}

fn address(host: &str, path: &str) -> SecretUrl {
    let url: Url = format!("https://{host}/{path}")
        .parse()
        .expect("a test address is valid");
    SecretUrl::new(url)
}

fn stream(source: StreamSource, codec: Codec) -> Stream {
    Stream {
        way: WayId::Client {
            name: "visionos".into(),
            form: match source {
                StreamSource::Hls(_) => Form::Hls,
                _ => Form::File,
            },
        },
        itag: if codec == Codec::Opus { 251 } else { 140 },
        codec,
        source,
        duration: Duration::from_secs(9),
        loudness_db: None,
        expires_at: None,
        keep_in: None,
    }
}
