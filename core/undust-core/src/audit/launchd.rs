//! The settings files of launch agents and daemons, see launchd.plist(5).

use plist::{Dictionary, Value};

/// What Undust needs to know from one settings file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchConfig {
    pub label: Option<String>,
    /// What gets started: `Program`, or else the first of `ProgramArguments`.
    pub program: Option<String>,
    /// `BundleProgram`: a path inside the app that owns the file.
    pub bundle_program: Option<String>,
    /// Everything after the program's own name.
    pub arguments: Vec<String>,
    /// The file itself says "off". macOS may know better, see `btm.rs`.
    pub disabled: bool,
    /// Libraries that are loaded into the program.
    pub injected: Option<String>,
    /// Keys that are there but have the wrong type.
    pub invalid: Vec<&'static str>,
}

/// Returns `None` if this is not a dictionary, so not a launchd file at all.
pub fn parse(value: &Value) -> Option<LaunchConfig> {
    let dict = value.as_dictionary()?;
    let mut config = LaunchConfig::default();
    config.label = text(dict, "Label", &mut config.invalid);
    config.program = text(dict, "Program", &mut config.invalid);
    config.bundle_program = text(dict, "BundleProgram", &mut config.invalid);
    config.disabled = dict.get("Disabled").and_then(Value::as_boolean).unwrap_or(false);

    if let Some(value) = dict.get("ProgramArguments") {
        let strings: Option<Vec<String>> = value
            .as_array()
            .and_then(|list| list.iter().map(|v| v.as_string().map(String::from)).collect());
        match strings {
            Some(list) => {
                let mut list = list.into_iter();
                let name = list.next().filter(|name| !name.is_empty());
                if config.program.is_none() {
                    config.program = name;
                }
                config.arguments = list.collect();
            }
            None => config.invalid.push("ProgramArguments"),
        }
    }
    config.injected = dict
        .get("EnvironmentVariables")
        .and_then(Value::as_dictionary)
        .and_then(|env| env.get("DYLD_INSERT_LIBRARIES"))
        .and_then(Value::as_string)
        .filter(|libraries| !libraries.is_empty())
        .map(String::from);
    Some(config)
}

fn text(dict: &Dictionary, key: &'static str, invalid: &mut Vec<&'static str>) -> Option<String> {
    let value = dict.get(key)?;
    match value.as_string() {
        Some(text) if !text.is_empty() => Some(text.to_string()),
        Some(_) => None,
        None => {
            invalid.push(key);
            None
        }
    }
}

/// How a program that only runs other code gets that code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Code<'a> {
    /// A script file, as written in the arguments.
    Script(&'a str),
    /// Right in the arguments, as with `sh -c`.
    Inline,
}

/// `None` if `program` is not a shell or another interpreter. macOS ships these
/// signed by Apple, which says nothing about the script.
pub fn interpreted<'a>(program: &str, arguments: &'a [String]) -> Option<Code<'a>> {
    let name = program.rsplit('/').next().unwrap_or(program);
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let inline: &[char] = match base {
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "csh" | "tcsh" | "fish" => &['c'],
        "python" | "Python" | "pythonw" => &['c', 'm'],
        "perl" | "ruby" | "osascript" => &['e'],
        "node" => &['e', 'p'],
        "php" => &['r'],
        "env" => {
            // `env NAME=value program arguments…`
            let start = arguments.iter().position(|a| !a.starts_with('-') && !a.contains('='))?;
            return interpreted(&arguments[start], &arguments[start + 1..]);
        }
        _ => return None,
    };
    for argument in arguments {
        match argument.strip_prefix('-') {
            // Long options, `--` and a lone `-`, which means standard input.
            Some("" | "-") => {}
            Some(flag) if flag.starts_with('-') => {}
            // Short options can be joined: `sh -lc`.
            Some(flags) if flags.contains(inline) => return Some(Code::Inline),
            Some(_) => {}
            None => return Some(Code::Script(argument)),
        }
    }
    Some(Code::Inline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::plist;

    fn config(body: &str) -> LaunchConfig {
        let xml = format!("<plist version=\"1.0\"><dict>{body}</dict></plist>");
        parse(&plist::parse(xml.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn program_wins_over_program_arguments() {
        let arguments = "<key>ProgramArguments</key>\
             <array><string>/a/first</string><string>-x</string></array>";
        let both = config(&format!("<key>Program</key><string>/a/program</string>{arguments}"));
        assert_eq!(both.program.as_deref(), Some("/a/program"));
        assert_eq!(both.arguments, ["-x"]);
        assert_eq!(config(arguments).program.as_deref(), Some("/a/first"));
    }

    #[test]
    fn wrong_types_are_noted_and_the_rest_is_kept() {
        let bad = config(
            "<key>Label</key><integer>4</integer><key>Program</key><string>/x</string>\
             <key>ProgramArguments</key><array><string>/y</string><true/></array>",
        );
        assert_eq!(bad.invalid, ["Label", "ProgramArguments"]);
        assert_eq!(bad.program.as_deref(), Some("/x"));
        assert_eq!(config("<key>ProgramArguments</key><array/>"), LaunchConfig::default());
        assert_eq!(parse(&Value::Array(Vec::new())), None);
    }

    #[test]
    fn finds_libraries_that_are_loaded_into_the_program() {
        let env = |name: &str| {
            config(&format!(
                "<key>EnvironmentVariables</key><dict><key>{name}</key><string>/l</string></dict>"
            ))
            .injected
        };
        assert_eq!(env("DYLD_INSERT_LIBRARIES").as_deref(), Some("/l"));
        assert_eq!(env("PATH"), None);
    }

    #[test]
    fn finds_the_script_behind_an_interpreter() {
        let check = |line: &str| {
            let words: Vec<String> = line.split(' ').map(String::from).collect();
            interpreted(&words[0], &words[1..]).map(|code| match code {
                Code::Script(path) => path.to_string(),
                Code::Inline => "inline".to_string(),
            })
        };
        for (line, expected) in [
            ("/bin/sh /a/b.sh -c", Some("/a/b.sh")),
            ("/bin/bash -l /a/b.sh", Some("/a/b.sh")),
            ("/bin/zsh -lc curl", Some("inline")),
            ("/bin/zsh --login", Some("inline")),
            ("/usr/bin/env A=b python3.12 /a.py", Some("/a.py")),
            ("/usr/bin/python3 -m http.server", Some("inline")),
            ("/usr/bin/osascript -e beep", Some("inline")),
            ("/usr/bin/env /a/tool", None),
            ("/usr/bin/env", None),
            ("/usr/bin/defaults write", None),
            ("/a/bashful /x", None),
        ] {
            assert_eq!(check(line).as_deref(), expected, "{line}");
        }
    }
}
