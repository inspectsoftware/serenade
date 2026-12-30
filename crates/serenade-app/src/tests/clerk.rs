use std::sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering::Relaxed};

use serenade_core::{
    PlaylistId, VideoId,
    account::{AccountId, Channel, LoginId, Opinion, Tier, Wish},
    catalogue::Song,
};
use serenade_innertube::{Added, NewPlaylist, PlaylistEdit};
use serenade_services::{Account, AccountsView, Standing};
use serenade_store::{Play, SavedVideo};
use tokio::sync::watch;

use crate::{
    catalogue::{Answer, Trouble},
    registry::{Registry, SignInEnd},
};

pub const NEW_LIST: &str = "PLbrand0new";

#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    SignIn,
    SignInWith(String),
    Switch(Option<AccountId>),
    Remove(AccountId),
    Rate(VideoId, Opinion),
    Wish(Wish),
    Opinion(VideoId),
    Create(NewPlaylist),
    Delete(PlaylistId),
    Add(PlaylistId, Vec<VideoId>, bool),
    Edit(PlaylistId, Vec<PlaylistEdit>),
    ForgetPlay(String),
    ForgetLocalPlay(u64),
    ForgetLocalPlays,
    SaveVideo(VideoId),
    ForgetVideo(VideoId),
    BePrivate(bool),
}

/// Writes down what the window asks and answers as told.
#[derive(Default)]
pub struct Clerk {
    pub accounts: watch::Sender<AccountsView>,
    pub sign_in_end: Mutex<Option<SignInEnd>>,
    pub likes: Mutex<Vec<Song>>,
    pub plays: Mutex<Vec<Play>>,
    pub videos: Mutex<Vec<SavedVideo>>,
    pub refuses: AtomicBool,
    pub has_songs_already: AtomicBool,
    asked: Mutex<Vec<Asked>>,
}

pub fn account(id: u64, name: &str) -> Account {
    Account {
        id: AccountId(id),
        login: LoginId(id),
        channel: Channel {
            key: format!("key-{id}"),
            name: name.to_owned(),
            handle: Some(format!("@{name}")),
            picture: None,
            auth_user: 0,
            page_id: None,
            is_selected: true,
        },
        tier: Tier::Premium,
        is_over: false,
    }
}

impl Clerk {
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    pub fn sign_in_someone(&self) {
        self.accounts.send_modify(|view| {
            view.accounts = vec![account(1, "Somebody")];
            view.active = Some(AccountId(1));
        });
    }

    fn note(&self, asked: Asked) {
        self.asked.lock().unwrap().push(asked);
    }

    fn answer<T: Send + 'static>(&self, answer: T) -> Answer<T> {
        let refuses = self.refuses.load(Relaxed);
        Box::pin(async move {
            if refuses {
                Err(Trouble::Offline)
            } else {
                Ok(answer)
            }
        })
    }

    fn change_standing(&self, change: impl FnOnce(&mut Standing)) {
        self.accounts
            .send_modify(|view| change(Arc::make_mut(&mut view.standing)));
    }

    fn end_sign_in(&self) -> Answer<SignInEnd> {
        let end = *self.sign_in_end.lock().unwrap();
        match end {
            Some(end) => {
                if end == SignInEnd::Done {
                    self.sign_in_someone();
                }
                self.answer(end)
            }
            None => Box::pin(std::future::pending()),
        }
    }
}

impl Registry for Clerk {
    fn sign_in(&self) -> Answer<SignInEnd> {
        self.note(Asked::SignIn);
        self.end_sign_in()
    }

    fn sign_in_with(&self, headers: &str) -> Answer<SignInEnd> {
        self.note(Asked::SignInWith(headers.to_owned()));
        self.end_sign_in()
    }

    fn switch(&self, to: Option<AccountId>) -> Answer<()> {
        self.note(Asked::Switch(to));
        self.accounts.send_modify(|view| view.active = to);
        self.answer(())
    }

    fn remove(&self, account: AccountId) -> Answer<()> {
        self.note(Asked::Remove(account));
        self.accounts
            .send_modify(|view| view.accounts.retain(|known| known.id != account));
        self.answer(())
    }

    fn rate(&self, song: &Song, opinion: Opinion) {
        self.note(Asked::Rate(song.id.clone(), opinion));
        self.change_standing(|standing| standing.set_opinion(&song.id, opinion));
    }

    fn wish(&self, wish: Wish) {
        self.note(Asked::Wish(wish.clone()));
        self.change_standing(|standing| standing.want(wish));
    }

    fn ask_opinion(&self, song: &VideoId) {
        self.note(Asked::Opinion(song.clone()));
    }

    fn create_playlist(&self, new: NewPlaylist) -> Answer<PlaylistId> {
        self.note(Asked::Create(new));
        self.answer(PlaylistId::parse(NEW_LIST).unwrap())
    }

    fn delete_playlist(&self, list: &PlaylistId) -> Answer<()> {
        self.note(Asked::Delete(list.clone()));
        self.answer(())
    }

    fn add_to_playlist(
        &self,
        list: &PlaylistId,
        songs: Vec<VideoId>,
        even_twice: bool,
    ) -> Answer<Added> {
        self.note(Asked::Add(list.clone(), songs, even_twice));
        let are_there = self.has_songs_already.load(Relaxed) && !even_twice;
        self.answer(if are_there {
            Added::SomeAreThere
        } else {
            Added::All
        })
    }

    fn edit_playlist(&self, list: &PlaylistId, edits: Vec<PlaylistEdit>) -> Answer<()> {
        self.note(Asked::Edit(list.clone(), edits));
        self.answer(())
    }

    fn forget_play(&self, token: &str) -> Answer<()> {
        self.note(Asked::ForgetPlay(token.to_owned()));
        self.answer(())
    }

    fn local_likes(&self) -> Answer<Vec<Song>> {
        self.answer(self.likes.lock().unwrap().clone())
    }

    fn local_plays(&self) -> Answer<Vec<Play>> {
        self.answer(self.plays.lock().unwrap().clone())
    }

    fn forget_local_play(&self, play: u64) {
        self.note(Asked::ForgetLocalPlay(play));
    }

    fn forget_local_plays(&self) {
        self.note(Asked::ForgetLocalPlays);
    }

    fn saved_from_youtube(&self) -> Answer<Vec<SavedVideo>> {
        self.answer(self.videos.lock().unwrap().clone())
    }

    fn save_from_youtube(&self, video: SavedVideo) {
        self.note(Asked::SaveVideo(video.song.id));
    }

    fn forget_from_youtube(&self, video: &VideoId) {
        self.note(Asked::ForgetVideo(video.clone()));
    }

    fn be_private(&self, is_private: bool) {
        self.note(Asked::BePrivate(is_private));
    }
}
