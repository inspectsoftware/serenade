use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{self, Path, PathBuf},
    process::Command,
};

use clap::Args;
use minisign::{KeyAlgorithm, KeyPair, PublicKey, PublicKeyBox, SecretKey, SecretKeyBox};
use serenade_core::rules::Rules;
use serenade_services::feed::{check, signed_as};

use crate::{
    Failure,
    app::{answer, repository},
};

const KEYS: [(&str, &str); 3] = [
    ("fixes", "signs rules/rules.json"),
    ("release", "signs the list of the newest version"),
    (
        "spare",
        "replaces a lost or stolen key; keep it on another medium",
    ),
];
const RULES: &str = "rules/rules.json";
const SIGNATURE: &str = "rules/rules.json.minisig";
/// The setting of this copy of the repository that names the folder with the private keys.
const KEY_FOLDER: &str = "serenade.keys";

#[derive(Args)]
pub struct NewKeys {
    /// Folder outside the repository for the three private keys
    #[arg(long)]
    to: PathBuf,
    #[command(flatten)]
    password: Password,
}

#[derive(Args)]
pub struct Password {
    /// A file that holds the password, instead of typing it
    #[arg(long)]
    password_file: Option<PathBuf>,
}

impl Password {
    /// Nothing when it has to be typed.
    pub fn read(&self) -> Result<Option<String>, Failure> {
        let text = self.password_file.as_ref().map(fs::read_to_string);
        let text = text.transpose()?;
        Ok(text.map(|text| text.trim_end_matches(['\r', '\n']).to_owned()))
    }
}

#[derive(Args)]
pub struct Signing {
    /// The private key; without it the key is taken from the folder that `keys` filled
    #[arg(long)]
    key: Option<PathBuf>,
    #[command(flatten)]
    password: Password,
}

/// An opened private key that the app believes.
pub struct Seal(SecretKey);

pub fn make_keys(wanted: &NewKeys) -> Result<(), Failure> {
    fs::create_dir_all(&wanted.to)?;
    let (folder, repository) = (wanted.to.canonicalize()?, repository().canonicalize()?);
    if folder.starts_with(&repository) {
        return Err("the private keys must not lie inside the repository".into());
    }
    for (name, purpose) in KEYS {
        let public = public_key(name);
        let private = folder.join(private_name(name));
        if !fs::read_to_string(&public)?.trim().is_empty() {
            println!("{name}: exists already, nothing changed");
            continue;
        }
        println!("\n{name}: {purpose}");
        let (secret, shared) = new_pair(name, wanted.password.read()?)?;
        write_new(&private, &secret)?;
        fs::write(&public, shared)?;
        println!("private: {}", private.display());
        println!("public:  {}", public.display());
    }
    let folder = path::absolute(&wanted.to)?;
    let folder = folder.to_str().ok_or("the folder has an unusual name")?;
    git(&["config", "--local", KEY_FOLDER, folder])?;
    println!("\nCommit assets/keys. Never commit, upload or send the private keys.");
    Ok(())
}

pub fn sign_rules(signing: &Signing) -> Result<(), Failure> {
    let (rules_file, signature_file) = (repository().join(RULES), repository().join(SIGNATURE));
    let text = fs::read_to_string(&rules_file)?;
    let last = fs::read_to_string(&signature_file).ok();
    let rules = signable(&text, last.as_deref())?;
    let seal = Seal::open(signing, ["fixes", "spare"])?;
    fs::write(&signature_file, seal.sign(&text, &signed_as(&rules))?)?;
    println!("signed rules {}; commit both files, then:", rules.serial);
    println!("git push origin HEAD:rules");
    Ok(())
}

fn new_pair(name: &str, password: Option<String>) -> Result<(String, String), Failure> {
    let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, password)?;
    let comment = format!("Serenade {name} key, private");
    let secret = pair.sk.to_box(Some(&comment))?.into_string();
    let without_password = SecretKeyBox::from_string(&secret)?.into_secret_key(Some(String::new()));
    if without_password.is_ok() {
        return Err("a private key needs a password".into());
    }
    Ok((secret, pair.pk.to_box()?.into_string()))
}

