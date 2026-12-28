#![forbid(unsafe_code)]

mod check;
mod fixtures;
mod helper;
mod probe;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::probe::Question;

#[derive(Parser)]
#[command(about = "Tasks for working on Osmia")]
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
    Probe {
        #[arg(required = true)]
        questions: Vec<Question>,
    },
}

type Failure = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let outcome = match Arguments::parse().task {
        Task::Check => check::run(),
        Task::Fixtures => fixtures::record(),
        Task::Probe { questions } => probe::run(&questions),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("failed: {error}");
            ExitCode::FAILURE
        }
    }
}
