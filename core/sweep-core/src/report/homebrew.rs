//! Packages that Homebrew installed for others that are gone: `brew autoremove --dry-run`.
//! Removing them uninstalls programs, so this is for review only, and only names the command.

use super::{Draft, Finding, Reporter, Section};
use crate::Tier;

const QUESTION: &[&str] = &["brew", "autoremove", "--dry-run"];

/// Names beyond this are only counted.
const MAX_NAMES: usize = 5;

pub fn look(reporter: &Reporter, draft: &mut Draft) {
    // Not installed, or no answer: then there is nothing to say.
    let Ok(answer) = reporter.ask.ask(QUESTION) else { return };
    let names = parse(&answer);
    if names.is_empty() {
        return;
    }
    let shown = names.iter().take(MAX_NAMES).cloned().collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(MAX_NAMES);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    let mut finding = Finding::new(
        Section::Stores,
        "homebrew:autoremove",
        "Homebrew packages that nothing needs any more",
        Tier::Personal,
    )
    .because(format!(
        "Homebrew installed {shown}{more} for other packages, which are gone. Removing them \
         uninstalls programs that you may use directly. 'brew autoremove --dry-run' lists them, \
         and 'brew autoremove' is your choice."
    ));
    finding.items = names.len() as u64;
    draft.findings.push(finding);
}

/// "==> Would autoremove 2 unneeded formulae:" and one name on each line after it.
fn parse(answer: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut listing = false;
    for line in answer.lines().map(str::trim) {
        if let Some(head) = line.strip_prefix("==>") {
            listing = head.trim_start().starts_with("Would autoremove");
            continue;
        }
        let is_name = !line.is_empty()
            && line.len() <= 128
            && line.chars().all(|c| c.is_ascii_alphanumeric() || "@+-_./".contains(c));
        if listing && is_name {
            names.push(line.to_string());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_names_in_the_list_are_taken() {
        let answer = "==> Would autoremove 2 unneeded formulae:\nlibfoo\nopenssl@3\n\
                      ==> Something else\nnot-this\n";
        assert_eq!(parse(answer), ["libfoo", "openssl@3"]);
        assert!(parse("").is_empty());
        assert!(parse("==> Would autoremove 1 unneeded formula:\n$(rm -rf ~)\n").is_empty());
    }
}
