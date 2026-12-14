//! `kiln update`: self-update for copies installed by Kiln's release
//! installer, and a version check with instructions for everything else.
//!
//! Releases are built and published by dist (cargo-dist) from version tags.
//! Its installers leave an install receipt; axoupdater uses that receipt to
//! find the release source and rerun the installer for the new version.
//! Without a receipt (a cargo build, `cargo install`, a package manager) we
//! don't know how this copy got here, so we don't overwrite it.

use std::path::{Component, Path};

use anyhow::{Context, Result};
use axoupdater::{AxoUpdater, AxoupdateError, ReleaseSource, ReleaseSourceType, Version};

const APP: &str = env!("CARGO_PKG_NAME");
const REPO_OWNER: &str = "syed-mohd-fasih";
const REPO_NAME: &str = "kiln";

/// How this executable was installed, which decides how it can be updated.
#[derive(Debug, PartialEq, Eq)]
enum Install {
    /// Installed by Kiln's release installer; can update itself.
    Installer,
    /// Running out of a cargo `target/` directory.
    DevBuild,
    /// Anything else (cargo install, package manager, copied binary).
    Other,
}

pub fn run(check_only: bool) -> Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    let mut updater = AxoUpdater::new_for(APP);
    if let Ok(token) = std::env::var("KILN_GITHUB_TOKEN") {
        updater.set_github_token(&token);
    }

    let exe = std::env::current_exe().context("could not locate the running executable")?;
    let install = if updater.load_receipt().is_ok()
        && updater
            .check_receipt_is_for_this_executable()
            .unwrap_or(false)
    {
        Install::Installer
    } else if is_dev_build(&exe) {
        Install::DevBuild
    } else {
        Install::Other
    };

    if install != Install::Installer {
        let latest = latest_version(current)?;
        report_manual(&install, current, latest.as_ref());
        return Ok(());
    }

    println!("Checking for updates (current version {current})...");
    if check_only {
        if updater.is_update_needed_sync().map_err(explain)? {
            let latest = updater.query_new_version_sync().map_err(explain)?;
            println!(
                "Kiln {} is available. Run `kiln update` to install it.",
                latest.map_or("?".into(), |v| v.to_string())
            );
        } else {
            println!("Kiln is up to date.");
        }
        return Ok(());
    }

    match updater.run_sync().map_err(explain)? {
        Some(result) => println!("Updated Kiln {current} -> {}", result.new_version),
        None => println!("Kiln is up to date."),
    }
    Ok(())
}

/// Latest published version, without needing an install receipt.
fn latest_version(current: &str) -> Result<Option<Version>> {
    let mut updater = AxoUpdater::new_for(APP);
    updater.set_release_source(ReleaseSource {
        release_type: ReleaseSourceType::GitHub,
        owner: REPO_OWNER.into(),
        name: REPO_NAME.into(),
        app_name: APP.into(),
    });
    updater.set_current_version(current.parse()?)?;
    if let Ok(token) = std::env::var("KILN_GITHUB_TOKEN") {
        updater.set_github_token(&token);
    }
    match updater.query_new_version_sync() {
        Ok(v) => Ok(v),
        Err(AxoupdateError::NoStableReleases { .. } | AxoupdateError::ReleaseNotFound { .. }) => {
            Ok(None)
        }
        Err(e) => Err(explain(e)),
    }
}

fn report_manual(install: &Install, current: &str, latest: Option<&Version>) {
    let current_v: Option<Version> = current.parse().ok();
    match latest {
        None => println!("No Kiln releases have been published yet (this is {current})."),
        Some(latest) if current_v.as_ref().is_some_and(|c| c >= latest) => {
            println!("Kiln {current} is up to date.");
            return;
        }
        Some(latest) => println!("Kiln {latest} is available (this is {current})."),
    }
    match install {
        Install::DevBuild => println!(
            "This is a development build, so it can't update itself. Pull and rebuild:\n  git pull && cargo build --release"
        ),
        _ => println!(
            "This copy wasn't installed by the Kiln installer, so it can't update itself.\n\
             Reinstall with the installer to enable `kiln update`:\n  {}",
            installer_command()
        ),
    }
}

fn installer_command() -> String {
    let base = format!("https://github.com/{REPO_OWNER}/{REPO_NAME}/releases/latest/download");
    if cfg!(windows) {
        format!("powershell -ExecutionPolicy Bypass -c \"irm {base}/{APP}-installer.ps1 | iex\"")
    } else {
        format!("curl --proto '=https' --tlsv1.2 -LsSf {base}/{APP}-installer.sh | sh")
    }
}

/// True when the executable sits in a cargo build dir:
/// `target/{debug,release}` or `target/<triple>/{debug,release}`.
fn is_dev_build(exe: &Path) -> bool {
    let in_profile_dir = exe
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|d| d == "debug" || d == "release");
    in_profile_dir
        && exe
            .components()
            .any(|c| c == Component::Normal("target".as_ref()))
}

fn explain(err: AxoupdateError) -> anyhow::Error {
    anyhow::Error::new(err)
        .context("update check failed (set KILN_GITHUB_TOKEN if you are rate limited)")
}

/// axoupdater only offers this async; run it on a throwaway runtime.
#[allow(clippy::result_large_err)] // the error type is axoupdater's
trait QuerySync {
    fn query_new_version_sync(&mut self) -> Result<Option<Version>, AxoupdateError>;
}

impl QuerySync for AxoUpdater {
    fn query_new_version_sync(&mut self) -> Result<Option<Version>, AxoupdateError> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to start async runtime")
            .block_on(self.query_new_version())
            .map(|v| v.cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn detects_cargo_target_dirs() {
        assert!(is_dev_build(&PathBuf::from(
            "/home/u/dev/kiln/target/debug/kiln"
        )));
        assert!(is_dev_build(&PathBuf::from("/x/target/release/kiln")));
        assert!(is_dev_build(&PathBuf::from(
            "/x/target/x86_64-unknown-linux-gnu/release/kiln"
        )));
        assert!(!is_dev_build(&PathBuf::from("/opt/target/bin/kiln")));
        assert!(!is_dev_build(&PathBuf::from("/home/u/.cargo/bin/kiln")));
        assert!(!is_dev_build(&PathBuf::from("/usr/local/bin/kiln")));
    }

    #[test]
    fn installer_command_points_at_latest_release() {
        let cmd = installer_command();
        assert!(
            cmd.contains(
                "github.com/syed-mohd-fasih/kiln/releases/latest/download/kiln-installer."
            )
        );
    }
}
