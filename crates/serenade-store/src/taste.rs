use serenade_core::{
    VideoId,
    account::{AccountId, Opinion},
    catalogue::Song,
};

use crate::{
    Store, StoreError,
    player::{SONG_COLUMN_COUNT, SONG_COLUMNS, json, save_song, song, to_json},
    store::unix_now,
};

const MOST_PLAYS: usize = 5_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub id: u64,
    pub song: Song,
    pub at: u64,
}

/// A video that YouTube Music does not have, so no playlist of an account can hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedVideo {
    pub song: Song,
    pub at: u64,
}

impl Store {
    pub async fn saved_from_youtube(&self) -> Result<Vec<SavedVideo>, StoreError> {
        self.ask(|database| {
            let question = format!(
                "SELECT {SONG_COLUMNS}, added_at FROM youtube_songs JOIN songs USING (video_id)
                 ORDER BY added_at DESC, video_id"
            );
            let mut statement = database.prepare(&question)?;
            let rows = statement.query_map([], |row| {
                Ok(SavedVideo {
                    song: song(row)?,
                    at: row.get(SONG_COLUMN_COUNT)?,
                })
            })?;
            rows.collect()
        })
        .await
    }

    pub fn save_from_youtube(&self, video: SavedVideo) {
        self.tell("video", move |database| {
            let change = database.transaction()?;
            save_song(&change, &video.song)?;
            change.execute(
                "INSERT OR REPLACE INTO youtube_songs (video_id, added_at) VALUES (?, ?)",
                (video.song.id.as_str(), video.at),
            )?;
            change.commit()
        });
    }

    pub fn forget_from_youtube(&self, video: &VideoId) {
        let video = video.clone();
        self.tell("video", move |database| {
            let change = "DELETE FROM youtube_songs WHERE video_id = ?";
            database.execute(change, [video.as_str()]).map(drop)
        });
    }

    pub async fn opinions_of(
        &self,
        account: AccountId,
    ) -> Result<Vec<(VideoId, Opinion)>, StoreError> {
        let known = self.ask_everywhere(move |database| {
            let question = "SELECT video_id, opinion FROM opinions WHERE account_id = ?";
            let mut statement = database.prepare(question)?;
            let rows = statement.query_map([account.0], |row| {
                let id: String = row.get(0)?;
                Ok((VideoId::parse(&id), json(row, 1)?))
            })?;
            let known: rusqlite::Result<Vec<_>> = rows.collect();
            Ok(known?
                .into_iter()
                .filter_map(|(id, opinion)| Some((id?, opinion))))
        });
        Ok(known.await?.into_iter().flatten().collect())
    }

    pub fn remember_opinions(&self, account: AccountId, opinions: Vec<(VideoId, Opinion)>) {
        self.change("opinions", move |records| {
            let outdated = "DELETE FROM opinions
                WHERE account_id = ? AND video_id = ? AND opinion <> ?";
            for (song, opinion) in &opinions {
                let row = (account.0, song.as_str(), to_json(opinion));
                records.kept.execute(outdated, row)?;
            }
            let change = records.for_new_entries().transaction()?;
            for (song, opinion) in opinions {
                if opinion == Opinion::Neutral {
                    change.execute(
                        "DELETE FROM opinions WHERE account_id = ? AND video_id = ?",
                        (account.0, song.as_str()),
                    )?;
                } else {
                    change.execute(
                        "INSERT OR REPLACE INTO opinions (account_id, video_id, opinion)
                         VALUES (?, ?, ?)",
                        (account.0, song.as_str(), to_json(&opinion)),
                    )?;
                }
            }
            change.commit()
        });
    }

    pub async fn local_likes(&self) -> Result<Vec<Song>, StoreError> {
        let likes = self.ask_everywhere(|database| {
            let question = format!(
                "SELECT {SONG_COLUMNS} FROM local_likes JOIN songs USING (video_id)
                 ORDER BY liked_at DESC, video_id"
            );
            let mut statement = database.prepare(&question)?;
            let likes: rusqlite::Result<Vec<_>> = statement.query_map([], song)?.collect();
            likes
        });
        Ok(likes.await?.into_iter().flatten().collect())
    }

    pub fn like_locally(&self, song: &Song, is_liked: bool) {
        let song = song.clone();
        if !is_liked {
            return self.tell_everywhere("like", move |database| {
                let remove = "DELETE FROM local_likes WHERE video_id = ?";
                database.execute(remove, [song.id.as_str()]).map(drop)
            });
        }
        self.tell_new("like", move |database| {
            let change = database.transaction()?;
            save_song(&change, &song)?;
            change.execute(
                "INSERT OR IGNORE INTO local_likes (video_id, liked_at) VALUES (?, ?)",
                (song.id.as_str(), unix_now()),
            )?;
            change.commit()
        });
    }

