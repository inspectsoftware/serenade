use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use clap::Args;
use serenade_core::Version;

use crate::{Failure, app, icons, licences};

const PROGRAMS: [&str; 2] = ["serenade.exe", "serenade-web.exe"];
const SYMBOLS: [&str; 2] = ["serenade.pdb", "serenade_web.pdb"];
/// These come with Microsoft's build tools, not with Windows.
const NOT_IN_WINDOWS: [&str; 4] = ["VCRUNTIME", "MSVCP", "UCRTBASED", "api-ms-win-crt"];
const LARGEST_INSTALLER: u64 = 40 << 20;
const LARGEST_INSTALLED: u64 = 100 << 20;
const PORTABLE: &str = "Serenade keeps everything in the folder \"data\" beside this file.\r\n\
    Without this file it uses the folders of your Windows account.\r\n";

#[derive(Args)]
pub struct Wishes {
    /// Builds this version for a rehearsal: it installs beside a real copy and takes updates only
    /// from `serve-update`
    #[arg(long)]
    rehearsal: Option<Version>,
    /// Stops if this tag, such as v1.0.0, is not the version of the source
    #[arg(long, conflicts_with = "rehearsal")]
    tag: Option<String>,
}

pub struct Package {
    pub installer: PathBuf,
    pub portable: PathBuf,
    pub symbols: PathBuf,
}

pub fn run(wishes: &Wishes) -> Result<(), Failure> {
    let own_tag = format!("v{}", Version::own());
    if wishes.tag.as_ref().is_some_and(|tag| *tag != own_tag) {
        return Err(format!("the source is {own_tag}").into());
    }
    let package = build(wishes.rehearsal)?;
    for file in [&package.installer, &package.portable, &package.symbols] {
        let size = fs::metadata(file)?.len();
        println!("{:6.1} MB  {}", megabytes(size), file.display());
    }
    Ok(())
}

fn folder() -> PathBuf {
    app::target().join("package")
}

/// Where everything lies that a release needs.
pub fn ready() -> PathBuf {
    folder().join("ready")
}

pub fn installer_of(version: Version) -> String {
    format!("Serenade-{version}-setup.exe")
}

pub fn portable_of(version: Version) -> String {
    format!("Serenade-{version}-portable.zip")
}

pub fn build(rehearsal: Option<Version>) -> Result<Package, Failure> {
    let version = rehearsal.unwrap_or_else(Version::own);
    let folder = folder();
    let built = compile(&folder, rehearsal)?;
    let files = folder.join("files");
    start_over(&files)?;
    for program in PROGRAMS {
        needs_only_windows(&built.join(program))?;
        fs::copy(built.join(program), files.join(program))?;
    }
    fs::copy(app::repository().join("LICENSE"), files.join("LICENSE.txt"))?;
    fs::write(files.join("licences.html"), licences::page()?)?;
    let installed = size_of_files(&files)?;
    within("everything installed", installed, LARGEST_INSTALLED)?;

    let ready = ready();
    fs::create_dir_all(&ready)?;
    let portable = ready.join(portable_of(version));
    let inside = folder.join("portable");
    start_over(&inside)?;
    let named = inside.join("Serenade");
    copy_files(&files, &named)?;
    fs::write(named.join("portable"), PORTABLE)?;
    zip(&inside, "Serenade", &portable)?;

    let symbols = ready.join(format!("Serenade-{version}-symbols.zip"));
    let inside = folder.join("symbols");
    start_over(&inside)?;
    let named = inside.join("Serenade");
    fs::create_dir_all(&named)?;
    for file in SYMBOLS {
        fs::copy(built.join(file), named.join(file))?;
    }
    zip(&inside, "Serenade", &symbols)?;

    icons::draw_for_installer(&files)?;
    let installer = compile_installer(&files, &ready, version, rehearsal.is_some())?;
    within(
        "the installer",
        fs::metadata(&installer)?.len(),
        LARGEST_INSTALLER,
    )?;
    Ok(Package {
        installer,
        portable,
        symbols,
    })
}

fn compile(folder: &Path, rehearsal: Option<Version>) -> Result<PathBuf, Failure> {
    let mut cargo = Command::new("cargo");
    cargo
        .args(["build", "--release", "--locked"])
        .args(["--package", "serenade-app", "--package", "serenade-web"])
        .env("CARGO_TARGET_DIR", folder)
        .env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
        .env("CARGO_PROFILE_RELEASE_STRIP", "none");
    if let Some(version) = rehearsal {
        cargo
            .args(["--features", "serenade-app/test-update"])
            .env("SERENADE_VERSION", version.to_string());
    }
    done(&mut cargo, "the build")?;
    Ok(folder.join("release"))
}

