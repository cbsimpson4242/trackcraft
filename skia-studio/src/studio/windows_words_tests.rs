// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that can be on show, in other languages: made-up ones that find
//! what nobody can translate and what has no room, and the ones that come with
//! the program.
//!
//! To try a wording without a new build, put the folder with the languages into
//! `LANGUAGES`: `LANGUAGES=/path/to/src/help` and one of these tests.
use super::{sharp, small, told};
use super::*;
use crate::lang::{made, holding};

/// Every text goes through the language.
#[test]
fn every_text_on_a_page_can_be_translated() -> Result<()> {
    let pages = holding(Some(made::marked()), || small::pages_in(""));
    // Patches that come with the program have names of their own, and some
    // texts are only here for tests.
    let own = |t: &String| crate::audio::modular::PRESETS.contains(&t.as_str()) || t.contains("test did not");
    let tests = ["no plug-in", "Patch placed"];
    let missed: Vec<_> = made::all_missed().into_iter().filter(|t| !own(t) && !tests.contains(&t.as_str())).collect();
    ensure!(missed.is_empty(), "not in the list of texts:\n{}", missed.join("\n"));
    pages
}
#[test]
fn every_text_of_a_panel_can_be_translated() -> Result<()> {
    holding(Some(made::marked()), || small::shown_in(""))
}

#[test]
fn every_text_without_a_track_can_be_translated() -> Result<()> {
    holding(Some(made::marked()), || small::empty_in(""))
}

fn shipped(name: &str) -> &'static lang::Tongue {
    let built = languages::BUILT.iter().find(|b| b.name == name).unwrap();
    let Some(dir) = std::env::var_os("LANGUAGES") else {
        return languages::known(built.file).unwrap();
    };
    let file = PathBuf::from(dir).join(built.code).join("interface.lang");
    languages::known(&std::fs::read_to_string(file).unwrap()).unwrap()
}
/// A test for each language and arrangement, so that they run side by side.
macro_rules! rooms {
    ($($name:ident $tongue:expr, $what:expr;)*) => { $(
        #[test]
        fn $name() -> Result<()> {
            holding(Some($tongue), $what)
        }
    )* };
}
rooms! {
    pages_have_room_for_longer_words made::long(), || small::pages_in("");
    panels_have_room_for_longer_words made::long(), || small::shown_in("");
    questions_have_room_for_longer_words made::long(), small::every_question_has_room;
    commands_have_room_for_longer_words made::long(), small::whatever_a_command_opens_has_room;
    pages_can_be_read_from_the_right made::backwards(), || small::pages_in("");
    panels_can_be_read_from_the_right made::backwards(), || small::shown_in("");
    pages_have_room_in_german shipped("Deutsch"), || small::pages_in("");
    panels_have_room_in_german shipped("Deutsch"), || small::shown_in("");
    questions_have_room_in_german shipped("Deutsch"), small::every_question_has_room;
    commands_have_room_in_german shipped("Deutsch"), small::whatever_a_command_opens_has_room;
    nothing_yet_has_room_for_longer_words made::long(), || small::empty_in("");
    nothing_yet_can_be_read_from_the_right made::backwards(), || small::empty_in("");
    nothing_yet_has_room_in_german shipped("Deutsch"), || small::empty_in("");
    nothing_yet_has_room_in_spanish shipped("Español"), || small::empty_in("");
    nothing_yet_has_room_in_spanish_beside_the_mixer shipped("Español"), || small::empty_in("dual-mixer");
    help_has_room_in_german shipped("Deutsch"), small::what_explains_the_program_has_room;
    pages_have_room_in_spanish shipped("Español"), || small::pages_in("");
    panels_have_room_in_spanish shipped("Español"), || small::shown_in("");
    questions_have_room_in_spanish shipped("Español"), small::every_question_has_room;
    commands_have_room_in_spanish shipped("Español"), small::whatever_a_command_opens_has_room;
    help_has_room_in_spanish shipped("Español"), small::what_explains_the_program_has_room;
    layouts_with_longer_words_have_sharp_edges made::long(), sharp::every_window_layout_has_sharp_edges_between_whole_scales;
    longer_words_have_sharp_edges made::long(), sharp::whatever_a_window_shows_has_sharp_edges_between_whole_scales;
    words_from_the_right_have_sharp_edges made::backwards(), sharp::every_window_layout_has_sharp_edges_between_whole_scales;
}
rooms! {
    pages_are_told_in_german shipped("Deutsch"), || told::pages_in("");
    panels_are_told_in_german shipped("Deutsch"), || told::shown_in("");
    questions_are_told_in_german shipped("Deutsch"), told::every_question_is_told;
    commands_are_told_in_german shipped("Deutsch"), told::whatever_a_command_opens_is_told;
    help_is_told_in_german shipped("Deutsch"), told::what_explains_the_program_is_told;
    pages_are_told_in_spanish shipped("Español"), || told::pages_in("");
    panels_are_told_in_spanish shipped("Español"), || told::shown_in("");
    questions_are_told_in_spanish shipped("Español"), told::every_question_is_told;
    commands_are_told_in_spanish shipped("Español"), told::whatever_a_command_opens_is_told;
    help_is_told_in_spanish shipped("Español"), told::what_explains_the_program_is_told;
    values_of_the_browser_have_room_in_german shipped("Deutsch"), small::every_value_of_the_browser_has_room;
    values_of_the_browser_have_room_in_spanish shipped("Español"), small::every_value_of_the_browser_has_room;
}
/// What the other arrangements of windows have.
macro_rules! arrangements {
    ($($pages:ident $shown:ident $tongue:expr, $profile:literal;)*) => { $(
        #[test]
        fn $pages() -> Result<()> {
            holding(Some($tongue), || small::pages_in($profile))
        }
        #[test]
        fn $shown() -> Result<()> {
            holding(Some($tongue), || small::shown_in($profile))
        }
    )* };
}
arrangements! {
    longer_pages_on_a_small_display longer_panels_on_a_small_display made::long(), "small";
    german_pages_on_a_small_display german_panels_on_a_small_display shipped("Deutsch"), "small";
    longer_pages_on_a_tablet longer_panels_on_a_tablet made::long(), "tablet";
    german_pages_on_three_displays german_panels_on_three_displays shipped("Deutsch"), "triple";
    spanish_pages_beside_the_mixer spanish_panels_beside_the_mixer shipped("Español"), "dual-mixer";
    longer_pages_beside_the_arrangement longer_panels_beside_the_arrangement made::long(), "dual-edit";
    longer_pages_in_a_studio longer_panels_in_a_studio made::long(), "dual-studio";
}

