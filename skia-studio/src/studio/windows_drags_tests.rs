// SPDX-License-Identifier: GPL-3.0-or-later
//! Whatever the pointer drags has a command that the palette finds. The test
//! pulls at a few of each kind of spot on every page and panel, and looks up
//! those that follow in the list below.
use super::{
    seen::shot,
    small::{every_panel, every_place},
    *,
};
use std::collections::BTreeMap;

/// What is dragged and which commands do the same. A control that turns while
/// it is dragged goes by the keys of whatever has the focus.
const DRAGS: &[(&str, &[&str])] = &[
    ("Arrange(Block(, ))", &["blocks.earlier", "blocks.later", "blocks.lane-up", "blocks.start-later", "blocks.end-later"]),
    ("Arrange(Field)", &["arrange.more-next", "arrange.more-down", "arrange.range-right"]),
    ("Arrange(Height())", &["track.taller", "track.shorter"]),
    ("Arrange(Strand(Edge()))", &["lanes.taller", "lanes.lower-lane"]),
    ("Arrange(Strand(Graph()))", &["automation.up", "automation.later", "automation.extend-next", "automation.insert"]),
    ("Arrange(Time)", &["arrange.range-left", "arrange.range-right", "view.zoom-range"]),
    ("Carried(Area)", &["curves.up", "curves.later", "curves.add", "curves.extend-next"]),
    ("Carried(Knob(Amount))", &["curves.more", "curves.less"]),
    ("Carried(Knob(Length))", &["curves.longer", "curves.shorter"]),
    ("Clip(, )", &["arrange.nudge-left", "arrange.nudge-right", "arrange.carry-up", "arrange.copy"]),
    ("Curve", &["automation.up", "automation.later", "automation.extend-next", "automation.insert"]),
    ("Curves(Canvas)", &["board.up", "board.later", "board.add", "board.line"]),
    ("Event(Area)", &["events.slide-later", "events.point-up", "events.extend-next", "events.split"]),
    ("Event(Bar)", &["events.scroll-left", "events.zoom-in"]),
    ("Event(Knob(Act(Chance)))", &["events.chance-up", "focus.raise"]),
    ("Event(Knob(Act(Loudness)))", &["events.louder", "focus.raise"]),
    ("Event(Knob(Act(Passes)))", &["events.passes-more", "focus.raise"]),
    ("Event(Knob(Act(Rate)))", &["events.rate-up", "focus.raise"]),
    ("Event(Knob(Act(Repeats)))", &["events.repeats-more", "focus.raise"]),
    ("Event(Knob(Act(Timing)))", &["events.timing-up", "focus.raise"]),
    ("Event(Knob(Cross))", &["events.cross-longer", "events.cross-shorter"]),
    ("Event(Knob(Formant))", &["events.formant-up", "events.formant-down"]),
    ("Event(Knob(Gain))", &["events.gain-up", "events.gain-down"]),
    ("Event(Knob(Pan))", &["events.pan-left", "events.pan-right"]),
    ("Event(Knob(Pitch))", &["events.pitch-up", "events.pitch-down"]),
    ("Event(Knob(Sense))", &["events.onsets-more", "events.onsets-fewer"]),
    ("Event(Knob(Strength))", &["events.strength-up", "events.strength-down"]),
    ("Event(Marks)", &["events.next-onset", "events.earlier", "events.add"]),
    ("FadeIn(, )", &["inspector.raise", "inspector.lower"]),
    ("FadeOut(, )", &["inspector.raise", "inspector.lower"]),
    ("Grid(Across)", &["launcher.page-left", "launcher.page-right"]),
    ("Grid(Cell(, ))", &["launcher.carry-left", "launcher.carry-down", "launcher.copy"]),
    ("Grid(Down)", &["launcher.page-up", "launcher.page-down"]),
    ("Grid(Group(, ))", &["launcher.carry-up", "launcher.carry-down"]),
    ("Grid(Rail(, ))", &["launcher.carry-left", "launcher.carry-right"]),
    ("Grid(Scene())", &["launcher.carry-left", "launcher.carry-right"]),
    ("Help(Edge)", &["panel.wider", "panel.narrower"]),
    ("Inspect(Edge)", &["view.side-wider", "view.side-narrower"]),
    ("Inspect(Row())", &["inspector.raise", "inspector.lower"]),
    ("Left(, )", &["audio.start-left", "audio.start-right", "inspector.raise"]),
    ("Library(Row())", &["browse.use", "browse.use-new"]),
    ("Sampler(Cut())", &["focus.raise", "focus.lower"]),
    ("Sampler(Edge(, High))", &["zones.high-up", "zones.high-down"]),
    ("Sampler(Edge(, Loud))", &["zones.loud-up", "zones.loud-down"]),
    ("Sampler(Edge(, Low))", &["zones.low-up", "zones.low-down"]),
    ("Sampler(Edge(, Soft))", &["zones.soft-up", "zones.soft-down"]),
    ("Sampler(Mark(End))", &["sample.carry-left", "sample.carry-right", "sample.end"]),
    ("Sampler(Mark(Slice()))", &["sample.carry-left", "sample.carry-right"]),
    ("Sampler(Mark(Start))", &["sample.carry-left", "sample.carry-right", "sample.start"]),
    ("Sampler(Root())", &["zones.root-up", "zones.root-down"]),
    ("Sampler(Strip(, Level))", &["focus.raise", "focus.lower"]),
    ("Sampler(Strip(, Pan))", &["focus.raise", "focus.lower"]),
    ("Sampler(Wave)", &["sample.left", "sample.right"]),
    ("Sampler(Whole)", &["sample.left", "sample.zoom-out"]),
    ("Sampler(Worth(, ))", &["focus.raise", "focus.lower"]),
    ("Sampler(Zone())", &["zones.left", "zones.up", "zones.next"]),
    ("Device(Handle())", &["device.up", "device.right", "device.wider"]),
    ("Master", &["mixer.up", "mixer.down"]),
    ("Device(Open())", &["row.earlier", "row.later", "row.outside", "row.into", "row.to-next", "row.to-previous"]),
    ("Nest(Card())", &["row.earlier", "row.later", "row.outside", "row.into", "row.to-next", "row.to-previous"]),
    ("Nest(Row())", &["tree.up", "tree.down", "tree.into", "tree.out"]),
    ("Pan()", &["mixer.up", "inspector.raise"]),
    ("Patch(Canvas)", &["patch.scroll-left", "patch.scroll-up", "patch.extend-right"]),
    ("Resize", &["view.dock-taller", "view.dock-shorter"]),
    ("Right(, )", &["audio.end-left", "audio.end-right", "inspector.raise"]),
    ("Roll(Grid)", &["notes.nudge-right", "notes.transpose-up", "notes.extend-right", "notes.lengthen", "notes.insert"]),
    ("Roll(Keys)", &["notes.listen", "keys.panel"]),
    ("Roll(PitchBar)", &["notes.scroll-up", "notes.scroll-down"]),
    ("Roll(Ruler)", &["notes.locate", "notes.left", "notes.right"]),
    ("Roll(TimeBar)", &["notes.scroll-left", "notes.scroll-right", "notes.zoom-in"]),
    ("Roll(Velocity)", &["notes.louder", "notes.softer", "notes.ramp"]),
    ("Rows(Cell(, ))", &["rows.raise", "rows.toggle", "rows.tie"]),
    ("Seek", &["arrange.cursor-left", "arrange.cursor-right", "marker.next"]),
    ("Strip(Desk())", &["mixer.next-part", "mixer.up"]),
    ("Strip(Pan())", &["mixer.next-part", "mixer.up"]),
    ("Strip(View(Edge))", &["mixer.lanes-higher", "mixer.lanes-lower"]),
    ("Strip(Volume())", &["mixer.up", "mixer.down"]),
    ("Tables(Level)", &["bench.up", "bench.zero"]),
    ("Tables(Phase)", &["bench.up", "bench.zero"]),
    ("Tables(Wave)", &["bench.up", "bench.zero"]),
    ("Tempo(Speed)", &["tempo.up", "tempo.down", "tempo.type"]),
    ("Volume()", &["mixer.up", "inspector.raise"]),
    ("Wave(Bar)", &["audio.scroll-left", "audio.zoom-in"]),
    ("Wave(Knob(Gain))", &["audio.gain-up", "audio.gain-down"]),
    ("Wave(Knob(Pan))", &["audio.pan-left", "audio.pan-right"]),
    ("Wave(Knob(Pitch))", &["audio.pitch-up", "audio.pitch-down"]),
    ("Wave(Knob(Sense))", &["audio.onsets-more", "audio.onsets-fewer"]),
    ("Wave(Knob(Strength))", &["audio.strength-up", "audio.strength-down"]),
    ("Wave(Wave)", &["audio.extend-left", "audio.extend-right", "audio.point-up"]),
];
/// Buttons are pressed and not dragged. What moves in the window while one is
/// held goes on by itself, such as the light on a key that is heard, and the
/// ground of a window is not dragged.
const STILL: [&str; 7] = ["Do(", "Pick(", "Tab(", "Name(", "Power(", "Panel)", "Sampler(Keys)"];

