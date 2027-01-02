// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools of the editors: pointer, time, pencil, knife, eraser, audition
//! and spray.
//!
//! One choice for every editor, made in one place. What a tool does is the
//! same edit that a command does, so there is one way of splitting, deleting
//! and drawing, and the keys reach all of it: `tools/keys.rs` has a command
//! that uses the tool at the playhead or the note cursor.
//!
//! `switch` says which tool a gesture gets while modifiers are held. The
//! gestures are in `tools/lanes.rs` for the arrangement, `tools/wave.rs` for
//! audio clips, `tools/events.rs` for the events in them, `tools/curve.rs` for
//! the automation page and `tools/notes.rs` for notes. Lanes with automation in
//! the arrangement have theirs in `lanes/pointer.rs`, and `tools/strands.rs`
//! joins them to the tools. Another editor joins with a name in `Editor` and a
//! file of its own.
//!
//! What is under the pointer decides which editor a press is for. In the
//! arrangement the first of these that is there has it:
//!
//! 1. A clip whose events have the keys: handles and edges of its events, then
//!    its body. A curve over the clips makes room for it.
//! 2. The edges, fades and title of a clip, and the title of a curve over it.
//! 3. A curve over the clips, everywhere below their titles.
//! 4. The body of a clip, or a block of clips on the row of a folder.
//! 5. A lane with automation. It has room of its own below its track. If it
//!    shows automation clips, tools do to them what they do to other clips.
//! 6. The empty row of a track.
//!
//! Marked time takes no press away from any of them. Only the time tool in a
//! lane of points takes hold of it there: its corners, its edges, its top, its
//! body. The frame around selected points belongs to the pointer in the same
//! way: with that in hand its handles come first, then points, then the line.
//! So a press is never for both, and the tool in hand says for which.
use super::*;
pub(super) use lane_tools::NO_CLIPS;
use roll::tools::Tool as Hand;

#[cfg(test)]
#[path = "tools/block_tests.rs"]
mod block_tests;
#[path = "tools/grid.rs"]
pub mod grid;
#[cfg(test)]
#[path = "tools/layer_tests.rs"]
mod layer_tests;
#[path = "tools/strands.rs"]
mod lane_tools;
#[path = "tools/lent.rs"]
pub(super) mod lent;
#[path = "tools/listen.rs"]
pub mod listen;
#[path = "tools/marked.rs"]
mod marked;
#[cfg(test)]
#[path = "tools/marked_tests.rs"]
mod marked_tests;
#[path = "tools/select.rs"]
pub mod select;
#[cfg(test)]
#[path = "tools/met_tests.rs"]
mod met_tests;
#[cfg(test)]
#[path = "tools/select_tests.rs"]
mod select_tests;
#[path = "tools/spray.rs"]
pub mod spray;
#[cfg(test)]
#[path = "tools/strand_tests.rs"]
mod strand_tests;
#[cfg(test)]
#[path = "tools/tests.rs"]
pub(super) mod tests;
#[cfg(test)]
#[path = "tools/view_tests.rs"]
mod view_tests;
#[path = "tools/views.rs"]
pub mod views;

