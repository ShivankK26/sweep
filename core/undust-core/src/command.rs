//! Rules whose owner tool does the cleaning, e.g. `brew cleanup`.
//!
//! Undust cannot stop a tool halfway or put back what it deleted. So it finds out
//! beforehand what the tool is going to do, and does not run it if in doubt:
//!
//! 1. the scan found nothing in the rule's folders that has to stay,
//! 2. the tool is installed and has a version the rule was written for,
//! 3. the tool says it works in the folders that the rule names,
//! 4. the path guard accepts these folders, and what a dry run lists,
//! 5. nobody is using the tool or its folders.
//!
//! All of this is checked for the preview, and again right before the command.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use regex::Regex;
use serde::Serialize;

use crate::{
    Cleaner, GuardedPath, Rule, ScanReport, Selection, SkipReason, Tier,
    action::SpaceReturns,
    clean::Skipped,
    guard::path_key,
    in_use::Activity,
    journal::{Event, Journal},
    measure::Meter,
    mover::Stop,
    pattern::PathSet,
    rule::{ActionType, Category, Location, SizeMethod, SizeParser, Tool},
    tool::{Version, VersionRange},
    walk::Cancelled,
};

/// Lines of a dry run that a preview keeps.
const PREVIEW_LINES: usize = 50;

/// Simulators live here. `simctl` can use other places, but only if told to.
const SIMULATORS: &str = "Library/Developer/CoreSimulator/Devices";

/// A command that passed all checks. Only [`Cleaner::plan`] and
/// [`Cleaner::plan_models`] can make one.
#[derive(Clone, Debug, Serialize)]
pub struct PlannedCommand {
    pub rule_id: String,
    pub category: Category,
    pub tier: Tier,
    pub command: Vec<String>,
    /// Always `false`.
    pub(crate) undoable: bool,
    pub(crate) space_returns: SpaceReturns,
    /// The program that would run, and its version.
    pub program: PathBuf,
    pub version: String,
    /// The folders it cleans. Empty if only the tool knows.
    pub paths: Vec<GuardedPath>,
    /// `None` if unknown.
    pub reclaimable_bytes: Option<u64>,
    /// The command may free less than `reclaimable_bytes`.
    pub upper_bound: bool,
    /// `None` if the tool cannot tell in advance what it will do.
    pub dry_run: Option<DryRun>,
    pub rebuild_notes: String,
    pub warning: Option<String>,
}

impl PlannedCommand {
    pub(crate) fn skipped(&self, reason: SkipReason) -> Skipped {
        Skipped {
            rule_id: self.rule_id.clone(),
            tier: self.tier,
            path: None,
            reclaimable_bytes: self.reclaimable_bytes,
            reason,
        }
    }
}

/// What the tool itself says it would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DryRun {
    pub command: Vec<String>,
    /// The first lines it printed.
    pub lines: Vec<String>,
    /// How many more there were.
    pub more_lines: usize,
}

/// A command that was started. It may have deleted something even if it failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ran {
    /// Of the entry in the journal.
    pub id: String,
    pub rule_id: String,
    pub tier: Tier,
    pub command: Vec<String>,
    /// `None` if it did not end by itself.
    pub exit_code: Option<i32>,
    /// Why it did not succeed.
    pub error: Option<String>,
    /// How much smaller the rule's folders are now, or what the tool reports.
    /// `None` if unknown. The space is free already.
    pub freed_bytes: Option<u64>,
}

/// What to run, and what the journal says about it.
pub(crate) struct CommandOrder<'a> {
    pub rule_id: &'a str,
    pub tier: Tier,
    pub command: &'a [String],
    pub program: &'a Path,
    pub version: &'a str,
    /// Of what the command works on. `None` if unknown.
    pub size_before: Option<u64>,
}

/// The answers of a tool.
struct Answers {
    program: PathBuf,
    version: String,
    dry_run: Option<DryRun>,
}