#[derive(Default)]
struct Pulls {
    tried: BTreeMap<String, usize>,
    drags: BTreeMap<String, String>,
}
/// The window as it looks with the pointer out of it.
fn look(a: &mut Studio) -> Vec<u8> {
    let _ = a.tick();
    a.hover = None;
    let id = a.window_ids()[0];
    let image = shot(a, id);
    let map = image.pixmap();
    map.bytes().unwrap().to_vec()
}
/// Whether the window changes with the pointer while this place is held, and
/// whether it changes once more as the pointer goes back. What is done in the
/// background, such as an export that says that it has ended, changes it once.
fn pulled(a: &mut Studio, x: f32, y: f32) -> (bool, bool) {
    if a.press(x, y).is_err() {
        let _ = a.release();
        return (false, false);
    }
    // A star in the browser is written down, and then the list is read and
    // searched once more, each on a thread of its own. What comes of it has to
    // be there before the pointer moves, or it looks as if the pointer did it.
    browser::tests::until(a, "listed", browser::tests::listed).unwrap();
    look(a);
    let before = look(a);
    // Else it moves by itself.
    let still = look(a) == before;
    let (mut moved, mut back) = (false, false);
    if still {
        let mut last = vec![];
        for d in [8., 16., 24.] {
            a.motion(x + d, y + d * 0.75);
            last = look(a);
            moved |= last != before;
        }
        a.motion(x, y);
        back = look(a) != last;
    }
    let _ = a.release();
    // A list of choices lies over all that comes after it.
    a.desk.choices = None;
    look(a);
    (moved, back)
}
impl Pulls {
    fn go(&mut self, a: &mut Studio, what: &str) -> Result<()> {
        look(a);
        let (sheet, now, all) = (a.sheet(), a.now.clone(), a.hits.clone());
        let mut last = String::new();
        for h in all {
            if let (true, Some(s)) = (a.sheet() != sheet, sheet) {
                // What took its place may have changed the song as well.
                a.now = now.clone();
                a.open_sheet(s).with_context(|| format!("{what}, after {last}"))?;
                look(a);
            }
            let kind: String = format!("{:?}", h.action).chars().filter(|c| !c.is_ascii_digit()).collect();
            if STILL.iter().any(|b| kind.contains(b)) {
                continue;
            }
            let tried = self.tried.entry(kind.clone()).or_default();
            *tried += 1;
            if *tried > 2 || self.drags.contains_key(&kind) {
                continue;
            }
            // Something may have opened over it, or it lies somewhere else now.
            let free = |&(x, y): &(f32, f32)| {
                let on = |o: &&Hit| x >= o.x && x < o.x + o.w && y >= o.y && y < o.y + o.h;
                a.hits.iter().rev().find(on).is_some_and(|o| o.action == h.action)
            };
            let at = |n: usize| [0.5, 0.25, 0.75, 0.1, 0.9][n];
            let mut all = (0..25).map(|n| (h.x + h.w * at(n % 5), h.y + h.h * at(n / 5)));
            let Some((x, y)) = all.find(free) else {
                *tried -= 1;
                continue;
            };
            last = kind.clone();
            // Something may be done in the background just then, so what has
            // moved is tried once more. If it does not lie there any longer, it
            // has to have gone back with the pointer.
            let on = |a: &Studio| a.hit(x, y).is_some_and(|o| o.action == h.action);
            let (moved, back) = pulled(a, x, y);
            let again = moved && if on(a) { pulled(a, x, y).0 } else { back };
            if again {
                self.drags.insert(kind, what.into());
            }
        }
        Ok(())
    }
}
#[test]
fn whatever_is_dragged_has_a_command() -> Result<()> {
    let ids = DRAGS.iter().flat_map(|d| d.1);
    let gone: Vec<_> = ids.filter(|id| commands::registry().find(id).is_none()).collect();
    anyhow::ensure!(gone.is_empty(), "no such commands: {gone:?}");
    let mut all = Pulls::default();
    // The other pages are one program that goes from one to the next.
    every_place(PROFILES[0], &mut |a, what| match what.starts_with("go.") {
        true => all.go(a, what),
        false => Ok(()),
    })?;
    // Windows with several panes.
    every_place(PROFILES[3], &mut |a, what| match what.starts_with("go.mixer") {
        true => all.go(a, what),
        false => Ok(()),
    })?;
    every_panel(PROFILES[0], &mut |a, what| all.go(a, what))?;
    let gone: Vec<_> = DRAGS.iter().map(|d| d.0).filter(|k| !all.tried.contains_key(*k)).collect();
    anyhow::ensure!(gone.is_empty(), "nowhere shown: {gone:?}");
    let known: BTreeMap<_, _> = DRAGS.iter().copied().collect();
    let missing: Vec<_> = all.drags.iter().filter(|(k, _)| !known.contains_key(k.as_str())).collect();
    let text: Vec<_> = missing.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    anyhow::ensure!(text.is_empty(), "{} are dragged and have no command here\n{}", text.len(), text.join("\n"));
    Ok(())
}
/// The line between two panes of a window lies around them, so that the walk
/// above does not come to it.
#[test]
fn the_line_between_two_panes_moves_by_keys() -> Result<()> {
    let mut a = sharp::made("dual-edit", crate::theme::Theme::Dark)?;
    let line = |h: &Hit| matches!(h.action, Action::Window(Part::Divider(_)));
    let split = a.windows.list.iter().position(|w| w.over.iter().any(line));
    let w = split.context("no line")?;
    a.shown_enter((w, 0));
    let high = |a: &Studio| a.windows.list[w].panes.iter().map(|p| p.rect.h).collect::<Vec<_>>();
    let before = high(&a);
    a.perform(commands::index("view.dock-taller"))?;
    seen(&mut a);
    let after = high(&a);
    assert_ne!(before, after);
    assert_eq!(before.iter().sum::<f32>(), after.iter().sum::<f32>());
    Ok(())
}