/// What the pointer does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    /// Select, move, resize at the edges, and catch with a frame.
    #[default]
    Pointer,
    /// Mark a range of time over one or several tracks.
    Time,
    /// Draw clips, notes, fades and curves.
    Pencil,
    /// Split what it is drawn through.
    Knife,
    /// Delete what it touches.
    Eraser,
    /// Hear what it is on for as long as it is held there.
    Audition,
    /// Scatter notes, or copies of clips, along its way.
    Spray,
}
impl Tool {
    /// Digits choose the first five.
    pub const ALL: [Self; 7] = [
        Self::Pointer,
        Self::Time,
        Self::Pencil,
        Self::Knife,
        Self::Eraser,
        Self::Audition,
        Self::Spray,
    ];
    /// The tools that an editor has a use for.
    pub fn of(editor: Editor) -> &'static [Self] {
        match editor {
            Editor::Arrange | Editor::Notes => &Self::ALL,
            Editor::Audio => &Self::ALL[..6],
            Editor::Curve | Editor::Lane => &Self::ALL[..5],
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Pointer => "Pointer",
            Self::Time => "Time",
            Self::Pencil => "Pencil",
            Self::Knife => "Knife",
            Self::Eraser => "Eraser",
            Self::Audition => "Audition",
            Self::Spray => "Spray",
        }
    }
    /// The registered command that chooses it.
    pub fn command(self) -> &'static str {
        match self {
            Self::Pointer => "tool.pointer",
            Self::Time => "tool.time",
            Self::Pencil => "tool.pencil",
            Self::Knife => "tool.knife",
            Self::Eraser => "tool.eraser",
            Self::Audition => "tool.audition",
            Self::Spray => "tool.spray",
        }
    }
}
/// Editors that keep a tool of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    Arrange,
    Notes,
    Audio,
    /// The automation page.
    Curve,
    /// Lanes with automation in the arrangement, the curve over its clips and
    /// the lane of the tempo. They share the tool of the arrangement.
    Lane,
}
impl Editor {
    pub fn name(self) -> &'static str {
        match self {
            Self::Arrange => "the arrangement",
            Self::Notes => "the piano roll",
            Self::Audio => "the audio editor",
            Self::Curve => "automation",
            Self::Lane => "the lanes and the arrangement",
        }
    }
}
/// Modifier keys as they are when the button goes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// The tool one gesture gets, and whether it goes its second way: time over
/// all tracks, a cut at every grid line, or erasing only a part.
///
/// | Tool    | Ctrl    | Alt         | Ctrl+Alt | Shift              |
/// |---------|---------|-------------|----------|--------------------|
/// | Pointer | as ever | Time *      | as ever  | adds, then no snap |
/// | Time    | Pointer | second way  | Knife    | extends            |
/// | Pencil  | Pointer | Eraser      | Knife    | no snap            |
/// | Knife   | Pointer | second way  | Eraser   | no snap            |
/// | Eraser  | Pointer | second way  | Knife    | no snap            |
/// | Audition| Pointer | second way  | Knife    |                    |
/// | Spray   | Pointer | Eraser      | Knife    | no snap            |
///
/// `*` in the arrangement. Elsewhere Alt keeps what it did: no snap, and
/// bending a curve. With the pointer Ctrl adds and copies, draws a clip on an
/// empty lane, and with Alt splits by a click and slides what is in a clip by
/// a drag. The pencil of the piano roll selects with Shift or Ctrl and leaves
/// the grid with Alt, as it always did; Ctrl+Alt is the knife there.
///
/// In a lane with automation the pointer frames points with Shift, adds with
/// Ctrl and bends with Alt. There Ctrl held after the pencil went down keeps it
/// level, and Ctrl on marked time takes it along to another place.
pub fn switch(editor: Editor, tool: Tool, held: Held) -> (Tool, bool) {
    let drawing = editor == Editor::Notes && tool == Tool::Pencil;
    match (tool, held.ctrl, held.alt) {
        (Tool::Pointer | Tool::Pencil, true, true) if editor == Editor::Notes => {
            (Tool::Knife, false)
        }
        (Tool::Pointer, false, true) if editor == Editor::Arrange => (Tool::Time, false),
        (Tool::Pointer, ..) => (Tool::Pointer, false),
        _ if drawing => (Tool::Pencil, false),
        (Tool::Knife, true, true) => (Tool::Eraser, false),
        (_, true, true) => (Tool::Knife, false),
        (_, true, false) => (Tool::Pointer, false),
        (Tool::Pencil | Tool::Spray, false, true) => (Tool::Eraser, false),
        (tool, false, alt) => (tool, alt),
    }
}

/// A gesture of a tool that has no other home. Those that mark time and draw
/// clips in the arrangement are the arrangement's own.
pub(super) enum Stroke {
    Lanes(arrange::strokes::Stroke),
    Wave(clip::strokes::Stroke),
    Events(events::strokes::Stroke),
    Curve(envelope::strokes::Stroke),
    /// Changes what is in view, and nothing else.
    View(views::Grip),
    /// Is heard, and changes nothing either.
    Listen(listen::Listen),
    /// Copies of clips on their way.
    Spray(spray::Stroke),
}

