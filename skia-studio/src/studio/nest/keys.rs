// SPDX-License-Identifier: GPL-3.0-or-later
//! Actions for devices inside devices. Those with the short keys belong to the
//! list on the Devices tab while it has the keys.
use super::super::nest::{edits::Where, NO_HOLDER};
use super::{Context, Rows, Run::Call, Studio, CTRL, SHIFT};
use crate::studio::commands::{recording_or_live, NO_TRACKS};

fn editing(a: &Studio) -> Option<&'static str> {
    recording_or_live(a).or_else(|| looking(a))
}
fn looking(a: &Studio) -> Option<&'static str> {
    a.now.session.tracks.is_empty().then_some(NO_TRACKS)
}
fn walking(a: &Studio) -> Option<&'static str> {
    let bus = "The device page of a bus goes through its devices with Module";
    looking(a).or_else(|| a.on_bus().then_some(bus))
}
fn chosen(a: &Studio) -> Option<&'static str> {
    if a.on_bus() {
        return editing(a);
    }
    editing(a).or_else(|| {
        a.chosen_device()
            .is_none()
            .then_some("This track has no devices yet")
    })
}
fn before(a: &Studio) -> Option<&'static str> {
    editing(a).or_else(|| why(a.card_gap(Some(false))))
}
fn behind(a: &Studio) -> Option<&'static str> {
    editing(a).or_else(|| why(a.card_gap(Some(true))))
}
fn inside(a: &Studio) -> Option<&'static str> {
    editing(a).or_else(|| why(a.card_gap(None)))
}
/// What an edit would answer now, if it cannot be done.
fn why<T>(done: anyhow::Result<T>) -> Option<&'static str> {
    let told = |e: anyhow::Error| e.downcast_ref::<&'static str>().copied();
    done.err()
        .map(|e| told(e).unwrap_or("This cannot be done here"))
}
fn earlier(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.shift_place(-1)))
}
fn later(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.shift_place(1)))
}
fn wrapped(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_wraps(false)))
}
fn page_wrapped(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_wraps(true)))
}
fn into(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.inner_place()))
}
fn outside(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.out_place()))
}
fn copies(a: &Studio) -> Option<&'static str> {
    looking(a).or_else(|| why(a.nest_lift()))
}
fn twin(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_twin()))
}
fn named(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_named()))
}
fn replaced(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| a.swap_refusal())
}
fn switched(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_switchable(&a.chosen_devices())))
}
fn cut(a: &Studio) -> Option<&'static str> {
    removed(a).or_else(|| copies(a))
}
fn removed(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.nest_free()))
}
fn above(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.aside_to(-1)))
}
fn below(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| why(a.aside_to(1)))
}
fn within(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| (!a.nest_unwraps(false)).then_some(NO_HOLDER))
}
fn page_within(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| (!a.nest_unwraps(true)).then_some(NO_HOLDER))
}
fn copied(a: &Studio) -> Option<&'static str> {
    use crate::studio::arrange::Copied;
    let ready = matches!(a.shelf.copied, Some((_, Copied::Nested(_))));
    editing(a).or_else(|| (!ready).then_some("Copy a device of the list first"))
}
fn shared(a: &Studio) -> Option<&'static str> {
    editing(a).or_else(|| a.layers_refusal())
}
fn padded(a: &Studio) -> Option<&'static str> {
    editing(a).or_else(|| a.padless())
}
fn contained(a: &Studio) -> Option<&'static str> {
    let none = a.container().is_none();
    looking(a).or_else(|| none.then_some("This track has no instrument container"))
}

fn plain(a: &Studio) -> Option<&'static str> {
    looking(a).or_else(|| a.plain_refusal())
}
fn plain_edit(a: &Studio) -> Option<&'static str> {
    chosen(a).or_else(|| a.plain_refusal())
}

