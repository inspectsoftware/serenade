use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serenade_core::{
    Cookie, brand,
    helper::{FromHelper, PROTOCOL, ToHelper, from_line, to_line},
};

use crate::Failure;

pub struct Helper {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

pub fn build_beside_this_tool() -> Result<PathBuf, Failure> {
    let program = std::env::current_exe()?.with_file_name("serenade-web.exe");
    let mut build = Command::new("cargo");
    build.args(["build", "--quiet", "--package", "serenade-web"]);
    if program.parent().is_some_and(|it| it.ends_with("release")) {
        build.arg("--release");
    }
    if build.status()?.success() {
        Ok(program)
    } else {
        Err("serenade-web did not build".into())
    }
}

impl Helper {
    pub fn start(data: &Path) -> Result<Self, Failure> {
        let mut process = Command::new(build_beside_this_tool()?)
            .arg(data)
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
                _ => {}
            }
        };
        self.quit()?;
        cookies
    }

    pub fn quit(mut self) -> Result<(), Failure> {
        self.tell(&ToHelper::Quit)?;
        self.process.wait()?;
        Ok(())
    }

    pub fn tell(&mut self, message: &ToHelper) -> Result<(), Failure> {
        self.input.write_all(to_line(message).as_bytes())?;
        Ok(self.input.flush()?)
    }

    pub fn hear(&mut self) -> Result<FromHelper, Failure> {
        let mut line = String::new();
        match self.output.read_line(&mut line)? {
            0 => Err("the helper ended early".into()),
            _ => Ok(from_line(&line)?),
        }
    }
}
