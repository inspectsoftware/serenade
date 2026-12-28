mod keeper;

use std::{
    borrow::Cow,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use rquickjs::{CatchResultExt, Context, Ctx, Runtime, context::EvalOptions};
use serde_json::{Value, json};
use serenade_core::Token;
use serenade_net::{Call, Net};
use tokio::sync::oneshot;
use url::Url;

pub use self::keeper::{SolverKeeper, SolverState};
use crate::TubeError;

const VERSION: &str = "0.9.0";
const LIBRARY: &str = include_str!("../../../../assets/solver/yt.solver.lib.min.js");
const CORE: &str = include_str!("../../../../assets/solver/yt.solver.core.min.js");
const BEFORE_LIBRARY: &str = "globalThis.structuredClone ??= (x) => JSON.parse(JSON.stringify(x));";
const AFTER_LIBRARY: &str = "globalThis.require = (name) => (lib?.lib ?? lib)[name];";
const RUN: &str = "JSON.stringify(jsc.default(JSON.parse(input)))";

const THREAD_STACK: usize = 64 << 20;
const SCRIPT_STACK: usize = 48 << 20;
const MEMORY_LIMIT: usize = 256 << 20;
const TIME_LIMIT: Duration = Duration::from_secs(30);

const VERSION_PAGE: &str = "https://www.youtube.com/iframe_api";
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum SolverError {
    #[error("the solver stopped: {0}")]
    Script(String),
    #[error("the solver found no answer")]
    NoAnswer,
}

pub struct PlayerScript {
    pub version: String,
    pub signature_timestamp: u32,
    source: String,
}

/// The two files that find the answers in YouTube's player script.
pub struct Scripts {
    pub version: String,
    library: Cow<'static, str>,
    core: Cow<'static, str>,
}

#[derive(Clone)]
pub struct Solver {
    pub version: String,
    pub signature_timestamp: u32,
    prepared: Arc<str>,
    scripts: Arc<Scripts>,
}

#[derive(Clone, Debug, Default)]
pub struct Challenges {
    pub n: Option<Token>,
    pub signature: Option<Token>,
}

impl PlayerScript {
    pub async fn newest_version(net: &Net) -> Result<String, TubeError> {
        let page = net.send(Call::get(address(VERSION_PAGE))).await?;
        let version = find_version(page.text()?);
        version
            .map(str::to_owned)
            .ok_or(TubeError::Changed("the player version is missing"))
    }

    pub async fn fetch(net: &Net, version: String) -> Result<Self, TubeError> {
        let script =
            format!("https://www.youtube.com/s/player/{version}/player_ias.vflset/en_US/base.js");
        let source = net
            .send(Call::get(address(&script)).timeout(SCRIPT_TIMEOUT))
            .await?
            .text()?
            .to_owned();
        let signature_timestamp = find_timestamp(&source)
            .ok_or(TubeError::Changed("the player script has no timestamp"))?;
        Ok(Self {
            version,
            signature_timestamp,
            source,
        })
    }
}

impl Scripts {
    pub fn built_in() -> Arc<Self> {
        Arc::new(Self {
            version: VERSION.to_owned(),
            library: LIBRARY.into(),
            core: CORE.into(),
        })
    }
}

impl Solver {
    pub async fn prepare(script: PlayerScript, scripts: Arc<Scripts>) -> Result<Self, TubeError> {
        let input = json!({
            "type": "player",
            "player": script.source,
            "requests": [],
            "output_preprocessed": true,
        });
        let output = run(input, scripts.clone()).await?;
        let prepared = output["preprocessed_player"]
            .as_str()
            .ok_or(SolverError::NoAnswer)?;
        Ok(Self {
            version: script.version,
            signature_timestamp: script.signature_timestamp,
            prepared: prepared.into(),
            scripts,
        })
    }

    pub async fn solve(&self, locked: Challenges) -> Result<Challenges, TubeError> {
        let requests: Vec<Value> = [("n", &locked.n), ("sig", &locked.signature)]
            .into_iter()
            .filter_map(|(kind, challenge)| {
                let challenge = challenge.as_ref()?.expose();
                Some(json!({"type": kind, "challenges": [challenge]}))
            })
            .collect();
        if requests.is_empty() {
            return Ok(Challenges::default());
        }
        let input = json!({
            "type": "preprocessed",
            "preprocessed_player": &*self.prepared,
            "requests": requests,
        });
        let output = run(input, self.scripts.clone()).await?;
        let mut answers = output["responses"].as_array().into_iter().flatten();
        let mut open = |challenge: Option<Token>| match challenge {
            Some(challenge) => answer_to(answers.next(), &challenge).map(Some),
            None => Ok(None),
        };
        Ok(Challenges {
            n: open(locked.n)?,
            signature: open(locked.signature)?,
        })
    }
}

fn answer_to(response: Option<&Value>, challenge: &Token) -> Result<Token, SolverError> {
    response
        .and_then(|response| response["data"][challenge.expose()].as_str())
        .filter(|answer| !answer.is_empty() && *answer != challenge.expose())
        .map(Token::new)
        .ok_or(SolverError::NoAnswer)
}

async fn run(input: Value, scripts: Arc<Scripts>) -> Result<Value, SolverError> {
    let (done, result) = oneshot::channel();
    thread::Builder::new()
        .name("solver".to_owned())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let _ = done.send(run_here(&input, &scripts));
        })
        .map_err(|error| SolverError::Script(error.to_string()))?;
    result.await.unwrap_or(Err(SolverError::NoAnswer))
}

