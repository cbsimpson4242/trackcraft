// SPDX-License-Identifier: GPL-3.0-or-later
//! What a screen reader is told in another language.
use super::*;
use crate::{
    lang::{holding, made, say},
    studio::{languages, windows::tests::small},
};
use std::collections::{BTreeMap, BTreeSet};

/// The first word of a text that did not go through the language, which marks
/// every word of its own. Names that somebody gave stay as they are.
fn unsaid(text: &str, given: &[String]) -> Option<String> {
    let mut rest = text.to_string();
    for name in given {
        rest = without(&rest, name);
    }
    // Places of files, and the names of fields in braces.
    let taken = |w: &str| w.contains('/') || w.starts_with('{') || w.ends_with('}');
    // "Bb" and "C#4" are keys.
    let key = |w: &str| {
        let w = w.trim_end_matches(|c: char| !c.is_alphanumeric());
        w.len() < 3 && w.starts_with(|c| ('A'..='G').contains(&c)) && w.ends_with(['b', '#'])
    };
    let own = |w: &&str| {
        let parts = w.split(|c: char| !c.is_alphabetic()).filter(|p| p.chars().count() > 1);
        let word = parts.into_iter().any(|p| !made::SAME.contains(&p));
        word && !w.contains(made::MARK) && !taken(w) && !key(w)
    };
    rest.split_whitespace().find(own).map(String::from)
}
/// A text without a name, where that stands as a word of its own.
fn without(text: &str, name: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(name) {
        let (before, after) = (&rest[..at], &rest[at + name.len()..]);
        let joined = before.ends_with(char::is_alphanumeric) || after.starts_with(char::is_alphanumeric);
        out += before;
        out += if joined { name } else { " " };
        rest = after;
    }
    out + rest
}
/// What the help says stands in files of its own, and not every language has
/// them all.
fn of_help(a: &Studio, tree: &tree::Tree) -> impl Fn(usize, &str) -> bool {
    let program: BTreeSet<String> = commands::registry().list.iter().map(|c| c.about.text().to_string()).collect();
    let kept = a.access.about.borrow();
    let mut told: BTreeSet<String> = kept.1.values().filter(|t| !program.contains(*t)).cloned().collect();
    for t in help::article::english().topics() {
        told.extend(t.title.clone());
    }
    // The chosen row of the manual has the text beside it.
    let manual = a.desk.help.manual.as_ref().and_then(|m| m.reader.article.as_ref());
    told.extend(manual.map(|m| a.words_of(m, false).join(" ")));
    // The panel of the help, with all that is in it.
    let mut inside = vec![false; tree.nodes.len()];
    let help = format!("{}Help", made::MARK);
    for i in 0..tree.nodes.len() {
        let n = &tree.nodes[i];
        inside[i] = inside[n.parent] || n.role == tree::Role::Panel && n.name.starts_with(&help);
    }
    move |i, text| inside[i] || told.iter().any(|t| !t.is_empty() && text.starts_with(t.as_str()))
}
/// Names that the pictures of questions and the list of devices hold.
const LONG: &str = "A project with a rather long name for the second album";
const GONE: &str = "The requested device is no longer available. For example, it has been unplugged.";
/// Looks at every name, value and text that a reader gets.
fn look(a: &mut Studio, what: &str, bad: &mut BTreeMap<String, String>) -> usize {
    shell_tests::see(a);
    let mut given = shell_tests::names(a);
    // Languages are called what they call themselves, and what the sound
    // system of the machine says is not said by the program.
    given.extend(["Deutsch", "Español", "Ogg Vorbis", "24-bit", "A set of shortcuts with a long name", LONG, GONE].map(String::from));
    given.extend([format!("{LONG}.tcs"), format!("{LONG}.tcs.bak")]);
    // A plug-in of the tests has the name of a word.
    given.insert("Listen:".into());
    // Sounds that come with the program keep their names.
    let word = |i: &session::library::Item| matches!(i.origin, session::library::Origin::Factory(t) if t.is_word());
    given.extend(session::library::factory::all().iter().filter(|i| !word(i)).map(|i| i.about.name.clone()));
    // The longest first, as one may be a part of another.
    let mut given: Vec<_> = given.into_iter().filter(|n| n.chars().count() > 1).collect();
    given.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let (tree, _) = a.access_tree(true);
    let help = of_help(a, &tree);
    for (i, n) in tree.nodes.iter().enumerate() {
        for (kind, t) in [("name", &n.name), ("value", &n.value), ("text", &n.about)] {
            if let Some(w) = unsaid(t, &given).filter(|_| !help(i, t)) {
                bad.entry(format!("{kind} of {:?}: “{w}” in “{t}”", n.role)).or_insert_with(|| what.into());
            }
        }
    }
    tree.nodes.len()
}
/// In a language that marks its words, each word of every name, value and text
/// is marked, whatever is on show.
fn marked(every: impl FnOnce(small::Look) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let (mut bad, mut seen) = (BTreeMap::new(), 0);
    holding(Some(made::marked()), || {
        every(&mut |a, what| {
            seen += look(a, what, &mut bad);
            Ok(())
        })
    })?;
    println!("{seen} things looked at");
    anyhow::ensure!(seen > 1000, "only {seen} things");
    let all: Vec<_> = bad.iter().map(|(t, at)| format!("{t}, first {at}")).collect();
    anyhow::ensure!(all.is_empty(), "{} are in no language\n{}", all.len(), all.join("\n"));
    Ok(())
}
#[test]
fn everything_that_a_reader_is_told_can_be_translated() -> anyhow::Result<()> {
    marked(|look| small::every_place("", look))
}
#[test]
fn what_a_reader_is_told_of_a_panel_can_be_translated() -> anyhow::Result<()> {
    marked(|look| small::every_panel("", look))
}
#[test]
fn what_a_reader_is_told_of_a_question_can_be_translated() -> anyhow::Result<()> {
    marked(small::every_question)
}
#[test]
fn what_a_reader_is_told_after_a_command_can_be_translated() -> anyhow::Result<()> {
    marked(small::every_opening)
}
#[test]
fn a_reader_is_told_german_and_that_it_is_german() -> anyhow::Result<()> {
    let built = languages::BUILT.iter().find(|b| b.code == "de").unwrap();
    let german = languages::known(built.file).unwrap();
    holding(Some(german), || {
        let mut a = song();
        for (id, there) in [
            ("go.settings", ["Farbschema", "Sprache"]),
            ("go.mixer", ["Lautstärke", "Panorama"]),
        ] {
            a.perform(commands::index(id))?;
            shell_tests::see(&mut a);
            let (tree, _) = a.access_tree(true);
            assert_eq!(tree.speaks, "de");
            for name in there {
                let found = tree.nodes.iter().any(|n| n.name.contains(name));
                let all: Vec<_> = tree.nodes.iter().map(|n| &n.name).collect();
                assert!(found, "{id}: no {name} in {all:?}");
            }
            // The control with the focus says what it is and its value.
            assert!(tree.focus().is_some(), "{id}");
        }
        assert_eq!(a.access_tree(true).0.nodes[0].name, "TrackCraft");
        assert_eq!(say("Volume"), "Lautstärke");
        Ok(())
    })
}
