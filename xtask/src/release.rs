use std::{
    fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serenade_core::{Version, brand};
use serenade_services::update::{Installer, Latest, SCHEMA, signed_as};
use tempfile::TempDir;

use crate::{
    Failure,
    app::answer,
    package::installer_of,
    signing::{Seal, Signing, git},
};

pub const LIST: &str = "latest.json";
pub const LIST_SIGNATURE: &str = "latest.json.minisig";
const GITHUB: &str = "https://github.com/";
const WORKFLOW: &str = ".github/workflows/release.yml";
const WORKFLOW_NAME: &str = "release.yml";
const STARTS_WITHIN: Duration = Duration::from_mins(2);
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(20);

/// GitHub's build of one commit, as `gh run list` tells about it.
#[derive(Deserialize)]
struct Build {
    status: String,
    conclusion: String,
    url: String,
}

/// Signs and publishes the installer that GitHub built from the newest commit here. A stolen
/// account cannot do that, because the key is only on the maintainer's PC.
pub fn publish(signing: &Signing) -> Result<(), Failure> {
    let version = Version::own();
    let tag = format!("v{version}");
    let tag = tag.as_str();
    let repository = repository()?;
    if !git(&["ls-remote", "--tags", "origin", tag])?.is_empty() {
        return Err(format!("{version} is public already; raise the version first").into());
    }
    let commit = git(&["rev-parse", "HEAD"])?;
    let seal = Seal::open(signing, ["release", "spare"])?;
    wait_for_build(&commit, repository)?;

    let folder = TempDir::new()?;
    let installer = folder.path().join(installer_of(version));
    gh(Command::new("gh")
        .args(["release", "download", tag, "--repo", repository])
        .args(["--pattern", &installer_of(version)])
        .arg("--dir")
        .arg(folder.path()))?;
    gh(Command::new("gh")
        .args(["attestation", "verify"])
        .arg(&installer)
        .args(["--repo", repository])
        .args(["--signer-workflow", &format!("{repository}/{WORKFLOW}")])
        .args(["--source-digest", &commit])
        .arg("--deny-self-hosted-runners"))?;
    let list = list_of(version, Installer::of(&installer)?)?;
    let signature = seal.sign(&list, &signed_as(version))?;
    for (name, text) in [(LIST, list), (LIST_SIGNATURE, signature)] {
        let file = folder.path().join(name);
        fs::write(&file, text)?;
        gh(Command::new("gh")
            .args(["release", "upload", tag, "--repo", repository, "--clobber"])
            .arg(&file))?;
    }
    gh(Command::new("gh")
        .args(["release", "edit", tag, "--repo", repository])
        .args(["--draft=false", "--latest"]))?;
    println!(
        "{version} is public. Every copy gets it within a day and installs it at its next start"
    );
    Ok(())
}

fn wait_for_build(commit: &str, repository: &str) -> Result<(), Failure> {
    let start = Instant::now();
    let mut is_told = false;
    loop {
        match build_of(commit, repository)? {
            Some(build) if build.status == "completed" => {
                return match build.conclusion.as_str() {
                    "success" => Ok(()),
                    other => {
                        Err(format!("GitHub's build ended with {other}: {}", build.url).into())
                    }
                };
            }
            Some(build) if !is_told => {
                println!("waiting for GitHub, about half an hour: {}", build.url);
                is_told = true;
            }
            None if start.elapsed() > STARTS_WITHIN => {
                return Err("GitHub does not build the newest commit here; push it first".into());
            }
            _ => {}
        }
        thread::sleep(LOOK_AGAIN_AFTER);
    }
}

fn build_of(commit: &str, repository: &str) -> Result<Option<Build>, Failure> {
    let told = answer(
        Command::new("gh")
            .args(["run", "list", "--repo", repository])
            .args(["--workflow", WORKFLOW_NAME, "--commit", commit])
            .args(["--limit", "1", "--json", "status,conclusion,url"]),
    )?;
    let builds: Vec<Build> = serde_json::from_str(&told)?;
    Ok(builds.into_iter().next())
}

pub fn list_of(version: Version, installer: Installer) -> Result<String, Failure> {
    let latest = Latest {
        schema: SCHEMA,
        version,
        installers: vec![installer],
    };
    let text = format!("{}\n", serde_json::to_string_pretty(&latest)?);
    Latest::read(&text)?;
    Ok(text)
}

fn repository() -> Result<&'static str, Failure> {
    let name = brand::REPOSITORY.strip_prefix(GITHUB);
    name.ok_or_else(|| "the repository is not at GitHub".into())
}

fn gh(command: &mut Command) -> Result<(), Failure> {
    if command.status()?.success() {
        Ok(())
    } else {
        Err("GitHub's tool did not do that".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_can_read_the_list_of_a_release() {
        let folder = TempDir::new().unwrap();
        let version = "1.2.3".parse().unwrap();
        let file = folder.path().join(installer_of(version));
        fs::write(&file, "installer").unwrap();
        let installer = Installer::of(&file).unwrap();
        let list = list_of(version, installer.clone()).unwrap();
        let read = Latest::read(&list).unwrap();
        assert_eq!((read.version, read.installers), (version, vec![installer]));
        assert_eq!(repository().unwrap().split('/').count(), 2);
    }
}
