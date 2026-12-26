//! Compares version numbers that people made up.

use std::cmp::Ordering;

#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    /// Without leading zeros, so that a longer one is larger.
    Number(&'a str),
    Word(String),
}

fn parts(version: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = version.trim();
    if let Some(number) = rest.strip_prefix(['v', 'V'])
        && number.starts_with(|c: char| c.is_ascii_digit())
    {
        rest = number;
    }
    while let Some(first) = rest.chars().next() {
        let kind = |c: char| (c.is_ascii_digit(), c.is_alphabetic());
        let end = rest.find(|c| kind(c) != kind(first)).unwrap_or(rest.len());
        let (part, tail) = rest.split_at(end);
        match kind(first) {
            (true, _) => parts.push(Part::Number(part.trim_start_matches('0'))),
            (_, true) => parts.push(Part::Word(part.to_lowercase())),
            // Dots, spaces and the like only separate.
            _ => {}
        }
        rest = tail;
    }
    parts
}

/// `2.10` is newer than `2.9`, `2.0` than `2.0b3`, and `2.0` is the same as `2`.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (parts(a), parts(b));
    let zero = Part::Number("");
    for i in 0..a.len().max(b.len()) {
        let order = match (a.get(i).unwrap_or(&zero), b.get(i).unwrap_or(&zero)) {
            (Part::Number(a), Part::Number(b)) => a.len().cmp(&b.len()).then(a.cmp(b)),
            (Part::Word(a), Part::Word(b)) => a.cmp(b),
            // A word means a test version: 2.0 beta comes before 2.0 and 2.0.1.
            (Part::Number(_), Part::Word(_)) => Ordering::Greater,
            (Part::Word(_), Part::Number(_)) => Ordering::Less,
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

pub fn is_newer(candidate: &str, than: &str) -> bool {
    compare(candidate, than) == Ordering::Greater
}

/// Whether there is anything to compare. "latest" says nothing.
pub fn is_version(text: &str) -> bool {
    text.len() <= 100
        && text.contains(|c: char| c.is_ascii_digit())
        && !text.contains(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_like_people_do() {
        for (older, newer) in [
            ("2.9", "2.10"),
            ("1.0", "1.0.1"),
            ("2.0b3", "2.0"),
            ("2.0b3", "2.0.1"),
            ("2.0-beta.2", "2.0-beta.10"),
            ("2.0 alpha", "2.0 beta"),
            ("2.0-rc1", "2.0"),
            ("v1.2", "1.3"),
            ("1.2.3 (456)", "1.2.3 (457)"),
            ("20260101", "20260102"),
            ("99999999999999999999998", "99999999999999999999999"),
            ("", "1"),
        ] {
            assert!(is_newer(newer, older), "{newer} > {older}");
            assert!(!is_newer(older, newer), "{older} < {newer}");
        }
        for (a, b) in [("2", "2.0.0"), ("1.02", "1.2"), ("V3.1", "3.1"), ("1-0", "1.0")] {
            assert_eq!(compare(a, b), Ordering::Equal, "{a} = {b}");
        }
    }

    #[test]
    fn some_texts_are_no_versions() {
        assert!(is_version("3.7.10"));
        for text in ["latest", "", "1\n2"] {
            assert!(!is_version(text), "{text}");
        }
    }
}
