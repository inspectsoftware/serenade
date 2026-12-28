use std::sync::Arc;

use serenade_net::{Answer, Call, NetError};

use super::{Tube, user_agent};
use crate::{Login, Session, TubeError};

const RENEWAL: &str = "https://accounts.youtube.com/RotateCookies";
const RENEWAL_ORIGIN: &str = "https://accounts.youtube.com";
const RENEWAL_BODY: &str = r#"[000,"-0000000000000000000"]"#;
const UNAUTHORIZED: u16 = 401;
const SIGNED_OUT: &str = r#""logged_in","value":"0""#;
const ANSWER_START: usize = 16 << 10;

impl Tube {
    /// Sends a request with the account's cookies. When YouTube no longer accepts them they
    /// are renewed once; if that does not help either, the sign-in is over.
    pub(crate) async fn send_as(&self, session: &Session, call: Call) -> Result<Answer, TubeError> {
        let login = session.login();
        if login.is_over() {
            return Err(TubeError::Expired);
        }
        let used = login.jar();
        match self.send_signed(session, call.clone()).await {
            Err(TubeError::Expired) => {}
            answer => return answer,
        }
        if Arc::ptr_eq(&used, &login.jar()) {
            self.renew(login).await?;
        }
        let answer = self.send_signed(session, call).await;
        if matches!(answer, Err(TubeError::Expired)) && !login.is_lent() {
            login.end();
        }
        answer
    }

    /// Fetches fresh cookies for a sign-in, as an open YouTube tab does.
    pub async fn renew(&self, login: &Login) -> Result<(), TubeError> {
        let before = login.jar();
        let _turn = login.wait_for_renewal().await;
        if login.is_over() || login.is_lent() {
            return Err(TubeError::Expired);
        }
        if !Arc::ptr_eq(&before, &login.jar()) {
            return Ok(());
        }
        let url = RENEWAL.parse().expect("the address is fixed");
        let call = Call::post_text(url, RENEWAL_BODY)
            .secret_header("cookie", &before.header_for("accounts.youtube.com"))?
            .header("origin", RENEWAL_ORIGIN)?
            .header("user-agent", user_agent(self.rules().catalogue_client()))?;
        match self.net.send(call).await {
            Ok(answer) => {
                login.take_cookies("accounts.youtube.com", &answer, self.net.now());
                Ok(())
            }
            Err(NetError::Status(UNAUTHORIZED)) => {
                login.end();
                Err(TubeError::Expired)
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn send_signed(&self, session: &Session, call: Call) -> Result<Answer, TubeError> {
        let host = call.url().host_str().unwrap_or_default().to_owned();
        let call = session
            .sign(call, self.net.now())?
            .header("user-agent", user_agent(self.rules().catalogue_client()))?;
        let answer = match self.net.send(call).await {
            Err(NetError::Status(UNAUTHORIZED)) => return Err(TubeError::Expired),
            answer => answer?,
        };
        if is_signed_out(&answer.body) {
            return Err(TubeError::Expired);
        }
        session.login().take_cookies(&host, &answer, self.net.now());
        Ok(answer)
    }
}

fn is_signed_out(body: &[u8]) -> bool {
    let start = &body[..body.len().min(ANSWER_START)];
    let text = String::from_utf8_lossy(start);
    text.replace([' ', '\n'], "").contains(SIGNED_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_says_that_it_is_for_a_guest() {
        let answer = |value: &str| {
            format!(
                r#"{{"responseContext":{{"params":[{{"key": "logged_in", "value": "{value}"}}]}}}}"#
            )
        };
        assert!(is_signed_out(answer("0").as_bytes()));
        assert!(!is_signed_out(answer("1").as_bytes()));
        assert!(!is_signed_out(b""));
    }
}
