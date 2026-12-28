use std::{
    io,
    process::{Command, Output, Stdio},
    thread,
    time::Instant,
};

use crate::Failure;

struct Step {
    name: &'static str,
    arguments: &'static [&'static str],
    install: Option<&'static str>,
}

const FORMAT: Step = Step {
    name: "format",
    arguments: &["fmt", "--all", "--check"],
    install: None,
};
const LICENCES: Step = Step {
    name: "licences and advisories",
    arguments: &["deny", "--log-level", "error", "check"],
    install: Some("cargo install cargo-deny --version 0.22.3 --locked"),
};
const LINTS: Step = Step {
    name: "lints",
    arguments: &[
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--",
        "-D",
        "warnings",
    ],
    install: None,
};
const TESTS: Step = Step {
    name: "tests",
    arguments: &[
        "nextest",
        "run",
        "--workspace",
        "--all-features",
        "--cargo-quiet",
    ],
    install: Some("cargo install cargo-nextest --version 0.9.154 --locked"),
};

pub fn run() -> Result<(), Failure> {
    let quick = thread::spawn(|| [FORMAT, LICENCES].map(perform));
    let compiled = [LINTS, TESTS].map(perform);
    let quick = quick.join().map_err(|_| "a check crashed")?;
    let failed: Vec<_> = quick.into_iter().chain(compiled).flatten().collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join(", ").into())
    }
}

fn perform(step: Step) -> Option<&'static str> {
    let started = Instant::now();
    let outcome = Command::new("cargo")
        .args(step.arguments)
        .stdin(Stdio::null())
        .output();
    let passed = report(&step, &outcome);
    let verdict = if passed { "ok" } else { "FAILED" };
    println!(
        "{verdict:6} {} ({:.1} s)",
        step.name,
        started.elapsed().as_secs_f32()
    );
    (!passed).then_some(step.name)
}

fn report(step: &Step, outcome: &io::Result<Output>) -> bool {
    match outcome {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            print!("{}", String::from_utf8_lossy(&output.stdout));
            let errors = String::from_utf8_lossy(&output.stderr);
            eprint!("{errors}");
            if let (true, Some(install)) = (errors.contains("no such command"), step.install) {
                println!("missing tool, install it with: {install}");
            }
            false
        }
        Err(error) => {
            eprintln!("cargo did not start: {error}");
            false
        }
    }
}
