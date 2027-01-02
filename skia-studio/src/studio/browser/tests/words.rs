// SPDX-License-Identifier: GPL-3.0-or-later
//! What the browser says about sounds in another language. Categories, tags and
//! lines are words of the program, and names are not. Files hold the English.
use super::*;
use crate::{
    lang::{self, holding},
    studio::languages,
};
use session::library::{factory, Facet};

fn tongue(code: &str) -> &'static lang::Tongue {
    let built = languages::BUILT.iter().find(|b| b.code == code).unwrap();
    languages::known(built.file).unwrap()
}
/// Every line, tag and category of a sound that comes with the program has
/// words, and its name is the one that it has everywhere.
#[test]
fn supplied_sounds_are_described_in_every_language_and_keep_their_names() {
    let all = factory::all();
    let tell = |i: &Item| {
        let a = &i.about;
        let tags: Vec<String> = a.tags.iter().map(|t| lang::tag(t).to_string()).collect();
        (i.called().to_string(), lang::known(&a.comment).words().to_string(), tags, Facet::Category.word(&a.category).to_string())
    };
    let plain: Vec<_> = all.iter().map(|i| tell(i)).collect();
    let lines = plain.iter().filter(|p| !p.1.is_empty()).count();
    assert!(lines > 1100, "{lines} lines");
    for code in ["de", "es"] {
        let there = holding(Some(tongue(code)), || all.iter().map(|i| tell(i)).collect::<Vec<_>>());
        for ((i, a), b) in all.iter().zip(&plain).zip(&there) {
            // What is one of the devices, voices of a drum and so on is called by
            // a word, as on its page.
            let word = matches!(i.origin, session::library::Origin::Factory(t) if t.is_word());
            assert!(word || a.0 == b.0, "{code}: {} is called {}", a.0, b.0);
            if i.about.comment.is_empty() {
                continue;
            }
            assert!(a.1 != b.1 || a.1 == "Boing", "{code}: {} has no line: {}", a.0, a.1);
            assert!(!b.3.is_empty() && a.2.len() == b.2.len(), "{code}: {}", a.0);
        }
        let of = |t: &str| holding(Some(tongue(code)), || lang::tag(t).to_string());
        assert_eq!(of("slow"), if code == "de" { "langsam" } else { "lento" });
        // The same word of the interface may have other words as a tag.
        assert_eq!(of("one of somebody"), "one of somebody");
    }
}
/// Typed in German, kept in English, and found by both.
#[test]
fn tags_are_typed_in_the_language_and_kept_in_english() -> Result<()> {
    let dir = tempfile::tempdir()?;
    holding(Some(tongue("de")), || {
        let mut a = open(dir.path())?;
        device(&mut a, sound::Kind::Echo)?;
        key(&mut a, "Ctrl+Shift+K")?;
        a.type_text("Spiegelsaal")?;
        keys(&mut a, "Tab Right Tab")?;
        let shown = a.browser.form.as_ref().unwrap().field("Category").to_string();
        a.type_text("langsam, warm, slow, mein Wort")?;
        keys(&mut a, "Enter")?;
        settle(&mut a)?;
        let file = library(dir.path()).join("Sound device/Spiegelsaal.tcpreset");
        let about = preset::peek(&file).ok().context("Not written")?.about;
        assert_eq!(about.tags, ["slow", "warm", "mein Wort"]);
        assert!(!about.category.is_empty());
        assert_eq!(*lang::known(&about.category).words(), *shown);
        assert!(shown == about.category || lang::english(&about.category).is_none(), "{}", about.category);
        a.browser_panel()?;
        for words in ["spiegelsaal langsam", "spiegelsaal slow", "spiegelsaal mein"] {
            search(&mut a, words)?;
            assert_eq!((a.browser.count(), first(&a).as_str()), (1, "Spiegelsaal"), "{words}");
        }
        // Supplied sounds are found by their line in both languages.
        for words in ["Glühbirne aufglimmen", "bulb glowing"] {
            search(&mut a, words)?;
            assert_eq!(a.browser.count(), 1, "{words}");
        }
        Ok(())
    })
}
