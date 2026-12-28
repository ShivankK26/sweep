//! Questions to the user. No answer is never a yes.

use std::{collections::BTreeSet, io};

/// `None` at the end of the input.
fn read_line() -> io::Result<Option<String>> {
    let mut line = String::new();
    Ok((io::stdin().read_line(&mut line)? > 0).then_some(line))
}

/// Shows `text` and a question about a list with numbers from 1 to `last`. `None` if there is
/// no answer, or an empty one.
pub fn which(text: &str, last: usize) -> io::Result<Option<BTreeSet<usize>>> {
    let mut out = text.to_string();
    loop {
        out.push_str("Which ones? For example 1 3-5, or all. Nothing means none: ");
        // Nobody reads this, so nobody can answer either.
        if !crate::print(&out)? {
            return Ok(None);
        }
        let Some(answer) = read_line()? else {
            crate::print("\n")?;
            return Ok(None);
        };
        match parse_numbers(&answer, last) {
            Ok(numbers) => return Ok(Some(numbers).filter(|numbers| !numbers.is_empty())),
            Err(why) => out = format!("{}. ", crate::table::printable(&why)),
        }
    }
}

/// Shows `question` and waits for a yes.
pub fn yes(question: &str) -> io::Result<bool> {
    if !crate::print(&format!("{question} [y/N] "))? {
        return Ok(false);
    }
    let answer = read_line()?;
    if answer.is_none() {
        crate::print("\n")?;
    }
    Ok(answer.is_some_and(|a| ["y", "yes"].contains(&a.trim().to_lowercase().as_str())))
}

/// Reads "1 3-5" or "all". Numbers go from 1 to `last`.
fn parse_numbers(text: &str, last: usize) -> Result<BTreeSet<usize>, String> {
    if text.trim().eq_ignore_ascii_case("all") {
        return Ok((1..=last).collect());
    }
    let mut numbers = BTreeSet::new();
    for part in text.split(|c: char| c.is_whitespace() || c == ',').filter(|p| !p.is_empty()) {
        let number = |text: &str| {
            text.parse::<usize>()
                .ok()
                .filter(|n| (1..=last).contains(n))
                .ok_or_else(|| format!("'{part}' is not in the list, which goes from 1 to {last}"))
        };
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to) = (number(from)?, number(to)?);
        if from > to {
            return Err(format!("'{part}' goes backwards"));
        }
        numbers.extend(from..=to);
    }
    Ok(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_without_guessing() {
        let read = |text| parse_numbers(text, 9).map(|n| n.into_iter().collect::<Vec<_>>());
        assert_eq!(read(" 3, 1 5-7 6\n"), Ok(vec![1, 3, 5, 6, 7]));
        assert_eq!(read("All\n").unwrap().len(), 9);
        assert_eq!(read(" \n"), Ok(vec![]));
        for wrong in ["0", "10", "1-10", "5-3", "-3", "1-", "x", "1 all", "1.5", "1-2-3"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }
}
