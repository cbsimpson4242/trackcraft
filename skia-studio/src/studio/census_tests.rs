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

/// Of a plug-in in two formats the list offers both, or the one that is wanted.
#[test]
fn one_format_of_two_can_stay_off_the_list() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    a.refresh_tools(900.);
    let entry = |path: &str, names: &[&str]| -> Result<File> {
        let found = names.iter().map(|n| Found {
            id: format!("id.{n}"),
            name: n.to_string(),
            maker: "Honest works".into(),
            ..Found::default()
        });
        let found: Vec<_> = found.collect();
        let mark = serde_json::json!({
            "path": path, "binary": path, "inode": 1, "size": 1,
            "modified": [1, 0], "changed": [1, 0],
        });
        Ok(serde_json::from_value(serde_json::json!({ "mark": mark, "found": found }))?)
    };
    let files = vec![
        entry("/none/a.clap", &["Good", "Alone here"])?,
        entry("/none/b.vst3", &["Good", "Alone there"])?,
    ];
    let known = Census::change(|c| {
        c.files = files;
        Ok(())
    })?;
    let first = serde_json::to_string(&known)?;
    assert!(!first.contains("prefer"), "{first}");
    a.hosted.census.list = known.into();
    let listed = |a: &mut Studio| -> Result<Vec<(String, String)>> {
        command(a, "plugin.list")?;
        let all = rows(a).into_iter().filter(|r| r.2.contains("/none/"));
        let all = all.map(|r| (r.0, r.1.split(' ').next().unwrap().to_string()));
        let all = all.collect();
        press(a, "Esc")?;
        Ok(all)
    };
    let row = |name: &str, format: &str| (name.to_string(), format.to_string());
    let [alone_here, alone_there] = [row("Alone here", "CLAP"), row("Alone there", "VST3")];
    let both = [
        row("Good", "CLAP"),
        alone_here.clone(),
        row("Good", "VST3"),
        alone_there.clone(),
    ];
    assert_eq!(listed(&mut a)?, both);
    // By command.
    command(&mut a, "plugin.format")?;
    assert!(a.status.starts_with("Only CLAP"), "{}", a.status);
    assert!(a.status.contains("1 plug-in left out"), "{}", a.status);
    assert_eq!(listed(&mut a)?, [both[0].clone(), alone_here.clone(), alone_there.clone()]);
    // From the list itself, which stays open and shows what is left.
    command(&mut a, "plugin.list")?;
    choose(&mut a, "two formats")?;
    let all = rows(&a);
    let now = all.iter().find(|r| r.0 == "Plug-ins in two formats");
    let now = &now.context("the choice is gone")?.2;
    assert_eq!(now, "Only VST3 where there is a choice   •   1 left out");
    press(&mut a, "Esc")?;
    assert_eq!(listed(&mut a)?, [alone_here, both[2].clone(), alone_there]);
    // It is kept for the next start, and comes round.
    assert_eq!(Census::load().prefer, Prefer::Vst3);
    command(&mut a, "plugin.format")?;
    assert_eq!(listed(&mut a)?, both);
    assert_eq!(serde_json::to_string(&Census::load())?, first);
    Ok(())
}
