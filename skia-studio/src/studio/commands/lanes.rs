// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of the lanes with automation in the arrangement. What each does is in
//! `studio/lanes.rs` and the files beside it.
//!
//! In the arrangement letters are for clips. Alt with a number is for the
//! automation of the selected track, from opening its lanes with 1 to handing
//! everything back with 9.
use super::*;
use crate::{
    audio::automation::{Layer, Owner},
    session::lanes::rules::Rule,
    studio::strands::{Ask, Do, Key, Place, Tool},
};

const NO_TRACK: &str = "Select a track or a folder with a bus first";
const NO_LANE: &str = "Open an automation lane first";
/// The lane with the keys.
fn here(a: &mut Studio, f: impl FnOnce(&mut Studio, Place) -> Result<()>) -> Result<()> {
    let place = a.arrange.strands.at.clone();
    f(a, place.context(NO_LANE)?)
}
fn host(a: &mut Studio, f: impl FnOnce(&mut Studio, Owner) -> Result<()>) -> Result<()> {
    let owner = a.strand_host().context(NO_TRACK)?;
    f(a, owner)
}
fn some_host(a: &Studio) -> Option<&'static str> {
    a.strand_host().is_none().then_some(NO_TRACK)
}
fn some_lane(a: &Studio) -> Option<&'static str> {
    (!a.strands_ready()).then_some(NO_LANE)
}
fn drawn(a: &Studio) -> Option<&'static str> {
    let some = |o| {
        let all = a.now.session.drawn(o);
        all.iter()
            .any(|p| *p != crate::audio::automation::Param::Tempo)
    };
    match a.strand_host() {
        None => Some(NO_TRACK),
        Some(o) => (!some(o)).then_some("Nothing here has a curve yet"),
    }
}
fn stray(a: &Studio) -> Option<&'static str> {
    (!a.strand_strays()).then_some(strands::NOT_HELD)
}
fn stray_here(a: &Studio) -> Option<&'static str> {
    let held = |o| !a.now.session.shelf(o).held.is_empty();
    let some = a.strand_host().is_some_and(held);
    (!some).then_some(strands::NOT_HELD)
}

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    r.section("Automation lanes", Context::Global, 0);
    r.add("lanes.show-setting", &["Ctrl+Alt+5"], "Show this setting's lane", "Open the lane of the control with the focus, or of the one that was moved last", Call(Studio::strand_show_here))
        .when(|a| a.strand_aim().is_none().then_some("Move a control or give it the focus first"));
    r.add("lanes.back-all", &["Alt+9"], "Hand everything back to automation", "Every setting that was moved by hand follows its curve again", Call(Studio::strand_return_all)).when(stray);
    r.add("lanes.master", &[], "Automation lanes of the master", "Show or hide the lanes of the master below the ruler", Call(|a| a.strand_open(Owner::PROJECT)));
    r.add("lanes.master-choose", &[], "Find a setting of the master", "List every setting of the master and the project that can have a lane", Call(|a| a.strand_choose(Owner::PROJECT)));

    r.add("lanes.kind-own", &[], "Lane of the setting's own curve", "Open the lane with the value itself, for this lane or the control that was moved last", Call(|a| a.strand_kind_here(None))).when(|a| a.strand_kind_refusal(None));
    r.add("lanes.kind-offset", &[], "Lane that moves the value up and down", "Open a relative lane for this setting. Its middle changes nothing", Call(|a| a.strand_kind_here(Some(Layer::Add)))).when(|a| a.strand_kind_refusal(Some(Layer::Add)));
    r.add("lanes.kind-scale", &[], "Lane that scales the value", "Open a relative lane for this setting that takes its value towards zero. Its top changes nothing", Call(|a| a.strand_kind_here(Some(Layer::Scale)))).when(|a| a.strand_kind_refusal(Some(Layer::Scale)));

    r.add("lanes.dice-song", &[], "New dice for the whole song", "Throw every random range of points in the song anew, in curves and in notes", Call(Studio::dice_song)).when(|a| a.dice_song_refusal());

    r.section("Arrangement: automation", Context::Arrange, 0);
    r.add("lanes.open", &["Alt+1"], "Automation lanes", "Open the lanes of this track, give them the keys, or hide them", Call(Studio::strand_open_here)).when(some_host);
    r.add("lanes.choose", &["Alt+2"], "Find a setting for a lane", "List everything of this track that can be automated, by where it lives", Call(Studio::strand_choose_here)).when(some_host);
    r.add("lanes.every", &["Alt+3"], "A lane for every curve", "Open a lane for every setting of this track that has a curve", Call(|a| host(a, Studio::strand_every))).when(drawn);
    r.add("lanes.cover", &["Alt+4"], "Curve over the clips", "Show one curve over the clips of this track, or no longer", Call(Studio::strand_cover))
        .when(|a| match a.strand_host() {
            None => Some(NO_TRACK),
            Some(o) => (o == Owner::PROJECT).then_some("The master has no clips to show a curve over"),
        });
    r.add("lanes.carry", &["Alt+5"], "Move automation with clips", "Take curves along when clips are moved, copied, split or deleted, or leave them", Call(Studio::strand_carry));
    r.add("lanes.read", &["Alt+6"], "Read automation", "Let this track follow its curves, or leave its controls where they are", Call(|a| host(a, Studio::strand_listen))).when(some_host);
    r.add("lanes.write", &["Alt+7"], "Write mode of this track", "Step through off, touch, latch and write for controls moved while playing", Call(|a| host(a, |a, o| {
        a.strand_step_mode(o, 1);
        Ok(())
    }))).when(some_host);
    r.add("lanes.back-track", &["Alt+8"], "Hand this track back to automation", "Settings of this track that were moved by hand follow their curves again", Call(|a| host(a, |a, o| a.strand_return(o, None)))).when(stray_here);

    let ctx = Context::Strands;
    macro_rules! key {
        ($id:literal, $keys:expr, $name:literal, $about:literal, $key:expr) => {
            r.add($id, &$keys, $name, $about, Call(|a| a.strand_key($key))).when(|a| a.strand_refusal($key))
        };
    }
    r.section("Automation lanes: move and select", ctx, 0);
    key!("lanes.previous-point", ["Left"], "Previous point", "Go to the point before, or move marked time earlier", Key::Step(-1)).repeats();
    key!("lanes.next-point", ["Right"], "Next point", "Go to the next point, move marked time later, or draw with the pencil", Key::Step(1)).repeats();
    key!("lanes.extend-previous", ["Shift+Left"], "Add the point before", "Add it to the selection, or end marked time earlier", Key::Extend(-1)).repeats();
    key!("lanes.extend-next", ["Shift+Right"], "Add the next point", "Add it to the selection, or end marked time later", Key::Extend(1)).repeats();
    key!("lanes.all", ["Ctrl+A"], "Select all points of a lane", "Select every point of this curve", Key::All);
    key!("lanes.mark", ["M"], "Mark time in a lane", "Mark the time of the selected points, of the arrangement, or a bar", Key::Mark);
    key!("lanes.up", ["Page Up", "Shift+Tab"], "Lane above", "Give the keys to the lane above", Key::Lane(-1)).repeats();
    key!("lanes.down", ["Page Down", "Tab"], "Lane below", "Give the keys to the lane below", Key::Lane(1)).repeats();
    key!("lanes.mark-up", ["Shift+Page Up"], "Mark the lane above as well", "Take the lane above into the marked time, or out of it", Key::Reach(-1));
    key!("lanes.mark-down", ["Shift+Page Down"], "Mark the lane below as well", "Take the lane below into the marked time, or out of it", Key::Reach(1));
    key!("lanes.leave", ["Esc"], "Leave the lane", "Drop a drag, clear the selection, or give the keys back to the arrangement", Key::Escape);
    r.add("lanes.help", &["H"], "List automation lane keys", "List the keys of the automation lanes, and change them", Call(|a| a.show_keys("Automation lanes: move and select")));

    r.section("Automation lanes: change", ctx, 0);
    key!("lanes.insert", ["N", "Insert"], "Add a point in the lane", "Add a point at the playhead, on the curve", Key::Insert);
    key!("lanes.delete", ["Delete", "Backspace"], "Delete points", "Delete the selected points, or those in marked time", Key::Delete);
    r.add("lanes.type", &["Alt+Enter", "Alt+Keypad Enter"], "Type value and time", "Type the exact value and time of the selected points", Call(|a| a.strand_ask(Ask::Point)))
        .when(|a| some_lane(a).or_else(|| a.arrange.strands.chosen.is_empty().then_some("Select a point first")));
    key!("lanes.raise", ["Up"], "Raise values", "Raise the selected points or marked time, or the pen", Key::Raise(1)).repeats();
    key!("lanes.lower", ["Down"], "Lower values", "Lower the selected points or marked time, or the pen", Key::Raise(-1)).repeats();
    key!("lanes.raise-fine", ["Shift+Up"], "Raise values slightly", "Raise them by the smallest step", Key::RaiseFine(1)).repeats();
    key!("lanes.lower-fine", ["Shift+Down"], "Lower values slightly", "Lower them by the smallest step", Key::RaiseFine(-1)).repeats();
    key!("lanes.earlier", ["Ctrl+Left"], "Move automation earlier", "Move points or marked time to the grid line before", Key::Shift(-1)).repeats();
    key!("lanes.later", ["Ctrl+Right"], "Move automation later", "Move points or marked time to the next grid line", Key::Shift(1)).repeats();
    key!("lanes.earlier-fine", ["Ctrl+Shift+Left"], "Move automation 1 ms earlier", "Move points or marked time by a millisecond", Key::ShiftFine(-1)).repeats();
    key!("lanes.later-fine", ["Ctrl+Shift+Right"], "Move automation 1 ms later", "Move points or marked time by a millisecond", Key::ShiftFine(1)).repeats();
    key!("lanes.bend-up", ["Alt+Up"], "Bend the line up", "Lift the middle of the line after the selected points", Key::Bend(1)).repeats();
    key!("lanes.bend-down", ["Alt+Down"], "Bend the line down", "Lower the middle of the line after the selected points", Key::Bend(-1)).repeats();
    key!("lanes.shape", ["S"], "Next line shape", "Straight, hold, ease in, ease out and S-shape after the selected points", Key::Shape(1));
    key!("lanes.shape-back", ["Shift+S"], "Previous line shape", "The line shape before", Key::Shape(-1));
    key!("lanes.copy", ["Ctrl+C"], "Copy automation", "Copy marked time or the selected points", Key::Copy);
    key!("lanes.cut", ["Ctrl+X"], "Cut automation", "Copy marked time or the selected points and take them out", Key::Cut);
    key!("lanes.paste", ["Ctrl+V"], "Paste automation", "Put copied curves at the playhead, also into another setting or track", Key::Paste);

    r.section("Automation lanes: ranges", ctx, 0);
    key!("lanes.grow", ["Ctrl+Up"], "Scale values up", "Spread values from their middle, top or bottom", Key::Scale(1)).repeats();
    key!("lanes.shrink", ["Ctrl+Down"], "Scale values down", "Gather values at their middle, top or bottom", Key::Scale(-1)).repeats();
    r.add("lanes.anchor", &["B"], "Scale around", "Scale and draw shapes around the middle, from the top or from the bottom", Call(|a| a.strand_do(Do::Anchor, 1))).when(some_lane);
    key!("lanes.tilt-end-up", ["Ctrl+Shift+Up"], "Tilt the end up", "Raise the end and leave the start", Key::Tilt(1)).repeats();
    key!("lanes.tilt-end-down", ["Ctrl+Shift+Down"], "Tilt the end down", "Lower the end and leave the start", Key::Tilt(-1)).repeats();
    key!("lanes.tilt-start-up", ["Alt+Shift+Up"], "Tilt the start up", "Raise the start and leave the end", Key::Lean(1)).repeats();
    key!("lanes.tilt-start-down", ["Alt+Shift+Down"], "Tilt the start down", "Lower the start and leave the end", Key::Lean(-1)).repeats();
    key!("lanes.longer", ["Alt+Right"], "Stretch automation", "Make marked time or the selected points last longer", Key::Stretch(1)).repeats();
    key!("lanes.shorter", ["Alt+Left"], "Squeeze automation", "Make marked time or the selected points shorter", Key::Stretch(-1)).repeats();
    key!("lanes.duplicate", ["Ctrl+D"], "Duplicate automation", "Repeat marked time or the selected points once, after themselves", Key::Duplicate);
    r.add("lanes.repeat", &["Ctrl+Shift+D"], "Repeat automation", "Type how often to repeat it", Call(|a| a.strand_ask(Ask::Times))).when(|a| a.strand_refusal(Key::Duplicate));
    key!("lanes.reverse", ["X"], "Reverse automation in time", "Turn marked time or the selected points around", Key::Reverse);
    key!("lanes.mirror", ["I"], "Mirror automation values", "Turn values upside down", Key::Mirror);
    key!("lanes.range-wider", ["Y"], "Wider random range", "Let the selected points land further from their values, each time they are played", Key::Range(1)).repeats();
    key!("lanes.range-narrower", ["Shift+Y"], "Narrower random range", "Keep the selected points closer to their values, down to no range at all", Key::Range(-1)).repeats();
    r.add("lanes.range-type", &["Alt+Shift+Enter", "Alt+Shift+Keypad Enter"], "Type a random range", "Type how far the selected points may land from their values", Call(|a| a.strand_ask(Ask::Range))).when(|a| a.strand_refusal(Key::Range(1)));
    key!("lanes.range-dice", ["E"], "New dice for random ranges", "Throw the selected points anew, those in marked time, or all of the lane", Key::Dice);
    key!("lanes.range-none", ["Shift+E"], "Remove random ranges", "Let the selected points land on their values again, or all of the lane", Key::NoRange);
    key!("lanes.thin", ["K"], "Thin automation", "Remove points as long as the curve stays within the tolerance", Key::Thin);

    r.section("Automation lanes: tools", ctx, 0);
    r.add("lanes.tool", &["T"], "Next automation tool", "Points, range, pencil, line, shapes, knife or eraser", Call(|a| {
        a.strand_tool_step(1);
        Ok(())
    })).when(some_lane);
    r.add("lanes.tool-back", &["Shift+T"], "Previous automation tool", "The tool before", Call(|a| {
        a.strand_tool_step(-1);
        Ok(())
    })).when(some_lane);
    macro_rules! tool {
        ($id:literal, $name:literal, $about:literal, $tool:expr) => {
            r.add($id, &[], $name, $about, Call(|a| {
                a.strand_tool($tool);
                Ok(())
            })).when(some_lane)
        };
    }
    tool!("lanes.tool-points", "Point tool", "Add, move and bend single points", Tool::Point);
    tool!("lanes.tool-range", "Range tool", "Mark time over lanes, and scale, shift, tilt or stretch it", Tool::Range);
    tool!("lanes.tool-pencil", "Pencil tool", "Draw curves freely", Tool::Pencil);
    tool!("lanes.tool-line", "Line tool", "Draw straight lines", Tool::Line);
    tool!("lanes.tool-shapes", "Shape tool", "Repeat ramps, triangles, sines, squares or random steps on the grid", Tool::Shape);
    tool!("lanes.tool-knife", "Knife in lanes", "Add points where the line is, over all lanes it is drawn through", Tool::Knife);
    tool!("lanes.tool-eraser", "Eraser tool", "Clear curves over a stretch of time", Tool::Erase);
    key!("lanes.use", ["Enter", "Keypad Enter"], "Use the automation tool", "Add or type a point, mark time, set down the pencil, draw or erase", Key::Use);
    r.add("lanes.wave", &["Q"], "Next shape to repeat", "Ramp up, ramp down, triangle, sine, square or random steps", Call(|a| a.strand_do(Do::Wave, 1))).when(some_lane);
    r.add("lanes.wave-back", &["Shift+Q"], "Previous shape to repeat", "The shape before", Call(|a| a.strand_do(Do::Wave, -1))).when(some_lane);
    r.add("lanes.period-longer", &["]"], "Longer shapes", "Let one shape last longer", Call(|a| a.strand_do(Do::Period, 1))).when(some_lane).repeats();
    r.add("lanes.period-shorter", &["["], "Shorter shapes", "Let one shape last shorter", Call(|a| a.strand_do(Do::Period, -1))).when(some_lane).repeats();
    r.add("lanes.depth-more", &["Shift+]"], "Deeper shapes", "Let shapes go further from their base", Call(|a| a.strand_do(Do::Depth, 1))).when(some_lane).repeats();
    r.add("lanes.depth-less", &["Shift+["], "Shallower shapes", "Let shapes stay closer to their base", Call(|a| a.strand_do(Do::Depth, -1))).when(some_lane).repeats();
    r.add("lanes.seed", &["J"], "Other random steps", "Draw random steps from another seed", Call(|a| a.strand_do(Do::Seed, 1))).when(some_lane);
    r.add("lanes.seed-back", &["Shift+J"], "Random steps before", "Go back to the seed before", Call(|a| a.strand_do(Do::Seed, -1))).when(some_lane);
    r.add("lanes.looser", &["."], "Fewer points", "Let the pencil and thinning stray further from what was drawn", Call(|a| a.strand_do(Do::Close, 1))).when(some_lane);
    r.add("lanes.closer", &[","], "More points", "Keep the pencil and thinning closer to what was drawn", Call(|a| a.strand_do(Do::Close, -1))).when(some_lane);

    r.section("Automation lanes: the lane", ctx, 0);
    r.add("lanes.power", &["C"], "Curve on or off", "Switch this curve off without deleting it, on again, or hand its setting back", Call(|a| here(a, |a, p| a.strand_power(p.owner, &p.param))))
        .when(|a| some_lane(a).or_else(|| {
            let tempo = a.arrange.strands.at.as_ref().is_some_and(|p| p.param == crate::audio::automation::Param::Tempo);
            tempo.then_some("The tempo always follows its curve")
        }));
    r.add("lanes.back", &["U"], "Hand this setting back to its curve", "The setting of this lane was moved by hand and follows its curve again", Call(|a| here(a, |a, p| a.strand_return(p.owner, Some(&p.param)))))
        .when(|a| {
            let held = |p: &Place| a.now.session.shelf(p.owner).held.contains(&p.param);
            some_lane(a).or_else(|| (!a.arrange.strands.at.as_ref().is_some_and(held)).then_some(strands::NOT_HELD))
        });
    r.add("lanes.device", &["D"], "Open what the lane belongs to", "Show the device, page or window with the setting of this lane", Call(|a| here(a, |a, p| a.strand_device(p.owner, &p.param)))).when(some_lane);
    key!("lanes.kind", ["O"], "Next kind of curve", "Open the lane of the value itself, of what moves it up and down, or of what scales it", Key::Kind(1));
    key!("lanes.kind-back", ["Shift+O"], "Previous kind of curve", "The kind before", Key::Kind(-1));
    r.add("lanes.write-here", &["W"], "Write into this curve", "Moves of this setting's control are written into this curve while writing, or into its own again", Call(Studio::strand_write_here))
        .when(|a| some_lane(a).or_else(|| {
            let several = a.arrange.strands.at.as_ref().is_some_and(|p| a.strand_several(p.owner, &p.param));
            (!several).then_some("This setting has one curve, which is written anyway")
        }));
    r.add("lanes.flatten", &["F"], "Flatten the curves of this setting", "Put the curves over this setting, and those of its clips, into its own. It sounds the same", Call(|a| a.strand_flatten_here(false)))
        .when(|a| some_lane(a).or_else(|| { let p = a.arrange.strands.at.as_ref()?; a.strand_flatten_refusal(p.owner, &p.param, false) }));
    r.add("lanes.relative", &["Shift+F"], "Make this curve relative", "Split it into a flat curve and an offset with the way it goes. It sounds the same", Call(|a| a.strand_flatten_here(true)))
        .when(|a| some_lane(a).or_else(|| { let p = a.arrange.strands.at.as_ref()?; a.strand_flatten_refusal(p.owner, &p.param, true) }));
    macro_rules! rule {
        ($id:literal, $name:literal, $about:literal, $rule:expr) => {
            r.add($id, &[], $name, $about, Call(|a| a.strand_rule_here($rule))).when(|a| some_lane(a).or_else(|| a.strand_rule_refusal()))
        };
    }
    r.add("lanes.rule", &["L"], "Next rule for clips and time", "What this lane does when clips or time are moved: as the project has it, follow, stay or locked", Call(|a| a.strand_rule_next(1))).when(|a| some_lane(a).or_else(|| a.strand_rule_refusal()));
    r.add("lanes.rule-back", &["Shift+L"], "Previous rule for clips and time", "The rule before", Call(|a| a.strand_rule_next(-1))).when(|a| some_lane(a).or_else(|| a.strand_rule_refusal()));
    rule!("lanes.rule-project", "Lane as the project has it", "This lane does what “Move automation with clips” says", None);
    rule!("lanes.rule-follow", "Lane follows clips", "The curve of this lane is moved, copied, deleted, stretched and split with the clips above it", Some(Rule::Follows));
    rule!("lanes.rule-stay", "Lane stays", "The curve of this lane stays when clips are moved, and goes along only with time that is put in or taken out", Some(Rule::Stays));
    rule!("lanes.rule-lock", "Lock the lane", "No edit of clips or of time changes the curve of this lane. Drawing in it still does", Some(Rule::Locked));
    key!("lanes.taller", ["Z"], "Next lane height", "Small, usual or high", Key::Size(1));
    key!("lanes.lower-lane", ["Shift+Z"], "Previous lane height", "The height before", Key::Size(-1));
    key!("lanes.fold", ["V"], "Fold the lane", "Leave only the name of this lane and a thin line, or unfold it", Key::Fold);
    key!("lanes.move-up", ["Ctrl+Page Up"], "Move the lane up", "Put this lane before the one above", Key::Order(-1));
    key!("lanes.move-down", ["Ctrl+Page Down"], "Move the lane down", "Put this lane after the one below", Key::Order(1));
    key!("lanes.remove", ["Shift+Delete", "Shift+Backspace"], "Remove the lane", "Take this lane away. Its curve stays and is still heard", Key::Close);
}
