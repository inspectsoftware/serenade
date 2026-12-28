use serde_json::{Value, json};
use serenade_core::{
    PageId, PlaylistId, VideoId,
    catalogue::{Continuation, Found, Page, PageLink, Suggestions, UpNext},
    lyrics::Lyrics,
};
use url::Url;

use super::Tube;
use crate::{TubeError, parse};

pub const HOME: &str = "FEmusic_home";
pub const EXPLORE: &str = "FEmusic_explore";
pub const CHARTS: &str = "FEmusic_charts";
pub const MOODS: &str = "FEmusic_moods_and_genres";
pub const NEW_RELEASES: &str = "FEmusic_new_releases";
pub const HISTORY: &str = "FEmusic_history";

const RADIO: &str = "wAEB";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchFilter {
    Songs,
    Videos,
    Albums,
    Artists,
    Playlists,
    Podcasts,
    Episodes,
}

impl SearchFilter {
    fn params(self) -> String {
        let kind = match self {
            Self::Songs => "II",
            Self::Videos => "IQ",
            Self::Albums => "IY",
            Self::Artists => "Ig",
            Self::Playlists => "Io",
            Self::Podcasts => "JQ",
            Self::Episodes => "JI",
        };
        format!("EgWKAQ{kind}AWoMEA4QChADEAQQCRAF")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    Page(PageLink),
    Charts {
        country: String,
    },
    MoreOfPage(Continuation),
    Search {
        text: String,
        filter: Option<SearchFilter>,
    },
    MoreOfSearch(Continuation),
    Suggestions {
        text: String,
    },
    UpNext {
        song: Option<VideoId>,
        list: PlaylistId,
    },
    MoreUpNext(Continuation),
    Tabs(VideoId),
}

impl Question {
    pub fn page(name: &'static str) -> Self {
        Self::Page(PageLink {
            id: PageId::fixed(name),
            params: None,
        })
    }

    fn request(&self) -> (&'static str, Value) {
        match self {
            Self::Page(link) => (
                "browse",
                with_params(json!({ "browseId": link.id }), &link.params),
            ),
            Self::Charts { country } => (
                "browse",
                json!({ "browseId": CHARTS, "formData": { "selectedValues": [country] } }),
            ),
            Self::Search { text, filter } => (
                "search",
                with_params(json!({ "query": text }), &filter.map(SearchFilter::params)),
            ),
            Self::Suggestions { text } => {
                ("music/get_search_suggestions", json!({ "input": text }))
            }
            Self::UpNext { song, list } => {
                let mut body = json!({
                    "playlistId": list,
                    "isAudioOnly": true,
                    "enablePersistentPlaylistPanel": true,
                });
                if let Some(song) = song {
                    body["videoId"] = json!(song);
                }
                if list.as_str().starts_with("RD") {
                    body["params"] = RADIO.into();
                }
                ("next", body)
            }
            Self::Tabs(song) => ("next", json!({ "videoId": song, "isAudioOnly": true })),
            Self::MoreOfPage(token) => ("browse", json!({ "continuation": token })),
            Self::MoreOfSearch(token) => ("search", json!({ "continuation": token })),
            Self::MoreUpNext(token) => ("next", json!({ "continuation": token })),
        }
    }
}

fn with_params(mut body: Value, params: &Option<String>) -> Value {
    if let Some(params) = params {
        body["params"] = params.as_str().into();
    }
    body
}

impl Tube {
    pub async fn answer(&self, question: &Question) -> Result<Value, TubeError> {
        let (endpoint, body) = question.request();
        self.ask(endpoint, body).await
    }

    pub async fn page(&self, link: &PageLink) -> Result<Page, TubeError> {
        let answer = self.answer(&Question::Page(link.clone())).await?;
        let mut page = parse::page(&answer, Some(&link.id))?;
        if link.id.is_album() && parse::has_videos(&page) {
            self.pair_with_audio(&mut page).await;
        }
        Ok(page)
    }

    async fn pair_with_audio(&self, album: &mut Page) {
        let Some(list) = album.header.as_ref().and_then(|it| it.plays.as_ref()) else {
            return;
        };
        let question = Question::Page(PageLink {
            id: list.page(),
            params: None,
        });
        if let Ok(answer) = self.answer(&question).await
            && let Ok(playlist) = parse::page(&answer, None)
        {
            parse::prefer_songs(album, &playlist);
        }
    }

    pub async fn charts(&self, country: &str) -> Result<Page, TubeError> {
        let country = country.to_owned();
        parse::page(&self.answer(&Question::Charts { country }).await?, None)
    }

    pub async fn more_of_page(&self, next: Continuation) -> Result<Page, TubeError> {
        parse::page(&self.answer(&Question::MoreOfPage(next)).await?, None)
    }

    pub async fn search(
        &self,
        text: &str,
        filter: Option<SearchFilter>,
    ) -> Result<Found, TubeError> {
        let text = text.to_owned();
        parse::search(&self.answer(&Question::Search { text, filter }).await?)
    }

    pub async fn more_of_search(&self, next: Continuation) -> Result<Found, TubeError> {
        parse::search(&self.answer(&Question::MoreOfSearch(next)).await?)
    }

    pub async fn suggestions(&self, text: &str) -> Result<Suggestions, TubeError> {
        let text = text.to_owned();
        parse::suggestions(&self.answer(&Question::Suggestions { text }).await?)
    }

    pub async fn up_next(
        &self,
        song: Option<VideoId>,
        list: PlaylistId,
    ) -> Result<UpNext, TubeError> {
        parse::up_next(&self.answer(&Question::UpNext { song, list }).await?)
    }

    pub async fn more_up_next(&self, next: Continuation) -> Result<UpNext, TubeError> {
        parse::up_next(&self.answer(&Question::MoreUpNext(next)).await?)
    }

    pub async fn lyrics(&self, song: &VideoId) -> Result<Option<Lyrics>, TubeError> {
        let tabs = self.answer(&Question::Tabs(song.clone())).await?;
        match parse::lyrics_page(&tabs) {
            Some(page) => parse::lyrics(&self.ask_for_lyrics(&page).await?),
            None => Ok(None),
        }
    }

    pub async fn channel(&self, address: &Url) -> Result<PageLink, TubeError> {
        let body = json!({ "url": address });
        parse::resolved_page(&self.ask("navigation/resolve_url", body).await?)
    }

    pub async fn account_menu(&self) -> Result<Value, TubeError> {
        self.ask("account/account_menu", json!({})).await
    }
}
