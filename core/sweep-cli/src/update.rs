//! \`sweep update\`: the newest release of Sweep, from GitHub.

use std::{env, error::Error, fmt::Write, time::Duration};

use clap::Args;
use sweep_core::{
    PathGuard, Tools,
    network::Online,
    self_update::{Release, ReleaseVersion, download, install, installed_by_homebrew, newest},
};

#[derive(Args)]
pub struct UpdateArgs {
    /// Only say whether there is a newer version. Changes nothing
    #[arg(long)]
    check: bool,
    /// Also take test builds (prereleases), such as v0.1.0-alpha.5
    #[arg(long)]
    pre: bool,
}

/// What may happen to this copy of Sweep.
enum Copy {
    /// Homebrew installed it, so Homebrew updates it.
    Homebrew,
    /// Built with cargo, without the version of a release.
    FromSource,
    /// Installed from a release, such as by \`scripts/install.sh\`.
    Release,
}

/// A release is 25 MB, also over a slow connection.
const DOWNLOAD_TIME: Duration = Duration::from_secs(15 * 60);

pub fn run(
    args: &UpdateArgs,
    guard: &PathGuard,
    this: &str,
    from_source: bool,
) -> Result<String, Box<dyn Error>> {
    let current =
        ReleaseVersion::parse(this).ok_or_else(|| format!("'{this}' is not a version"))?;
    let exe = env::current_exe()?.canonicalize()?;
    let copy = if installed_by_homebrew(&exe) {
        Copy::Homebrew
    } else if from_source {
        Copy::FromSource
    } else {
        Copy::Release
    };

    eprintln!("Asking GitHub for the newest release of Sweep.");
    let mut out = String::new();
    let Some(release) = newest(&Online::with_consent(), args.pre)? else {
        if args.pre {
            out.push_str("There is no release of Sweep yet.\n");
        } else {
            out.push_str(
                "There is no release of Sweep yet, only test builds. 'sweep update --pre' takes \
                 those too.\n",
            );
        }
        return Ok(out);
    };
    let kind = if release.prerelease { "test build" } else { "release" };
    if release.version <= current {
        writeln!(out, "Sweep {current} is up to date. The newest {kind} is {}.", release.tag)?;
        if !args.pre && current.is_pre() {
            out.push_str("This is a test build. 'sweep update --pre' looks for newer ones.\n");
        }
        return Ok(out);
    }
    writeln!(out, "Sweep {} is out, a {kind}. This is {current}.", release.tag)?;
    match copy {
        Copy::Homebrew => {
            out.push_str("Homebrew installed this copy, so Homebrew updates it:\n\n");
            out.push_str("  brew update && brew upgrade sweep\n");
            if release.prerelease {
                out.push_str(
                    "\nHomebrew gets a test build only once the formula of the tap points at \
                     it.\n",
                );
            }
        }
        Copy::FromSource => {
            out.push_str(
                "This copy was built from source, so it is not replaced. Pull the new version and \
                 build it again, or install a release:\n\n",
            );
            out.push_str(
                "  curl -fsSL https://raw.githubusercontent.com/ShivankK26/sweep/main/scripts/install.sh | sh\n",
            );
        }
        Copy::Release if args.check => {
            let pre = if args.pre { " --pre" } else { "" };
            writeln!(out, "'sweep update{pre}' installs it in the place of {}.", exe.display())?;
        }
        Copy::Release => {
            print!("{out}");
            out.clear();
            update(&release, &exe, guard, &mut out)?;
        }
    }
    Ok(out)
}

fn update(
    release: &Release,
    exe: &std::path::Path,
    guard: &PathGuard,
    out: &mut String,
) -> Result<(), Box<dyn Error>> {
    eprintln!("Downloading Sweep {}.", release.tag);
    let download = download(&Online::with_consent_for(DOWNLOAD_TIME), release)?;
    writeln!(out, "The checksum is right: {}", download.sha256)?;
    install(exe, guard, &Tools::system(guard.home()), &download.program, &release.version)?;
    writeln!(out, "Updated: {} is now Sweep {}.", exe.display(), release.version)?;
    out.push_str("Sweep keeps its history of cleanups, so 'sweep undo' still works.\n");
    Ok(())
}