    pub async fn local_history(&self) -> Result<Vec<Play>, StoreError> {
        self.ask(|database| {
            let question = format!(
                "SELECT {SONG_COLUMNS}, local_history.id, played_at
                 FROM local_history JOIN songs USING (video_id)
                 ORDER BY local_history.id DESC"
            );
            let mut statement = database.prepare(&question)?;
            let rows = statement.query_map([], |row| {
                Ok(Play {
                    id: row.get(SONG_COLUMN_COUNT)?,
                    song: song(row)?,
                    at: row.get(SONG_COLUMN_COUNT + 1)?,
                })
            })?;
            rows.collect()
        })
        .await
    }

    pub fn remember_play(&self, song: &Song) {
        let song = song.clone();
        self.tell_new("play", move |database| {
            let change = database.transaction()?;
            save_song(&change, &song)?;
            change.execute(
                "INSERT INTO local_history (video_id, played_at) VALUES (?, ?)",
                (song.id.as_str(), unix_now()),
            )?;
            change.execute(
                "DELETE FROM local_history WHERE id NOT IN
                 (SELECT id FROM local_history ORDER BY id DESC LIMIT ?)",
                [MOST_PLAYS],
            )?;
            change.commit()
        });
    }

    pub fn forget_play(&self, play: u64) {
        self.tell("play", move |database| {
            let change = "DELETE FROM local_history WHERE id = ?";
            database.execute(change, [play]).map(drop)
        });
    }

    pub fn forget_all_plays(&self) {
        self.tell("plays", |database| {
            database.execute("DELETE FROM local_history", []).map(drop)
        });
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::{
        account::{Channel, Marks},
        catalogue::SongKind,
        queue::SavedQueue,
    };

    use super::*;

    fn a_song(number: u32) -> Song {
        Song {
            id: VideoId::parse(&format!("{number:011}")).unwrap(),
            title: format!("Song {number}"),
            artists: Vec::new(),
            album: None,
            duration: None,
            cover: None,
            kind: SongKind::Song,
            explicit: false,
            playable: true,
            note: None,
            counterpart: None,
            marks: Marks::default(),
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        (folder, store)
    }

    #[tokio::test]
    async fn likes_and_plays_on_this_computer_outlive_the_queue() {
        let (_folder, store) = store();
        let [one, two, three] = [1, 2, 3].map(a_song);
        for song in [&one, &two, &one] {
            store.like_locally(song, true);
            store.remember_play(song);
        }
        store.remember_play(&three);
        store.like_locally(&two, false);
        store.save_queue(SavedQueue::default());
        assert_eq!(
            store.local_likes().await.unwrap(),
            std::slice::from_ref(&one)
        );
        let plays = store.local_history().await.unwrap();
        let songs: Vec<_> = plays.iter().map(|play| play.song.clone()).collect();
        assert_eq!(songs, [three, one.clone(), two.clone(), one.clone()]);
        assert!(plays[0].at > 1_700_000_000);
        store.forget_play(plays[0].id);
        assert_eq!(store.local_history().await.unwrap().len(), 3);
        store.forget_all_plays();
        assert_eq!(store.local_history().await.unwrap(), []);
    }

    #[tokio::test]
    async fn videos_saved_from_youtube_outlive_the_queue() {
        let (_folder, store) = store();
        let video = |number, at| SavedVideo {
            song: a_song(number),
            at,
        };
        for saved in [video(1, 10), video(2, 20), video(1, 30), video(3, 5)] {
            store.save_from_youtube(saved);
        }
        store.forget_from_youtube(&a_song(3).id);
        store.save_queue(SavedQueue::default());
        let saved = store.saved_from_youtube().await.unwrap();
        assert_eq!(saved, [video(1, 30), video(2, 20)]);
    }

    #[tokio::test]
    async fn each_account_has_its_own_opinions() {
        let (_folder, store) = store();
        let channel = |key: &str| Channel {
            key: key.into(),
            name: key.into(),
            handle: None,
            picture: None,
            auth_user: 0,
            page_id: None,
            is_selected: false,
        };
        let channels = vec![channel("a"), channel("b")];
        store.keep_login(None, channels).await.unwrap();
        let accounts = store.accounts().await.unwrap().accounts;
        let (one, two) = (a_song(1).id, a_song(2).id);
        store.remember_opinions(
            accounts[0].id,
            vec![
                (one.clone(), Opinion::Liked),
                (two.clone(), Opinion::Disliked),
            ],
        );
        store.remember_opinions(accounts[0].id, vec![(one, Opinion::Neutral)]);
        let first = store.opinions_of(accounts[0].id).await.unwrap();
        assert_eq!(first, [(two, Opinion::Disliked)]);
        assert_eq!(store.opinions_of(accounts[1].id).await.unwrap(), []);
    }
}
