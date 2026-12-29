#![forbid(unsafe_code)]

mod access;
mod accounts;
mod app;
mod check;
mod explain;
mod fixtures;
mod helper;
mod icons;
mod licences;
mod measure;
mod package;
mod play;
mod probe;
mod rehearsal;
mod release;
mod signing;
mod soak;
mod update_server;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::{
    play::Songs,
    probe::Questions,
    signing::{NewKeys, Signing},
};

#[derive(Parser)]
#[command(about = "Tasks for working on Serenade")]
struct Arguments {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Formatting, lints, tests, licences and advisories
    Check,
    /// Records YouTube's answers for the tests, without anything personal
    Fixtures,
    /// Asks the real YouTube; needs a person at the keyboard to sign in
    Probe(Questions),
    /// Plays songs or a playlist, or goes on with the last queue
    Play(Songs),
    /// Measures the app's speed, memory and processor use, muted
    Measure(measure::Wishes),
    /// Reads every view the way a screen reader does, and walks through it with Tab
    Access(access::Wishes),
    /// Lets the app play for hours, muted, and writes down what it uses
    Soak(soak::Wishes),
    /// Draws the app's icon file from its picture
    Icons,
    /// Builds the installer, the portable zip and the symbols for crash reports
    Package(package::Wishes),
    /// Tells which lines of the source a crash report is about
    Explain(explain::Wishes),
    /// Installs, updates and uninstalls test versions that never touch a real copy
    Rehearse(rehearsal::Wishes),
    /// Serves a test version as an update, on this PC only
    ServeUpdate(update_server::Wishes),
    /// Makes the three signing keys; asks for a password for each
    Keys(NewKeys),
    /// Signs rules/rules.json for the fixes feed; asks for the password
    SignRules(Signing),
    /// Checks and signs the installer of a draft release; asks for the password
    SignRelease(release::Draft),
}

type Failure = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let outcome = match Arguments::parse().task {
        Task::Check => check::run(),
        Task::Fixtures => fixtures::record(),
        Task::Probe(questions) => probe::run(&questions),
        Task::Play(songs) => play::run(&songs),
        Task::Measure(wishes) => measure::run(&wishes),
        Task::Access(wishes) => access::run(&wishes),
        Task::Soak(wishes) => soak::run(&wishes),
        Task::Icons => icons::draw(),
        Task::Package(wishes) => package::run(&wishes),
        Task::Explain(wishes) => explain::run(&wishes),
        Task::Rehearse(wishes) => rehearsal::run(&wishes),
        Task::ServeUpdate(wishes) => update_server::run(&wishes),
        Task::Keys(wanted) => signing::make_keys(&wanted),
        Task::SignRules(signing) => signing::sign_rules(&signing),
        Task::SignRelease(draft) => release::sign(&draft),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("failed: {error}");
            ExitCode::FAILURE
        }
    }
}
