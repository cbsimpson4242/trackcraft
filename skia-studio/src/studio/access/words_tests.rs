// SPDX-License-Identifier: GPL-3.0-or-later
//! What a screen reader is told in another language.
use super::*;
use crate::{
    lang::{holding, made, say},
    studio::{commands::tests::every_page, languages},
};
use std::collections::BTreeSet;

/// In a language that marks its words, no name, value or text is without them.
#[test]
fn everything_that_a_reader_is_told_can_be_translated() -> anyhow::Result<()> {
    let word = |t: &str| {
        let words = t.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() > 1);
        words.into_iter().any(|w| !made::SAME.contains(&w))
    };
    let mut bad = BTreeSet::new();
    let mut seen = 0;
    holding(Some(made::marked()), || {
        every_page(&mut |a| {
            shell_tests::see(a);
            let names = shell_tests::names(a);
            let (tree, _) = a.access_tree(true);
            let page = format!("{:?}", a.sheet());
            for n in &tree.nodes {
                seen += 1;
                for (what, t) in [("name", &n.name), ("value", &n.value)] {
                    let own = names.iter().any(|name| t.contains(name)) || t.starts_with(&*std::env::temp_dir().to_string_lossy());
                    if word(t) && !t.contains(made::MARK) && !own {
                        bad.insert(format!("{page}: {what} of {:?} {}: {t}", n.role, n.name));
                    }
                }
            }
        })
    })?;
    println!("{seen} things looked at");
    let all: Vec<_> = bad.into_iter().collect();
    anyhow::ensure!(all.is_empty(), "{} are in no language\n{}", all.len(), all.join("\n"));
    Ok(())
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
