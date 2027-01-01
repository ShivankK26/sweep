//! AI-agent folders: an exact allowlist instead of a deny list.
//!
//! Agents keep caches next to things that exist nowhere else: their memory of your projects,
//! chats, skills, plugins and sign-ins. Other cleaners have deleted those by guessing (a
//! `memory` folder inside `~/.claude/projects` looked like a cache, and an uninstaller took
//! `~/.claude` because an app had the same name). Here nothing is guessed: below the folders
//! in [`ROOTS`], only an item in [`CHANGEABLE`] may ever move or be deleted, whatever a rule,
//! an uninstall or a pick says. Everything else in them may still be shown, never changed.

use super::{DenyReason, split};

/// Folders of AI agents, relative to the home folder.
const ROOTS: &[&str] = &[
    ".agents",
    ".claude",
    ".codex",
    ".config/opencode",
    ".copilot",
    ".cursor",
    ".gemini",
    ".local/share/claude",
    ".local/share/opencode",
    ".opencode",
    ".t3",
    "conductor",
    "Library/Application Support/Claude",
];

/// What may change below [`ROOTS`]: the path itself or anything inside it. `*` stands for
/// any one name, so `.claude/cache/*` allows what is in the folder but not the folder.
/// Only caches, logs and the work trees of agents belong here, each one named by a rule of
/// the catalog.
const CHANGEABLE: &[&str] = &[
    ".claude/cache/*",
    ".claude/debug/*",
    ".claude/shell-snapshots/*",
    ".claude/statsig/*",
    ".claude/telemetry/*",
    ".codex/log",
    // Work trees: only as a whole, and `clean.rs` asks git first.
    ".codex/worktrees/*/*",
    ".cursor/worktrees/*/*",
    ".t3/worktrees/*/*",
    ".copilot/logs/*",
    ".gemini/antigravity-browser-profile/Default/Cache",
    ".gemini/antigravity-browser-profile/Default/Code Cache",
    ".gemini/antigravity-browser-profile/Default/DawnGraphiteCache",
    ".gemini/antigravity-browser-profile/Default/DawnWebGPUCache",
    ".gemini/antigravity-browser-profile/Default/GPUCache",
    ".gemini/antigravity-browser-profile/GraphiteDawnCache",
    ".gemini/antigravity-browser-profile/component_crx_cache",
    ".gemini/antigravity-browser-profile/extensions_crx_cache",
    ".local/share/opencode/log",
    ".t3/caches",
    ".t3/userdata/logs",
    "Library/Application Support/Claude/Cache",
    "Library/Application Support/Claude/Code Cache",
    "Library/Application Support/Claude/DawnGraphiteCache",
    "Library/Application Support/Claude/DawnWebGPUCache",
    "Library/Application Support/Claude/GPUCache",
    "Library/Application Support/Claude/sentry",
];

/// Never changed below [`ROOTS`], even inside something in [`CHANGEABLE`].
const NEVER: &[&str] = &["memory", "memories", "projects", "sessions", "skills", "plugins"];

/// Names of agent folders that projects have too. There only the work trees in them may
/// change, and only what is inside a work tree, never the work tree itself.
const IN_PROJECTS: &[&str] = &[".agents", ".claude", ".codex", ".cursor", ".gemini"];

/// `inside` is the folded path below the home folder, or `None` for a path elsewhere.
/// `key` is the whole folded path.
pub(super) fn agent_denial(key: &[String], inside: Option<&[String]>) -> Result<(), DenyReason> {
    if let Some(inside) = inside {
        if let Some(root) = ROOTS.iter().find(|root| inside.starts_with(&split(root))) {
            return home_denial(inside, root);
        }
        // `~/.claude.json` and its backups hold the settings of Claude Code.
        if inside.len() == 1 && inside[0].starts_with(".claude") {
            return Err(DenyReason::AgentData(format!("~/{}", inside[0])));
        }
        if let Some(root) = ROOTS.iter().find(|root| split(root).starts_with(inside)) {
            return Err(DenyReason::AgentData(format!("~/{root}")));
        }
    }
    project_denial(key)
}

fn home_denial(inside: &[String], root: &str) -> Result<(), DenyReason> {
    let allowed = CHANGEABLE.iter().any(|pattern| {
        let pattern = split(pattern);
        inside.len() >= pattern.len()
            && pattern.iter().zip(inside).all(|(want, have)| want == "*" || want == have)
    });
    let never = inside.iter().any(|name| NEVER.contains(&name.as_str()));
    if allowed && !never { Ok(()) } else { Err(DenyReason::AgentData(format!("~/{root}"))) }
}

