use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use clap::Args;
use minisign::{KeyAlgorithm, KeyPair};
use serenade_core::{Version, brand};
use serenade_services::update::{Installer, signed_as};

use crate::{
    Failure,
    package::{installer_of, ready},
    release::{LIST, LIST_SIGNATURE, list_of},
    signing::signature,
};

#[derive(Args)]
pub struct Wishes {
    /// The version that a rehearsal can update to
    #[arg(default_value = "1.0.0")]
    version: Version,
    /// Folder with the installer
    #[arg(long)]
    folder: Option<PathBuf>,
}

/// Stands in for the project's releases on GitHub, with a key that nobody keeps.
pub struct UpdateServer {
    address: SocketAddr,
    key: String,
    is_damaged: Arc<AtomicBool>,
}

struct Files {
    answers: HashMap<String, Vec<u8>>,
    installer: String,
    is_damaged: Arc<AtomicBool>,
}

pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let folder = wishes.folder.clone().unwrap_or_else(ready);
    let server = UpdateServer::start(&folder, wishes.version)?;
    println!("Start a rehearsal of an older version with these variables:");
    for (name, value) in server.variables() {
        println!("$env:{name} = '{value}'");
    }
    println!("Ctrl+C ends the server.");
    loop {
        thread::park();
    }
}

impl UpdateServer {
    pub fn start(folder: &Path, version: Version) -> Result<Self, Failure> {
        let name = installer_of(version);
        let installer = folder.join(&name);
        let list = list_of(version, Installer::of(&installer)?)?;
        let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)?;
        let signature = signature(&list, &signed_as(version), &pair.sk)?;
        let host = brand::REPOSITORY.trim_start_matches("https:/");
        let place = |file: &str| format!("{host}/releases/{file}");
        let installer_place = place(&format!("download/v{version}/{name}"));
        let is_damaged = Arc::new(AtomicBool::new(false));
        let files = Arc::new(Files {
            answers: HashMap::from([
                (place(&format!("latest/download/{LIST}")), list.into_bytes()),
                (
                    place(&format!("latest/download/{LIST_SIGNATURE}")),
                    signature.into_bytes(),
                ),
                (installer_place.clone(), fs::read(&installer)?),
            ]),
            installer: installer_place,
            is_damaged: is_damaged.clone(),
        });
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        thread::spawn(move || {
            for caller in listener.incoming().map_while(Result::ok) {
                let files = files.clone();
                thread::spawn(move || files.answer(caller));
            }
        });
        let key = pair.pk.to_box()?.into_string();
        let key = key.lines().last().unwrap_or_default().to_owned();
        Ok(Self {
            address,
            key,
            is_damaged,
        })
    }

    pub fn damage_installer(&self, is_damaged: bool) {
        self.is_damaged.store(is_damaged, Ordering::Relaxed);
    }

    pub fn tell(&self, app: &mut Command) {
        app.envs(self.variables());
    }

    fn variables(&self) -> [(&'static str, String); 2] {
        [
            ("SERENADE_UPDATE_FROM", self.address.to_string()),
            ("SERENADE_UPDATE_KEY", self.key.clone()),
        ]
    }
}

impl Files {
    fn answer(&self, mut caller: TcpStream) -> std::io::Result<()> {
        let mut lines = BufReader::new(caller.try_clone()?).lines();
        let request = lines.next().transpose()?.unwrap_or_default();
        for line in lines {
            if line?.is_empty() {
                break;
            }
        }
        let place = request.split(' ').nth(1).unwrap_or_default();
        let (status, mut body) = match self.answers.get(place) {
            Some(body) => ("200 OK", body.clone()),
            None => ("404 Not Found", Vec::new()),
        };
        if place == self.installer
            && self.is_damaged.load(Ordering::Relaxed)
            && let Some(last) = body.last_mut()
        {
            *last ^= 1;
        }
        write!(
            caller,
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )?;
        caller.write_all(&body)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use serenade_net::Net;
    use serenade_services::{Cause, Keys, UpdateError, Updates};
    use tempfile::TempDir;

    use super::*;

    #[tokio::test]
    async fn the_app_takes_an_update_from_it_but_no_damaged_one() {
        let (release, kept) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let version = "99.0.0".parse().unwrap();
        fs::write(release.path().join(installer_of(version)), "installer").unwrap();
        let server = UpdateServer::start(release.path(), version).unwrap();
        let key = format!("untrusted comment: test\n{}", server.key);
        let keys = Keys::read("", &key, "").unwrap();
        let net = Net::with_stand_in(server.address).unwrap();
        let updates = Updates::new(net, kept.path().to_owned(), keys);

        let update = updates.look(Cause::Asked, SystemTime::now()).await;
        let update = update.unwrap().unwrap();
        assert_eq!(update.version, version);
        server.damage_installer(true);
        let damaged = updates.fetch(&update).await;
        assert!(matches!(damaged, Err(UpdateError::Damaged)));
        server.damage_installer(false);
        let installer = updates.fetch(&update).await.unwrap();
        assert_eq!(fs::read(installer).unwrap(), b"installer");
    }
}