/// The tools in hand.
#[derive(Default)]
pub struct Hands {
    arrange: Tool,
    audio: Tool,
    curve: Tool,
    pub snap: grid::Snap,
    pub(super) stroke: Option<Stroke>,
    /// The arrangement marks time for the time tool, or draws a clip for the
    /// pencil: on a track, and over a clip if one was there.
    pub(super) marking: bool,
    pub(super) drawing: Option<(usize, Option<(usize, usize)>)>,
    /// Ctrl or Alt chose the tool of this gesture, and means nothing else until
    /// it ends.
    masked: (bool, bool),
    /// The tool of a gesture in a lane, and whether it goes its second way.
    lane: Option<(Tool, bool)>,
    /// Shift was down when the button went down, so it does not free the
    /// gesture from the grid until it is pressed again.
    eager: bool,
    /// A tool other than the pointer is at work.
    busy: bool,
    /// Where the pointer is.
    pub(super) at: (f32, f32),
    /// Where marking time with the keys began.
    pub(super) began: Option<u64>,
    /// What the editors show, and showed before.
    pub(super) views: views::Views,
    /// Tools that are there only while a key is down.
    pub(super) loans: lent::Loans,
}
impl Hands {
    /// Keep what is chosen when another project comes on show.
    pub(super) fn take_over(&mut self, from: &Self) {
        *self = Self {
            arrange: from.arrange,
            audio: from.audio,
            curve: from.curve,
            snap: from.snap,
            at: from.at,
            loans: from.loans.clone(),
            views: views::Views::take_over(&from.views),
            ..Self::default()
        };
    }
}

/// Where tools do not work.
const NOT_HERE: &str = "This tool has nothing to do in this editor";
const DRAWING: &str = "Tools do not work in the curve window. Its buttons choose lines and steps";
const MILLING: &str = "Tools do not work in the wavetable window. Drag to draw in it";

impl Studio {
    /// Another window has the seat, with tools of its own in hand.
    pub(super) fn trade_tools(&mut self, o: &mut displays::InHand) {
        use std::mem::swap;
        swap(&mut self.hands.arrange, &mut o.arrange);
        swap(&mut self.hands.audio, &mut o.audio);
        swap(&mut self.hands.curve, &mut o.curve);
        swap(&mut self.midi.roll.tools.tool, &mut o.notes);
        swap(&mut self.midi.roll.select, &mut o.select);
    }
}

/// Buttons of the tool strips. Everything else is a registered command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Choose a tool for an editor, whichever has the keys.
    Pick(Editor, Tool),
    /// A layer of the piano roll, or a switch of it.
    Layer(u8, clips::Switch),
    /// The strip with the whole song.
    Strip,
    /// The arrangement goes back to the view before.
    Back,
}

