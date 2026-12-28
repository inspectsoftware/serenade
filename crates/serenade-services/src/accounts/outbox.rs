use std::{sync::Weak, time::Duration};

use serenade_core::account::AccountId;
use serenade_innertube::TubeError;
use serenade_net::NetError;
use serenade_store::{StoreError, WaitingWish};
use tokio::time::{sleep, timeout};

use super::{AccountNews, Accounts, Office};

const UNTIL_SETTLED: Duration = Duration::from_millis(800);
const LOOK_EVERY: Duration = Duration::from_secs(30);
const WAITS: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_mins(2),
    Duration::from_mins(10),
    Duration::from_hours(1),
];

pub(super) async fn empty(office: Weak<Office>) {
    loop {
        let Some(open) = office.upgrade() else {
            return;
        };
        let accounts = Accounts(open);
        match accounts.send_next_wish().await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => tracing::warn!(%error, "the waiting changes cannot be read"),
        }
        let _ = timeout(LOOK_EVERY, accounts.0.has_wishes.notified()).await;
        drop(accounts);
        sleep(UNTIL_SETTLED).await;
    }
}

impl Accounts {
    pub(super) async fn send_next_wish(&self) -> Result<bool, StoreError> {
        let next = self.0.store.next_wish(self.reachable()).await?;
        let Some(waiting) = next else {
            return Ok(false);
        };
        self.send(waiting).await;
        Ok(true)
    }

    fn reachable(&self) -> Vec<AccountId> {
        let view = self.0.view.borrow();
        let accounts = view.accounts.iter().filter(|account| !account.is_over);
        accounts.map(|account| account.id).collect()
    }

    async fn send(&self, waiting: WaitingWish) {
        let WaitingWish {
            account,
            wish,
            attempts,
        } = waiting;
        let Some(session) = self.session_of(account) else {
            return;
        };
        let store = &self.0.store;
        let is_listening = self.desk().active == Some(account);
        match self.0.tube.fulfil(&session, &wish).await {
            Ok(()) => {
                store.drop_wish(account, &wish);
                if let serenade_core::account::Wish::Opinion { song, opinion } = &wish {
                    store.remember_opinions(account, vec![(song.clone(), *opinion)]);
                }
                if is_listening {
                    self.change_standing(|standing| standing.was_done(&wish));
                }
            }
            Err(error) if is_final(&error) => {
                tracing::warn!(%error, "YouTube does not make a change");
                store.drop_wish(account, &wish);
                if is_listening {
                    self.change_standing(|standing| standing.was_refused(&wish));
                    let _ = self.0.news.send(AccountNews::NotDone(wish));
                }
            }
            Err(error) => {
                tracing::info!(%error, "a change waits");
                let place = usize::try_from(attempts).unwrap_or(WAITS.len());
                let wait = WAITS[place.min(WAITS.len() - 1)];
                store.postpone_wish(account, &wish, wait);
            }
        }
    }
}

fn is_final(error: &TubeError) -> bool {
    match error {
        TubeError::NotDone | TubeError::Refused(_) | TubeError::NotFound => true,
        TubeError::Net(NetError::Status(status)) => (400..500).contains(status),
        _ => false,
    }
}
