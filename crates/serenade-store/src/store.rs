use std::{
    path::Path,
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension};
use tokio::sync::oneshot;

use crate::{StoreError, db, db::Recovery};

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

#[derive(Clone)]
pub struct Store(Arc<Worker>);

struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Store {
    pub fn open(path: &Path) -> Result<(Self, Option<Recovery>), StoreError> {
        let (mut database, recovery) = db::open(path)?;
        let (jobs, waiting) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name("serenade-store".to_owned())
            .spawn(move || waiting.iter().for_each(|job| job(&mut database)))?;
        let worker = Worker {
            jobs: Some(jobs),
            thread: Some(thread),
        };
        Ok((Self(Arc::new(worker)), recovery))
    }

    pub(crate) async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (answer, waiting) = oneshot::channel();
        self.add(Box::new(move |database| {
            let _ = answer.send(question(database));
        }));
        Ok(waiting.await.map_err(|_| StoreError::Closed)??)
    }

    pub(crate) fn ask_and_wait<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (answer, waiting) = mpsc::sync_channel(1);
        self.add(Box::new(move |database| {
            let _ = answer.send(question(database));
        }));
        Ok(waiting.recv().map_err(|_| StoreError::Closed)??)
    }

    pub(crate) fn tell(
        &self,
        what: &'static str,
        change: impl FnOnce(&mut Connection) -> rusqlite::Result<()> + Send + 'static,
    ) {
        self.add(Box::new(move |database| {
            if let Err(error) = change(database) {
                tracing::warn!(what, %error, "a change was not saved");
            }
        }));
    }

    fn add(&self, job: Job) {
        if let Some(jobs) = &self.0.jobs {
            let _ = jobs.send(job);
        }
    }

    pub async fn prefers_hls_for(&self, network: &str) -> Result<Duration, StoreError> {
        let network = network.to_owned();
        let question = "SELECT prefer_hls_until FROM networks WHERE id = ?";
        let until: Option<u64> = self
            .ask(move |database| {
                database
                    .query_row(question, [network], |row| row.get(0))
                    .optional()
            })
            .await?;
        let left = until.unwrap_or(0).saturating_sub(unix_now());
        Ok(Duration::from_secs(left))
    }

    pub fn prefer_hls(&self, network: &str, how_long: Duration) {
        let network = network.to_owned();
        let until = unix_now() + how_long.as_secs();
        self.tell("network", move |database| {
            database.execute(
                "DELETE FROM networks WHERE prefer_hls_until < ?",
                [unix_now()],
            )?;
            let change = "INSERT OR REPLACE INTO networks (id, prefer_hls_until) VALUES (?, ?)";
            database.execute(change, (network, until)).map(drop)
        });
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) fn unix_now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_network_remembers_its_preference_for_a_while() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("serenade.db");
        let (store, _) = Store::open(&path).unwrap();
        store.prefer_hls("home", Duration::from_secs(600));
        store.prefer_hls("work", Duration::ZERO);
        drop(store);
        let (store, _) = Store::open(&path).unwrap();
        let home = store.prefers_hls_for("home").await.unwrap();
        assert!(home > Duration::from_secs(590) && home <= Duration::from_secs(600));
        for other in ["work", "cafe"] {
            let left = store.prefers_hls_for(other).await.unwrap();
            assert_eq!(left, Duration::ZERO);
        }
    }
}
