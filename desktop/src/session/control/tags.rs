// SPDX-License-Identifier: GPL-3.0-or-later
//! Words that a page of remote controls is found by. They are kept in small
//! letters, so that "Mix" and "mix" are the same.

/// Most words on one page, and most letters in one of them.
pub const MOST: usize = 8;
pub const LONGEST: usize = 24;

/// One word as it is kept. None if nothing is left of it.
pub fn clean(text: &str) -> Option<String> {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(
            word.chars()
                .filter(|c| !c.is_control() && *c != ',')
                .flat_map(char::to_lowercase),
        );
    }
    let out: String = out.chars().take(LONGEST).collect();
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}
/// What somebody typed, with commas between the words.
pub fn parse(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for tag in text.split(',').filter_map(clean) {
        if out.len() < MOST && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}
pub fn valid(tags: &[String]) -> bool {
    tags.len() <= MOST
        && tags
            .iter()
            .enumerate()
            .all(|(i, t)| clean(t).as_ref() == Some(t) && !tags[..i].contains(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_kept_once_and_in_small_letters() {
        assert_eq!(
            parse(" Mix, perform ,MIX,, Slow   move"),
            ["mix", "perform", "slow move"]
        );
        assert!(parse(" , ").is_empty());
        let long = "x".repeat(60);
        assert_eq!(parse(&long)[0].len(), LONGEST);
        let many: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        assert_eq!(parse(&many.join(",")).len(), MOST);
        for text in ["a, b", "Größe, ß", "one two  three", "İ"] {
            assert!(valid(&parse(text)), "{text}");
        }
        for bad in [
            vec!["Mix"],
            vec![""],
            vec!["a", "a"],
            vec!["a,b"],
            vec![" a"],
        ] {
            let bad: Vec<String> = bad.into_iter().map(Into::into).collect();
            assert!(!valid(&bad), "{bad:?}");
        }
    }
}