fn compile_installer(
    files: &Path,
    ready: &Path,
    version: Version,
    is_rehearsal: bool,
) -> Result<PathBuf, Failure> {
    let mut compiler = Command::new(installer_compiler()?);
    compiler
        .arg("/Q")
        .arg(format!("/DVersion={version}"))
        .arg(format!("/DFiles={}", plain(files)?))
        .arg(format!("/DOutput={}", plain(ready)?));
    if is_rehearsal {
        compiler.arg("/DRehearsal");
    }
    compiler.arg(app::repository().join("installer/serenade.iss"));
    done(&mut compiler, "the installer")?;
    Ok(ready.join(installer_of(version)))
}

fn installer_compiler() -> Result<PathBuf, Failure> {
    let places = [
        ("LOCALAPPDATA", r"Programs\Inno Setup 7"),
        ("ProgramFiles", "Inno Setup 7"),
        ("ProgramFiles(x86)", "Inno Setup 7"),
    ];
    let known = places.into_iter().filter_map(|(variable, folder)| {
        let place = PathBuf::from(std::env::var_os(variable)?);
        Some(place.join(folder).join("ISCC.exe"))
    });
    let mut known = known.filter(|compiler| compiler.exists());
    known
        .next()
        .ok_or_else(|| "Inno Setup 7 is missing: https://jrsoftware.org/isdl.php".into())
}

/// Names of the libraries stand in the program as plain text.
fn needs_only_windows(program: &Path) -> Result<(), Failure> {
    let bytes = fs::read(program)?.to_ascii_uppercase();
    for library in NOT_IN_WINDOWS {
        let wanted = library.to_ascii_uppercase();
        let is_named = bytes
            .windows(wanted.len())
            .any(|part| part == wanted.as_bytes());
        if is_named {
            let program = program.display();
            return Err(format!("{program} needs {library}, which a new Windows lacks").into());
        }
    }
    Ok(())
}

/// Windows has a program for zip files.
fn tar() -> Result<Command, Failure> {
    let windows = PathBuf::from(std::env::var("SystemRoot")?);
    Ok(Command::new(windows.join(r"System32\tar.exe")))
}

pub fn unzip(file: &Path, to: &Path) -> Result<(), Failure> {
    let mut tar = tar()?;
    tar.args(["--extract", "--file"])
        .arg(plain(file)?)
        .arg("--directory")
        .arg(plain(to)?);
    done(&mut tar, "a zip file")
}

fn zip(folder: &Path, inside: &str, to: &Path) -> Result<(), Failure> {
    if to.exists() {
        fs::remove_file(to)?;
    }
    let mut tar = tar()?;
    tar.args(["--auto-compress", "--create", "--file"])
        .arg(plain(to)?)
        .arg("--directory")
        .arg(plain(folder)?)
        .arg(inside);
    done(&mut tar, "a zip file")
}

fn copy_files(from: &Path, to: &Path) -> Result<(), Failure> {
    fs::create_dir_all(to)?;
    for file in fs::read_dir(from)? {
        let file = file?;
        fs::copy(file.path(), to.join(file.file_name()))?;
    }
    Ok(())
}

fn size_of_files(folder: &Path) -> Result<u64, Failure> {
    let mut size = 0;
    for file in fs::read_dir(folder)? {
        size += file?.metadata()?.len();
    }
    Ok(size)
}

fn within(what: &str, size: u64, limit: u64) -> Result<(), Failure> {
    let (size_mb, limit_mb) = (megabytes(size), megabytes(limit));
    println!("{what}: {size_mb:.1} MB of {limit_mb:.0} MB");
    if size <= limit {
        Ok(())
    } else {
        Err(format!("{what} is too large").into())
    }
}

fn megabytes(size: u64) -> f64 {
    size as f64 / f64::from(1 << 20)
}

pub fn start_over(folder: &Path) -> Result<(), Failure> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    Ok(fs::create_dir_all(folder)?)
}

fn done(command: &mut Command, what: &str) -> Result<(), Failure> {
    if command.status()?.success() {
        Ok(())
    } else {
        Err(format!("{what} failed").into())
    }
}

/// A path without the prefix that old programs do not know.
fn plain(path: &Path) -> Result<String, Failure> {
    let path = path.canonicalize().or_else(|_| std::path::absolute(path))?;
    let path = path.to_string_lossy();
    Ok(path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned())
}