impl Seal {
    /// Opens the first of the keys that may sign, or the chosen one.
    pub fn open(signing: &Signing, may_sign: [&str; 2]) -> Result<Self, Failure> {
        let key = match &signing.key {
            Some(key) => key.clone(),
            None => usual_key(may_sign[0])?,
        };
        let key =
            fs::read_to_string(&key).map_err(|error| format!("{}: {error}", key.display()))?;
        let known = may_sign.map(|name| fs::read_to_string(public_key(name)));
        let known: Vec<_> = known.into_iter().collect::<Result<_, _>>()?;
        Self::of(&key, signing.password.read()?, &known)
    }

    fn of(key: &str, password: Option<String>, known: &[String]) -> Result<Self, Failure> {
        let key = SecretKeyBox::from_string(key)?.into_secret_key(password)?;
        let own = PublicKey::from_secret_key(&key)?;
        let is_own = |text: &String| {
            let known = PublicKeyBox::from_string(text).and_then(PublicKeyBox::into_public_key);
            known.is_ok_and(|known| known == own)
        };
        if !known.iter().any(is_own) {
            return Err("the app does not believe this key here".into());
        }
        Ok(Self(key))
    }

    pub fn sign(&self, text: &str, comment: &str) -> Result<String, Failure> {
        signature(text, comment, &self.0)
    }
}

fn usual_key(name: &str) -> Result<PathBuf, Failure> {
    let folder = git(&["config", "--get", KEY_FOLDER])
        .map_err(|_| "say with --key where the private key is")?;
    Ok(Path::new(&folder).join(private_name(name)))
}

/// What git answers about this copy of the repository.
pub fn git(words: &[&str]) -> Result<String, Failure> {
    answer(Command::new("git").current_dir(repository()).args(words))
}

fn private_name(name: &str) -> String {
    format!("serenade-{name}.key")
}

pub fn signature(text: &str, comment: &str, key: &SecretKey) -> Result<String, Failure> {
    let signature = minisign::sign(None, key, text.as_bytes(), Some(comment), Some(comment))?;
    Ok(signature.into_string())
}

fn signable(text: &str, last_signature: Option<&str>) -> Result<Rules, Failure> {
    if text.contains('\r') {
        return Err("the rules have Windows line ends, but GitHub serves them without".into());
    }
    let rules = check(text.as_bytes())?;
    let last = last_signature.and_then(signed_serial).unwrap_or(0);
    if rules.serial <= last {
        return Err(format!("serial {} was signed already, use {}", last, last + 1).into());
    }
    Ok(rules)
}

fn signed_serial(signature: &str) -> Option<u64> {
    let comment = signature
        .lines()
        .find_map(|line| line.strip_prefix("trusted comment: "))?;
    comment.rsplit(' ').next()?.parse().ok()
}

fn write_new(path: &Path, text: &str) -> Result<(), Failure> {
    let file = OpenOptions::new().write(true).create_new(true).open(path);
    let mut file = file.map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(text.as_bytes())?;
    Ok(file.sync_all()?)
}

fn public_key(name: &str) -> PathBuf {
    repository().join(format!("assets/keys/{name}.pub"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_rules_with_unix_line_ends_are_signed() {
        let mut rules = Rules::built_in();
        rules.serial = 7;
        let text = serde_json::to_string_pretty(&rules).unwrap();
        let signature = |serial| {
            format!("untrusted comment: x\nabc\ntrusted comment: Serenade rules {serial}\ndef\n")
        };
        assert_eq!(signable(&text, None).unwrap().serial, 7);
        assert!(signable(&text, Some(&signature(6))).is_ok());
        assert!(signable(&text, Some(&signature(7))).is_err());
        assert!(signable(&text.replace('\n', "\r\n"), None).is_err());
        assert!(signable("{}", None).is_err());
    }

    #[test]
    fn only_a_known_key_with_its_password_signs() {
        let (key, public) = new_pair("fixes", Some("bee".to_owned())).unwrap();
        let rules = Rules::built_in();
        let text = serde_json::to_string(&rules).unwrap();
        let sign = |password: &str, public: &str| {
            let known = [String::new(), public.to_owned()];
            Seal::of(&key, Some(password.to_owned()), &known)?.sign(&text, &signed_as(&rules))
        };
        let signature = sign("bee", &public).unwrap();
        assert_eq!(signed_serial(&signature), Some(rules.serial));
        assert!(sign("wasp", &public).is_err());
        assert!(sign("bee", "").is_err());
        assert!(new_pair("fixes", Some(String::new())).is_err());
    }
}
