use serde::Deserialize;
use serenade_core::{
    VideoId,
    helper::{VideoNews, VideoPlace},
    stream::LoadId,
};
use serenade_win::{OwnLook, WindowId as Handle};
use tao::{
    dpi::LogicalSize,
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Theme, Window, WindowId},
};
use wry::{
    NewWindowResponse, WebView, WebViewBuilderExtWindows,
    http::{Request, Response},
};

use crate::{
    News,
    environment::{self, OpenError},
    links, looks,
    room::Room,
};

const PAGE: &str = include_str!("page/video.js");
const OWN_SCHEME: &str = "serenade.player";
const OWN_ADDRESS: &str = "https://serenade.player.localhost/";
const OWN_PAGE: &str = include_str!("page/video.html");
const EMBEDDED: &str = "https://www.youtube-nocookie.com/embed/";
const WHOLE_PAGE: &str = "https://www.youtube.com/watch?v=";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromVideo {
    Ready,
    Playing,
    Paused,
    At { at_ms: u64, length_ms: u64 },
    Ad { left_ms: u64 },
    Ended,
    Refused,
    Escaped,
}

pub struct Film {
    pub load: LoadId,
    pub video: VideoId,
    pub start_ms: u64,
    pub title: String,
    pub volume: u8,
    pub place: VideoPlace,
}

pub struct VideoWindow {
    webview: WebView,
    window: Window,
    handle: Handle,
    film: Film,
    own_look: OwnLook,
    has_own_place: bool,
    fills_screen: bool,
    is_whole_page: bool,
    must_pause: bool,
}

