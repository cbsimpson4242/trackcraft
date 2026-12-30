// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of the start page. Letters go to its search, so everything else has
//! Alt. What each does is in `studio/start.rs`.
use super::*;
use crate::studio::start::Key as S;

/// The way to it, with those to the other pages.
#[rustfmt::skip]
pub(super) fn go(r: &mut Rows) {
    use Run::Call;
    r.add("go.start", &[], "Start page", "Every project that you have, with a search, templates and copies of unsaved work", Call(Studio::open_start))
        .when(|a| a.capturing().then_some(TAKING));
}
#[rustfmt::skip]
pub(super) fn start(r: &mut Rows) {
    use Run::Call;
    r.section("Start page", Context::Start, 0);
    let mut add = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Call(run));
    };
    add("start.use", &["Enter", "Keypad Enter"], "Open chosen project", "Open the project, or start a new one from the chosen template or copy", |a| a.start_key(S::Use));
    add("start.close", &["Esc"], "Leave start page", "Clear the search, or go back to the project", |a| a.start_key(S::Close));
    add("start.side", &["Tab"], "Next part of the start page", "Go from the templates to the recovery copies and the projects", |a| a.start_key(S::Side(1)));
    add("start.side-back", &["Shift+Tab"], "Previous part of the start page", "Go back to the recovery copies and the templates", |a| a.start_key(S::Side(-1)));
    add("start.erase", &["Backspace"], "Delete a character of the project search", "Delete the last character", |a| a.start_key(S::Erase));
    add("start.wipe", &["Ctrl+Backspace"], "Clear project search", "Show all projects again", |a| a.start_key(S::Wipe));
    add("start.pin", &["Alt+P"], "Pin project", "Keep the project at the top of the list, or let it go again", |a| a.start_key(S::Pin));
    add("start.find", &["Alt+L"], "Find missing project", "Point at the new place of a project that was moved or renamed", |a| a.start_key(S::Find));
    add("start.folder", &["Alt+F"], "Open folder of project", "Show the folder that the project's file is in", |a| a.start_key(S::Folder));
    add("start.inside", &["Alt+I"], "Look into project from start page", "Go back to the open project, and look into the chosen one in the browser to bring parts of it in", |a| a.start_key(S::Inside));
    add("start.remove", &["Alt+Delete"], "Take project off the list", "It is no longer listed here. The file stays", |a| a.start_key(S::Remove));
    add("start.restore", &["Alt+Z"], "List removed projects again", "Bring everything back that was taken off the list", |a| a.start_key(S::Restore));
    add("start.sort", &["Alt+O"], "Sort projects", "By date, the latest first, or by name", |a| a.start_key(S::Sort));
    add("start.again", &["Alt+R"], "Look for projects again", "Go through the project folders now. It happens by itself every few seconds", |a| a.start_key(S::Again));
    add("start.add-folder", &["Alt+A"], "Add project folder", "Look for projects in another folder as well", |a| a.start_key(S::AddFolder));
    add("start.templates", &["Alt+T"], "Look after templates", "Open the page of all templates", |a| a.start_key(S::Templates));
    let mut held = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Call(run)).repeats();
    };
    held("start.up", &["Up"], "Previous project in the list", "Move up the list, and on to the cards above it", |a| a.start_key(S::Move(-1)));
    held("start.down", &["Down"], "Next project in the list", "Move down from the cards to the list, and through it", |a| a.start_key(S::Move(1)));
    held("start.page-up", &["Page Up"], "Project list up", "Move up by a page", |a| a.start_key(S::Leaf(-1)));
    held("start.page-down", &["Page Down"], "Project list down", "Move down by a page", |a| a.start_key(S::Leaf(1)));
    held("start.first", &["Home"], "First project in the list", "Move to the first project", |a| a.start_key(S::Edge(false)));
    held("start.last", &["End"], "Last project in the list", "Move to the last project", |a| a.start_key(S::Edge(true)));
    held("start.left", &["Left"], "Card to the left", "Choose the template or copy before", |a| a.start_key(S::Across(-1)));
    held("start.right", &["Right"], "Card to the right", "Choose the next template or copy", |a| a.start_key(S::Across(1)));
}
