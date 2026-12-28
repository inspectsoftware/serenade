use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use osmia_core::{
    Cookie, brand,
    helper::{FromHelper, PROTOCOL, ToHelper, from_line, to_line},
};

use crate::Failure;

pub struct Helper {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Helper {
    pub fn start() -> Result<Self, Failure> {
        let built = Command::new("cargo")
            .args(["build", "--quiet", "--release", "--package", "osmia-web"])
            .status()?;
        if !built.success() {
            return Err("osmia-web did not build".into());
        }
        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target");
        let mut process = Command::new(target.join("release/osmia-web.exe"))
            .arg(target.join("probe"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = process.stdin.take().ok_or("the helper has no input")?;
        let output = process.stdout.take().ok_or("the helper has no output")?;
        let mut helper = Self {
            process,
            input,
            output: BufReader::new(output),
        };
        helper.tell(&ToHelper::Hello(PROTOCOL))?;
        match helper.hear()? {
            FromHelper::Hello(PROTOCOL) => Ok(helper),
            _ => Err("the helper speaks another version".into()),
        }
    }

    pub fn sign_in(mut self) -> Result<Vec<Cookie>, Failure> {
        self.tell(&ToHelper::SignIn {
            title: format!("{} - Sign in", brand::NAME),
        })?;
        let cookies = loop {
            match self.hear()? {
                FromHelper::SignedIn { cookies } => break Ok(cookies),
                FromHelper::SignInRefused => {
                    println!("Google refused the sign-in window (U1 fails)")
                }
                FromHelper::SignInClosed => break Err("the window was closed".into()),
                FromHelper::MissingWebview => break Err("the WebView2 runtime is missing".into()),
                FromHelper::Hello(_) => {}
            }
        };
        self.tell(&ToHelper::Quit)?;
        self.process.wait()?;
        cookies
    }

    fn tell(&mut self, message: &ToHelper) -> Result<(), Failure> {
        self.input.write_all(to_line(message).as_bytes())?;
        Ok(self.input.flush()?)
    }

    fn hear(&mut self) -> Result<FromHelper, Failure> {
        let mut line = String::new();
        match self.output.read_line(&mut line)? {
            0 => Err("the helper ended early".into()),
            _ => Ok(from_line(&line)?),
        }
    }
}
