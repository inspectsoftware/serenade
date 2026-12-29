use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use serenade_core::{
    Cookie,
    account::{AccountId, LoginId},
};
use serenade_innertube::{CookieJar, Login};
use serenade_store::StoreError;
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};

use super::{AccountNews, Accounts, AccountsView, Minded, Minder, Office, jar_name};
use crate::steady::steadily;

const RENEW_EVERY: Duration = Duration::from_mins(10);
const GATHER_CHANGES: Duration = Duration::from_secs(2);
const TIER_LASTS: Duration = Duration::from_hours(24);
const DOUBTED_TIER_LASTS: Duration = Duration::from_mins(10);
const LOOK_AT_TIERS_EVERY: Duration = Duration::from_hours(1);
const LOOK_AT_PLAYER_EVERY: Duration = Duration::from_hours(6);
const TRY_PLAYER_AGAIN: Duration = Duration::from_mins(5);

impl Accounts {
    pub(super) fn start_upkeep(&self) {
        let (office, view) = (Arc::downgrade(&self.0), self.view());
        tokio::spawn({
            let office = office.clone();
            async move { steadily("tiers", || watch_tiers(office.clone())).await }
        });
        tokio::spawn({
            let office = office.clone();
            async move { steadily("solver", || keep_solver(office.clone(), view.clone())).await }
        });
        tokio::spawn(async move {
            steadily("waiting changes", || super::outbox::empty(office.clone())).await;
        });
    }

    pub(super) fn read_jar(&self, id: LoginId) -> CookieJar {
        let kept = match self.0.secrets.read(&jar_name(id)) {
            Ok(kept) => kept,
            Err(error) => {
                tracing::warn!(%error, "a sign-in cannot be read any more");
                None
            }
        };
        kept.and_then(|bytes| CookieJar::from_bytes(&bytes))
            .unwrap_or_else(|| CookieJar::new(Vec::<Cookie>::new()))
    }

    pub(super) fn keep_jar(&self, id: LoginId) {
        let Some(login) = self.login(id) else {
            return;
        };
        let name = jar_name(id);
        let kept = if login.is_over() {
            self.0.secrets.remove(&name)
        } else {
            self.0.secrets.write(&name, &login.jar().to_bytes())
        };
        if let Err(error) = kept {
            tracing::warn!(%error, "a sign-in is not kept");
        }
    }

    pub(super) fn start_minding(&self, id: LoginId, login: Arc<Login>, renewal_age: Duration) {
        let first_renewal = Instant::now() + RENEW_EVERY.saturating_sub(renewal_age);
        let office = Arc::downgrade(&self.0);
        let minder = tokio::spawn(mind(office, id, login.clone(), first_renewal));
        let minded = Minded {
            login,
            _minder: Minder(minder.abort_handle()),
        };
        self.desk().logins.insert(id, minded);
    }

    fn sign_in_changed(&self, id: LoginId, has_ended: bool) {
        self.keep_jar(id);
        self.publish();
        if has_ended {
            let view = self.0.view.borrow().clone();
            if let Some(account) = view.active().filter(|account| account.login == id) {
                let _ = self.0.news.send(AccountNews::SignInEnded(account.clone()));
            }
        }
    }

    pub(super) async fn check_tier(&self, lasts: Duration) -> Result<(), StoreError> {
        let Some(account) = self.listening() else {
            return Ok(());
        };
        let kept = self.0.store.accounts().await?.accounts;
        let record = kept.into_iter().find(|record| record.id == account);
        let session = self.session_of(account);
        let (Some(record), Some(session)) = (record, session) else {
            return Ok(());
        };
        if record.tier_age < lasts {
            return Ok(());
        }
        match self.0.tube.tier_of(&session).await {
            Ok(tier) => {
                self.0.store.set_tier(account, tier);
                self.use_tier(account, tier);
            }
            Err(error) => tracing::warn!(%error, "the kind of account is not known"),
        }
        Ok(())
    }

    fn use_tier(&self, account: AccountId, tier: serenade_core::account::Tier) {
        let is_active = {
            let mut desk = self.desk();
            let mut records = desk.records.iter_mut();
            if let Some(record) = records.find(|record| record.id == account) {
                record.tier = tier;
            }
            desk.active == Some(account)
        };
        if is_active {
            self.0.tube.use_session(self.session_of(account));
        }
        self.publish();
    }
}

async fn mind(office: Weak<Office>, id: LoginId, login: Arc<Login>, first_renewal: Instant) {
    let mut changes = login.watch();
    let mut was_over = login.is_over();
    let mut renewals = interval_at(first_renewal, RENEW_EVERY);
    renewals.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
                let is_over = changes.borrow().is_over;
                if is_over == was_over {
                    sleep(GATHER_CHANGES).await;
                }
                changes.mark_unchanged();
                let Some(office) = office.upgrade() else {
                    return;
                };
                Accounts(office).sign_in_changed(id, is_over && !was_over);
                was_over = is_over;
            }
            _ = renewals.tick() => {
                if login.is_over() || login.is_lent() {
                    continue;
                }
                let Some(office) = office.upgrade() else {
                    return;
                };
                match office.tube.renew(&login).await {
                    Ok(()) => office.store.set_renewed(id),
                    Err(error) => tracing::warn!(%error, "a sign-in was not renewed"),
                }
            }
        }
    }
}

async fn watch_tiers(office: Weak<Office>) {
    let mut is_doubtful = false;
    loop {
        let Some(open) = office.upgrade() else {
            return;
        };
        let tube = open.tube.clone();
        let lasts = if is_doubtful {
            DOUBTED_TIER_LASTS
        } else {
            TIER_LASTS
        };
        if let Err(error) = Accounts(open).check_tier(lasts).await {
            tracing::warn!(%error, "the kind of account was not looked up");
        }
        is_doubtful = tokio::select! {
            () = tube.tier_doubted() => true,
            () = sleep(LOOK_AT_TIERS_EVERY) => false,
        };
    }
}

async fn keep_solver(office: Weak<Office>, mut view: tokio::sync::watch::Receiver<AccountsView>) {
    while view.wait_for(AccountsView::needs_solver).await.is_ok() {
        let Some(open) = office.upgrade() else {
            return;
        };
        let (solver, files) = (open.solver.clone(), open.tube.rules().solver.clone());
        drop(open);
        let wait = match solver.look(&files).await {
            Ok(()) => LOOK_AT_PLAYER_EVERY,
            Err(error) => {
                tracing::warn!(%error, "the solver is not ready");
                TRY_PLAYER_AGAIN
            }
        };
        sleep(wait).await;
    }
}
