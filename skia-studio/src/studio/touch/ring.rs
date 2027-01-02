// SPDX-License-Identifier: GPL-3.0-or-later
//! A ring of actions around a finger that rests on something, or around the
//! pointer. Everything in it is a registered command, so it does what the key
//! or the palette would do. A slide towards an action and lifting runs it;
//! lifting in the middle leaves the ring open for taps. The middle turns it to
//! its second half.
use super::*;
use commands::{index, registry};

/// Actions around the middle, and in both halves.
pub const AROUND: usize = 8;
const ALL: usize = 2 * AROUND;
/// So far from where it began a finger chooses nothing, in millimetres.
const MIDDLE: f32 = 7.;
/// Size of an action, and the way to its middle for up, up right and right.
pub const PILL: (f32, f32) = (132., 34.);
const WAYS: [(f32, f32); 3] = [(0., 108.), (104., 66.), (134., 0.)];

macro_rules! things {
    ($($(#[$d:meta])* $v:ident $name:literal $key:literal [$($id:literal)*])*) => {
        /// What a ring is for.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Under { $($(#[$d])* $v),* }
        impl Default for Under {
            fn default() -> Self {
                Self::ALL[0]
            }
        }
        impl Under {
            pub const ALL: &'static [Self] = &[$(Self::$v),*];
            pub fn name(self) -> &'static str {
                match self { $(Self::$v => $name),* }
            }
            /// Its name in the settings.
            pub fn key(self) -> &'static str {
                match self { $(Self::$v => $key),* }
            }
            /// The actions it has unless the settings say otherwise, from the
            /// top clockwise. The second eight are its second half.
            pub fn usual(self) -> [&'static str; ALL] {
                match self { $(Self::$v => [$($id),*]),* }
            }
        }
    };
}
things! {
    Clip "Clip" "clip" [
        "edit.split" "edit.duplicate" "arrange.copy" "arrange.mute"
        "edit.delete" "arrange.name" "arrange.cut" "arrange.open"
        "arrange.paste" "arrange.color-next" "bounce.in-place" "arrange.rest"
        "view.zoom-selection" "arrange.all" "arrange.takes" "arrange.none"
    ]
    Note "Note" "note" [
        "notes.octave-up" "notes.duplicate" "notes.copy" "notes.quantize"
        "notes.octave-down" "notes.delete" "notes.cut" "notes.mute"
        "notes.louder" "notes.lengthen" "notes.all" "notes.ramp"
        "notes.softer" "notes.shorten" "notes.join-next" "notes.tools"
    ]
    Event "Event" "event" [
        "events.split" "events.duplicate" "events.copy" "events.reverse"
        "events.delete" "events.normalize" "events.cut" "events.mute"
        "events.paste" "events.pitch-up" "events.gain-up" "events.join"
        "events.sampler" "events.pitch-down" "events.gain-down" "stretch.page"
    ]
    /// One that plays by chance, on some passes or several times.
    Acting "Event with operators" "operators" [
        "events.write-out" "events.chance-up" "events.repeats-more" "events.seed"
        "events.plain" "events.when-next" "events.repeats-fewer" "events.chance-down"
        "events.split" "events.duplicate" "events.copy" "events.panel"
        "events.delete" "stretch.page" "events.cut" "events.mute"
    ]
    /// A point of the curve that notes or events carry for a setting.
    Trace "Event curve" "curve" [
        "curves.shape" "curves.figure" "curves.copy" "curves.same"
        "curves.delete" "curves.loop" "curves.paste" "curves.all"
        "curves.up" "curves.more" "curves.later" "curves.longer"
        "curves.down" "curves.less" "curves.earlier" "curves.choose"
    ]
    /// The curve in the curve window, at one of its points.
    Drawn "Drawn curve" "drawn" [
        "board.line" "board.add" "board.pictures" "board.save"
        "board.remove" "board.turn" "board.close" "board.backward"
        "board.time" "board.level" "board.next" "board.sort"
        "board.time-back" "board.level-back" "board.previous" "board.other"
    ]
    /// A cycle in the wavetable window.
    Table "Wavetable" "wavetable" [
        "bench.add" "bench.mark" "bench.fade" "bench.spectrum"
        "bench.remove" "bench.zero" "bench.close" "bench.formula"
        "bench.even" "bench.centre" "bench.start" "bench.agree"
        "bench.cut" "bench.listen" "bench.save" "bench.new"
    ]
    /// A clip in the audio editor that has no events yet.
    Audio "Audio clip" "audio" [
        "audio.normalize" "audio.reverse" "audio.crop" "audio.slice"
        "audio.fit" "audio.sampler" "audio.loop" "audio.events"
        "audio.pitch-up" "audio.gain-up" "audio.follow" "audio.kit"
        "audio.pitch-down" "audio.gain-down" "stretch.page" "audio.quantize"
    ]
    /// An automation clip in its lane.
    Block "Automation clip" "block" [
        "blocks.split" "blocks.duplicate" "blocks.copy" "blocks.mute"
        "blocks.delete" "blocks.name" "blocks.cut" "blocks.points"
        "blocks.paste" "blocks.link" "blocks.reverse" "blocks.loop"
        "blocks.unique" "blocks.color" "blocks.join" "blocks.all"
    ]
    /// Points of a lane, or time that is marked in it.
    Points "Automation" "points" [
        "lanes.shape" "lanes.duplicate" "lanes.copy" "lanes.type"
        "lanes.delete" "lanes.reverse" "lanes.cut" "lanes.mirror"
        "lanes.raise" "lanes.paste" "lanes.longer" "lanes.thin"
        "lanes.lower" "lanes.relative" "lanes.shorter" "blocks.make"
    ]
    Track "Track" "track" [
        "track.rename" "track.duplicate" "track.copy" "track.color-next"
        "track.delete" "track.group" "track.paste" "track.bounce"
        "lanes.open" "track.up" "track.taller" "track.solo-safe"
        "track.fold" "track.down" "track.shorter" "arrange.takes"
    ]
    Strip "Mixer strip" "strip" [
        "mixer.reset" "mixer.add-send" "track.copy-devices" "mixer.solo-safe"
        "mixer.rest" "track.rename" "track.paste-devices" "mixer.cue"
        "mixer.solo-only" "track.duplicate" "track.color-next" "mixer.side"
        "track.delete" "mixer.fold" "mixer.tap" "track.group"
    ]
    /// The strip of a layer or pad, which commands for tracks do not mean.
    Inner "Layer or pad" "inner" [
        "mixer.reset" "mixer.add-send" "mixer.solo-add" "mixer.open"
        "mixer.rest" "mixer.fold" "mixer.solo-only" "mixer.auto-back"
        "mixer.lanes" "mixer.auto-mode" "mixer.lane-here" "mixer.tall"
        "mixer.pictures" "mixer.auto-read" "mixer.knobs" "mixer.show"
    ]
    Slot "Slot or scene" "slot" [
        "launcher.launch" "launcher.duplicate" "launcher.copy" "launcher.record"
        "launcher.clear" "launcher.name" "launcher.paste" "launcher.edit"
        "launcher.scene" "launcher.color-next" "launcher.arrange" "launcher.insert"
        "launcher.stop" "launcher.cut" "launcher.rest" "launcher.pin"
    ]
    Device "Device" "device" [
        "go.device" "sound.device.power" "sound.chain.move" "sound.chain.add-or-remove"
        "sound.chain.add-or-remove.lower" "sound.device.preset" "sound.chain.move.lower" "sound.device.type"
        "track.copy-devices" "sound.device.family" "lanes.show-setting" "go.modulators"
        "track.paste-devices" "sound.device.preset.lower" "sound.device.type.lower" "go.sound"
    ]
    /// A card of the row of devices.
    Card "Card" "card" [
        "row.before" "row.switch" "row.after" "row.replace"
        "row.inside" "row.remove" "row.fold" "row.duplicate"
        "row.outside" "row.copy" "row.later" "row.paste"
        "row.into" "row.cut" "row.earlier" "row.rename"
    ]
    /// A module of a patch, or the canvas around it.
    Patch "Patch" "patch" [
        "patch.add" "patch.duplicate" "patch.copy" "patch.power"
        "patch.delete" "patch.name" "patch.paste" "patch.swap"
        "patch.fit" "patch.frame" "patch.all" "patch.unplug"
        "patch.cut" "patch.text" "patch.save" "patch.load"
    ]
    /// The arrangement where no clip is.
    Empty "Empty space" "empty" [
        "arrange.paste" "marker.add" "edit.snap" "arrange.in-range"
        "arrange.insert-time" "arrange.loop" "arrange.all" "file.browse"
        "view.fit" "edit.redo" "view.zoom-in" "track.rename"
        "view.zoom-back" "edit.undo" "view.zoom-out" "help.palette"
    ]
    /// The piano roll where no note is.
    Grid "Between notes" "grid" [
        "notes.paste" "notes.all" "notes.grid-finer" "edit.snap"
        "notes.insert" "notes.locate" "notes.grid-coarser" "notes.preview"
        "notes.fit" "edit.redo" "notes.zoom-in" "notes.steps"
        "notes.tools" "edit.undo" "notes.zoom-out" "notes.effects"
    ]
}

