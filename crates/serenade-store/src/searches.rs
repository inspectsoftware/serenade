use crate::{Store, StoreError};

const KEPT: usize = 50;

impl Store {
    pub fn remember_search(&self, text: &str) {
        if self.is_private() {
            return;
        }
        let text = text.to_owned();
        self.tell("search", move |database| {
            database.execute("INSERT OR REPLACE INTO searches (text) VALUES (?)", [text])?;
            let oldest = "DELETE FROM searches WHERE id NOT IN
                (SELECT id FROM searches ORDER BY id DESC LIMIT ?)";
            database.execute(oldest, [KEPT]).map(drop)
        });
    }

    pub fn forget_search(&self, text: &str) {
        let text = text.to_owned();
        self.tell("search", move |database| {
            database
                .execute("DELETE FROM searches WHERE text = ?", [text])
                .map(drop)
        });
    }

    pub fn forget_all_searches(&self) {
        self.tell("searches", |database| {
            database.execute("DELETE FROM searches", ()).map(drop)
        });
    }

    pub async fn past_searches(&self) -> Result<Vec<String>, StoreError> {
        self.ask(|database| {
            database
                .prepare("SELECT text FROM searches ORDER BY id DESC")?
                .query_map((), |row| row.get(0))?
                .collect()
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_last_fifty_searches_are_kept_newest_first() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        for number in 0..60 {
            store.remember_search(&format!("song {number}"));
        }
        store.remember_search("song 30");
        store.forget_search("song 58");
        let searches = store.past_searches().await.unwrap();
        assert_eq!(searches.len(), 49);
        assert_eq!(searches[..3], ["song 30", "song 59", "song 57"]);
        assert_eq!(searches.last().unwrap(), "song 10");
        store.forget_all_searches();
        assert!(store.past_searches().await.unwrap().is_empty());
    }
}
