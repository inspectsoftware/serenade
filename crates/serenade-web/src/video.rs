use serde::Deserialize;
use serenade_core::{VideoId, helper::VideoNews, stream::LoadId};
use tao::{
    dpi::LogicalSize,
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Fullscreen, Theme, Window, WindowBuilder, WindowId},
};
use wry::{
    NewWindowResponse, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    http::{Request, Response},
};

use crate::{
    News,
    environment::{self, OpenError},
    guest::Guest,
    links,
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
    Playing,
    Paused,
    Refused,
}

pub struct VideoWindow {
    webview: WebView,
    window: Window,
    load: LoadId,
    video: VideoId,
    is_whole_page: bool,
}

impl VideoWindow {
    pub fn open(
        target: &EventLoopWindowTarget<News>,
        news: &EventLoopProxy<News>,
        guest: &mut Guest,
        load: LoadId,
        video: VideoId,
        start_ms: u64,
        title: &str,
    ) -> Result<Self, OpenError> {
        let window = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(640.0, 360.0))
            .with_min_inner_size(LogicalSize::new(320.0, 180.0))
            .with_theme(Some(Theme::Dark))
            .with_background_color((0, 0, 0, 255))
            .build(target)
            .map_err(OpenError::Window)?;
        let (reports, opens, fills) = (news.clone(), news.clone(), news.clone());
        let webview = WebViewBuilder::new()
            .with_environment(guest.environment()?)
            .with_https_scheme(true)
            .with_custom_protocol(OWN_SCHEME.to_owned(), |_, _| {
                Response::new(OWN_PAGE.as_bytes().into())
            })
            .with_url(embedded(&video, start_ms))
            .with_autoplay(true)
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
        window.set_focus();
        Ok(Self {
            webview,
            window,
            load,
            video,
            is_whole_page: false,
        })
    }

    pub fn window(&self) -> WindowId {
        self.window.id()
    }

    pub fn load(&self) -> LoadId {
        self.load
    }

    pub fn show(&mut self, load: LoadId, video: VideoId, start_ms: u64, title: &str) {
        self.window.set_title(title);
        self.window.set_minimized(false);
        self.window.set_focus();
        self.go(&embedded(&video, start_ms));
        self.load = load;
        self.video = video;
        self.is_whole_page = false;
    }

    pub fn pause(&self) {
        if let Err(error) = self.webview.evaluate_script("window.serenadePause?.()") {
            eprintln!("the video did not pause: {error}");
        }
    }

    pub fn fill_screen(&self, is_full: bool) {
        self.window
            .set_fullscreen(is_full.then_some(Fullscreen::Borderless(None)));
    }

    pub fn hear(&mut self, message: FromVideo) -> Option<VideoNews> {
        match message {
            FromVideo::Playing => Some(VideoNews::Playing),
            FromVideo::Paused => Some(VideoNews::Paused),
            FromVideo::Refused => {
                if !self.is_whole_page {
                    self.is_whole_page = true;
                    self.go(&format!("{WHOLE_PAGE}{}", self.video));
                }
                None
            }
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
