use std::time::Duration;

use rusqlite::OptionalExtension;
use serenade_core::{account::AccountId, catalogue::Page};

use crate::{Store, StoreError, store::unix_now};

#[derive(Clone, Debug, PartialEq)]
pub struct KeptPage {
    pub page: Page,
    pub age: Duration,
}

impl Store {
    pub fn keep_page(&self, account: Option<AccountId>, name: &str, page: &Page) {
        let Ok(text) = serde_json::to_string(page) else {
            return;
        };
        let (account, name) = (owner(account), name.to_owned());
        self.tell_new("page", move |database| {
            let change = "INSERT OR REPLACE INTO pages (account_id, name, page, kept_at)
                          VALUES (?, ?, ?, ?)";
            database
                .execute(change, (account, name, text, unix_now()))
                .map(drop)
        });
    }

    pub async fn kept_page(
        &self,
        account: Option<AccountId>,
        name: &str,
    ) -> Result<Option<KeptPage>, StoreError> {
        let key = (owner(account), name.to_owned());
        let question = "SELECT page, kept_at FROM pages WHERE account_id = ? AND name = ?";
        let kept: Vec<Option<(String, u64)>> = self
            .ask_everywhere(move |database| {
                database
                    .query_row(question, (key.0, &key.1), |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })
                    .optional()
            })
            .await?;
        Ok(kept
            .into_iter()
            .flatten()
            .next()
            .and_then(|(page, kept_at)| {
                Some(KeptPage {
                    page: serde_json::from_str(&page).ok()?,
                    age: Duration::from_secs(unix_now().saturating_sub(kept_at)),
                })
            }))
    }
}

fn owner(account: Option<AccountId>) -> u64 {
    account.map_or(0, |account| account.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(chip: &str) -> Page {
        Page {
            header: None,
            chips: Vec::new(),
            countries: vec![chip.to_owned()],
            shelves: Vec::new(),
            next: None,
            skipped: Vec::new(),
        }
    }

    #[tokio::test]
    async fn the_newest_copy_of_a_page_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        assert_eq!(store.kept_page(None, "home").await.unwrap(), None);
        store.keep_page(None, "home", &page("DE"));
        store.keep_page(None, "home", &page("FR"));
        let kept = store.kept_page(None, "home").await.unwrap().unwrap();
        assert_eq!(kept.page, page("FR"));
        assert!(kept.age < Duration::from_secs(5));
        let other = store.kept_page(Some(AccountId(1)), "home").await;
        assert_eq!(other.unwrap(), None);
    }

    #[tokio::test]
    async fn a_page_of_an_older_version_is_not_used() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        store.tell("page", |database| {
            let change = "INSERT INTO pages VALUES (0, 'home', '{\"shelf\": 1}', 0)";
            database.execute(change, ()).map(drop)
        });
        assert_eq!(store.kept_page(None, "home").await.unwrap(), None);
    }
}
