use std::io::Write;

use self_update::backends::github;

use super::progress;
use crate::{
    cli::UpdateArgs,
    error::{Error, Result},
};

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO_OWNER: &str = "rrbe";
const REPO_NAME: &str = "prompt-manager";

pub fn run(arguments: UpdateArgs) -> Result<()> {
    run_with(arguments, &GitHubUpdater, &mut anstream::stderr(), true)
}

trait Updater {
    fn available_version(&self) -> Result<Option<String>>;
    fn install(&self, version: &str) -> Result<String>;
}

struct GitHubUpdater;

impl Updater for GitHubUpdater {
    fn available_version(&self) -> Result<Option<String>> {
        let updater = base_builder()
            .build()
            .map_err(|error| update_error("configure update", error))?;
        let releases = updater
            .get_latest_release()
            .map_err(|error| update_error("check for updates", error))?;
        let available = releases
            .is_update_available()
            .map_err(|error| update_error("compare versions", error))?;
        Ok(available.then(|| {
            releases
                .latest()
                .expect("latest release response contains one release")
                .version()
                .to_owned()
        }))
    }

    fn install(&self, version: &str) -> Result<String> {
        let asset_name = release_asset(version, self_update::get_target())?;
        let checksum_name = format!("{asset_name}.sha256");
        let expected_asset_name = asset_name.clone();
        let mut builder = base_builder();
        builder
            .release_tag(format!("v{version}"))
            .asset_matcher(move |assets| {
                assets
                    .iter()
                    .find(|asset| asset.name() == expected_asset_name)
                    .cloned()
            })
            .bin_path_in_archive(format!("pm{}", std::env::consts::EXE_SUFFIX))
            .checksum_from_asset(checksum_name)
            .check_install_path_writable(true)
            .unattended();
        let status = builder
            .build()
            .map_err(|error| update_error("configure update", error))?
            .update()
            .map_err(|error| update_error("install update", error))?;
        Ok(status.version().to_owned())
    }
}

fn release_asset(version: &str, target: &str) -> Result<String> {
    let platform = match target {
        "aarch64-apple-darwin" => "apple-arm",
        "x86_64-apple-darwin" => "apple-intel",
        "aarch64-unknown-linux-gnu" => "linux-arm",
        "x86_64-unknown-linux-gnu" => "linux-intel",
        "aarch64-pc-windows-msvc" => "windows-arm.exe",
        "x86_64-pc-windows-msvc" => "windows-intel.exe",
        _ => return Err(Error::Message(format!("no release binary for {target}"))),
    };
    Ok(format!("pm-v{version}-{platform}"))
}

fn base_builder() -> github::UpdateBuilder {
    let mut builder = github::Update::configure();
    builder
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name("pm")
        .target(self_update::get_target())
        .current_version(CURRENT_VERSION)
        .auth_token_from_env();
    builder
}

fn update_error(action: &str, error: self_update::Error) -> Error {
    Error::Message(format!("failed to {action}: {error}"))
}

fn run_with(
    arguments: UpdateArgs,
    updater: &impl Updater,
    output: &mut impl Write,
    colors_enabled: bool,
) -> Result<()> {
    let available = progress::run("Checking for updates", |_| updater.available_version())?;
    let Some(version) = available else {
        let status = super::output::style_text(
            "is up to date",
            anstyle::AnsiColor::Green.on_default(),
            colors_enabled,
        );
        writeln!(output, "pm {CURRENT_VERSION} {status}")?;
        return Ok(());
    };

    if arguments.check {
        let status = super::output::style_text(
            "is available",
            anstyle::AnsiColor::Yellow.on_default(),
            colors_enabled,
        );
        writeln!(output, "pm {version} {status} (current: {CURRENT_VERSION})")?;
        return Ok(());
    }

    let installed_version = progress::run(format!("Installing pm {version}"), |_| {
        updater.install(&version)
    })?;
    let status = super::output::style_text(
        "updated pm",
        anstyle::AnsiColor::Green.on_default(),
        colors_enabled,
    );
    writeln!(
        output,
        "{status} from {CURRENT_VERSION} to {installed_version}"
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn release_assets_use_short_platform_names() {
        for (target, platform) in [
            ("aarch64-apple-darwin", "apple-arm"),
            ("x86_64-apple-darwin", "apple-intel"),
            ("aarch64-unknown-linux-gnu", "linux-arm"),
            ("x86_64-unknown-linux-gnu", "linux-intel"),
            ("aarch64-pc-windows-msvc", "windows-arm.exe"),
            ("x86_64-pc-windows-msvc", "windows-intel.exe"),
        ] {
            assert_eq!(
                release_asset("1.2.3", target).unwrap(),
                format!("pm-v1.2.3-{platform}")
            );
        }
        assert!(release_asset("1.2.3", "aarch64-unknown-linux-musl").is_err());
    }

    struct FakeUpdater {
        available: Option<String>,
        installed: Cell<bool>,
    }

    impl Updater for FakeUpdater {
        fn available_version(&self) -> Result<Option<String>> {
            Ok(self.available.clone())
        }

        fn install(&self, version: &str) -> Result<String> {
            self.installed.set(true);
            Ok(version.to_owned())
        }
    }

    #[test]
    fn check_reports_available_version_without_installing() {
        let updater = FakeUpdater {
            available: Some("9.0.0".into()),
            installed: Cell::new(false),
        };
        let mut output = Vec::new();

        run_with(UpdateArgs { check: true }, &updater, &mut output, false).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            format!("pm 9.0.0 is available (current: {CURRENT_VERSION})\n")
        );
        assert!(!updater.installed.get());
    }

    #[test]
    fn colors_available_update_status_when_enabled() {
        let updater = FakeUpdater {
            available: Some("9.0.0".into()),
            installed: Cell::new(false),
        };
        let mut output = Vec::new();

        run_with(UpdateArgs { check: true }, &updater, &mut output, true).unwrap();

        assert!(
            String::from_utf8(output)
                .unwrap()
                .contains("\u{1b}[33mis available\u{1b}[0m")
        );
    }

    #[test]
    fn update_installs_available_version() {
        let updater = FakeUpdater {
            available: Some("9.0.0".into()),
            installed: Cell::new(false),
        };
        let mut output = Vec::new();

        run_with(UpdateArgs { check: false }, &updater, &mut output, false).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            format!("updated pm from {CURRENT_VERSION} to 9.0.0\n")
        );
        assert!(updater.installed.get());
    }

    #[test]
    fn failed_update_check_returns_the_error_without_printing_a_status() {
        struct Offline;
        impl Updater for Offline {
            fn available_version(&self) -> Result<Option<String>> {
                Err(Error::Message("offline".into()))
            }

            fn install(&self, _: &str) -> Result<String> {
                panic!("unexpected installation")
            }
        }

        let mut output = Vec::new();
        let error =
            run_with(UpdateArgs { check: false }, &Offline, &mut output, false).unwrap_err();
        assert_eq!(error.to_string(), "offline");
        assert!(output.is_empty());
    }

    #[test]
    fn reports_when_current_version_is_latest() {
        let updater = FakeUpdater {
            available: None,
            installed: Cell::new(false),
        };
        let mut output = Vec::new();

        run_with(UpdateArgs { check: false }, &updater, &mut output, false).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            format!("pm {CURRENT_VERSION} is up to date\n")
        );
        assert!(!updater.installed.get());
    }
}
