use std::time::Duration;

use rusqlite::OptionalExtension;
use serenade_core::account::{AccountId, Wish};

use crate::{
    Store, StoreError,
    player::{json, to_json},
    store::unix_now,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingWish {
    pub account: AccountId,
    pub wish: Wish,
    pub attempts: u32,
}

impl Store {
    /// Keeps what an account wants last for a thing; an earlier wish for it is dropped.
    pub fn add_wish(&self, account: AccountId, wish: &Wish) {
        let (kind, target) = wish.subject();
        let (kind, target, wish) = (kind, target.to_owned(), to_json(wish));
        self.change("waiting change", move |records| {
            let earlier = "DELETE FROM outbox WHERE account_id = ? AND kind = ? AND target = ?";
            records.kept.execute(earlier, (account.0, kind, &target))?;
            let change = "INSERT OR REPLACE INTO outbox (account_id, kind, target, wish)
                          VALUES (?, ?, ?, ?)";
            let outbox = records.for_new_entries();
            outbox
                .execute(change, (account.0, kind, target, wish))
                .map(drop)
        });
    }

    pub async fn wishes_of(&self, account: AccountId) -> Result<Vec<Wish>, StoreError> {
        let wishes = self.ask_everywhere(move |database| {
            let mut statement = database.prepare("SELECT wish FROM outbox WHERE account_id = ?")?;
            let rows = statement.query_map([account.0], |row| json(row, 0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        });
        Ok(wishes.await?.into_iter().flatten().collect())
    }

    /// The next change that may be tried now, for one of these accounts.
    pub async fn next_wish(
        &self,
        accounts: Vec<AccountId>,
    ) -> Result<Option<WaitingWish>, StoreError> {
        let accounts: Vec<u64> = accounts.into_iter().map(|account| account.0).collect();
        let next = self.ask_everywhere(move |database| {
            let question = "SELECT account_id, wish, attempts FROM outbox
                            WHERE next_try_at <= ?
                              AND account_id IN (SELECT value FROM json_each(?))
                            ORDER BY next_try_at LIMIT 1";
            database
                .query_row(question, (unix_now(), to_json(&accounts)), |row| {
                    Ok(WaitingWish {
                        account: AccountId(row.get(0)?),
                        wish: json(row, 1)?,
                        attempts: row.get(2)?,
                    })
                })
                .optional()
        });
        Ok(next.await?.into_iter().flatten().next())
    }

    /// Takes a change out unless something else is wanted by now.
    pub fn drop_wish(&self, account: AccountId, wish: &Wish) {
        let (kind, target) = wish.subject();
        let (kind, target, wish) = (kind, target.to_owned(), to_json(wish));
        self.tell_everywhere("waiting change", move |database| {
            let change = "DELETE FROM outbox
                          WHERE account_id = ? AND kind = ? AND target = ? AND wish = ?";
            database
                .execute(change, (account.0, kind, &target, &wish))
                .map(drop)
        });
    }

    pub fn postpone_wish(&self, account: AccountId, wish: &Wish, wait: Duration) {
        let (kind, target) = wish.subject();
        let (kind, target) = (kind, target.to_owned());
        let next = unix_now() + wait.as_secs();
        self.tell_everywhere("waiting change", move |database| {
            let change = "UPDATE outbox SET attempts = attempts + 1, next_try_at = ?
                          WHERE account_id = ? AND kind = ? AND target = ?";
            database
                .execute(change, (next, account.0, kind, &target))
                .map(drop)
        });
    }

    pub fn try_wishes_now(&self) {
        self.tell_everywhere("waiting changes", |database| {
            database
                .execute("UPDATE outbox SET next_try_at = 0", [])
                .map(drop)
        });
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::{
        VideoId,
        account::{Channel, Opinion},
    };

    use super::*;

    fn like(opinion: Opinion) -> Wish {
        Wish::Opinion {
            song: VideoId::parse("gAjR4_CbPpQ").unwrap(),
            opinion,
        }
    }

    async fn store_and_account() -> (tempfile::TempDir, Store, AccountId) {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let channel = Channel {
            key: "a".into(),
            name: "A".into(),
            handle: None,
            picture: None,
            auth_user: 0,
            page_id: None,
            is_selected: true,
        };
        store.keep_login(None, vec![channel]).await.unwrap();
        let account = store.accounts().await.unwrap().accounts[0].id;
        (folder, store, account)
    }

    #[tokio::test]
    async fn only_the_last_wish_for_a_song_waits() {
        let (_folder, store, account) = store_and_account().await;
        for opinion in [Opinion::Liked, Opinion::Neutral, Opinion::Disliked] {
            store.add_wish(account, &like(opinion));
        }
        let next = store.next_wish(vec![account]).await.unwrap().unwrap();
        assert_eq!(next.wish, like(Opinion::Disliked));
        store.drop_wish(account, &like(Opinion::Liked));
        assert!(store.next_wish(vec![account]).await.unwrap().is_some());
        store.drop_wish(account, &next.wish);
        assert_eq!(store.next_wish(vec![account]).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_postponed_wish_waits_for_its_time_and_its_account() {
        let (_folder, store, account) = store_and_account().await;
        let wish = like(Opinion::Liked);
        store.add_wish(account, &wish);
        assert_eq!(store.next_wish(vec![]).await.unwrap(), None);
        store.postpone_wish(account, &wish, Duration::from_secs(60));
        assert_eq!(store.next_wish(vec![account]).await.unwrap(), None);
        store.try_wishes_now();
        let again = store.next_wish(vec![account]).await.unwrap().unwrap();
        assert_eq!((again.wish, again.attempts), (wish, 1));
    }
}
