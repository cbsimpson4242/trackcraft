// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of the page of templates. Letters go to its search, so everything else
//! has Alt. What each does is in `studio/templates.rs`.
use super::*;
use crate::studio::templates::Key as S;

/// The way to it, with those to the other pages.
#[rustfmt::skip]
pub(super) fn go(r: &mut Rows) {
    use Run::Call;
    r.add("go.templates", &[], "Templates page", "What new projects can begin with: describe, copy, delete, and choose the usual one", Call(Studio::open_stock))
        .when(|a| a.capturing().then_some(TAKING));
}
#[rustfmt::skip]
pub(super) fn templates(r: &mut Rows) {
    use Run::Call;
    r.section("Templates page", Context::Stock, 0);
    let mut add = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Call(run));
    };
    add("stock.use", &["Enter", "Keypad Enter"], "New project from template", "Start a project from the chosen template, or bring back a deleted one", |a| a.stock_key(S::Use));
    add("stock.close", &["Esc"], "Leave templates page", "Clear the search, or go back to the project", |a| a.stock_key(S::Close));
    add("stock.side", &["Tab", "Shift+Tab"], "Next part of the templates page", "Go from the templates to the lists beside them, and back", |a| a.stock_key(S::Side));
    add("stock.erase", &["Backspace"], "Delete a character of the template search", "Delete the last character", |a| a.stock_key(S::Erase));
    add("stock.wipe", &["Ctrl+Backspace"], "Clear template search", "Show all templates again", |a| a.stock_key(S::Wipe));
    add("stock.edit", &["Alt+E"], "Describe template", "Change its name, what it is for and its tags", |a| a.stock_key(S::Edit));
    add("stock.duplicate", &["Alt+D"], "Duplicate template", "Make a copy under another name", |a| a.stock_key(S::Copy));
    add("stock.base", &["Alt+S"], "Start new projects with it", "New projects begin with the chosen template, or empty", |a| a.stock_key(S::Base));
    add("stock.discard", &["Alt+Delete"], "Delete template", "Move it to the trash. It can be brought back", |a| a.stock_key(S::Discard));
    add("stock.restore", &["Alt+Z"], "Bring back deleted template", "Take it out of the trash", |a| a.stock_key(S::Restore));
    add("stock.empty", &["Alt+Shift+Delete"], "Empty template trash", "Delete what is in there for good, after a question", |a| a.stock_key(S::Empty));
    add("stock.save", &["Alt+N"], "Keep project as template", "Make a template of the project that is open", |a| a.stock_key(S::Save));
    let mut held = |id: &'static str, keys: &[&str], name, about, run: fn(&mut Studio) -> Result<()>| {
        r.add(id, keys, name, about, Call(run)).repeats();
    };
    held("stock.up", &["Up"], "Template above", "Move up a row", |a| a.stock_key(S::Move(-1)));
    held("stock.down", &["Down"], "Template below", "Move down a row", |a| a.stock_key(S::Move(1)));
    held("stock.left", &["Left"], "Previous template", "Choose the one before", |a| a.stock_key(S::Across(-1)));
    held("stock.right", &["Right"], "Next template", "Choose the one after", |a| a.stock_key(S::Across(1)));
    held("stock.page-up", &["Page Up"], "Templates up", "Move up by a page", |a| a.stock_key(S::Leaf(-1)));
    held("stock.page-down", &["Page Down"], "Templates down", "Move down by a page", |a| a.stock_key(S::Leaf(1)));
    held("stock.first", &["Home"], "First template", "Move to the first one", |a| a.stock_key(S::Edge(false)));
    held("stock.last", &["End"], "Last template", "Move to the last one", |a| a.stock_key(S::Edge(true)));
}
