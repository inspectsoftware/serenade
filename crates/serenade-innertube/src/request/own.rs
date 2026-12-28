use std::time::Instant;

use serde_json::{Value, json};
use serenade_core::{
    PageId, PlaylistId, VideoId,
    account::{Channel, Opinion, Visibility, Wish},
};

use super::{Tube, catalogue::Question, lock};
use crate::{Session, TubeError, parse};

const MOST_AT_ONCE: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPlaylist {
    pub title: String,
    pub description: String,
    pub visibility: Visibility,
    pub songs: Vec<VideoId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaylistEdit {
    Rename(String),
    Describe(String),
    Show(Visibility),
    Remove {
        song: VideoId,
        entry: String,
    },
    Move {
        entry: String,
        before: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    All,
    SomeAreThere,
}

impl Tube {
    pub async fn channels(&self, session: &Session) -> Result<Vec<Channel>, TubeError> {
        let answer = self
            .ask_as(session, "account/accounts_list", json!({}))
            .await?;
        match parse::channels(&answer, session.auth_user()) {
            Err(TubeError::Changed(what)) => {
                tracing::warn!(what, "only the channel in use is known");
                Ok(vec![self.active_channel(session).await?])
            }
            channels => channels,
        }
    }

    pub async fn active_channel(&self, session: &Session) -> Result<Channel, TubeError> {
        let menu = self
            .ask_as(session, "account/account_menu", json!({}))
            .await?;
        parse::active_channel(&menu, session.auth_user())
            .ok_or(TubeError::Changed("the account menu names no account"))
    }

    /// What the account thinks of a song that no page has told yet.
    pub async fn opinion_of(&self, song: &VideoId) -> Result<Opinion, TubeError> {
        let session = self.own_session()?;
        let (endpoint, body) = Question::Tabs(song.clone()).request();
        let answer = self.ask_as(&session, endpoint, body).await?;
        parse::opinion_of(&answer, song).ok_or(TubeError::Changed("the like button is missing"))
    }

    pub async fn fulfil(&self, session: &Session, wish: &Wish) -> Result<(), TubeError> {
        let rate = |is_liked: bool| {
            if is_liked {
                "like/like"
            } else {
                "like/removelike"
            }
        };
        let (endpoint, body) = match wish {
            Wish::Opinion { song, opinion } => {
                let endpoint = match opinion {
                    Opinion::Liked => "like/like",
                    Opinion::Disliked => "like/dislike",
                    Opinion::Neutral => "like/removelike",
                };
                (endpoint, json!({ "target": { "videoId": song } }))
            }
            Wish::Save { list, is_saved } => {
                (rate(*is_saved), json!({ "target": { "playlistId": list } }))
            }
            Wish::Keep { token, .. } => return self.send_feedback(session, token).await,
            Wish::Follow {
                channel,
                is_followed,
            } => {
                let endpoint = if *is_followed {
                    "subscription/subscribe"
                } else {
                    "subscription/unsubscribe"
                };
                (endpoint, json!({ "channelIds": [channel] }))
            }
        };
        self.ask_as(session, endpoint, body).await.map(drop)
    }

    pub async fn forget_play(&self, token: &str) -> Result<(), TubeError> {
        self.send_feedback(&self.own_session()?, token).await
    }

    async fn send_feedback(&self, session: &Session, token: &str) -> Result<(), TubeError> {
        let body = json!({ "feedbackTokens": [token] });
        let answer = self.ask_as(session, "feedback", body).await?;
        let is_done = answer["feedbackResponses"][0]["isProcessed"] == true;
        is_done.then_some(()).ok_or(TubeError::NotDone)
    }

    pub async fn create_playlist(&self, new: &NewPlaylist) -> Result<PlaylistId, TubeError> {
        let (first, rest) = new.songs.split_at(new.songs.len().min(MOST_AT_ONCE));
        let body = json!({
            "title": without_brackets(&new.title),
            "description": without_brackets(&new.description),
            "privacyStatus": visibility(new.visibility),
            "videoIds": first,
        });
        let answer = self
            .ask_as(&self.own_session()?, "playlist/create", body)
            .await?;
        let list = answer["playlistId"]
            .as_str()
            .and_then(PlaylistId::parse)
            .ok_or(TubeError::NotDone)?;
        *lock(&self.newest_list) = Some((list.page(), Instant::now()));
        if !rest.is_empty() {
            self.add_to_playlist(&list, rest, true).await?;
        }
        Ok(list)
    }

    pub async fn delete_playlist(&self, list: &PlaylistId) -> Result<(), TubeError> {
        let body = json!({ "playlistId": list });
        self.ask_as(&self.own_session()?, "playlist/delete", body)
            .await?;
        lock(&self.newest_list).take_if(|(newest, _)| *newest == list.page());
        Ok(())
    }

    pub async fn add_to_playlist(
        &self,
        list: &PlaylistId,
        songs: &[VideoId],
        even_twice: bool,
    ) -> Result<Added, TubeError> {
        let session = self.own_session()?;
        for part in songs.chunks(MOST_AT_ONCE) {
            let actions = part.iter().map(|song| {
                let mut action = json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": song });
                if even_twice {
                    action["dedupeOption"] = "DEDUPE_OPTION_SKIP".into();
                }
                action
            });
            let answer = self.edit(&session, list, actions.collect()).await?;
            if !is_done(&answer) {
                let asks_again = !parse::find_all(&answer, "dedupeOption").is_empty();
                return if asks_again && !even_twice {
                    Ok(Added::SomeAreThere)
                } else {
                    Err(refusal(&answer))
                };
            }
        }
        Ok(Added::All)
    }

    pub async fn edit_playlist(
        &self,
        list: &PlaylistId,
        edits: &[PlaylistEdit],
    ) -> Result<(), TubeError> {
        let session = self.own_session()?;
        for part in edits.chunks(MOST_AT_ONCE) {
            let actions = part.iter().map(PlaylistEdit::action).collect();
            let answer = self.edit(&session, list, actions).await?;
            if !is_done(&answer) {
                return Err(refusal(&answer));
            }
        }
        Ok(())
    }

    async fn edit(
        &self,
        session: &Session,
        list: &PlaylistId,
        actions: Vec<Value>,
    ) -> Result<Value, TubeError> {
        let body = json!({ "playlistId": list, "actions": actions });
        self.ask_as(session, "browse/edit_playlist", body).await
    }

    pub async fn own_page(&self, page: &PageId) -> Result<Value, TubeError> {
        let body = json!({ "browseId": page });
        self.ask_as(&self.own_session()?, "browse", body).await
    }
}

impl PlaylistEdit {
    fn action(&self) -> Value {
        match self {
            Self::Rename(title) => json!({
                "action": "ACTION_SET_PLAYLIST_NAME",
                "playlistName": without_brackets(title),
            }),
            Self::Describe(text) => json!({
                "action": "ACTION_SET_PLAYLIST_DESCRIPTION",
                "playlistDescription": without_brackets(text),
            }),
            Self::Show(to) => json!({
                "action": "ACTION_SET_PLAYLIST_PRIVACY",
                "playlistPrivacy": visibility(*to),
            }),
            Self::Remove { song, entry } => json!({
                "action": "ACTION_REMOVE_VIDEO",
                "setVideoId": entry,
                "removedVideoId": song,
            }),
            Self::Move { entry, before } => {
                let mut action = json!({
                    "action": "ACTION_MOVE_VIDEO_BEFORE",
                    "setVideoId": entry,
                });
                if let Some(before) = before {
                    action["movedSetVideoIdSuccessor"] = before.as_str().into();
                }
                action
            }
        }
    }
}

fn is_done(answer: &Value) -> bool {
    answer["status"] == "STATUS_SUCCEEDED"
}

fn refusal(answer: &Value) -> TubeError {
    parse::first_text(answer).map_or(TubeError::NotDone, TubeError::Refused)
}

fn visibility(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "PUBLIC",
        Visibility::Unlisted => "UNLISTED",
        Visibility::Private => "PRIVATE",
    }
}

fn without_brackets(text: &str) -> String {
    text.replace(['<', '>'], "").trim().to_owned()
}