#[derive(Clone, Debug)]
pub struct Ring {
    /// Its middle, and where the finger came down.
    pub at: (f32, f32),
    from: (f32, f32),
    pub wide: f32,
    pub under: Under,
    /// The second half is on show.
    pub more: bool,
    /// What lifting the finger, or Enter, would run.
    pub pick: Option<usize>,
    /// The finger that opened it and is still down.
    held: Option<Id>,
    /// That finger has been outside the middle.
    left: bool,
    /// The device that it is for.
    device: Option<usize>,
}
impl Ring {
    /// Middle of an action.
    pub fn place(&self, n: usize) -> (f32, f32) {
        let (x, y) = match n % AROUND {
            0 => (WAYS[0].0, -WAYS[0].1),
            1 => (WAYS[1].0, -WAYS[1].1),
            2 => WAYS[2],
            3 => WAYS[1],
            4 => WAYS[0],
            5 => (-WAYS[1].0, WAYS[1].1),
            6 => (-WAYS[2].0, WAYS[2].1),
            _ => (-WAYS[1].0, -WAYS[1].1),
        };
        (self.at.0 + x * self.wide, self.at.1 + y * self.wide)
    }
    /// What a finger means that has come here: the action below it, or the one
    /// in whose direction it went.
    pub fn choice(&self, (x, y): (f32, f32), dead: f32) -> Option<usize> {
        let (w, h) = (PILL.0 * self.wide / 2., PILL.1 * self.wide / 2.);
        let on = |n: &usize| {
            let (px, py) = self.place(*n);
            (x - px).abs() <= w && (y - py).abs() <= h
        };
        if let Some(n) = (0..AROUND).find(on) {
            return Some(n);
        }
        let (dx, dy) = (x - self.from.0, y - self.from.1);
        if dx.hypot(dy) < dead {
            return None;
        }
        // From the top clockwise, in eighths that have their middle there.
        let turn = dx.atan2(-dy).to_degrees().rem_euclid(360.);
        Some(((turn + 22.5) / 45.) as usize % AROUND)
    }
}
/// An action as it is drawn.
pub struct Item {
    pub name: &'static str,
    pub why: Option<&'static str>,
}
/// Position of a command whose name is kept in the settings.
fn known(id: &str) -> Option<usize> {
    registry().list.iter().position(|c| c.id == id)
}

