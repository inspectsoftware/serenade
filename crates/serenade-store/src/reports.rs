use std::time::Duration;

use serenade_core::listen::{ListenService, Report};

use crate::{
    Store, StoreError,
    player::{json, to_json},
    store::unix_now,
};

const MOST_WAITING: u32 = 5_000;
const LONGEST_WAIT: Duration = Duration::from_hours(14 * 24);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingReport {
    pub id: u64,
    pub report: Report,
}

impl Store {
    /// Keeps something a listening website should hear. Of too many, the oldest go.
    pub fn add_report(&self, service: ListenService, report: &Report) {
        let report = to_json(report);
        self.tell("waiting report", move |database| {
            let service = service.key();
            let change = "INSERT INTO reports (service, report, made_at) VALUES (?, ?, ?)";
            database.execute(change, (service, report, unix_now()))?;
            let too_many = "DELETE FROM reports WHERE service = ?1 AND id <= (
                                SELECT id FROM reports WHERE service = ?1
                                ORDER BY id DESC LIMIT 1 OFFSET ?2)";
            database
                .execute(too_many, (service, MOST_WAITING))
                .map(drop)
        });
    }

    /// The oldest reports first. Those that no website takes any more are gone.
    pub async fn waiting_reports(
        &self,
        service: ListenService,
        at_most: usize,
    ) -> Result<Vec<WaitingReport>, StoreError> {
        self.ask(move |database| {
            let oldest = unix_now().saturating_sub(LONGEST_WAIT.as_secs());
            database.execute("DELETE FROM reports WHERE made_at < ?", [oldest])?;
            let question = "SELECT id, report FROM reports WHERE service = ? ORDER BY id LIMIT ?";
            let mut statement = database.prepare(question)?;
            let rows = statement.query_map((service.key(), at_most as u64), |row| {
                Ok(WaitingReport {
                    id: row.get(0)?,
                    report: json(row, 1)?,
                })
            })?;
            rows.collect()
        })
        .await
    }

    pub fn drop_reports(&self, reports: Vec<u64>) {
        self.tell("waiting reports", move |database| {
            let change = "DELETE FROM reports WHERE id IN (SELECT value FROM json_each(?))";
            database.execute(change, [to_json(&reports)]).map(drop)
        });
    }

    pub fn forget_reports(&self, service: ListenService) {
        self.tell("waiting reports", move |database| {
            let change = "DELETE FROM reports WHERE service = ?";
            database.execute(change, [service.key()]).map(drop)
        });
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::{VideoId, listen::Track};

    use super::*;

    fn listen(started_at: u64) -> Report {
        Report::Listen {
            track: Track {
                id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
                title: "One".into(),
                artists: vec!["Band".into()],
                album: None,
                length: None,
            },
            started_at,
        }
    }

    async fn waiting(store: &Store, service: ListenService) -> Vec<u64> {
        let reports = store.waiting_reports(service, 10_000).await.unwrap();
        let reports = reports.into_iter().map(|waiting| match waiting.report {
            Report::Listen { started_at, .. } => started_at,
            Report::Love { .. } => 0,
        });
        reports.collect()
    }

    #[tokio::test]
    async fn reports_wait_in_order_and_for_one_website() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        for at in 1..=3 {
            store.add_report(ListenService::LastFm, &listen(at));
        }
        store.add_report(ListenService::ListenBrainz, &listen(9));
        assert_eq!(waiting(&store, ListenService::LastFm).await, [1, 2, 3]);
        let first = store.waiting_reports(ListenService::LastFm, 2).await;
        store.drop_reports(first.unwrap().into_iter().map(|it| it.id).collect());
        assert_eq!(waiting(&store, ListenService::LastFm).await, [3]);
        store.forget_reports(ListenService::LastFm);
        assert!(waiting(&store, ListenService::LastFm).await.is_empty());
        assert_eq!(waiting(&store, ListenService::ListenBrainz).await, [9]);
    }

    #[tokio::test]
    async fn only_the_newest_five_thousand_of_two_weeks_wait() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        for at in 1..=5_010 {
            store.add_report(ListenService::LastFm, &listen(at));
        }
        let left = waiting(&store, ListenService::LastFm).await;
        assert_eq!((left.len(), left[0]), (5_000, 11));
        let old = unix_now() - 15 * 24 * 3600;
        store.tell("test", move |database| {
            let change = "UPDATE reports SET made_at = ? WHERE id <= 5000";
            database.execute(change, [old]).map(drop)
        });
        assert_eq!(waiting(&store, ListenService::LastFm).await.len(), 10);
    }
}