impl Cleaner<'_> {
    /// `None` if the rule has no command or found nothing.
    pub(crate) fn plan_command(
        &self,
        rule: &Rule,
        report: &ScanReport,
        selection: &Selection,
        activity: &mut Activity,
    ) -> Option<Result<PlannedCommand, Skipped>> {
        if rule.action.kind != ActionType::NativeCommand {
            return None;
        }
        let tier = rule.effective_tier();
        let selected = selection.includes(tier, &rule.id);
        let finding = report.findings.iter().find(|f| f.rule_id == rule.id);
        // Only the tool could tell, and it is not going to be asked.
        let unknown = !selected || rule.size.method != SizeMethod::Command;
        if finding.is_none() && unknown {
            return None;
        }
        let mut size = finding.map(|f| f.reclaimable_bytes);
        let paths: Vec<GuardedPath> =
            finding.iter().flat_map(|f| &f.items).map(|item| item.path.clone()).collect();

        let mut check = || {
            if !selected {
                return Err(SkipReason::NotSelected);
            }
            self.rule(&rule.id, ActionType::NativeCommand)?;
            let command = rule.action.command.clone().ok_or(SkipReason::ReviewOnly)?;
            // A tool does not know what other rules or `never_touch` protect.
            if let Some(kept) = report.withheld.iter().find(|w| w.rule_id == rule.id) {
                return Err(SkipReason::ToolReach(kept.path.clone()));
            }
            if finding.is_some_and(|f| f.items.iter().any(|item| !item.complete)) {
                return Err(SkipReason::Incomplete);
            }
            self.check_idle(rule, &paths.iter().collect::<Vec<_>>(), activity)?;
            let answers = self.question(rule, &paths, true)?;
            if finding.is_none() {
                size = self.reported_size(rule, &answers.program)?;
                if size == Some(0) {
                    return Err(SkipReason::NothingToClean);
                }
            }
            Ok((command, answers))
        };
        let result = check();
        Some(match result {
            Ok((command, answers)) => Ok(PlannedCommand {
                rule_id: rule.id.clone(),
                category: rule.category,
                tier,
                command,
                undoable: false,
                space_returns: SpaceReturns::Immediately,
                program: answers.program,
                version: answers.version,
                paths,
                reclaimable_bytes: size,
                upper_bound: rule.size.upper_bound,
                dry_run: answers.dry_run,
                rebuild_notes: rule.rebuild.notes.clone(),
                warning: rule.warning.clone(),
            }),
            Err(reason) => Err(Skipped {
                rule_id: rule.id.clone(),
                tier,
                path: None,
                reclaimable_bytes: size,
                reason,
            }),
        })
    }

    pub(crate) fn run_command(
        &self,
        planned: &PlannedCommand,
        run_id: &str,
        journal: &mut Journal,
        activity: &mut Activity,
    ) -> Result<Ran, Stop> {
        let rule = self.rule(&planned.rule_id, ActionType::NativeCommand)?;
        self.guard.check_rule(&rule.id).map_err(|why| SkipReason::Guard(why.to_string()))?;
        if rule.action.command.as_ref() != Some(&planned.command) {
            return Err(SkipReason::Changed.into());
        }
        let measured = self.folder_size(rule, &planned.paths)?;
        let answers = self.question(rule, &planned.paths, false)?;
        if (&answers.program, &answers.version) != (&planned.program, &planned.version) {
            return Err(
                SkipReason::ToolCheck("another version was installed just now".into()).into()
            );
        }
        let program = &answers.program;
        let before = match rule.size.method {
            SizeMethod::DuAllocated => Some(measured),
            SizeMethod::Command => self.reported_size(rule, program)?,
        };
        self.check_idle(rule, &planned.paths.iter().collect::<Vec<_>>(), activity)?;

        let order = CommandOrder {
            rule_id: &planned.rule_id,
            tier: planned.tier,
            command: &planned.command,
            program,
            version: &answers.version,
            size_before: before,
        };
        self.execute(&order, run_id, journal, || match rule.size.method {
            SizeMethod::DuAllocated => self.folder_size(rule, &planned.paths).ok(),
            SizeMethod::Command => self.reported_size(rule, program).ok().flatten(),
        })
    }

    /// Runs a command that passed all checks, with a record before and after.
    pub(crate) fn execute(
        &self,
        order: &CommandOrder,
        run_id: &str,
        journal: &mut Journal,
        size_after: impl FnOnce() -> Option<u64>,
    ) -> Result<Ran, Stop> {
        let mut record = |event| journal.append(run_id, order.rule_id, order.tier, event);
        let intent_id = record(Event::CommandIntent {
            command: order.command.to_vec(),
            program: order.program.display().to_string(),
            version: order.version.into(),
        })?;
        let result = self.tools.clean(order.program, order.command);
        let (exit_code, error) = match &result {
            Ok(finished) => (finished.exit_code, finished.problem.clone()),
            Err(not_started) => (None, Some(not_started.clone())),
        };
        let after = if result.is_ok() { size_after() } else { None };
        let freed_bytes =
            order.size_before.zip(after).map(|(before, after)| before.saturating_sub(after));
        let id = record(Event::CommandRan {
            intent_id,
            command: order.command.to_vec(),
            exit_code,
            freed_bytes,
            error: error.clone(),
        })?;
        result.map_err(SkipReason::Failed)?;
        Ok(Ran {
            id,
            rule_id: order.rule_id.into(),
            tier: order.tier,
            command: order.command.to_vec(),
            exit_code,
            error,
            freed_bytes,
        })
    }

    /// Asks the tool everything that has to be known before it may delete. The
    /// dry run is only repeated if there is something to check in it.
    fn question(
        &self,
        rule: &Rule,
        paths: &[GuardedPath],
        for_preview: bool,
    ) -> Result<Answers, SkipReason> {
        let tool = rule.tool.as_ref().ok_or(SkipReason::ReviewOnly)?;
        let (program, version) = self.check_tool(tool)?;
        for location in &tool.locations {
            self.check_location(&program, location, paths)?;
        }
        let dry_run = match &rule.action.dry_run_command {
            Some(command) if for_preview || rule.action.dry_run_paths.is_some() => {
                Some(self.rehearse(rule, &program, command)?)
            }
            _ => None,
        };
        Ok(Answers { program, version, dry_run })
    }

    /// Finds the tool, and checks its version and everything else that has to be true.
    pub(crate) fn check_tool(&self, tool: &Tool) -> Result<(PathBuf, String), SkipReason> {
        let (program, version) = self.detect(tool)?;
        for check in &tool.checks {
            let answer = self.tools.ask(&program, &check.command).map_err(SkipReason::ToolCheck)?;
            let pattern = Regex::new(&check.pattern)
                .map_err(|e| SkipReason::ToolCheck(format!("bad rule: {e}")))?;
            if !pattern.is_match(answer.stdout.trim()) {
                return Err(SkipReason::ToolCheck(check.otherwise.clone()));
            }
        }
        Ok((program, version))
    }

    /// Finds the first copy of the tool that works, like a shell would.
    fn detect(&self, tool: &Tool) -> Result<(PathBuf, String), SkipReason> {
        let wanted = VersionRange::parse(&tool.versions)
            .ok_or_else(|| SkipReason::ToolCheck("bad rule: tool.versions".into()))?;
        let mut problem = None;
        for program in self.tools.find(&tool.name) {
            match self.tools.ask(&program, &tool.version_command) {
                Ok(answer) => {
                    return match Version::find(&answer.stdout) {
                        Some((version, text)) if wanted.contains(&version) => {
                            Ok((program, text.into()))
                        }
                        Some((_, text)) => Err(SkipReason::ToolVersion {
                            found: text.into(),
                            wanted: wanted.to_string(),
                        }),
                        None => Err(SkipReason::ToolCheck(format!(
                            "{} does not say its version",
                            program.display()
                        ))),
                    };
                }
                // E.g. a version manager's stand-in without a version chosen.
                Err(e) => problem = problem.or(Some(e)),
            }
        }
        Err(problem
            .map_or_else(|| SkipReason::ToolNotFound(tool.name.clone()), SkipReason::ToolCheck))
    }

    /// The tool's settings may send it anywhere, so it has to name a real folder
    /// inside one of those the scan checked.
    fn check_location(
        &self,
        program: &Path,
        location: &Location,
        paths: &[GuardedPath],
    ) -> Result<(), SkipReason> {
        let answer = self.tools.ask(program, &location.command).map_err(SkipReason::ToolCheck)?;
        let mut lines = answer.stdout.lines().filter(|line| !line.trim().is_empty());
        let (Some(folder), None) = (lines.next(), lines.next()) else {
            let command = location.command.join(" ");
            return Err(SkipReason::ToolCheck(format!("'{command}' did not name one folder")));
        };
        let mut folder = PathBuf::from(folder);
        folder.extend(&location.subfolder);

        self.guard.check_change(&folder).map_err(|why| SkipReason::Guard(why.to_string()))?;
        let real = match fs::canonicalize(&folder) {
            Ok(real) => real,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(SkipReason::NothingToClean);
            }
            Err(e) => return Err(SkipReason::ToolCheck(format!("{}: {e}", folder.display()))),
        };
        self.guard.admit_change(&folder).map_err(|why| SkipReason::Guard(why.to_string()))?;
        let key = path_key(&folder);
        let is_inside = |item: &GuardedPath| match (&key, path_key(item.as_path())) {
            (Ok(key), Ok(item)) => key.starts_with(&item),
            _ => false,
        };
        if path_key(&real) != key || !paths.iter().any(is_inside) {
            return Err(SkipReason::ToolCheck(format!(
                "it is set up to work in {}, which this rule does not cover",
                real.display()
            )));
        }
        Ok(())
    }

    /// Runs the dry run and checks every path it lists.
    fn rehearse(
        &self,
        rule: &Rule,
        program: &Path,
        command: &[String],
    ) -> Result<DryRun, SkipReason> {
        let answer = self.tools.ask(program, command).map_err(SkipReason::ToolCheck)?;
        if let Some(pattern) = &rule.action.dry_run_paths {
            let bad_rule = |e: String| SkipReason::ToolCheck(format!("bad rule: {e}"));
            let pattern = Regex::new(pattern).map_err(|e| bad_rule(e.to_string()))?;
            let never_touch = self.never_touch(rule)?;
            if answer.truncated {
                let why = format!("'{}' lists too much to check", command.join(" "));
                return Err(SkipReason::ToolCheck(why));
            }
            for line in answer.stdout.lines() {
                let Some(path) = pattern.captures(line).and_then(|found| found.get(1)) else {
                    // The tool may have changed its wording since the rule was
                    // written, so a path that nobody checked is a no.
                    if line.split_whitespace().any(|word| word.starts_with('/')) {
                        let why = format!("cannot tell what this means: {}", line.trim());
                        return Err(SkipReason::ToolCheck(why));
                    }
                    continue;
                };
                self.check_reach(Path::new(path.as_str()), &never_touch)?;
            }
        }
        let mut lines: Vec<String> =
            answer.stdout.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
        let more_lines = lines.len().saturating_sub(PREVIEW_LINES);
        lines.truncate(PREVIEW_LINES);
        Ok(DryRun { command: command.to_vec(), lines, more_lines })
    }

    /// Checks a path that a tool wants to delete, both as written and where it
    /// really is. The tool may have links of its own on the way.
    fn check_reach(&self, path: &Path, never_touch: &PathSet) -> Result<(), SkipReason> {
        let real = match (path.parent().map(fs::canonicalize), path.file_name()) {
            (Some(Ok(parent)), Some(name)) => Some(parent.join(name)),
            // Its folder is gone or cannot be seen, so the text has to do.
            _ => None,
        };
        for path in [Some(path), real.as_deref()].into_iter().flatten() {
            if self.guard.check_change(path).is_err() || never_touch.covers(path) {
                return Err(SkipReason::ToolReach(path.display().to_string()));
            }
        }
        Ok(())
    }

    fn never_touch(&self, rule: &Rule) -> Result<PathSet, SkipReason> {
        PathSet::new(&rule.never_touch, self.guard.home())
            .map_err(|e| SkipReason::NeverTouch(e.to_string()))
    }

    /// Checks and measures the rule's folders. A missing one counts as empty.
    pub(crate) fn folder_size(
        &self,
        rule: &Rule,
        paths: &[GuardedPath],
    ) -> Result<u64, SkipReason> {
        let never_touch = self.never_touch(rule)?;
        let mut meter = Meter::default();
        let mut total = 0;
        for path in paths {
            let path = path.as_path();
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                _ => {}
            }
            self.guard.admit_change(path).map_err(|why| SkipReason::Guard(why.to_string()))?;
            crate::preflight::check(path, self.guard.home()).map_err(SkipReason::Protected)?;
            let now =
                meter.measure(path, &never_touch).map_err(|Cancelled| SkipReason::Incomplete)?;
            if let Some(inner) = now.forbidden {
                return Err(SkipReason::NeverTouch(inner.display().to_string()));
            }
            if !now.gaps.is_empty() {
                return Err(SkipReason::Incomplete);
            }
            total += now.reclaimable;
        }
        Ok(total)
    }

    /// The size only the tool knows. `None` if it does not say.
    fn reported_size(&self, rule: &Rule, program: &Path) -> Result<Option<u64>, SkipReason> {
        let (Some(command), Some(parser)) = (&rule.size.command, rule.size.parse) else {
            return Ok(None);
        };
        let Ok(answer) = self.tools.ask(program, command) else { return Ok(None) };
        match parser {
            SizeParser::DockerBuildCache => Ok(docker_build_cache(&answer.stdout)),
            SizeParser::SimctlUnavailable => {
                let Some(folders) = unavailable_simulators(&answer.stdout) else { return Ok(None) };
                self.simulator_size(rule, &folders)
            }
        }
    }

    fn simulator_size(&self, rule: &Rule, folders: &[PathBuf]) -> Result<Option<u64>, SkipReason> {
        let all = path_key(&self.guard.home().join(SIMULATORS));
        let mut paths = Vec::new();
        for folder in folders {
            let is_simulator = match (&all, path_key(folder)) {
                (Ok(all), Ok(folder)) => folder.len() == all.len() + 1 && folder.starts_with(all),
                _ => false,
            };
            if !is_simulator {
                return Err(SkipReason::ToolReach(folder.display().to_string()));
            }
            if fs::symlink_metadata(folder).is_ok_and(|meta| meta.is_dir()) {
                let admitted = self.guard.admit(folder);
                paths.push(admitted.map_err(|why| SkipReason::Guard(why.to_string()))?);
            }
        }
        match self.folder_size(rule, &paths) {
            Ok(0) if !folders.is_empty() => Ok(None),
            Ok(size) => Ok(Some(size)),
            Err(SkipReason::Incomplete) => Ok(None),
            Err(reason) => Err(reason),
        }
    }
}