#[rustfmt::skip]
pub(super) fn all(r: &mut Rows) {
    r.section("Devices in devices", Context::Global, 0);
    r.add("nest.focus", &["Ctrl+Shift+1"], "Keys to the list of devices", "Show every device of the track, and what containers hold, and move through it with the arrows", Call(Studio::nest_keys)).when(looking);
    r.add("nest.row", &[], "Keys to the row of devices", "Move from card to card with the arrows, and add, move and change devices right there", Call(Studio::card_enter)).when(looking);
    r.add("nest.add", &["Alt+Insert"], "Add device or container", "Search all devices and add one behind the chosen one", Call(|a| a.nest_list(Where::Behind))).when(editing);
    r.add("nest.add-inside", &["Alt+Shift+Insert"], "Add device into container", "Search all devices and put one into the chosen container", Call(|a| a.nest_list(Where::Inside))).when(chosen);
    r.add("nest.replace", &[], "Replace device", "Search all devices and put one in the place of the chosen one", Call(|a| a.nest_list(Where::Instead))).when(chosen);
    r.add("nest.wrap", &["Ctrl+Alt+Shift+Insert"], "Wrap devices in container", "Put the chosen devices into a new container that takes their place", Call(|a| a.nest_list(Where::Around))).when(page_wrapped);
    r.add("nest.unwrap", &["Ctrl+Alt+Insert"], "Unwrap container", "Put what is in the chosen container in its place", Call(|a| { a.nest_follow_page(); a.nest_unwrap() })).when(page_within);
    r.add("nest.in", &["Ctrl+Alt+\\"], "Into the chain", "Go to the first device in the chosen container", Call(|a| a.nest_walk(Studio::tree_in))).when(walking);
    r.add("nest.out", &["Ctrl+Alt+Shift+\\"], "Out of the chain", "Go to the container around the chosen device", Call(|a| a.nest_walk(Studio::tree_up))).when(walking);
    r.add("nest.beside-next", &["Ctrl+Alt+Shift+]"], "Next chain of container", "Go to the chain beside this one", Call(|a| a.nest_walk(|a| a.tree_beside(1)))).when(walking).repeats();
    r.add("nest.beside-previous", &["Ctrl+Alt+Shift+["], "Previous chain of container", "Go to the chain before this one", Call(|a| a.nest_walk(|a| a.tree_beside(-1)))).when(walking).repeats();
    r.add("nest.container", &["Ctrl+Shift+Insert"], "Instrument container page", "Show how the container of this track mixes and chooses its layers", Call(Studio::open_container)).when(contained);
    r.add("nest.value-layers", &[], "Copy value to all layers", "Give the setting with the focus to the same device in every other layer", Call(Studio::value_to_layers)).when(shared);
    r.add("nest.pad-effects", &[], "Effects on a pad", "Put devices behind the sound of the chosen pad of the drum machine", Call(Studio::pad_effects)).when(padded);

    r.section("List of devices", Context::Tree, 0);
    r.add("tree.down", &["Down"], "Next device in list", "Choose the row below", Call(|a| a.tree_move(1, false))).repeats();
    r.add("tree.up", &["Up"], "Previous device in list", "Choose the row above", Call(|a| a.tree_move(-1, false))).repeats();
    r.add("tree.down-too", &["Shift+Down"], "Choose device below too", "Take the row below along, if it is in the same chain", Call(|a| a.tree_move(1, true))).repeats();
    r.add("tree.up-too", &["Shift+Up"], "Choose device above too", "Take the row above along, if it is in the same chain", Call(|a| a.tree_move(-1, true))).repeats();
    r.add("tree.first", &["Home"], "First device in list", "Choose the first row", Call(|a| a.tree_move(-10_000, false)));
    r.add("tree.last", &["End"], "Last device in list", "Choose the last row", Call(|a| a.tree_move(10_000, false)));
    r.add("tree.in", &["Right"], "Unfold or go inside", "Show what the container holds, then go to the first device in it", Call(Studio::tree_in)).repeats();
    r.add("tree.out", &["Left"], "Fold or go outside", "Hide what the container holds, or go to the container around", Call(Studio::tree_out)).repeats();
    r.add("tree.open", &["Enter", "Keypad Enter"], "Open device of list", "Show the page of the chosen device", Call(Studio::nest_open));
    r.add("tree.switch", &["Shift+Enter", "Shift+Keypad Enter"], "Device of list on or off", "Switch the chosen devices off, or on again", Call(Studio::nest_power)).when(switched);
    r.add("tree.add", &["Insert"], "Add behind this device", "Search all devices and add one behind the chosen one", Call(|a| a.nest_list(Where::Behind))).when(editing);
    r.add("tree.add-inside", &["Ctrl+Insert"], "Add inside this container", "Search all devices and put one into the chosen container", Call(|a| a.nest_list(Where::Inside))).when(chosen);
    r.add("tree.replace", &["Shift+Insert"], "Replace this device", "Search all devices and put one in the place of the chosen one", Call(|a| a.nest_list(Where::Instead))).when(chosen);
    r.add("tree.remove", &["Delete", "Backspace"], "Remove devices of list", "Take the chosen devices away with everything in them", Call(Studio::nest_delete)).when(removed);
    r.add("tree.copy", &["Ctrl+C"], "Copy devices of list", "Copy the chosen devices with everything in them, also for another project", Call(Studio::nest_copy)).when(copies);
    r.add("tree.cut", &["Ctrl+X"], "Cut devices of list", "Copy the chosen devices and remove them", Call(Studio::nest_cut)).when(cut);
    r.add("tree.paste", &["Ctrl+V"], "Paste devices into list", "Put the copied devices behind the chosen one, or into the chosen chain", Call(Studio::nest_paste)).when(copied);
    r.add("tree.duplicate", &["Ctrl+D"], "Duplicate devices of list", "Put a copy of the chosen devices behind them", Call(Studio::nest_duplicate)).when(twin);
    r.add("tree.earlier", &["Alt+Up"], "Move devices earlier", "Move the chosen devices towards the start of their chain", Call(|a| a.nest_shift(-1))).when(earlier).repeats();
    r.add("tree.later", &["Alt+Down"], "Move devices later", "Move the chosen devices towards the end of their chain", Call(|a| a.nest_shift(1))).when(later).repeats();
    r.add("tree.into", &["Alt+Right"], "Move devices into container", "Move the chosen devices into the container next to them", Call(Studio::nest_into)).when(into);
    r.add("tree.outside", &["Alt+Left"], "Move devices out of container", "Move the chosen devices behind the container they are in", Call(Studio::nest_out)).when(outside);
    r.add("tree.wrap", &["Ctrl+G"], "Wrap devices of list", "Put the chosen devices into a new container that takes their place", Call(|a| a.nest_list(Where::Around))).when(wrapped);
    r.add("tree.unwrap", &["Ctrl+Shift+G"], "Unwrap container of list", "Put what is in the chosen container in its place", Call(Studio::nest_unwrap)).when(within);
    r.add("tree.rename", &["Ctrl+F2"], "Name device", "Give the chosen device, layer or container a name", Call(Studio::nest_rename)).when(named);
    r.add("tree.knob-next", &["Ctrl+Down"], "Next knob of plain device", "Give the keys to the next knob of the chosen filter, drive or delay", Call(|a| a.plain_pick(1))).when(plain).repeats();
    r.add("tree.knob-previous", &["Ctrl+Up"], "Previous knob of plain device", "Give the keys to the knob before", Call(|a| a.plain_pick(-1))).when(plain).repeats();
    r.add("tree.knob-more", &["Ctrl+Right"], "Raise plain knob", "Turn the knob with the keys up a step", Call(|a| a.plain_turn(1, false))).when(plain_edit).repeats();
    r.add("tree.knob-less", &["Ctrl+Left"], "Lower plain knob", "Turn the knob with the keys down a step", Call(|a| a.plain_turn(-1, false))).when(plain_edit).repeats();
    r.add("tree.knob-more-fine", &["Ctrl+Shift+Right"], "Raise plain knob slightly", "Turn the knob with the keys up by a fine step", Call(|a| a.plain_turn(1, true))).when(plain_edit).repeats();
    r.add("tree.knob-less-fine", &["Ctrl+Shift+Left"], "Lower plain knob slightly", "Turn the knob with the keys down by a fine step", Call(|a| a.plain_turn(-1, true))).when(plain_edit).repeats();
    r.add("tree.leave", &["Esc"], "Leave the list of devices", "Give the keys back to the arrangement", Call(Studio::tree_leave)).loose(SHIFT | CTRL);

    r.section("Row of devices", Context::Cards, 0);
    r.add("row.right", &["Right"], "Next card", "Choose the device to the right", Call(|a| a.card_move(1, false))).repeats();
    r.add("row.left", &["Left"], "Previous card", "Choose the device to the left", Call(|a| a.card_move(-1, false))).repeats();
    r.add("row.right-too", &["Shift+Right"], "Choose next card too", "Take the device to the right along, if it is in the same chain", Call(|a| a.card_move(1, true))).repeats();
    r.add("row.left-too", &["Shift+Left"], "Choose previous card too", "Take the device to the left along, if it is in the same chain", Call(|a| a.card_move(-1, true))).repeats();
    r.add("row.first", &["Home"], "First card", "Choose the first device of the row", Call(|a| a.card_move(-10_000, false)));
    r.add("row.last", &["End"], "Last card", "Choose the last device of the row", Call(|a| a.card_move(10_000, false)));
    r.add("row.in", &["Down"], "Inside this card", "Unfold a container, or go to the first device in it", Call(Studio::card_in)).repeats();
    r.add("row.out", &["Up"], "Out of this chain", "Go to the card of the container around", Call(Studio::card_out)).repeats();
    r.add("row.open", &["Enter", "Keypad Enter"], "Open page of this card", "Show all settings of the chosen device", Call(Studio::nest_open));
    r.add("row.after", &["Insert", "Ctrl+Right"], "Add after this card", "Search everything that can stand right behind the chosen device, and put it there", Call(|a| a.card_add(Some(true)))).when(behind);
    r.add("row.before", &["Ctrl+Left"], "Add before this card", "Search everything that can stand right ahead of the chosen device, and put it there", Call(|a| a.card_add(Some(false)))).when(before);
    r.add("row.inside", &["Ctrl+Insert", "Ctrl+Down"], "Add inside this card", "Search everything that can stand in the chosen container, and put it at the end of its chain", Call(|a| a.card_add(None))).when(inside);
    r.add("row.switch", &["Shift+Enter", "Shift+Keypad Enter"], "Card on or off", "Switch the chosen devices off, or on again", Call(Studio::nest_power)).when(switched);
    r.add("row.fold", &["Ctrl+Up"], "Fold or unfold card", "Show what a container holds or put it away, and make the card of any other device narrow or wide", Call(Studio::card_fold)).when(chosen);
    r.add("row.replace", &["Shift+Insert"], "Replace device of this card", "Search all devices for one in its place. What would be lost is told first", Call(Studio::card_replace)).when(replaced);
    r.add("row.remove", &["Delete", "Backspace"], "Remove devices of cards", "Take the chosen devices away with everything in them", Call(Studio::nest_delete)).when(removed);
    r.add("row.duplicate", &["Ctrl+D"], "Duplicate devices of cards", "Put a copy of the chosen devices behind them", Call(Studio::nest_duplicate)).when(twin);
    r.add("row.rename", &["Ctrl+F2"], "Name device of this card", "Give the chosen device, layer or container a name", Call(Studio::nest_rename)).when(named);
    r.add("row.copy", &["Ctrl+C"], "Copy devices of cards", "Copy the chosen devices with everything in them, also for another project", Call(Studio::nest_copy)).when(copies);
    r.add("row.cut", &["Ctrl+X"], "Cut devices of cards", "Copy the chosen devices and remove them", Call(Studio::nest_cut)).when(cut);
    r.add("row.paste", &["Ctrl+V"], "Paste devices after card", "Put the copied devices behind the chosen one, or into the chosen chain", Call(Studio::nest_paste)).when(copied);
    r.add("row.earlier", &["Alt+Left"], "Move card left", "Move the chosen devices towards the start of their chain", Call(|a| a.nest_shift(-1))).when(earlier).repeats();
    r.add("row.later", &["Alt+Right"], "Move card right", "Move the chosen devices towards the end of their chain", Call(|a| a.nest_shift(1))).when(later).repeats();
    r.add("row.outside", &["Alt+Up"], "Move card out of container", "Move the chosen devices behind the container they are in", Call(Studio::nest_out)).when(outside);
    r.add("row.into", &["Alt+Down"], "Move card into the one beside it", "Move the chosen devices into the container next to them", Call(Studio::nest_into)).when(into);
    r.add("row.to-next", &["Alt+Shift+Down"], "Move card to next track", "Take the chosen devices to the track below, behind the devices there", Call(|a| a.card_aside(1))).when(below);
    r.add("row.to-previous", &["Alt+Shift+Up"], "Move card to previous track", "Take the chosen devices to the track above, behind the devices there", Call(|a| a.card_aside(-1))).when(above);
    r.add("row.leave", &["Esc"], "Leave the row of devices", "Give the keys back to the arrangement", Call(Studio::tree_leave)).loose(SHIFT | CTRL);
}
