use serde::Deserialize;
use serde_json::{Value, json};
use serenade_core::{
    VideoId,
    helper::{PlayerNews, PlayerReport},
    stream::LoadId,
};
use tao::{
    dpi::LogicalSize,
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::{Window, WindowBuilder, WindowId},
};
use wry::{NewWindowResponse, PageLoadEvent, WebView, http::Request};

use crate::{
    News,
    environment::{self, OpenError},
    links,
    room::Room,
};

const PAGE: &str = include_str!("page/player.js");
const HOST: &str = "music.youtube.com";
const HOME: &str = "https://music.youtube.com/";

#[derive(Clone, Debug)]
pub struct Wish {
    pub load: LoadId,
    pub song: VideoId,
    pub start_ms: u64,
    pub plays: bool,
    pub volume: u8,
    pub consent_title: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum FromPage {
    Ready(Ready),
    News(PlayerNews),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ready {
    Ready,
}

pub struct BackupPlayer {
    webview: WebView,
    window: Window,
    wish: Option<Wish>,
    is_ready: bool,
    is_asking: bool,
}

impl BackupPlayer {
    pub fn open(
        target: &EventLoopWindowTarget<News>,
        news: &EventLoopProxy<News>,
        room: &Room,
        wish: Wish,
    ) -> Result<Self, OpenError> {
        let window = WindowBuilder::new()
            .with_title(&wish.consent_title)
            .with_inner_size(LogicalSize::new(720.0, 640.0))
            .with_visible(false)
            .with_skip_taskbar(true)
            .build(target)
            .map_err(OpenError::Window)?;
        let (loads, reports, opens) = (news.clone(), news.clone(), news.clone());
        let address = format!("https://{HOST}/watch?v={}&hl=en", wish.song);
        let webview = room
            .builder(&address)
            .with_autoplay(true)
            .with_devtools(false)
            .with_focused(false)
            .with_initialization_script_for_main_only(PAGE, true)
            .with_navigation_handler(|url| links::is_player_page(&url))
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(move |url, _| {
                links::open_outside(&opens, &url);
                NewWindowResponse::Deny
            })
            .with_on_page_load_handler(move |event, url| {
                let _ = loads.send_event(match event {
                    PageLoadEvent::Started => News::PlayerPageLeft,
                    PageLoadEvent::Finished => News::PlayerPageAt(url),
                });
            })
            .with_ipc_handler(move |message| {
                if let Some(message) = read(&message) {
                    let _ = reports.send_event(News::FromPlayerPage(message));
                }
            })
            .build(&window)
            .map_err(OpenError::Wry)?;
        environment::set_muted(&webview, true)?;
        room.enter(&webview, &address)?;
        Ok(Self {
            webview,
            window,
            wish: Some(wish),
            is_ready: false,
            is_asking: false,
        })
    }

    pub fn window(&self) -> WindowId {
        self.window.id()
    }

    pub fn read_cookies(&self, news: &EventLoopProxy<News>) -> bool {
        let news = news.clone();
        let asked = environment::read_cookies(&self.webview, HOME, move |cookies| {
            let _ = news.send_event(News::AccountCookies(cookies));
        });
        asked.is_ok()
    }

    pub fn load(&mut self, wish: Wish) {
        self.window.set_title(&wish.consent_title);
        self.wish = Some(wish);
        self.send_wish();
    }

    pub fn play(&mut self) {
        self.change(|wish| wish.plays = true);
        self.order("play", &Value::Null);
    }

    pub fn pause(&mut self) {
        self.change(|wish| wish.plays = false);
        self.order("pause", &Value::Null);
    }

    pub fn seek(&mut self, to_ms: u64) {
        self.change(|wish| wish.start_ms = to_ms);
        self.order("seek", &json!({ "to_ms": to_ms }));
    }

    pub fn set_volume(&mut self, volume: u8) {
        self.change(|wish| wish.volume = volume);
        self.order("volume", &json!(volume));
    }

    pub fn stop(&mut self) {
        self.wish = None;
        self.order("stop", &Value::Null);
        self.stop_asking();
    }

    pub fn page_left(&mut self) {
        self.is_ready = false;
    }

    pub fn page_at(&mut self, url: &str) -> bool {
        if links::is_consent_page(url) {
            let is_new = !self.is_asking && self.wish.is_some();
            if is_new {
                self.is_asking = true;
                let _ = self.window.set_skip_taskbar(false);
                self.window.set_visible(true);
                self.window.set_focus();
            }
            is_new
        } else {
            self.stop_asking()
        }
    }

    pub fn is_asking(&self) -> bool {
        self.is_asking
    }

    pub fn hear(&mut self, message: FromPage) -> Option<PlayerNews> {
        match message {
            FromPage::Ready(Ready::Ready) => {
                self.is_ready = true;
                self.send_wish();
                None
            }
            FromPage::News(news) => {
                let wish = self.wish.as_mut().filter(|wish| wish.load == news.load)?;
                match news.report {
                    PlayerReport::Sound { at_ms, .. } => wish.start_ms = at_ms,
                    PlayerReport::PausedItself => wish.plays = false,
                    PlayerReport::Ended | PlayerReport::Refused { .. } => self.wish = None,
                    PlayerReport::Ad { .. } => {}
                }
                Some(news)
            }
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Wish)) {
        if let Some(wish) = &mut self.wish {
            change(wish);
        }
    }

    fn send_wish(&mut self) {
        let Some(wish) = self.wish.as_ref().filter(|_| self.is_ready) else {
            return;
        };
        let load = json!({
            "load": wish.load,
            "song": wish.song,
            "start_ms": wish.start_ms,
            "plays": wish.plays,
            "volume": wish.volume,
        });
        self.order("load", &load);
        if let Err(error) = environment::set_muted(&self.webview, false) {
            eprintln!("the page stays muted: {error}");
        }
    }

    fn order(&self, order: &str, value: &Value) {
        if !self.is_ready {
            return;
        }
        let call = format!("window.serenade({}, {value})", json!(order));
        if let Err(error) = self.webview.evaluate_script(&call) {
            eprintln!("the page did not take an order: {error}");
        }
    }

    fn stop_asking(&mut self) -> bool {
        let was_asking = std::mem::take(&mut self.is_asking);
        if was_asking {
            self.window.set_visible(false);
            let _ = self.window.set_skip_taskbar(true);
        }
        was_asking
    }
}

fn read(message: &Request<String>) -> Option<FromPage> {
    let is_from_page = message.uri().host() == Some(HOST);
    let message = serde_json::from_str(message.body());
    message.ok().filter(|_| is_from_page)
}

#[cfg(test)]
mod tests {
    use serenade_core::helper::Doing;

    use super::*;

    fn message(from: &str, body: &str) -> Option<FromPage> {
        read(&Request::builder().uri(from).body(body.to_owned()).unwrap())
    }

    const SONG_PAGE: &str = "https://music.youtube.com/watch?v=gAjR4_CbPpQ";

    #[test]
    fn the_page_tells_readiness_and_its_songs() {
        assert!(matches!(
            message(SONG_PAGE, "\"ready\""),
            Some(FromPage::Ready(Ready::Ready))
        ));
        let sound = r#"{"load":3,"report":{"sound":{"doing":"playing","at_ms":5,"length_ms":9}}}"#;
        let Some(FromPage::News(news)) = message(SONG_PAGE, sound) else {
            panic!("the page's report is not understood");
        };
        assert_eq!(news.load, LoadId(3));
        assert_eq!(
            news.report,
            PlayerReport::Sound {
                doing: Doing::Playing,
                at_ms: 5,
                length_ms: 9
            }
        );
        for plain in ["\"ended\"", "\"paused_itself\"", r#"{"ad":{"left_ms":1}}"#] {
            let body = format!(r#"{{"load":3,"report":{plain}}}"#);
            assert!(message(SONG_PAGE, &body).is_some(), "{plain}");
        }
    }

    #[test]
    fn a_page_cannot_speak_for_the_helper_or_from_elsewhere() {
        assert!(message(SONG_PAGE, r#"{"signed_in":{"cookies":[]}}"#).is_none());
        assert!(message(SONG_PAGE, "\"quit\"").is_none());
        assert!(message("https://evil.example/", "\"ready\"").is_none());
    }
}