/// Words that go the way of a language file and come back as they were are the
/// same picture, to the pixel.
#[test]
fn english_is_the_same_picture_by_the_way_of_a_file() -> Result<()> {
    let _dir = audio::plugins::tests::setup();
    let of = |tongue| {
        holding(tongue, || -> Result<Vec<(String, u64)>> {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut all = vec![];
            let mut put = |name: String, a: &mut Studio| {
                let picture = draw(a, 0, (1160, 740));
                let mut h = DefaultHasher::new();
                picture.peek_pixels().unwrap().bytes().unwrap().hash(&mut h);
                all.push((name, h.finish()));
            };
            crate::studio::commands::tests::every_page(&mut |a| {
                let name = format!("{:?}", a.sheet());
                put(name, a)
            })?;
            for (name, open) in sharp::SHOWN {
                let mut a = sharp::made("", crate::theme::Theme::Dark)?;
                open(&mut a)?;
                put(name.to_string(), &mut a);
            }
            Ok(all)
        })
    };
    let (plain, again) = (of(None)?, of(None)?);
    ensure!(plain.len() > 60, "{} pictures", plain.len());
    // The folder of this run has a name that nobody knows beforehand.
    let folder = |i: usize| plain[i] != again[i] && ["Some(Files)", "start page"].contains(&&*plain[i].0);
    let mut other: Vec<usize> = (0..plain.len()).collect();
    // Some pages show what a worker has found so far, so what differs is drawn
    // again. A picture that differs each time differs by its words.
    for _ in 0..3 {
        let file = of(Some(made::same()))?;
        other.retain(|&i| plain[i] != file[i] && again[i] != file[i] && !folder(i));
        if other.is_empty() {
            break;
        }
    }
    let other: Vec<_> = other.into_iter().map(|i| &plain[i].0).collect();
    ensure!(other.is_empty(), "other pictures: {other:?}");
    Ok(())
}
/// Longer words take room, but they never take a button away.
#[test]
fn everything_can_be_clicked_in_every_language() -> Result<()> {
    use std::collections::BTreeSet;
    let _dir = audio::plugins::tests::setup();
    let of = |tongue| {
        holding(tongue, || -> Result<Vec<(String, BTreeSet<String>)>> {
            let mut all = vec![];
            let mut put = |name: String, a: &mut Studio| {
                draw(a, 0, (1160, 740));
                let hits = a.window_hits(0);
                all.push((name, hits.iter().map(|h| format!("{:?}", h.action)).collect()));
            };
            crate::studio::commands::tests::every_page(&mut |a| {
                let name = format!("{:?}", a.sheet());
                put(name, a)
            })?;
            for profile in ["", "small"] {
                for (name, open) in sharp::SHOWN {
                    let mut a = sharp::made(profile, crate::theme::Theme::Dark)?;
                    open(&mut a)?;
                    put(format!("{name} {profile:?}"), &mut a);
                }
            }
            Ok(all)
        })
    };
    let plain = of(None)?;
    let mut gone = BTreeSet::new();
    for (tongue, name) in [(made::long(), "longer"), (shipped("Deutsch"), "de"), (shipped("Español"), "es")] {
        let other = of(Some(tongue))?;
        ensure!(plain.len() == other.len());
        for ((page, was), (_, is)) in plain.iter().zip(&other) {
            // The bar with pinned commands scrolls.
            let missing = was.difference(is).filter(|a| !a.starts_with("Pins(Button"));
            gone.extend(missing.map(|a| format!("{name}: {page}: {a}")));
        }
    }
    ensure!(gone.is_empty(), "{} are gone\n{}", gone.len(), gone.into_iter().collect::<Vec<_>>().join("\n"));
    Ok(())
}
