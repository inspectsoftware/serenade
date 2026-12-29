use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use serenade_core::listen::{ListenService, Report};
use serenade_store::StoreError;
use tokio::{sync::Notify, time::sleep};

use super::{
    Office,
    website::{Listen, Refusal, Website},
};

enum Round {
    Sent,
    NothingToSend,
    Later(Option<Duration>),
}

/// Sends what waits for a website, the oldest first, as long as the office is open.
pub async fn deliver<W: Website>(office: Weak<Office>, website: Arc<W>, bell: Arc<Notify>) {
    let mut failed = 0;
    loop {
        let Some(open) = office.upgrade() else {
            return;
        };
        let waits = open.pace.waits;
        let round = open.send_next(&*website).await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the waiting listens cannot be read");
            Round::Later(None)
        });
        drop(open);
        match round {
            Round::Sent => failed = 0,
            Round::NothingToSend => bell.notified().await,
            Round::Later(wait) => {
                sleep(wait.unwrap_or(waits[failed.min(waits.len() - 1)])).await;
                failed += 1;
            }
        }
    }
}

impl Office {
    async fn send_next<W: Website>(&self, website: &W) -> Result<Round, StoreError> {
        let service = W::SERVICE;
        let Some(key) = self.usable_key(service) else {
            return Ok(Round::NothingToSend);
        };
        let reports = self.store.waiting_reports(service, W::MOST_AT_ONCE).await?;
        let Some(first) = reports.first() else {
            return Ok(Round::NothingToSend);
        };
        if let Report::Love { track, is_loved } = &first.report {
            let answer = website.love(&key, track, *is_loved).await;
            return Ok(self.settle(service, vec![first.id], answer));
        }
        let (ids, listens): (Vec<_>, Vec<_>) = reports
            .iter()
            .map_while(|waiting| match &waiting.report {
                Report::Listen { track, started_at } => Some((
                    waiting.id,
                    Listen {
                        track,
                        started_at: *started_at,
                    },
                )),
                Report::Love { .. } => None,
            })
            .unzip();
        let answer = website.add(&key, &listens).await;
        if listens.len() == 1 || !matches!(answer, Err(Refusal::NotWanted)) {
            return Ok(self.settle(service, ids, answer));
        }
        for (id, listen) in ids.into_iter().zip(&listens) {
            let answer = website.add(&key, std::slice::from_ref(listen)).await;
            let round = self.settle(service, vec![id], answer);
            if !matches!(round, Round::Sent) {
                return Ok(round);
            }
        }
        Ok(Round::Sent)
    }

    fn settle(
        &self,
        service: ListenService,
        reports: Vec<u64>,
        answer: Result<(), Refusal>,
    ) -> Round {
        match answer {
            Ok(()) => {}
            Err(Refusal::NotWanted) => {
                tracing::info!(service = service.key(), "a report was not accepted");
            }
            Err(Refusal::Ended) => {
                self.end(service);
                return Round::NothingToSend;
            }
            Err(Refusal::Later(wait)) => return Round::Later(wait),
        }
        self.store.drop_reports(reports);
        Round::Sent
    }
}
