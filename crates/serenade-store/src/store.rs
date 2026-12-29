use std::{
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension};
use tokio::sync::oneshot;

use crate::{StoreError, db, db::Recovery};

type Job = Box<dyn FnOnce(&mut Records) + Send>;

#[derive(Clone)]
pub struct Store(Arc<Worker>);

struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    is_private: AtomicBool,
}

pub(crate) struct Records {
    pub kept: Connection,
    pub passing: Option<Connection>,
}

impl Records {
    fn survive(&mut self, job: Job) {
        if panic::catch_unwind(AssertUnwindSafe(|| job(self))).is_err() {
            tracing::error!("a question to the database crashed");
        }
    }

    pub fn for_new_entries(&mut self) -> &mut Connection {
        self.passing.as_mut().unwrap_or(&mut self.kept)
    }

    fn newest_first(&mut self) -> impl Iterator<Item = &mut Connection> {
        self.passing.iter_mut().chain([&mut self.kept])
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<(Self, Option<Recovery>), StoreError> {
        let (kept, recovery) = db::open(path)?;
        let mut records = Records {
            kept,
            passing: None,
        };
        let (jobs, waiting) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name("serenade-store".to_owned())
            .spawn(move || waiting.iter().for_each(|job| records.survive(job)))?;
        let worker = Worker {
            jobs: Some(jobs),
            thread: Some(thread),
            is_private: AtomicBool::new(false),
        };
        Ok((Self(Arc::new(worker)), recovery))
    }

    /// In private mode, new entries that name a song stay in memory and end with it.
    /// Downloads, accounts and the volume are kept as always.
    pub fn be_private(&self, is_private: bool) {
        if self.0.is_private.swap(is_private, Ordering::AcqRel) == is_private {
            return;
        }
        self.add(Box::new(move |records| {
            let passing = is_private.then(db::in_memory).transpose();
            records.passing = passing.unwrap_or_else(|error| {
                tracing::error!(%error, "private mode has no memory of its own");
                None
            });
        }));
    }

    pub fn is_private(&self) -> bool {
        self.0.is_private.load(Ordering::Acquire)
    }

    pub(crate) async fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (answer, waiting) = oneshot::channel();
        self.add(Box::new(move |records| {
            let _ = answer.send(question(&mut records.kept));
        }));
        Ok(waiting.await.map_err(|_| StoreError::Closed)??)
    }

    pub(crate) async fn ask_everywhere<T: Send + 'static>(
        &self,
        question: impl Fn(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<Vec<T>, StoreError> {
        let (answer, waiting) = oneshot::channel();
        self.add(Box::new(move |records| {
            let answers: Result<Vec<T>, _> = records.newest_first().map(question).collect();
            let _ = answer.send(answers);
        }));
        Ok(waiting.await.map_err(|_| StoreError::Closed)??)
    }

    pub(crate) fn ask_and_wait<T: Send + 'static>(
        &self,
        question: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, StoreError> {
        let (answer, waiting) = mpsc::sync_channel(1);
        self.add(Box::new(move |records| {
            let _ = answer.send(question(&mut records.kept));
        }));
        Ok(waiting.recv().map_err(|_| StoreError::Closed)??)
    }

    pub(crate) fn tell(
        &self,
        what: &'static str,
        change: impl FnOnce(&mut Connection) -> rusqlite::Result<()> + Send + 'static,
    ) {
        self.change(what, |records| change(&mut records.kept));
    }

    pub(crate) fn tell_new(
        &self,
        what: &'static str,
        change: impl FnOnce(&mut Connection) -> rusqlite::Result<()> + Send + 'static,
    ) {
        self.change(what, |records| change(records.for_new_entries()));
    }

    pub(crate) fn tell_everywhere(
        &self,
        what: &'static str,
        change: impl Fn(&mut Connection) -> rusqlite::Result<()> + Send + 'static,
    ) {
        self.change(what, move |records| {
            records.newest_first().try_for_each(change)
        });
    }

    pub(crate) fn change(
        &self,
        what: &'static str,
        change: impl FnOnce(&mut Records) -> rusqlite::Result<()> + Send + 'static,
    ) {
        self.add(Box::new(move |records| {
            if let Err(error) = change(records) {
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
    async fn a_crashed_question_does_not_stop_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let crashed: Result<(), _> = store.ask(|_| panic!("as planned")).await;
        assert!(matches!(crashed, Err(StoreError::Closed)));
        assert_eq!(store.ask(|_| Ok(4)).await.unwrap(), 4);
    }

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