impl VideoWindow {
    pub fn open(
        target: &EventLoopWindowTarget<News>,
        news: &EventLoopProxy<News>,
        room: &Room,
        film: Film,
    ) -> Result<Self, OpenError> {
        let stands_alone = film.place == VideoPlace::OwnWindow;
        let window = looks::window()
            .with_title(&film.title)
            .with_visible(false)
            .with_focused(stands_alone)
            .with_inner_size(LogicalSize::new(640.0, 360.0))
            .with_theme(Some(Theme::Dark))
            .with_background_color((0, 0, 0, 255))
            .build(target)
            .map_err(OpenError::Window)?;
        let (reports, opens, fills) = (news.clone(), news.clone(), news.clone());
        let address = embedded(&film.video, film.start_ms);
        let webview = room
            .builder(&address)
            .with_https_scheme(true)
            .with_custom_protocol(OWN_SCHEME.to_owned(), |_, _| {
                Response::new(OWN_PAGE.as_bytes().into())
            })
            .with_autoplay(true)
            .with_focused(stands_alone)
            .with_devtools(false)
            .with_background_color((0, 0, 0, 255))
            .with_initialization_script_for_main_only(PAGE, true)
            .with_navigation_handler(|url| {
                url.starts_with(OWN_ADDRESS) || links::is_player_page(&url)
            })
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(move |url, _| {
                links::open_outside(&opens, &url);
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |message| {
                if let Some(message) = read(&message) {
                    let _ = reports.send_event(News::FromVideoPage(message));
                }
            })
            .build(&window)
            .map_err(OpenError::Wry)?;
        environment::on_full_screen(&webview, move |is_full| {
            let _ = fills.send_event(News::VideoFillsScreen(is_full));
        })?;
        room.enter(&webview, &address)?;
        let handle = Handle::of(&window).ok_or(OpenError::NoHandle)?;
        let mut opened = Self {
            own_look: handle.own_look()?,
            webview,
            window,
            handle,
            film,
            has_own_place: false,
            fills_screen: false,
            is_whole_page: false,
            must_pause: false,
        };
        opened.settle();
        Ok(opened)
    }

    pub fn window(&self) -> WindowId {
        self.window.id()
    }

    pub fn load(&self) -> LoadId {
        self.film.load
    }

    pub fn show(&mut self, film: Film) {
        self.window.set_title(&film.title);
        self.window.set_minimized(false);
        self.go(&embedded(&film.video, film.start_ms));
        self.film = film;
        self.is_whole_page = false;
        self.must_pause = false;
        self.settle();
    }

    pub fn play(&mut self) {
        self.must_pause = false;
        self.order("play", "null");
    }

    pub fn pause(&mut self) {
        self.must_pause = true;
        self.order("pause", "null");
    }

    pub fn seek(&self, to_ms: u64) {
        self.order("seek", &format!("{{\"to_ms\":{to_ms}}}"));
    }

    pub fn set_volume(&mut self, volume: u8) {
        self.film.volume = volume;
        self.order("volume", &volume.to_string());
    }

    pub fn fill_screen(&mut self, is_full: bool) {
        if is_full && !self.fills_screen {
            self.remember_own_place();
        }
        self.fills_screen = is_full;
        self.settle();
    }

    pub fn place(&mut self, place: VideoPlace) {
        if !self.fills_screen && place != VideoPlace::OwnWindow {
            self.remember_own_place();
        }
        self.film.place = place;
        if !self.fills_screen {
            self.settle();
        }
    }

    pub fn leave_keyboard(&self) {
        self.handle.give_keyboard_to_parent();
    }

    pub fn hear(&mut self, message: FromVideo) -> Option<VideoNews> {
        match message {
            FromVideo::Ready => {
                self.set_volume(self.film.volume);
                if self.must_pause {
                    self.pause();
                }
                None
            }
            FromVideo::Playing => {
                self.must_pause = false;
                Some(VideoNews::Playing)
            }
            FromVideo::Paused => {
                self.must_pause = false;
                Some(VideoNews::Paused)
            }
            FromVideo::At { at_ms, length_ms } => Some(VideoNews::At { at_ms, length_ms }),
            FromVideo::Ad { left_ms } => Some(VideoNews::Ad { left_ms }),
            FromVideo::Ended => Some(VideoNews::Ended),
            FromVideo::Escaped => {
                self.leave_keyboard();
                None
            }
            FromVideo::Refused if self.is_whole_page => None,
            FromVideo::Refused => {
                self.is_whole_page = true;
                self.go(&format!("{WHOLE_PAGE}{}", self.film.video));
                let needs_own = self.film.place != VideoPlace::OwnWindow;
                self.settle();
                needs_own.then_some(VideoNews::NeedsOwnWindow)
            }
        }
    }

    fn settle(&mut self) {
        let settled = if self.fills_screen {
            self.handle.fill_screen()
        } else {
            match &self.film.place {
                _ if self.is_whole_page => self.stand_alone(),
                VideoPlace::OwnWindow => self.stand_alone(),
                VideoPlace::Hidden => {
                    self.handle.hide();
                    Ok(())
                }
                VideoPlace::Inside { window, at, holes } => {
                    let around = Handle::from_number(*window);
                    if !self.has_own_place {
                        self.own_look = Handle::centred_on_screen_of(self.own_look, around);
                    }
                    self.handle.live_in(around, *at, holes)
                }
            }
        };
        if let Err(error) = settled {
            eprintln!("the video did not go to its place: {error}");
        }
    }

    fn stand_alone(&mut self) -> serenade_win::Result<()> {
        self.has_own_place = true;
        self.handle.stand_alone(self.own_look)
    }

    fn remember_own_place(&mut self) {
        let stands_alone = self.is_whole_page || self.film.place == VideoPlace::OwnWindow;
        if stands_alone && let Ok(look) = self.handle.own_look() {
            self.own_look = look;
        }
    }

    fn order(&self, order: &str, value: &str) {
        let script = format!("window.serenade?.(\"{order}\", {value})");
        if let Err(error) = self.webview.evaluate_script(&script) {
            eprintln!("the video did not obey: {error}");
        }
    }

    fn go(&self, url: &str) {
        if let Err(error) = self.webview.load_url(url) {
            eprintln!("the video page did not open: {error}");
        }
    }
}

fn embedded(video: &VideoId, start_ms: u64) -> String {
    let start = start_ms / 1000;
    format!("{OWN_ADDRESS}#{EMBEDDED}{video}?autoplay=1&start={start}")
}

fn read(message: &Request<String>) -> Option<FromVideo> {
    let is_from_page = links::is_player_page(&message.uri().to_string());
    let message = serde_json::from_str(message.body());
    message.ok().filter(|_| is_from_page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(from: &str, body: &str) -> Option<FromVideo> {
        read(&Request::builder().uri(from).body(body.to_owned()).unwrap())
    }

    #[test]
    fn only_the_player_page_tells_about_the_video() {
        let page = "https://www.youtube-nocookie.com/embed/K0HSD_i2DvA";
        assert_eq!(message(page, "\"playing\""), Some(FromVideo::Playing));
        assert_eq!(
            message(page, "{\"at\":{\"at_ms\":1500,\"length_ms\":90000}}"),
            Some(FromVideo::At {
                at_ms: 1_500,
                length_ms: 90_000
            })
        );
        assert_eq!(message(page, "\"closed\""), None);
        assert_eq!(message("https://ads.example/", "\"playing\""), None);
    }

    #[test]
    fn a_video_starts_at_a_whole_second() {
        let video = VideoId::parse("K0HSD_i2DvA").unwrap();
        assert_eq!(
            embedded(&video, 61_900),
            "https://serenade.player.localhost/#https://www.youtube-nocookie.com/embed/K0HSD_i2DvA?autoplay=1&start=61"
        );
    }
}
