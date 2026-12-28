use std::{path::Path, time::Instant};

use serenade_core::{
    VideoId,
    helper::{Consent, Doing, FromHelper, PlayerNews, PlayerReport, ToHelper},
    stream::LoadId,
};

use crate::{Failure, helper::Helper};

const SONGS: [&str; 2] = [super::TEST_SONG, "lYBUbBu4W08"];
const LONG_ENOUGH_MS: u64 = 3_000;

pub fn ask(data: &Path) -> Result<(), Failure> {
    let mut helper = Helper::start(data)?;
    for (song, load) in SONGS.into_iter().zip(1..) {
        let load = LoadId(load);
        helper.tell(&ToHelper::Load {
            load,
            song: VideoId::parse(song).ok_or("the test song has a wrong id")?,
            start_ms: 0,
            plays: true,
            volume: 0,
            consent_title: "Answer YouTube's question to go on".to_owned(),
        })?;
        listen(&mut helper, load)?;
    }
    helper.quit()
}

fn listen(helper: &mut Helper, wanted: LoadId) -> Result<(), Failure> {
    let started = Instant::now();
    let after = |what: &str| println!("backup: {:5.1} s {what}", started.elapsed().as_secs_f32());
    let mut has_sound = false;
    let mut has_ad = false;
    loop {
        match helper.hear()? {
            FromHelper::MissingWebview => return Err("the WebView2 runtime is missing".into()),
            FromHelper::Consent(Consent::Asked) => after("YouTube asks its question"),
            FromHelper::Consent(Consent::Closed) => return Err("the question was closed".into()),
            FromHelper::Player(PlayerNews { load, report }) if load == wanted => match report {
                PlayerReport::Sound {
                    doing: Doing::Playing,
                    at_ms,
                    ..
                } => {
                    if !has_sound {
                        after("the song plays");
                    }
                    has_sound = true;
                    if at_ms > LONG_ENOUGH_MS {
                        return Ok(());
                    }
                }
                PlayerReport::Ad { .. } if !has_ad => {
                    has_ad = true;
                    after("an ad plays first");
                }
                PlayerReport::Refused { status, reason } => {
                    return Err(format!("it does not play: {status} {reason}").into());
                }
                _ => {}
            },
            _ => {}
        }
    }
}