impl Studio {
    /// The editor that the keys are for, or the one on show below.
    pub fn tool_editor(&self) -> Editor {
        use commands::Context as C;
        if self.strands_ready() {
            return Editor::Lane;
        }
        if self.arrange.focus {
            return Editor::Arrange;
        }
        for c in self.layers_below() {
            match c {
                C::Notes => return Editor::Notes,
                C::Audio | C::Events => return Editor::Audio,
                C::Curve => return Editor::Curve,
                C::Arrange => return Editor::Arrange,
                _ => {}
            }
        }
        Editor::Arrange
    }
    /// The tool of an editor. None in the piano roll while it holds one of its
    /// own that no other editor has.
    pub fn tool_of(&self, editor: Editor) -> Option<Tool> {
        let roll = &self.midi.roll;
        Some(match editor {
            Editor::Arrange | Editor::Lane => self.hands.arrange,
            Editor::Audio => self.hands.audio,
            Editor::Curve => self.hands.curve,
            Editor::Notes => match roll.tools.tool {
                Hand::Plain if roll.select => Tool::Pointer,
                Hand::Plain => Tool::Pencil,
                Hand::Time => Tool::Time,
                Hand::Knife => Tool::Knife,
                Hand::Eraser => Tool::Eraser,
                Hand::Audition => Tool::Audition,
                Hand::Spray => Tool::Spray,
                Hand::Glue | Hand::Stretch | Hand::Stamp | Hand::Pitch | Hand::Vibrato => {
                    return None
                }
            },
        })
    }
    pub fn tool_pick(&mut self, editor: Editor, tool: Tool) -> Result<()> {
        let lane = editor == Editor::Lane;
        ensure!(lane || Tool::of(editor).contains(&tool), NOT_HERE);
        self.tool_cancel();
        match editor {
            Editor::Arrange | Editor::Lane => {
                self.hands.arrange = tool;
                self.arrange.strands.pen = None;
            }
            Editor::Audio => self.hands.audio = tool,
            Editor::Curve => self.hands.curve = tool,
            Editor::Notes => {
                let roll = &mut self.midi.roll;
                roll.cancel();
                (roll.tools.tool, roll.select) = hand(tool, roll.select);
            }
        }
        if lane && Tool::of(editor).contains(&tool) {
            let own = self.strand_hand_tool();
            let about = match self.blocks_ready() {
                true => self.blocks_about(),
                false => own.about(),
            };
            self.status = said!("{own}   •   {about}", own = own.name(), about);
            return Ok(());
        }
        self.status = said!(
            "{tool} in {editor}   •   {hint}",
            tool = tool.name(),
            editor = editor.name(),
            hint = hint(editor, tool)
        );
        Ok(())
    }
    pub fn tool_choose(&mut self, tool: Tool) -> Result<()> {
        if let Some(why) = self.tool_elsewhere() {
            bail!(why);
        }
        self.tool_pick(self.tool_editor(), tool)
    }
    /// Why no tool can be chosen or used by a command now.
    pub(super) fn tool_elsewhere(&self) -> Option<&'static str> {
        let curves = self.drawing().then_some(DRAWING);
        curves.or(self.milling().then_some(MILLING))
    }
    /// Why a tool that not every editor has cannot be chosen.
    pub(super) fn tool_missing(&self, tool: Tool) -> Option<&'static str> {
        let editor = self.tool_editor();
        // The lanes share the tool of the arrangement.
        let there = editor == Editor::Lane || Tool::of(editor).contains(&tool);
        self.tool_elsewhere().or((!there).then_some(NOT_HERE))
    }
    pub(super) fn tool_action(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Pick(editor, tool) => self.tool_pick(editor, tool),
            Part::Layer(i, what) => self.layer_press(i.into(), what),
            Part::Strip => self.action(Fit),
            Part::Back => self.tool_view_step(Editor::Arrange, false),
        }
    }

    // ------------------------------------------------------------ pointer

    /// The editor under a hit, if tools work there.
    fn tool_under(&self, a: Action) -> Option<Editor> {
        Some(match a {
            Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) => Editor::Arrange,
            Action::Event(events::Part::Clip(..)) => Editor::Arrange,
            Action::Arrange(arrange::Part::Field | arrange::Part::Block(..)) => Editor::Arrange,
            Action::Event(events::Part::Area) | Wave(clip::Part::Wave) => Editor::Audio,
            Roll(roll::Part::Grid) => Editor::Notes,
            Curve => Editor::Curve,
            Action::Arrange(arrange::Part::Strand(strands::Part::Graph(_))) => Editor::Lane,
            Action::Tempo(pace::Part::Graph) => Editor::Lane,
            _ => return None,
        })
    }
    /// The tool that a press at a place would use now.
    pub fn tool_at(&self, a: Action) -> Option<(Editor, Tool, bool)> {
        let editor = self.tool_under(a)?;
        let m = self.midi.roll.mods;
        let held = Held {
            shift: m.shift,
            ctrl: m.ctrl,
            alt: m.alt,
        };
        let own = match self.touch_erases() {
            true => Tool::Eraser,
            false => self.tool_of(editor)?,
        };
        // In a lane there is nothing for some of them.
        let own = match editor == Editor::Lane && !Tool::of(editor).contains(&own) {
            true => Tool::Pointer,
            false => own,
        };
        if editor == Editor::Lane && own == Tool::Time && self.lane_takes_along(a, held) {
            return Some((editor, own, false));
        }
        // Alt at an edge of a clip stretches it.
        let edge = matches!(a, Left(..) | Right(..)) && held.alt && !held.ctrl;
        if own == Tool::Pointer && edge {
            return Some((editor, own, false));
        }
        let (tool, second) = switch(editor, own, held);
        Some((editor, tool, second))
    }
    /// The same for what is shown, also where only the audition tool works: on
    /// the slots of the launcher and the results of the browser.
    pub fn tool_over(&self, a: Action) -> Option<(Editor, Tool)> {
        let heard = self.listens_to(a).map(|(editor, _)| (editor, Tool::Audition));
        heard.or_else(|| self.tool_at(a).map(|(editor, tool, _)| (editor, tool)))
    }
    /// A press with a tool. False if the pointer does what it does without
    /// one, with the modifiers that are left to it.
    pub(super) fn tool_press(&mut self, hit: Hit, x: f32, y: f32) -> Result<bool> {
        self.hands.masked = (false, false);
        (self.hands.eager, self.hands.busy) = (false, false);
        self.hands.lane = None;
        self.hands.at = (x, y);
        self.ruler_press(hit.action, x, y);
        if hit.action == Action::Hand(Part::Strip) {
            self.range_press(hit, x);
            return Ok(true);
        }
        let Some((editor, tool, second)) = self.tool_at(hit.action) else {
            return Ok(false);
        };
        if editor == Editor::Lane {
            return self.lane_press(tool, second);
        }
        let own = self.tool_of(editor);
        let kept = own == Some(tool);
        // With one of the others in hand, Ctrl and Alt have said their piece.
        let mine =
            own != Some(Tool::Pointer) && (editor, own) != (Editor::Notes, Some(Tool::Pencil));
        self.hands.eager = matches!(tool, Tool::Pointer | Tool::Time);
        if mine || !kept {
            self.hands.masked = (true, true);
        }
        let before = self.midi.roll.mods;
        if editor == Editor::Notes {
            return self.notes_press(hit, (tool, second), x, y);
        }
        if tool == Tool::Pointer {
            self.modifiers(before.shift, before.ctrl, before.alt);
            return Ok(false);
        }
        self.modifiers(before.shift, before.ctrl, before.alt);
        self.hands.busy = true;
        match editor {
            Editor::Arrange if tool == Tool::Spray => self.spray_press(x, y)?,
            Editor::Arrange => self.lanes_tool(hit, tool, second, x, y)?,
            Editor::Audio => self.wave_tool(hit, tool, second, x, y)?,
            Editor::Curve => self.curve_tool(hit, tool, second, x, y)?,
            Editor::Notes | Editor::Lane => {}
        }
        Ok(true)
    }
    /// One gesture of the piano roll with a tool that may not be the one in
    /// hand. The gesture keeps what it began with.
    fn notes_press(&mut self, hit: Hit, tool: (Tool, bool), x: f32, y: f32) -> Result<bool> {
        let own = self.tool_of(Editor::Notes);
        if own == Some(tool.0) && !tool.1 {
            return Ok(false);
        }
        let roll = &mut self.midi.roll;
        let kept = (roll.tools.tool, roll.select);
        (roll.tools.tool, roll.select) = hand(tool.0, roll.select);
        roll.tools.second = tool.1;
        // Selecting with a tool in hand adds to what is selected.
        roll.mods.ctrl &= tool.0 == Tool::Pointer;
        roll.mods.alt = false;
        self.focus_panel();
        let done = match hit.action {
            Roll(part) => self.roll_press(part, hit, x, y),
            _ => Ok(()),
        };
        let roll = &mut self.midi.roll;
        (roll.tools.tool, roll.select) = kept;
        roll.tools.second = false;
        done.map(|()| true)
    }
    /// Modifiers that chose a tool are not there for anything else.
    pub(super) fn tool_mask(&mut self, m: &mut roll::Mods) {
        if !m.shift {
            self.hands.eager = false;
        }
        m.ctrl &= !self.hands.masked.0;
        m.alt &= !self.hands.masked.1;
    }
    /// Snapping is off for the gesture under way.
    pub(super) fn tool_free(&self) -> bool {
        let m = self.midi.roll.mods;
        // Copies of clips are linked while Shift is held.
        if !m.shift || m.ctrl || self.hands.eager {
            return false;
        }
        self.hands.busy || self.arrange.dragging() || self.dragging()
    }
    /// Something that lies on the timeline follows the pointer.
    fn dragging(&self) -> bool {
        let on = |d: &Drag| matches!(d.hit.action, Clip(..) | Left(..) | Right(..) | Curve | Seek);
        self.drag.as_ref().is_some_and(on)
    }
    /// The pointer moved. True if a tool follows it.
    pub(super) fn tool_motion(&mut self, x: f32, y: f32) -> bool {
        self.hands.at = (x, y);
        if self.listens_alone() {
            return false;
        }
        let pulled = |a: &mut Self| a.ruler_pulled(x, y);
        let Some(mut stroke) = self.hands.stroke.take().or_else(|| pulled(self)) else {
            return false;
        };
        match &mut stroke {
            Stroke::Lanes(s) => self.lanes_stroke(s, x, y),
            Stroke::Wave(s) => self.wave_stroke(s, x, y),
            Stroke::Events(s) => self.events_stroke(s, x, y),
            Stroke::Curve(s) => self.curve_stroke(s, x, y),
            Stroke::View(g) => self.view_stroke(g, x, y),
            Stroke::Listen(l) => self.listen_stroke(l, x, y),
            Stroke::Spray(s) => self.spray_stroke(s, x, y),
        }
        self.hands.stroke = Some(stroke);
        true
    }
    /// The button came up. True if that ended the gesture of a tool.
    pub(super) fn tool_release(&mut self) -> Result<bool> {
        self.ruler_done();
        let done = match self.hands.stroke.take() {
            None => self.lanes_let_go(),
            Some(Stroke::Lanes(s)) => self.lanes_done(s).map(|()| true),
            Some(Stroke::Wave(s)) => self.wave_done(s).map(|()| true),
            Some(Stroke::Events(s)) => self.events_done(s).map(|()| true),
            Some(Stroke::Curve(s)) => self.curve_done(s).map(|()| true),
            Some(Stroke::View(_)) => Ok(true),
            Some(Stroke::Listen(l)) => {
                self.listen_done(l);
                Ok(true)
            }
            Some(Stroke::Spray(s)) => self.spray_done(s).map(|()| true),
        };
        // Whatever else ends now still goes by the modifiers it was given.
        self.hands.masked = (false, false);
        (self.hands.marking, self.hands.busy) = (false, false);
        done
    }
    /// Let go of a tool in the middle of a gesture. False if none was at work.
    pub(super) fn tool_cancel(&mut self) -> bool {
        self.hands.masked = (false, false);
        (self.hands.marking, self.hands.busy) = (false, false);
        self.hands.lane = None;
        let Some(stroke) = self.hands.stroke.take() else {
            return false;
        };
        match stroke {
            Stroke::Lanes(s) => self.lanes_undone(s),
            Stroke::Wave(s) => self.wave_undone(s),
            Stroke::Events(s) => self.events_undone(s),
            Stroke::Curve(s) => self.curve_let_go(s),
            Stroke::View(g) => self.view_undone(g),
            Stroke::Listen(l) => {
                self.listen_done(l);
                self.status = say("Silent again").into();
                return true;
            }
            Stroke::Spray(_) => {}
        }
        self.status = say("Cancelled. Nothing changed").into();
        true
    }
    /// The shape of the pointer, where an editor or a tool has a say.
    pub fn any_pointer(&self) -> Option<roll::Pointer> {
        let own = || self.roll_pointer().or(self.wave_pointer());
        self.tool_pointer().or_else(own)
    }
    /// The shape of the pointer over something a tool works on.
    fn tool_pointer(&self) -> Option<roll::Pointer> {
        use roll::Pointer as P;
        match self.hands.stroke {
            Some(Stroke::View(_)) => return Some(P::Hand),
            Some(_) if !self.listens_alone() => return Some(P::Draw),
            _ => {}
        }
        if self.drag.is_none() && !self.arrange.dragging() {
            if let Some(p) = self.strip_pointer() {
                return Some(p);
            }
        }
        if self.lane_stroke().is_some() {
            return Some(P::Draw);
        }
        if self.drag.is_some() || self.arrange.dragging() {
            return None;
        }
        let (editor, tool) = self.tool_over(self.hover?)?;
        match tool {
            Tool::Pointer => None,
            Tool::Pencil if editor == Editor::Notes => None,
            _ => Some(P::Draw),
        }
    }
    /// The tool to show beside the pointer, and where that is.
    pub fn tool_mark(&self) -> Option<(Tool, f32, f32)> {
        let (x, y) = self.hands.at;
        let tool = match &self.hands.stroke {
            Some(_) if !self.pane_grabbed() || self.listens_alone() => return None,
            Some(Stroke::Lanes(s)) => s.tool,
            Some(Stroke::Wave(s)) => s.tool,
            Some(Stroke::Events(s)) => s.tool,
            Some(Stroke::Curve(s)) => s.tool,
            Some(Stroke::View(_)) => return None,
            Some(Stroke::Listen(_)) => Tool::Audition,
            Some(Stroke::Spray(_)) => Tool::Spray,
            None if self.lane_stroke().is_some() => self.tool_in_lane(),
            None if self.drag.is_some() || self.arrange.dragging() => return None,
            None => self.tool_over(self.hover?)?.1,
        };
        (tool != Tool::Pointer).then_some((tool, x, y))
    }

    // --------------------------------------------------------------- keys

    /// Use the tool where the playhead and the selected tracks are, or the
    /// cursor of the editor below. Like a click beside everything, finding
    /// nothing there is no failure: it is said, and nothing changes.
    pub(super) fn tool_use(&mut self, second: bool) -> Result<()> {
        if let Err(e) = self.tool_used(second) {
            self.status = said!("{e:#}", e);
        }
        Ok(())
    }
    fn tool_used(&mut self, second: bool) -> Result<()> {
        if let Some(why) = self.tool_elsewhere() {
            bail!(why);
        }
        // While it sounds, the same key ends it.
        let sounded = self.listens();
        self.release()?;
        self.tools_used();
        let editor = self.tool_editor();
        let tool = self.tool_of(editor);
        let tool = tool.context("Choose one of the shared tools first   •   4 to 8, Audition or Spray")?;
        ensure!(
            editor != Editor::Lane || Tool::of(editor).contains(&tool),
            NOT_HERE
        );
        if tool == Tool::Audition {
            return match sounded {
                true => Ok(()),
                false => self.listen_use(editor, second),
            };
        }
        self.editable()?;
        match editor {
            Editor::Arrange if tool == Tool::Spray => self.spray_use(),
            Editor::Arrange => self.arrange_use(tool, second),
            Editor::Notes => self.notes_use(tool, second),
            Editor::Audio => self.wave_use(tool, second),
            Editor::Curve => self.curve_use(tool, second),
            Editor::Lane => self.lane_use(tool, second),
        }
    }
    fn notes_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        self.roll_sync();
        ensure!(self.midi.roll.ready(), "Open a clip of notes first");
        if tool == Tool::Time {
            let (a, b) = self.midi.roll.mark_here(second);
            return self.notes_mark(a, b);
        }
        if tool == Tool::Spray {
            let edit = self.midi.roll.spray_here()?;
            return self.roll_apply(edit);
        }
        let area = self.roll_grid();
        let with = (hand(tool, false).0, tool == Tool::Pencil);
        let edit = self.midi.roll.use_tool(with, second, area)?;
        match edit {
            Some(edit) => self.roll_apply(edit),
            None => Ok(()),
        }
    }
    /// Where the time between two ticks of the open clip lies in the song, as
    /// far as the clip plays it.
    fn notes_span(&self, a: f64, b: f64) -> Option<(u64, u64)> {
        let c = self.midi.sheet.clip.as_ref()?;
        let (first, last) = self.midi.roll.window?;
        if a >= last || b <= first || self.midi.sheet.slot.is_some() {
            return None;
        }
        let from = match a <= first {
            true => c.start,
            false => self.roll_frame(a).ok()?,
        };
        let to = match b >= last {
            true => c.end(),
            false => self.roll_frame(b).ok()?,
        };
        Some((from, to))
    }
    /// Time that was marked in the piano roll is marked in the arrangement as
    /// well, on the track of the clip.
    pub(super) fn notes_mark(&mut self, a: u32, b: u32) -> Result<()> {
        let n = self.midi.roll.count();
        let chosen = told!("{what} selected", what = roll::plural(n));
        let Some((from, to)) = self.notes_span(a as f64, b as f64) else {
            self.status = said!("{chosen}   •   This part has no place in the arrangement", chosen);
            return Ok(());
        };
        self.arrange.range = (from < to).then_some((from, to));
        self.arrange.mark_on(Some(vec![self.now.track]));
        self.arrange.on = arrange::On::Time;
        self.status = said!("{chosen}   •   Their time is marked in the arrangement too", chosen);
        Ok(())
    }
}
/// The roll's own name for a tool, and whether it selects on empty ground.
fn hand(tool: Tool, select: bool) -> (Hand, bool) {
    match tool {
        Tool::Pointer => (Hand::Plain, true),
        Tool::Pencil => (Hand::Plain, false),
        Tool::Time => (Hand::Time, select),
        Tool::Knife => (Hand::Knife, select),
        Tool::Eraser => (Hand::Eraser, select),
        Tool::Audition => (Hand::Audition, select),
        Tool::Spray => (Hand::Spray, select),
    }
}
/// What a tool does in an editor, in a few words.
pub fn hint(editor: Editor, tool: Tool) -> &'static str {
    match (tool, editor) {
        (Tool::Pointer, Editor::Curve | Editor::Lane) => "Drag points, or add one by a click",
        (Tool::Pointer, _) => "Select, move, and resize at the edges",
        (Tool::Time, Editor::Curve) => "Drag over time to select its points",
        (Tool::Time, Editor::Lane) => {
            "Drag over lanes to mark time. End on a track to take its clips in. Alt marks all lanes"
        }
        (Tool::Time, Editor::Notes) => "Drag over time to mark it and select its notes",
        (Tool::Time, _) => "Drag over tracks to mark time. Shift extends it, Alt takes all tracks",
        (Tool::Pencil, Editor::Arrange) => "Draw a clip on an empty lane, or a fade on audio",
        (Tool::Pencil, Editor::Audio) => "Draw fades, or the points of an envelope",
        // Keeps its older habits there.
        (Tool::Pencil, Editor::Notes) => "Draw. Ctrl selects, Alt leaves the grid",
        (Tool::Pencil, _) => "Draw. Alt erases",
        (Tool::Knife, Editor::Curve | Editor::Lane) => "Add a point where the line is. Alt at every grid line",
        (Tool::Knife, _) => "Click to split. Alt splits at every grid line you drag over",
        (Tool::Audition, Editor::Notes) => {
            "Sweep a line over notes to hear them. Alt plays the clip on from there, or the other way round"
        }
        (Tool::Audition, Editor::Arrange) => {
            "Hold on a clip, a slot or a result to hear it. Alt plays a clip from its start"
        }
        (Tool::Audition, _) => "Hold on the clip to hear it from there. Alt plays it from its start",
        (Tool::Spray, Editor::Notes) => "Drag to scatter notes. The Draw page of the note tools says how. Alt erases",
        (Tool::Spray, _) => "Drag to scatter copies of the selected clips. Alt erases",
        (Tool::Eraser, _) => "Drag over what should go. Alt takes only the part you drag over",
    }
}
