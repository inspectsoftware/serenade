use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

use serenade_core::Cookie;
use serenade_net::Answer;
use tokio::sync::{Mutex, MutexGuard, watch};

use super::CookieJar;

#[derive(Clone, Debug)]
pub struct LoginState {
    pub jar: Arc<CookieJar>,
    pub is_over: bool,
}

/// One sign-in at Google. Its channels share its cookies, and only one program at a time
/// may renew them: this app, or the helper while a [`Loan`] is out.
#[derive(Debug)]
pub struct Login {
    state: watch::Sender<LoginState>,
    renewal: Mutex<()>,
    is_lent: AtomicBool,
}

pub struct Loan(Arc<Login>);

impl Login {
    pub fn new(jar: CookieJar) -> Arc<Self> {
        let is_over = !jar.is_signed_in();
        Arc::new(Self {
            state: watch::Sender::new(LoginState {
                jar: Arc::new(jar),
                is_over,
            }),
            renewal: Mutex::default(),
            is_lent: AtomicBool::new(false),
        })
    }

    pub fn jar(&self) -> Arc<CookieJar> {
        self.state.borrow().jar.clone()
    }

    pub fn is_over(&self) -> bool {
        self.state.borrow().is_over
    }

    pub fn is_lent(&self) -> bool {
        self.is_lent.load(Ordering::Acquire)
    }

    pub fn watch(&self) -> watch::Receiver<LoginState> {
        self.state.subscribe()
    }

    pub fn replace(&self, jar: CookieJar) {
        self.state.send_if_modified(|state| {
            let is_over = !jar.is_signed_in();
            let changes = *state.jar != jar || state.is_over != is_over;
            if changes {
                state.jar = Arc::new(jar);
                state.is_over = is_over;
            }
            changes
        });
    }

    pub fn lend(self: &Arc<Self>) -> Option<Loan> {
        let _not_renewing = self.renewal.try_lock().ok()?;
        if self.is_over() || self.is_lent.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Loan(self.clone()))
    }

    pub(crate) fn end(&self) {
        self.state
            .send_if_modified(|state| !std::mem::replace(&mut state.is_over, true));
    }

    pub(crate) async fn wait_for_renewal(&self) -> MutexGuard<'_, ()> {
        self.renewal.lock().await
    }

    pub(crate) fn take_cookies(&self, host: &str, answer: &Answer, now: SystemTime) {
        let mut lines = answer.headers.get_all("set-cookie").iter().peekable();
        if lines.peek().is_none() {
            return;
        }
        self.state.send_if_modified(|state| {
            let mut jar = CookieJar::clone(&state.jar);
            for line in lines.filter_map(|line| line.to_str().ok()) {
                jar.take(host, line, now);
            }
            let changes = jar != *state.jar;
            if changes {
                state.jar = Arc::new(jar);
            }
            changes
        });
    }
}

impl Loan {
    pub fn cookies(&self) -> Vec<Cookie> {
        self.0.jar().cookies().to_vec()
    }

    pub fn give_back(&self, cookies: Vec<Cookie>) {
        let jar = CookieJar::new(cookies);
        if jar.is_signed_in() {
            self.0.replace(jar);
        }
    }
}

impl Drop for Loan {
    fn drop(&mut self) {
        self.0.is_lent.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::Token;

    use super::*;

    fn jar(value: &str) -> CookieJar {
        CookieJar::new(vec![Cookie {
            name: "SAPISID".into(),
            value: Token::new(value),
            domain: ".youtube.com".into(),
            path: "/".into(),
        }])
    }

    #[test]
    fn a_login_is_lent_to_one_at_a_time() {
        let login = Login::new(jar("one"));
        let loan = login.lend().unwrap();
        assert!(login.lend().is_none());
        loan.give_back(jar("two").cookies().to_vec());
        loan.give_back(Vec::new());
        assert_eq!(*login.jar(), jar("two"));
        drop(loan);
        assert!(login.lend().is_some());
    }

    #[test]
    fn a_login_that_is_over_comes_back_with_new_cookies() {
        let login = Login::new(jar("one"));
        let mut news = login.watch();
        login.end();
        assert!(news.has_changed().unwrap() && news.borrow_and_update().is_over);
        login.end();
        assert!(!news.has_changed().unwrap());
        assert!(login.lend().is_none());
        login.replace(jar("two"));
        assert!(!login.is_over());
    }

    #[test]
    fn an_empty_jar_is_over_from_the_start() {
        assert!(Login::new(CookieJar::new(Vec::new())).is_over());
    }
}