/// Reads `docker system df --format '{{json .}}'`: one object per line.
fn docker_build_cache(output: &str) -> Option<u64> {
    output.lines().find_map(|line| {
        let row: serde_json::Value = serde_json::from_str(line).ok()?;
        if row["Type"] != "Build Cache" {
            return None;
        }
        // Like "1.2GB" or "1.2GB (40%)".
        docker_bytes(row["Reclaimable"].as_str()?.split_whitespace().next()?)
    })
}

/// Docker rounds to about four digits and uses decimal units.
pub(crate) fn docker_bytes(text: &str) -> Option<u64> {
    let unit = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let (number, unit) = text.split_at(unit);
    let factor = match unit {
        "B" => 1e0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => return None,
    };
    Some((number.parse::<f64>().ok()? * factor) as u64)
}

/// The device folders of the simulators that no installed runtime can start,
/// from `simctl list -j devices`. `None` if the output looks different.
fn unavailable_simulators(output: &str) -> Option<Vec<PathBuf>> {
    let list: serde_json::Value = serde_json::from_str(output).ok()?;
    let mut folders = Vec::new();
    for device in list["devices"].as_object()?.values().map(|v| v.as_array()) {
        for device in device? {
            if !device["isAvailable"].as_bool()? {
                // `dataPath` is the folder "data" in the device's folder.
                folders.push(Path::new(device["dataPath"].as_str()?).parent()?.to_path_buf());
            }
        }
    }
    Some(folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dockers_report_is_understood() {
        let output = r#"{"Active":"1","Reclaimable":"121.8MB (3%)","Size":"3.784GB","TotalCount":"9","Type":"Images"}
{"Active":"0","Reclaimable":"1.234GB","Size":"2GB","TotalCount":"7","Type":"Build Cache"}
"#;
        assert_eq!(docker_build_cache(output), Some(1_234_000_000));
        assert_eq!(docker_build_cache(&output.replace("1.234GB", "0B")), Some(0));
        assert_eq!(docker_build_cache(&output.replace("1.234GB", "20.5kB (7%)")), Some(20_500));
        for broken in ["", "Build Cache", &output.replace("1.234GB", "lots")] {
            assert_eq!(docker_build_cache(broken), None);
        }
    }

    #[test]
    fn only_unavailable_simulators_count() {
        let output = r#"{"devices": {
            "com.apple.CoreSimulator.SimRuntime.iOS-26-0": [
                {"dataPath": "/h/Devices/A/data", "isAvailable": true, "udid": "A"}],
            "com.apple.CoreSimulator.SimRuntime.iOS-17-0": [
                {"dataPath": "/h/Devices/B/data", "isAvailable": false, "udid": "B"}]
        }}"#;
        assert_eq!(unavailable_simulators(output), Some(vec!["/h/Devices/B".into()]));
        assert_eq!(unavailable_simulators(r#"{"devices": {}}"#), Some(vec![]));
        for broken in ["", "{}", &output.replace("isAvailable", "available")] {
            assert_eq!(unavailable_simulators(broken), None);
        }
    }
}
