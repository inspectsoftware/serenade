use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use clap::Args;
use minisign::{KeyAlgorithm, KeyPair, PublicKey, PublicKeyBox, SecretKeyBox};
use serenade_core::rules::Rules;
use serenade_services::feed::{check, signed_as};

use crate::Failure;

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

#[derive(Args)]
pub struct NewKeys {
    /// Folder outside the repository for the three private keys
    #[arg(long)]
    to: PathBuf,
}

#[derive(Args)]
pub struct Signing {
    /// The private key, `serenade-fixes.key` or `serenade-spare.key`
    #[arg(long)]
    key: PathBuf,
}

pub fn make_keys(wanted: &NewKeys) -> Result<(), Failure> {
    fs::create_dir_all(&wanted.to)?;
    let (folder, repository) = (wanted.to.canonicalize()?, repository().canonicalize()?);
    if folder.starts_with(&repository) {
        return Err("the private keys must not lie inside the repository".into());
    }
    for (name, purpose) in KEYS {
        let public = public_key(name);
        let private = folder.join(format!("serenade-{name}.key"));
        if !fs::read_to_string(&public)?.trim().is_empty() {
            println!("{name}: exists already, nothing changed");
            continue;
        }
        println!("\n{name}: {purpose}");
        let (secret, shared) = new_pair(name, None)?;
        write_new(&private, &secret)?;
        fs::write(&public, shared)?;
        println!("private: {}", private.display());
        println!("public:  {}", public.display());
    }
    println!("\nCommit assets/keys. Never commit, upload or send the private keys.");
    Ok(())
}

pub fn sign_rules(signing: &Signing) -> Result<(), Failure> {
    let (rules_file, signature_file) = (repository().join(RULES), repository().join(SIGNATURE));
    let text = fs::read_to_string(&rules_file)?;
    let last = fs::read_to_string(&signature_file).ok();
    let rules = signable(&text, last.as_deref())?;
    let key = fs::read_to_string(&signing.key)?;
    let public = [public_key("fixes"), public_key("spare")].map(fs::read_to_string);
    let public: Vec<_> = public.into_iter().collect::<Result<_, _>>()?;
    let signature = sign(&text, &rules, &key, None, &public)?;
    fs::write(&signature_file, signature)?;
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

fn sign(
    text: &str,
    rules: &Rules,
    key: &str,
    password: Option<String>,
    public_keys: &[String],
) -> Result<String, Failure> {
    let key = SecretKeyBox::from_string(key)?.into_secret_key(password)?;
    let own = PublicKey::from_secret_key(&key)?;
    let is_own = |text: &String| {
        let known = PublicKeyBox::from_string(text).and_then(PublicKeyBox::into_public_key);
        known.is_ok_and(|known| known == own)
    };
    if !public_keys.iter().any(is_own) {
        return Err("the app does not know this key for its rules".into());
    }
    let (comment, note) = (signed_as(rules), "signature of rules.json");
    let signature = minisign::sign(
        Some(&own),
        &key,
        text.as_bytes(),
        Some(&comment),
        Some(note),
    )?;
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

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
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
            let public = [String::new(), public.to_owned()];
            super::sign(&text, &rules, &key, Some(password.to_owned()), &public)
        };
        let signature = sign("bee", &public).unwrap();
        assert_eq!(signed_serial(&signature), Some(rules.serial));
        assert!(sign("wasp", &public).is_err());
        assert!(sign("bee", "").is_err());
        assert!(new_pair("fixes", Some(String::new())).is_err());
    }
}
