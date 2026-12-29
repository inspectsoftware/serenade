use std::{fs, path::PathBuf, process::Command};

use clap::Args;
use serenade_core::{Version, brand};
use serenade_services::update::{Installer, Latest, SCHEMA, signed_as};
use tempfile::TempDir;

use crate::{
    Failure,
    package::installer_of,
    signing::{Paper, Password},
};

pub const LIST: &str = "latest.json";
pub const LIST_SIGNATURE: &str = "latest.json.minisig";
const GITHUB: &str = "https://github.com/";
const WORKFLOW: &str = ".github/workflows/release.yml";

#[derive(Args)]
pub struct Draft {
    /// The tag of the draft on GitHub, such as v1.0.0
    tag: String,
    /// The private key, `serenade-release.key` or `serenade-spare.key`
    #[arg(long)]
    key: PathBuf,
    #[command(flatten)]
    password: Password,
}

/// Signs the installer that GitHub built. A stolen account cannot do that, because the key is only
/// on the maintainer's PC.
pub fn sign(draft: &Draft) -> Result<(), Failure> {
    let tag = &draft.tag;
    let version = tag.strip_prefix('v').ok_or("the tag has to begin with v")?;
    let version: Version = version.parse()?;
    let repository = repository()?;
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
        .args(["--source-ref", &format!("refs/tags/{tag}")]))?;
    let list = list_of(version, Installer::of(&installer)?)?;
    let paper = Paper {
        text: &list,
        comment: signed_as(version),
        known: ["release", "spare"],
    };
    let files = [
        (LIST, list.clone()),
        (
            LIST_SIGNATURE,
            paper.sign_with(&draft.key, &draft.password)?,
        ),
    ];
    for (name, text) in files {
        let file = folder.path().join(name);
        fs::write(&file, text)?;
        gh(Command::new("gh")
            .args(["release", "upload", tag, "--repo", repository, "--clobber"])
            .arg(&file))?;
    }
    println!("{version} is signed. Read the draft once more and publish it:");
    println!("{}/releases", brand::REPOSITORY);
    Ok(())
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