fn project_denial(key: &[String]) -> Result<(), DenyReason> {
    for (at, name) in key.iter().enumerate() {
        if !IN_PROJECTS.contains(&name.as_str()) {
            continue;
        }
        // `<project>/.claude/worktrees/<tree>/<something in it>`
        let in_work_tree =
            key.get(at + 1).is_some_and(|next| next == "worktrees") && key.len() > at + 3;
        if !in_work_tree {
            return Err(DenyReason::AgentData(format!("a {name} folder")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::PathGuard;

    const HOME: &str = "/Users/alex";

    fn change(path: &str) -> bool {
        let guard = PathGuard::lexical(Path::new(HOME)).unwrap();
        guard.check_change(Path::new(&format!("{HOME}/{path}"))).is_ok()
    }

    #[test]
    fn only_named_caches_and_logs_of_agents_may_change() {
        for path in [
            ".claude/cache/changelog.md",
            ".claude/debug/abc.txt",
            ".claude/shell-snapshots/snapshot-zsh-1.sh",
            ".claude/statsig/statsig.cached.evaluations.x",
            ".claude/telemetry/1p_failed_events.json",
            ".codex/log",
            ".codex/log/codex-tui.log",
            ".copilot/logs/session.log",
            ".local/share/opencode/log",
            ".t3/caches",
            ".t3/userdata/logs",
            ".codex/worktrees/abcd/app",
            ".cursor/worktrees/app/feature",
            ".t3/worktrees/app/branch",
            "Library/Application Support/Claude/Cache",
            "Library/Application Support/Claude/GPUCache/data_0",
            ".gemini/antigravity-browser-profile/Default/Code Cache",
            // Not agent folders at all.
            "Library/Caches/claude-cli-nodejs/-code-app",
            ".cache/opencode",
            "code/app/.claude/worktrees/feature/node_modules",
        ] {
            assert!(change(path), "{path} must be allowed");
        }
    }

    #[test]
    fn everything_else_of_agents_never_changes() {
        for path in [
            ".claude",
            ".claude/cache",
            ".claude/projects",
            ".claude/projects/-Users-alex-code-app",
            ".claude/projects/-Users-alex-code-app/memory",
            ".claude/projects/-Users-alex-code-app/memory/MEMORY.md",
            ".claude/projects/-Users-alex-code-app/2b4c.jsonl",
            ".claude/sessions",
            ".claude/skills/review/SKILL.md",
            ".claude/agents/reviewer.md",
            ".claude/commands/ship.md",
            ".claude/hooks",
            ".claude/plugins/cache/market/plugin/1.0.0",
            ".claude/plugins/installed_plugins.json",
            ".claude/plugins/data/x",
            ".claude/settings.json",
            ".claude/CLAUDE.md",
            ".claude/.credentials.json",
            ".claude/history.jsonl",
            ".claude/todos/x.json",
            ".claude/file-history/abc/1",
            ".claude/cache/memory",
            ".claude/debug/projects",
            ".claude.json",
            ".claude.json.backup",
            ".agents",
            ".agents/skills",
            ".agents/skills/pdf/SKILL.md",
            ".codex",
            ".codex/sessions/2026/12/31/rollout-1.jsonl",
            ".codex/memories/x.md",
            ".codex/skills/x",
            ".codex/auth.json",
            ".codex/config.toml",
            ".codex/state_5.sqlite",
            ".codex/worktrees/abcd",
            ".cursor/worktrees/app",
            ".codex/worktrees/abcd/projects",
            ".cursor/projects/x",
            ".cursor/chats/x",
            ".cursor/rules/x.mdc",
            ".gemini/tmp/x/chats/session.json",
            ".gemini/settings.json",
            ".copilot/session-state/x",
            ".local/share/opencode/storage/session/x",
            ".local/share/opencode/auth.json",
            ".config/opencode/opencode.json",
            ".t3/worktrees/app",
            ".t3/userdata/state.sqlite",
            "conductor/workspaces/app/tokyo",
            "Library/Application Support/Claude",
            "Library/Application Support/Claude/claude-code-sessions/x",
            "Library/Application Support/Claude/claude_desktop_config.json",
            ".local",
            ".local/share",
            "Library/Application Support",
            "code/app/.claude",
            "code/app/.claude/settings.json",
            "code/app/.claude/skills/x",
            "code/app/.claude/worktrees",
            "code/app/.claude/worktrees/feature",
            "code/app/.agents/skills/x",
            "code/app/.cursor/rules/x.mdc",
        ] {
            assert!(!change(path), "{path} must be denied");
        }
    }

    #[test]
    fn case_and_spelling_do_not_matter() {
        for path in [".CLAUDE/projects/x/memory", ".Claude/Skills", ".AGENTS/skills"] {
            assert!(!change(path), "{path} must be denied");
        }
        assert!(change(".Claude/Debug/x.txt"));
    }
}