fn run_here(input: &Value, scripts: &Scripts) -> Result<Value, SolverError> {
    let failed = |error: rquickjs::Error| SolverError::Script(error.to_string());
    let runtime = Runtime::new().map_err(failed)?;
    runtime.set_max_stack_size(SCRIPT_STACK);
    runtime.set_memory_limit(MEMORY_LIMIT);
    let started = Instant::now();
    runtime.set_interrupt_handler(Some(Box::new(move || started.elapsed() > TIME_LIMIT)));
    let context = Context::full(&runtime).map_err(failed)?;
    context.with(|ctx| {
        let (library, core) = (&scripts.library, &scripts.core);
        for part in [BEFORE_LIBRARY, library, AFTER_LIBRARY, core] {
            evaluate::<()>(&ctx, part)?;
        }
        ctx.globals()
            .set("input", input.to_string())
            .map_err(failed)?;
        let output: String = evaluate(&ctx, RUN)?;
        serde_json::from_str(&output).map_err(|_| SolverError::NoAnswer)
    })
}

fn evaluate<'js, T: rquickjs::FromJs<'js>>(ctx: &Ctx<'js>, code: &str) -> Result<T, SolverError> {
    let mut options = EvalOptions::default();
    options.strict = false;
    ctx.eval_with_options(code, options)
        .catch(ctx)
        .map_err(|error| SolverError::Script(first_line(&error.to_string())))
}

fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

fn address(url: &str) -> Url {
    Url::parse(url).expect("the player addresses are fixed")
}

fn find_version(page: &str) -> Option<&str> {
    let after = page
        .split_once("player\\/")
        .or_else(|| page.split_once("/player/"))?
        .1;
    let version = after.get(..8)?;
    version
        .bytes()
        .all(|b| b.is_ascii_hexdigit())
        .then_some(version)
}

fn find_timestamp(script: &str) -> Option<u32> {
    ["signatureTimestamp:", "sts:"].iter().find_map(|key| {
        let digits = script.split_once(key)?.1;
        let end = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        digits[..end].parse().ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_from_the_page() {
        let page = r"var scriptUrl = 'https:\/\/www.youtube.com\/s\/player\/4c4e7363\/www-widgetapi.vflset\/www-widgetapi.js';";
        assert_eq!(find_version(page), Some("4c4e7363"));
        assert_eq!(
            find_version("https://www.youtube.com/s/player/0123abcd/x.js"),
            Some("0123abcd")
        );
        assert_eq!(find_version(r"player\/..\/..\/"), None);
        assert_eq!(find_version(r"player\/4c4e"), None);
        assert_eq!(find_version(""), None);
    }

    #[test]
    fn the_timestamp_is_read_from_the_script() {
        assert_eq!(
            find_timestamp("x={a:1,signatureTimestamp:20732,b:2}"),
            Some(20732)
        );
        assert_eq!(find_timestamp("x={sts:20802}"), Some(20802));
        assert_eq!(find_timestamp("x={a:1}"), None);
    }

    #[test]
    fn an_unsolved_or_missing_answer_is_an_error() {
        let same = json!({"data": {"locked": "locked"}});
        assert!(answer_to(Some(&same), &Token::new("locked")).is_err());
        assert!(answer_to(Some(&json!({"type": "error"})), &Token::new("locked")).is_err());
        assert!(answer_to(None, &Token::new("locked")).is_err());
        let solved = json!({"data": {"locked": "free"}});
        assert_eq!(
            answer_to(Some(&solved), &Token::new("locked")).unwrap(),
            Token::new("free")
        );
    }

    #[tokio::test]
    async fn a_script_without_challenges_ends_with_an_error() {
        let script = PlayerScript {
            version: "00000000".into(),
            signature_timestamp: 1,
            source: "var nothing = 1;".into(),
        };
        let outcome = match Solver::prepare(script, Scripts::built_in()).await {
            Ok(solver) => {
                let n = Some(Token::new("locked"));
                solver
                    .solve(Challenges { n, signature: None })
                    .await
                    .map(|_| ())
            }
            Err(error) => Err(error),
        };
        assert!(matches!(outcome, Err(TubeError::Solver(_))));
    }

    #[test]
    fn a_script_that_never_ends_is_stopped() {
        let runtime = Runtime::new().unwrap();
        let started = Instant::now();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            started.elapsed() > Duration::from_millis(50)
        })));
        let context = Context::full(&runtime).unwrap();
        context.with(|ctx| assert!(evaluate::<()>(&ctx, "for (;;) {}").is_err()));
    }
}
