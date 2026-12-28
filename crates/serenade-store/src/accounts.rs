use std::time::Duration;

use rusqlite::{Connection, Row, Transaction};
use serenade_core::account::{AccountId, Channel, LoginId, Tier};

use crate::{
    Store, StoreError,
    player::{json, optional_json, to_json},
    store::unix_now,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRecord {
    pub id: AccountId,
    pub login: LoginId,
    pub renewal_age: Duration,
    pub channel: Channel,
    pub tier: Tier,
    pub tier_age: Duration,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountsRecord {
    pub accounts: Vec<AccountRecord>,
    pub active: Option<AccountId>,
}

impl Store {
    pub async fn accounts(&self) -> Result<AccountsRecord, StoreError> {
        self.ask(|database| read(database)).await
    }

    /// Adds a sign-in with its channels, or gives a known one the channels it has now.
    pub async fn keep_login(
        &self,
        known: Option<LoginId>,
        channels: Vec<Channel>,
    ) -> Result<LoginId, StoreError> {
        self.ask(move |database| {
            let change = database.transaction()?;
            let login = match known {
                Some(login) => {
                    renewed(&change, login)?;
                    login
                }
                None => {
                    let added = "INSERT INTO logins (added_at, renewed_at) VALUES (?1, ?1)";
                    change.execute(added, [unix_now()])?;
                    LoginId(change.last_insert_rowid().unsigned_abs())
                }
            };
            keep_channels(&change, login, &channels)?;
            change.commit()?;
            Ok(login)
        })
        .await
    }

    pub fn set_renewed(&self, login: LoginId) {
        self.tell("renewal", move |database| renewed(database, login));
    }

    pub fn use_account(&self, account: Option<AccountId>) {
        self.tell("active account", move |database| {
            let change = "UPDATE player_state SET account_id = ?";
            database.execute(change, [account.map(|it| it.0)]).map(drop)
        });
    }

    pub fn set_tier(&self, account: AccountId, tier: Tier) {
        self.tell("tier", move |database| {
            let change = "UPDATE accounts SET tier = ?, tier_seen_at = ? WHERE id = ?";
            database
                .execute(change, (to_json(&tier), unix_now(), account.0))
                .map(drop)
        });
    }

    /// Deletes everything kept for an account, and its sign-in when no other channel uses it.
    pub async fn remove_account(&self, account: AccountId) -> Result<(), StoreError> {
        self.ask(move |database| {
            let change = database.transaction()?;
            change.execute("DELETE FROM pages WHERE account_id = ?", [account.0])?;
            change.execute("DELETE FROM accounts WHERE id = ?", [account.0])?;
            change.execute(
                "DELETE FROM logins WHERE id NOT IN (SELECT login_id FROM accounts)",
                [],
            )?;
            change.commit()
        })
        .await
    }
}

fn renewed(database: &Connection, login: LoginId) -> rusqlite::Result<()> {
    let change = "UPDATE logins SET renewed_at = ? WHERE id = ?";
    database.execute(change, (unix_now(), login.0)).map(drop)
}

fn read(database: &Connection) -> rusqlite::Result<AccountsRecord> {
    let now = unix_now();
    let accounts = database
        .prepare(
            "SELECT accounts.id, login_id, channel_key, name, handle, picture, auth_user, page_id,
                    tier, tier_seen_at, renewed_at
             FROM accounts JOIN logins ON logins.id = login_id ORDER BY accounts.id",
        )?
        .query_map([], |row| account(row, now))?
        .collect::<Result<_, _>>()?;
    let active: Option<u64> =
        database.query_row("SELECT account_id FROM player_state", [], |row| row.get(0))?;
    Ok(AccountsRecord {
        accounts,
        active: active.map(AccountId),
    })
}

fn account(row: &Row, now: u64) -> rusqlite::Result<AccountRecord> {
    let since = |at: u64| Duration::from_secs(now.saturating_sub(at));
    Ok(AccountRecord {
        id: AccountId(row.get(0)?),
        login: LoginId(row.get(1)?),
        renewal_age: since(row.get(10)?),
        channel: Channel {
            key: row.get(2)?,
            name: row.get(3)?,
            handle: row.get(4)?,
            picture: optional_json(row, 5)?,
            auth_user: row.get(6)?,
            page_id: row.get(7)?,
            is_selected: false,
        },
        tier: json(row, 8)?,
        tier_age: since(row.get(9)?),
    })
}

fn keep_channels(
    change: &Transaction,
    login: LoginId,
    channels: &[Channel],
) -> rusqlite::Result<()> {
    let keys: Vec<&str> = channels
        .iter()
        .map(|channel| channel.key.as_str())
        .collect();
    change.execute(
        "DELETE FROM accounts WHERE login_id = ?
         AND channel_key NOT IN (SELECT value FROM json_each(?))",
        (login.0, to_json(&keys)),
    )?;
    for channel in channels {
        change.execute(
            "INSERT INTO accounts (login_id, channel_key, name, handle, picture, auth_user,
                                   page_id, tier)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (login_id, channel_key) DO UPDATE SET
                 name = excluded.name, handle = excluded.handle, picture = excluded.picture,
                 auth_user = excluded.auth_user, page_id = excluded.page_id",
            (
                login.0,
                &channel.key,
                &channel.name,
                &channel.handle,
                channel.picture.as_ref().map(to_json),
                channel.auth_user,
                &channel.page_id,
                to_json(&Tier::default()),
            ),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serenade_core::{
        VideoId,
        account::{Opinion, Wish},
    };

    use super::*;

    fn channel(key: &str) -> Channel {
        Channel {
            key: key.to_owned(),
            name: format!("Channel {key}"),
            handle: None,
            picture: None,
            auth_user: 0,
            page_id: None,
            is_selected: false,
        }
    }

    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        (folder, store)
    }

    fn keys(record: &AccountsRecord) -> Vec<&str> {
        let accounts = record.accounts.iter();
        accounts.map(|it| it.channel.key.as_str()).collect()
    }

    #[tokio::test]
    async fn a_sign_in_brings_its_channels_and_keeps_them_apart() {
        let (_folder, store) = store();
        assert_eq!(store.accounts().await.unwrap(), AccountsRecord::default());
        let one = store
            .keep_login(None, vec![channel("a"), channel("b")])
            .await
            .unwrap();
        let two = store.keep_login(None, vec![channel("a")]).await.unwrap();
        assert_ne!(one, two);
        let before = store.accounts().await.unwrap();
        assert_eq!(keys(&before), ["a", "b", "a"]);
        store.set_tier(before.accounts[0].id, Tier::Premium);
        store.use_account(Some(before.accounts[0].id));
        let mut renamed = channel("a");
        renamed.name = "New name".to_owned();
        store
            .keep_login(Some(one), vec![renamed, channel("c")])
            .await
            .unwrap();
        let after = store.accounts().await.unwrap();
        assert_eq!(keys(&after), ["a", "a", "c"]);
        let first = &after.accounts[0];
        assert_eq!(
            (first.id, first.tier),
            (before.accounts[0].id, Tier::Premium)
        );
        assert_eq!(first.channel.name, "New name");
        assert!(first.tier_age < Duration::from_secs(5));
        assert_eq!(after.active, Some(first.id));
    }

    #[tokio::test]
    async fn a_removed_account_leaves_nothing_behind() {
        let (_folder, store) = store();
        let channels = vec![channel("a"), channel("b")];
        store.keep_login(None, channels).await.unwrap();
        let accounts = store.accounts().await.unwrap().accounts;
        let wish = Wish::Opinion {
            song: VideoId::parse("gAjR4_CbPpQ").unwrap(),
            opinion: Opinion::Liked,
        };
        store.use_account(Some(accounts[0].id));
        for account in &accounts {
            store.add_wish(account.id, &wish);
        }
        store.remove_account(accounts[0].id).await.unwrap();
        let left = store.accounts().await.unwrap();
        assert_eq!((keys(&left), left.active), (vec!["b"], None));
        assert_eq!(store.wishes_of(accounts[0].id).await.unwrap(), []);
        assert_eq!(store.wishes_of(accounts[1].id).await.unwrap(), [wish]);
        store.remove_account(accounts[1].id).await.unwrap();
        let question = "SELECT count(*) FROM logins";
        let logins =
            store.ask(|database| database.query_row(question, [], |row| row.get::<_, u64>(0)));
        assert_eq!(logins.await.unwrap(), 0);
    }
}