impl Studio {
    /// The command at a place of a ring. Zero to seven are its first half.
    pub fn ring_command(&self, under: Under, n: usize) -> usize {
        let own = self.prefs.set.ring.get(under.key());
        let own = own.and_then(|all| all.get(&(n as u8)));
        let own = own.and_then(|id| known(id));
        own.unwrap_or_else(|| index(under.usual()[n % ALL]))
    }
    fn ring_why(&self, r: &Ring, i: usize) -> Option<&'static str> {
        // Its page is opened first, and has everything about it.
        let opens = r.device.is_some() && registry().list[i].id.starts_with("sound.");
        match opens {
            true => self.live.running.then_some(commands::LIVE),
            false => self.blocked_in(i, &self.layers_below()),
        }
    }
    pub fn ring(&self) -> Option<&Ring> {
        self.touch.ring.as_ref()
    }
    pub fn ring_items(&self) -> Vec<Item> {
        let Some(r) = &self.touch.ring else {
            return vec![];
        };
        let from = if r.more { AROUND } else { 0 };
        let item = |n: usize| {
            let i = self.ring_command(r.under, from + n);
            Item {
                name: &registry().list[i].name,
                why: self.ring_why(r, i),
            }
        };
        (0..AROUND).map(item).collect()
    }

    // ------------------------------------------------------------- opening

    /// Choose what is at a place, as its commands work on what is chosen.
    /// Nothing is changed by that. None where no ring belongs.
    fn ring_take(&mut self, hit: &Hit, (x, y): (f32, f32)) -> Result<Option<(Under, Option<usize>)>> {
        use arrange::Part as A;
        use session::folders::Row;
        let lanes = |a: &mut Self| {
            a.arrange.focus = true;
            a.arrange.strands.focus = false;
            a.inspector.focus = false;
            a.events.focus = false;
        };
        let mixing = self.layout.mixing();
        Ok(Some(match hit.action {
            Clip(i, j) | Left(i, j) | Right(i, j) | FadeIn(i, j) | FadeOut(i, j) => {
                lanes(self);
                if !self.picked().contains(&(i, j)) {
                    self.pick_clips(vec![(i, j)]);
                }
                (self.now.track, self.now.clip) = (i, j);
                self.arrange.on = arrange::On::Clips;
                (Under::Clip, None)
            }
            Action::Event(part @ (events::Part::Clip(..) | events::Part::Area)) => {
                match self.events_point_at(part, x, y)? {
                    true => (self.ring_event(), None),
                    false => return Ok(None),
                }
            }
            Action::Carried(carried::Part::Area) => {
                if self.carried_point_at(x, y)? {
                    return Ok(Some((Under::Trace, None)));
                }
                let below = self.events_shown() && self.events_point_at(events::Part::Area, x, y)?;
                if !below {
                    return Ok(None);
                }
                self.carried.focus = false;
                (self.ring_event(), None)
            }
            Action::Arrange(A::Strand(strands::Part::Graph(_))) | Action::Tempo(pace::Part::Graph) => {
                let n = match hit.action {
                    Action::Arrange(A::Strand(strands::Part::Graph(n))) => Some(n.into()),
                    _ => self.strand_tempo_lane(),
                };
                let Some(n) = n else { return Ok(None) };
                match self.strand_point_at(n, x, y)? {
                    Some(strands::fingers::Lies::Block) => (Under::Block, None),
                    Some(strands::fingers::Lies::Points) => (Under::Points, None),
                    None => return Ok(None),
                }
            }
            Wave(clip::Part::Wave) => {
                self.focus_panel();
                (Under::Audio, None)
            }
            Roll(roll::Part::Grid) => {
                self.focus_panel();
                self.roll_sync();
                let frame = self.midi.roll.frame(self.roll_grid());
                match self.midi.roll.touch(&frame, x, y) {
                    Some((i, _)) => {
                        if !self.midi.roll.picked(i) {
                            self.midi.roll.only(i);
                        }
                        (Under::Note, None)
                    }
                    None => {
                        let tick = frame.tick(x).max(0.) as u32;
                        let key = frame.key(y).clamp(0, 127) as u8;
                        self.midi.roll.cursor = (tick, key);
                        (Under::Grid, None)
                    }
                }
            }
            Select(i) if !mixing => {
                self.ring_track(Row::Track(i), (x, y))?;
                (Under::Track, None)
            }
            Action::Arrange(A::Folder(k)) if !mixing => {
                let row = self.arrange.rows.get(k).context("This row is gone")?.row;
                self.ring_track(row, (x, y))?;
                (Under::Track, None)
            }
            Action::Arrange(A::Field) => {
                lanes(self);
                let down = y - hit.y + self.arrange.above(self.first);
                let row = self.arrange.row_at(down);
                let row = row.and_then(|r| self.arrange.rows.get(r)).map(|l| l.row);
                if let Some(Row::Track(i)) = row.filter(|_| !self.live.running) {
                    (self.now.track, self.now.clip) = (i, 0);
                }
                if self.play.is_none() && !self.live.running {
                    self.cursor = self.grid(self.at(x) as f64);
                }
                (Under::Empty, None)
            }
            Strip(mixer::Part::Select(n)) => {
                self.mixer_select(n.into())?;
                (self.ring_strip(), None)
            }
            Select(i) => {
                let n = self.strip_under(x, y).unwrap_or(i);
                self.mixer_select(n)?;
                (self.ring_strip(), None)
            }
            Grid(launch::Part::Cell(i, j) | launch::Part::Play(i, j)) => {
                self.grid_focus(i, j);
                (Under::Slot, None)
            }
            Grid(launch::Part::Scene(j)) => {
                self.grid_focus(self.now.track, j);
                self.live.head = true;
                (Under::Slot, None)
            }
            Grid(launch::Part::Rail(id, j)) => {
                self.rail_focus(session::launcher::sweeps::Rail::Bus(id), j);
                (Under::Slot, None)
            }
            Device(device::Part::Open(i) | device::Part::Power(i)) => {
                self.card_take(nest::cards::On::Module(i));
                (Under::Card, None)
            }
            Action::Nest(nest::Part::Card(i) | nest::Part::Tool(i, _)) => {
                self.card_take(nest::cards::On::Card(i));
                (Under::Card, None)
            }
            Action::Curves(curves::Part::Canvas) => {
                self.curves_near(x, y);
                (Under::Drawn, None)
            }
            Action::Tables(
                part @ (tables::Part::Strip
                | tables::Part::Wave
                | tables::Part::Level
                | tables::Part::Phase),
            ) => {
                self.tables_near(part, x, y);
                (Under::Table, None)
            }
            Action::Patch(patch::Part::Canvas) => {
                self.patch_choose(x, y)?;
                (Under::Patch, None)
            }
            _ => return Ok(None),
        }))
    }
    /// Events that play by chance, on some passes or several times have more
    /// that can be done with them.
    fn ring_event(&self) -> Under {
        match self.events_with_operators() {
            true => Under::Acting,
            false => Under::Event,
        }
    }
    fn ring_track(&mut self, row: session::folders::Row, at: (f32, f32)) -> Result<()> {
        self.head_press(row, at.0, at.1)?;
        self.release()
    }
    /// Open the ring for what is at a place. False if there is none for it.
    pub(super) fn ring_open(&mut self, hit: &Hit, at: (f32, f32), held: Option<Id>) -> Result<bool> {
        let own = self.touch.real;
        // What is held on the way would choose something else.
        self.modifiers(false, false, false);
        self.release()?;
        let found = self.ring_take(hit, at);
        self.modifiers(own.0, own.1, own.2);
        let Some((under, device)) = found? else {
            return Ok(false);
        };
        self.ring_show(under, device, at, held);
        Ok(true)
    }
    fn ring_show(&mut self, under: Under, device: Option<usize>, from: (f32, f32), held: Option<Id>) {
        let wide = (self.touch.mm(9.) / PILL.1).clamp(1., 1.5);
        let (w, h) = self.touch_room();
        let from = (from.0, from.1 + self.pane_up());
        self.touch.window_id = self.window_id();
        // Its commands are about this pane, whatever comes over it.
        self.pane_leads();
        let reach = (
            (WAYS[2].0 + PILL.0 / 2.) * wide + 8.,
            (WAYS[0].1 + PILL.1 / 2.) * wide + 8.,
        );
        let inside = |v: f32, r: f32, all: f32| v.clamp(r, (all - r).max(r)).round();
        self.touch.glass = None;
        self.hover = None;
        self.touch.ring = Some(Ring {
            at: (inside(from.0, reach.0, w), inside(from.1, reach.1, h)),
            from,
            wide,
            under,
            more: false,
            pick: None,
            held,
            left: false,
            device,
        });
        self.status = format!("{}   •   Slide to an action and lift, or tap one", under.name());
    }
    /// The same for the pointer, where it is now, or for what has the keys.
    pub(in crate::studio) fn ring_here(&mut self) -> Result<()> {
        if self.ring_shut() {
            return Ok(());
        }
        ensure!(!self.overlay() && !self.typing(), "Close this first");
        use commands::Context as C;
        let at = self.pane_pointer();
        let keys = self.layers_below().first().copied();
        // Curves and the stretch page are often about something that is not
        // where the pointer is, and the keys are theirs.
        let graph = |a| {
            let lane = |p| matches!(p, arrange::Part::Strand(strands::Part::Graph(_)));
            matches!(a, Action::Tempo(pace::Part::Graph)) || matches!(a, Action::Arrange(p) if lane(p))
        };
        let there = |h: &Hit| match keys {
            Some(C::Stretch) => false,
            Some(C::Board) => h.action == Action::Curves(curves::Part::Canvas),
            Some(C::Bench) => matches!(h.action, Action::Tables(_)) && aim::ground(h.action),
            Some(C::Carried) => h.action == Action::Carried(carried::Part::Area),
            Some(C::Blocks | C::Strands) => graph(h.action),
            _ => true,
        };
        if let Some(hit) = self.hit(at.0, at.1).filter(there) {
            if self.ring_open(&hit, at, None)? {
                return Ok(());
            }
        }
        let under = self.layers_below().into_iter().find_map(|c| {
            Some(match c {
                C::Board => Under::Drawn,
                C::Bench => Under::Table,
                C::Arrange if self.picked().is_empty() => Under::Empty,
                C::Arrange => Under::Clip,
                C::Notes if self.midi.roll.count() > 0 => Under::Note,
                C::Notes => Under::Grid,
                C::Blocks => Under::Block,
                C::Strands => Under::Points,
                C::Carried if self.carried_focused() => Under::Trace,
                C::Stretch if self.events_shown() => self.ring_event(),
                C::Stretch => Under::Audio,
                C::Events => self.ring_event(),
                C::Audio => Under::Audio,
                C::Mixer => self.ring_strip(),
                C::Cards => Under::Card,
                C::Launcher => Under::Slot,
                C::Canvas => Under::Patch,
                _ => return None,
            })
        });
        self.ring_show(under.unwrap_or(Under::Track), None, at, None);
        Ok(())
    }

    // ----------------------------------------------------------- choosing

    fn ring_strip(&self) -> Under {
        match self.mixer.strips.get(self.mixer.at) {
            Some(s) if s.lane.inner() => Under::Inner,
            _ => Under::Strip,
        }
    }
    /// The finger that opened it moves. False if it is another one.
    pub(super) fn ring_follow(&mut self, c: &Contact) -> bool {
        let dead = self.touch.mm(MIDDLE);
        let y = c.y + self.pane_up();
        let Some(r) = self.touch.ring.as_mut().filter(|r| r.held == Some(c.id)) else {
            return false;
        };
        r.pick = r.choice((c.x, y), dead);
        match r.pick {
            Some(_) => r.left = true,
            // Back in the middle it turns to its other half.
            None if r.left => (r.left, r.more) = (false, !r.more),
            None => {}
        }
        self.ring_tell();
        true
    }
    /// Say what an action does while a finger is on it.
    fn ring_tell(&mut self) {
        let Some((r, n)) = self.touch.ring.as_ref().and_then(|r| Some((r, r.pick?))) else {
            return;
        };
        let i = self.ring_command(r.under, n + if r.more { AROUND } else { 0 });
        let c = &registry().list[i];
        let says = self.ring_why(r, i).unwrap_or(&c.about);
        self.status = format!("{}   •   {says}", c.name);
    }
    /// It lifts: what it points at is done. In the middle the ring stays open.
    pub(super) fn ring_lift(&mut self, c: &Contact) -> Option<Result<()>> {
        let r = self.touch.ring.as_mut().filter(|r| r.held == Some(c.id))?;
        r.held = None;
        // From now on places count, and not the way to them.
        r.from = r.at;
        Some(match r.pick {
            Some(n) => self.ring_run(n),
            None => Ok(()),
        })
    }
    pub(super) fn ring_undo(&mut self, id: Id) {
        if self.touch.ring.as_ref().is_some_and(|r| r.held == Some(id)) {
            self.ring_shut();
        }
    }
    /// Close it with nothing done. What it said goes with it.
    pub(super) fn ring_shut(&mut self) -> bool {
        let open = self.touch.ring.take().is_some();
        if open {
            self.status.clear();
        }
        open
    }
    fn ring_run(&mut self, n: usize) -> Result<()> {
        let Some(r) = self.touch.ring.take() else {
            return Ok(());
        };
        let i = self.ring_command(r.under, n + if r.more { AROUND } else { 0 });
        let c = &registry().list[i];
        if let Some(why) = self.ring_why(&r, i) {
            anyhow::bail!("{}: {why}", c.name);
        }
        if let Some(k) = r.device {
            let pages = c.id.starts_with("sound.") || c.id == "go.device";
            if pages {
                self.open_device(k)?;
                self.refresh_tools(self.desk.height);
            }
            if c.id == "go.device" {
                return Ok(());
            }
        }
        self.perform(i)
    }
    /// A tap or a click on an open ring.
    pub(super) fn ring_press(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Ring(n) if usize::from(n) < AROUND => self.ring_run(n.into()),
            Part::Ring(_) => {
                if let Some(r) = &mut self.touch.ring {
                    (r.more, r.pick) = (!r.more, None);
                }
                Ok(())
            }
            _ => {
                self.ring_shut();
                Ok(())
            }
        }
    }
    /// The keys while it is open. Any other key closes it and does its work.
    pub(in crate::studio) fn ring_key(&mut self, key: sdl2::keyboard::Keycode) -> Option<Result<()>> {
        use sdl2::keyboard::Keycode as K;
        let r = self.touch.ring.as_mut()?;
        let step = |r: &mut Ring, d: usize| {
            r.pick = Some(r.pick.map_or(0, |n| (n + d) % AROUND));
        };
        match key {
            K::ESCAPE => {
                self.ring_shut();
            }
            K::RIGHT | K::DOWN => step(r, 1),
            K::LEFT | K::UP => step(r, AROUND - 1),
            K::TAB | K::PAGEDOWN | K::PAGEUP => r.more = !r.more,
            K::RETURN | K::KP_ENTER | K::SPACE => {
                return Some(match r.pick {
                    Some(n) => self.ring_run(n),
                    None => Ok(()),
                });
            }
            // The key that opened it closes it.
            K::APPLICATION => return None,
            _ => {
                self.ring_shut();
                return None;
            }
        }
        self.ring_tell();
        Some(Ok(()))
    }

    // ------------------------------------------------------------ settings

    /// Put a command in a place of a ring, or what usually is there.
    pub(in crate::studio) fn ring_set(&mut self, under: Under, n: usize, command: Option<usize>) {
        let id = command.map(|i| registry().list[i].id.to_string());
        let id = id.filter(|id| id != under.usual()[n % ALL]);
        self.prefer(|s| {
            let own = s.ring.entry(under.key().into()).or_default();
            match id {
                Some(id) => drop(own.insert(n as u8, id)),
                None => drop(own.remove(&(n as u8))),
            }
            s.ring.retain(|_, own| !own.is_empty());
        });
        let i = self.ring_command(under, n);
        self.status = format!("{}, {}   •   {}", under.name(), side(n), registry().list[i].name);
    }
    /// A command was picked in the palette: whether a ring waited for it.
    pub(in crate::studio) fn ring_picked(&mut self, i: usize) -> bool {
        let Some((under, n)) = self.touch.wants.take() else {
            return false;
        };
        self.ring_set(under, n, Some(i));
        true
    }
}
/// Where in the ring a place is.
pub fn side(n: usize) -> String {
    const SIDES: [&str; AROUND] = [
        "Up", "Up right", "Right", "Down right", "Down", "Down left", "Left", "Up left",
    ];
    let more = if n % ALL >= AROUND { ", second half" } else { "" };
    format!("{}{more}", SIDES[n % AROUND])
}
/// Places of a ring in both halves.
pub const PLACES: usize = ALL;
