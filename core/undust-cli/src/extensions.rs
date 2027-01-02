//! `undust extensions`: browser extensions and what they may do.

use std::{error::Error, fmt::Write};

use clap::Args;
use undust_core::{
    PathGuard,
    browsers::{BrowserPlaces, Extension, ExtensionReport, extensions},
    full_disk_access,
    uninstall::Places,
};

use crate::{
    BrowserArgs,
    table::{notes, printable, size},
};

#[derive(Args)]
pub struct ExtensionsArgs {
    #[command(flatten)]
    browsers: BrowserArgs,
    /// Print the list as JSON
    #[arg(long)]
    json: bool,
}

pub fn run(args: &ExtensionsArgs, guard: &PathGuard) -> Result<String, Box<dyn Error>> {
    let home = guard.home();
    let places = BrowserPlaces::new(home, Places::new(home).applications, full_disk_access(home));
    let report = extensions(&places, args.browsers.access());
    if args.json { crate::json(&report) } else { Ok(text(&report)) }
}

fn text(report: &ExtensionReport) -> String {
    if !report.checked {
        return "Browser extensions: not checked\n\nThey are in your browser profiles, together \
                with your history, cookies and passwords. Undust\nreads only the part about \
                extensions, keeps nothing and sends nothing anywhere.\nTo allow it, add \
                --read-profiles.\n"
            .into();
    }
    let mut out = String::from("Browser extensions (read-only)\n");
    if report.extensions.is_empty() {
        out.push_str("\nNone found.\n");
    }
    let mut place = None;
    for extension in &report.extensions {
        let now = Some((&extension.browser, &extension.profile));
        if place != now {
            place = now;
            let profile = extension.profile.as_ref();
            let profile = profile.map_or(String::new(), |name| format!(", {}", printable(name)));
            let _ = writeln!(out, "\n{}{profile}", extension.browser);
        }
        one(&mut out, extension);
    }
    out.push('\n');
    let problems = report.coverage.iter().filter_map(|c| Some((&c.what, c.problem.as_ref()?)));
    let problems: Vec<_> =
        problems.map(|(what, why)| format!("{what}: {}", printable(why))).collect();
    notes(&mut out, "Not checked completely", problems.into_iter());
    out.push_str("Only the browser can remove an extension. Nothing was changed.\n");
    out
}

fn one(out: &mut String, extension: &Extension) {
    let state = match extension.enabled {
        Some(true) => "on",
        Some(false) => "off",
        None => "on or off is unknown",
    };
    let bytes = extension.program_bytes + extension.stored_bytes;
    let _ = writeln!(
        out,
        "  {} {}  {state}  {}{}  {}",
        printable(&extension.name),
        extension.version.as_deref().map_or("-".into(), printable),
        if extension.complete { "" } else { "at least " },
        size(bytes),
        extension.origin.label()
    );
    let _ = writeln!(out, "      {}", printable(&extension.id));
    for access in &extension.access {
        let _ = writeln!(out, "      - {access}");
    }
    if extension.changes_browser {
        out.push_str("      - Change the search engine, the start page or new tabs\n");
    }
}
