// SPDX-License-Identifier: GPL-3.0-or-later
//! The lists of plug-ins, worked from the keyboard.
use super::*;
use crate::{
    audio::plugins::tests::{compile_with, setup},
    studio::hosted::tests::{press, project, until},
};

fn command(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn rows(a: &Studio) -> Vec<(String, String, String)> {
    let p = a.desk.palette.as_ref().expect("no list is open");
    let row = |e: &Entry| (e.name.clone(), e.category.clone(), e.about.clone());
    p.rows.iter().map(row).collect()
}
/// Search the open list and use the first row, or that of this place.
fn choose(a: &mut Studio, search: &str) -> Result<()> {
    a.type_text(search)?;
    assert!(!rows(a).is_empty(), "nothing like {search}");
    press(a, "Enter")
}
fn over(a: &mut Studio) -> Result<()> {
    until(a, &mut None, "the search", |a| !a.hosted.census.looking())
}

#[test]
fn plugins_are_found_listed_added_and_tried_again() -> Result<()> {
    let dir = setup();
    let folder = std::fs::canonicalize(dir.path())?.join("shelf");
    std::fs::create_dir(&folder)?;
    let good = compile_with(&folder, "census_clap.c", "Mixed.clap", "-DPLAIN");
    let dead = compile_with(&folder, "census_clap.c", "Dead file.clap", "-DDEAD");
    let mut a = project(&[])?;
    a.refresh_tools(900.);

    // Nothing is known, and nothing is run before somebody has read what it means.
    a.look_for_plugins();
    assert!(!a.hosted.census.looking());
    command(&mut a, "plugin.list")?;
    assert_eq!(rows(&a).len(), 2);
    assert!(rows(&a)[0].2.contains("with your permissions"));
    choose(&mut a, "folders")?;
    choose(&mut a, "add a folder")?;
    a.type_text("/none/of/these")?;
    let no = format!("{:#}", press(&mut a, "Enter").unwrap_err());
    assert!(no.contains("not found"), "{no}");
    press(&mut a, "Esc")?;
    command(&mut a, "plugin.add-folder")?;
    a.type_text(folder.to_str().context("name")?)?;
    press(&mut a, "Enter")?;
    assert!(!a.hosted.census.looking(), "{}", a.status);
    command(&mut a, "plugin.look")?;
    assert!(a.status.contains("with your permissions"), "{}", a.status);
    assert!(!a.hosted.census.looking());
    command(&mut a, "plugin.look")?;
    assert!(a.hosted.census.looking() && a.hosted.active());
    over(&mut a)?;
    assert_eq!(a.status, "1 plug-in here   •   4 more do not work");

    // What is wrong with the others can be read, and one be tried again.
    command(&mut a, "plugin.troubles")?;
    let all = rows(&a);
    assert_eq!(all.len(), 4);
    let of = |name: &str| all.iter().find(|r| r.0 == name).expect("not there");
    assert_eq!(of("Dead").1, "CLAP blocked");
    assert!(of("Dead").2.contains("crashed") && of("Dead").2.contains("Bad works"));
    assert!(of("Stuck").2.contains("in time"));
    assert_eq!(of("Shy").1, "CLAP not usable");
    std::fs::remove_file(&dead)?;
    compile_with(&folder, "census_clap.c", "Dead file.clap", "-DPLAIN");
    choose(&mut a, "dead file")?;
    assert!(a.status.starts_with("Trying"), "{}", a.status);
    over(&mut a)?;
    assert_eq!(a.status, "2 plug-ins here   •   6 more do not work");

    // One goes on the channel that is on show.
    command(&mut a, "plugin.list")?;
    let good = good.display().to_string();
    let all = rows(&a);
    let row = all.iter().find(|r| r.2.ends_with(&good)).context("no")?;
    assert_eq!((&*row.0, &*row.1), ("Good", "CLAP effect"));
    assert_eq!(row.2, format!("Honest works   •   No window   •   {good}"));
    choose(&mut a, "honest")?;
    until(&mut a, &mut None, "the plug-in", |a| {
        !a.now.session.seats().is_empty()
    })?;
    let p = a.now.session.seats()[0].2.clone();
    assert!(p.approved() && p.name() == "Good");
    command(&mut a, "edit.undo")?;
    assert!(a.now.session.seats().is_empty());

    // A new start finds what is new, unless that is not wanted.
    compile_with(&folder, "census_clap.c", "Later.clap", "-DPLAIN");
    command(&mut a, "plugin.look-at-start")?;
    let mut b = project(&[])?;
    b.look_for_plugins();
    assert!(!b.hosted.census.looking());
    command(&mut b, "plugin.look-at-start")?;
    b.look_for_plugins();
    assert!(b.hosted.census.looking());
    over(&mut b)?;
    assert_eq!(b.status, "1 plug-in new here");
    // Without its folder nothing of it is left.
    command(&mut b, "plugin.folders")?;
    choose(&mut b, "shelf")?;
    assert!(b.status.contains("no longer"), "{}", b.status);
    command(&mut b, "plugin.list")?;
    assert_eq!(rows(&b).len(), 2);
    Ok(())
}
