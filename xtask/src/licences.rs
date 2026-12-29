use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf, process::Command};

use serde_json::Value;
use serenade_core::{Version, brand};
use tempfile::TempDir;

use crate::{Failure, app::repository};

const MISSING: &str = "cargo install cargo-about --version 0.9.3 --locked --features cli";
const HEAD: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>Licences of Serenade</title>
<style>
:root { color-scheme: light dark; }
body { max-width: 46rem; margin: 3rem auto; padding: 0 1.25rem; font: 1rem/1.55 "Segoe UI", sans-serif; }
h2 { margin: 2.5rem 0 .25rem; font-size: 1.15rem; }
p { margin: .25rem 0; }
summary { cursor: pointer; }
pre { white-space: pre-wrap; font: .8rem/1.5 Consolas, monospace; }
</style>
"#;

struct Part {
    name: String,
    text: String,
}

/// Writes down the licence of everything that is inside the app.
pub fn page() -> Result<String, Failure> {
    let mut page = HEAD.to_owned();
    writeln!(
        page,
        "<h1>{name} {version}</h1>\n<p>{name} is free software under the GNU General Public License, \
         version 3. Its source code is at <a href=\"{link}\">{link}</a>. It contains the work of \
         many others:</p>",
        name = brand::NAME,
        version = Version::own(),
        link = brand::REPOSITORY,
    )?;
    for part in parts()?.into_iter().chain(packages()?) {
        writeln!(
            page,
            "<h2>{}</h2>\n<details><summary>Licence</summary><pre>{}</pre></details>",
            part.name,
            escaped(&part.text)
        )?;
    }
    page.push_str("</html>\n");
    Ok(page)
}

fn parts() -> Result<Vec<Part>, Failure> {
    let own = |file: &str| fs::read_to_string(repository().join(file));
    let solver = own("assets/solver/yt.solver.lib.min.js")?;
    let banner = solver.trim_start_matches("/*!").split("*/").next();
    let of_package = |package: &str, file: &str| -> Result<String, Failure> {
        Ok(fs::read_to_string(folder_of(package)?.join(file))?)
    };
    let part = |name: &str, text: String| Part {
        name: name.to_owned(),
        text,
    };
    Ok(vec![
        part("yt-dlp EJS", own("assets/solver/LICENSE")?),
        part("meriyah and astring", banner.unwrap_or_default().to_owned()),
        part("Onest, the font", own("assets/fonts/Onest-OFL.txt")?),
        part(
            "Lucide, the icons",
            of_package("gpui-kit-assets", "LICENSE-LUCIDE")?,
        ),
        part("QuickJS", of_package("rquickjs-sys", "quickjs/LICENSE")?),
    ])
}

fn folder_of(package: &str) -> Result<PathBuf, Failure> {
    let mut cargo = Command::new("cargo");
    cargo.args(["metadata", "--locked", "--format-version", "1"]);
    let told: Value = serde_json::from_slice(&output(&mut cargo)?)?;
    let packages = told["packages"]
        .as_array()
        .ok_or("cargo names no packages")?;
    let manifest = packages
        .iter()
        .find(|known| known["name"] == package)
        .and_then(|known| known["manifest_path"].as_str())
        .ok_or_else(|| format!("{package} is not used any more"))?;
    Ok(PathBuf::from(manifest).with_file_name(""))
}

fn packages() -> Result<Vec<Part>, Failure> {
    let folder = TempDir::new()?;
    let file = folder.path().join("licences.json");
    let mut cargo = Command::new("cargo");
    cargo
        .args([
            "about", "generate", "--locked", "--fail", "--format", "json",
        ])
        .args(["--manifest-path", "crates/serenade-app/Cargo.toml"])
        .arg("--output-file")
        .arg(&file);
    output(&mut cargo).map_err(|error| format!("{error}\nif the tool is missing: {MISSING}"))?;
    let told: Value = serde_json::from_slice(&fs::read(&file)?)?;
    let licences = told["licenses"]
        .as_array()
        .ok_or("no licences were found")?;
    let mut users: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for licence in licences {
        let text = |field: &str| licence[field].as_str().unwrap_or_default().to_owned();
        let used_by = licence["used_by"].as_array().into_iter().flatten();
        users
            .entry((text("name"), text("text")))
            .or_default()
            .extend(used_by.map(|user| {
                let package = &user["crate"];
                let word = |field: &str| package[field].as_str().unwrap_or_default();
                format!("{} {}", word("name"), word("version"))
            }));
    }
    let named = users.into_iter().map(|((licence, text), users)| Part {
        name: format!("{}<br><small>{licence}</small>", users.join(", ")),
        text,
    });
    Ok(named.collect())
}

fn output(command: &mut Command) -> Result<Vec<u8>, Failure> {
    let answer = command.current_dir(repository()).output()?;
    if !answer.status.success() {
        return Err(String::from_utf8_lossy(&answer.stderr).into_owned().into());
    }
    Ok(answer.stdout)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
