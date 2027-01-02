// SPDX-License-Identifier: GPL-3.0-or-later
//! Wavetables of the project's own: the page that fills an oscillator with
//! one, and the ways from files and recordings into instruments, patches and
//! modulators. Anything that takes a table names itself as a `Goal`, so a file
//! picked from the list ends up where it was asked for.
use super::*;
use crate::{
    audio::{
        automation::Owner,
        wavetable::{self, Layout, Own, CYCLES, LONGEST, MOST, SHORTEST},
    },
    session::rig::Way,
    studio::patch::Home,
};

/// Who asked for a table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::studio) enum Goal {
    /// An oscillator from 0, of the instrument on a track or in one of its
    /// chains.
    Oscillator(usize, Way, usize),
    /// A module, by its track, chain, patch and number.
    Module(usize, Way, Home, u16),
    Modulator(Owner, Way, u16),
}
/// How a file says where its cycles end.
const HOLDS: [&str; 5] = [
    "Guess",
    "Rows of 2048",
    "Rows of 256",
    "Own length",
    "One cycle",
];
#[derive(Clone, Copy)]
pub(in crate::studio) struct State {
    wants: Option<Goal>,
    holds: usize,
    /// Samples in a cycle, for files of an unusual length.
    row: usize,
    /// The oscillator on the page, from 0.
    pub(super) osc: usize,
    clip: usize,
    cycles: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            wants: None,
            holds: 0,
            row: 1024,
            osc: 0,
            clip: 0,
            cycles: CYCLES,
        }
    }
}
impl State {
    fn layout(&self) -> Option<Layout> {
        match self.holds {
            0 => None,
            1 => Some(Layout::Row(2048)),
            2 => Some(Layout::Row(256)),
            3 => Some(Layout::Row(self.row)),
            _ => Some(Layout::Single),
        }
    }
    /// The oscillator on the page. Some instruments have only one.
    pub fn at(&self, kind: Kind) -> usize {
        match kind {
            Kind::Wavetable => self.osc % 2,
            _ => 0,
        }
    }
    /// The file list opens for something else.
    pub fn forget(&mut self) {
        self.wants = None;
    }
}
/// Settings of the oscillator that the page shows beside its table.
fn dials(kind: Kind, osc: usize) -> [String; 2] {
    match kind {
        Kind::Parts => ["wave.position".into(), "wave.blend".into()],
        _ => [format!("osc{}.position", osc + 1), "waves.blend".into()],
    }
}
/// The heading of a setting. Those of tables are all written down in advance.
fn heading(layout: &'static crate::audio::instruments::Layout, i: usize) -> &'static str {
    let title = layout.title(i);
    let mine = layout.groups().iter().find(|g| g.title == title);
    match mine.map(|g| &g.title) {
        Some(std::borrow::Cow::Borrowed(t)) => t,
        _ => "Settings",
    }
}
/// The name of a table for one line of a card.
pub(in crate::studio) fn named(own: Option<&Own>) -> String {
    own.map_or_else(|| say("Built in").into(), |w| short(&w.name))
}

impl Studio {
    pub(super) fn waves_params(&self, s: Shown<'_>) -> Vec<usize> {
        let layout = s.patch.kind.layout();
        let ids = dials(s.patch.kind, s.osc);
        ids.iter().filter_map(|id| layout.find(id)).collect()
    }
    pub(super) fn waves_tools(&self, s: Shown<'_>) -> Vec<Tool> {
        let e = &self.midi.inst.waves;
        let own = s.patch.waves[s.osc].as_ref();
        let clips = self.waves_clips();
        let clip = clips.get(e.clip % clips.len().max(1));
        let clip = clip.map_or_else(|| say("None").into(), |(_, _, name)| short(name));
        let which = match s.patch.kind {
            Kind::Wavetable => told!("{osc} of 2", osc = s.osc + 1),
            _ => say("1 of 1").into(),
        };
        let mut out = vec![
            tool("Instrument", "Oscillator", which, false),
            tool("Instrument", "Listen", "", false),
            tool("Instrument", "Table", named(own), own.is_some()),
            tool("Instrument", "Remove table", "", false),
        ];
        let layout = s.patch.kind.layout();
        for i in self.waves_params(s) {
            let (param, value) = (layout.param(i), s.patch.at(i));
            out.push(tool(
                heading(layout, i),
                param.name,
                param.show(value),
                value != param.default,
            ));
        }
        out.extend([
            tool("From a file", "Load file", "Browse", false),
            tool(
                "From a file",
                "File holds",
                HOLDS[e.holds % HOLDS.len()],
                false,
            ),
            tool(
                "From a file",
                "Row length",
                // Its help says that these are samples. A narrow card has no room.
                e.row.to_string(),
                false,
            ),
            tool("From audio", "Clip", clip, false),
            tool("From audio", "Most cycles", e.cycles, false),
            tool("From audio", "Cut a table", "", false),
        ]);
        out
    }
    /// The setting behind a control of the page, by its place on it.
    pub(super) fn waves_target(&self, s: Shown<'_>, i: usize) -> Option<usize> {
        self.waves_params(s).get(i.checked_sub(4)?).copied()
    }
    /// Control `i` of the page after its first two.
    pub(super) fn waves_page(&mut self, i: usize, d: i32, fine: bool) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let (kind, osc) = (s.patch.kind, s.osc);
        if let Some(k) = self.waves_target(s, i) {
            return self.inst_param(i + 2, k, d, fine);
        }
        let own = s.patch.waves[osc].clone();
        let goal = Goal::Oscillator(self.now.track, self.way(), osc);
        let e = &mut self.midi.inst.waves;
        match i {
            0 if kind == Kind::Wavetable => e.osc = cycle(osc, 2, d),
            0 => self.status = say("This instrument has one oscillator").into(),
            1 => self.inst_listen(),
            2 => return self.waves_step(goal, own.as_ref(), d),
            3 => {
                ensure!(own.is_some(), "This oscillator plays a built-in table");
                return self.waves_put(goal, None);
            }
            6 => return self.waves_browse(goal),
            7 => e.holds = cycle(e.holds, HOLDS.len(), d),
            8 => {
                let step = if fine { 1 } else { 32 };
                let next = (e.row / step) as i32 + d;
                let next = next.max(0) as usize * step;
                e.row = next.clamp(SHORTEST, LONGEST);
                e.holds = 3;
            }
            9 => {
                let clips = self.waves_clips();
                ensure!(!clips.is_empty(), "This project has no audio yet");
                let e = &mut self.midi.inst.waves;
                e.clip = cycle(e.clip % clips.len(), clips.len(), d);
                self.status = clips[e.clip].2.clone().into();
            }
            10 => {
                let next = if d > 0 { e.cycles * 2 } else { e.cycles / 2 };
                e.cycles = next.clamp(1, MOST);
            }
            _ => {
                let clips = self.waves_clips();
                let at = self.midi.inst.waves.clip % clips.len().max(1);
                let (track, clip, _) = clips.get(at).context("This project has no audio yet")?;
                return self.waves_cut(goal, *track, *clip);
            }
        }
        Ok(())
    }
    /// Clips that a table can be cut from, those of recordings first.
    pub(in crate::studio) fn waves_clips(&self) -> Vec<(usize, usize, String)> {
        let mut out = vec![];
        let tracks = &self.now.session.tracks;
        for notes in [false, true] {
            for (i, t) in tracks.iter().enumerate() {
                let heard = t.lane.clips.iter().enumerate();
                let heard = heard.filter(|(_, c)| !c.silent && t.keys(c) == notes);
                out.extend(heard.map(|(k, _)| (i, k, told!("{name} {number}", name = t.lane.name, number = k + 1))));
            }
        }
        out
    }
    /// The built-in tables, then each of the project, one after the other.
    pub(in crate::studio) fn waves_next(&self, now: Option<&Own>, d: i32) -> Option<Own> {
        let all = self.now.session.waves();
        let at = now.and_then(|w| all.iter().position(|a| *a == w));
        let next = cycle(at.map_or(0, |i| i + 1), all.len() + 1, d);
        next.checked_sub(1).map(|i| all[i].clone())
    }
    /// Go on to the next table of the project for whoever asks.
    pub(in crate::studio) fn waves_step(
        &mut self,
        goal: Goal,
        now: Option<&Own>,
        d: i32,
    ) -> Result<()> {
        if self.now.session.waves().is_empty() {
            self.status = say("This project has no table yet. Load one, or cut one from audio").into();
            return Ok(());
        }
        let next = self.waves_next(now, d);
        self.waves_put(goal, next)
    }
    /// List files for whoever asked.
    pub(in crate::studio) fn waves_browse(&mut self, goal: Goal) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        let page = self.midi.inst.page;
        let start = home()?.join("Music");
        let start = if start.is_dir() { start } else { home()? };
        self.browse(start)?;
        self.midi.inst.page = page;
        self.midi.inst.waves.wants = Some(goal);
        self.status = say("Choose a file of single cycles, one after the other").into();
        Ok(())
    }
    /// Take a file as a table, if one was asked for or the page is in front.
    pub(super) fn waves_takes(&mut self, path: &Path) -> Result<bool> {
        let listed = self.panel.browser.is_some();
        let picked = self.midi.inst.waves.wants.filter(|_| listed);
        let open = self.inst().filter(|s| s.page == Page::Waves);
        let open = open.map(|s| Goal::Oscillator(self.now.track, self.way(), s.osc));
        let Some(goal) = picked.or(open) else {
            return Ok(false);
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let ext = ext.to_ascii_lowercase();
        if path.is_dir() || matches!(ext.as_str(), "tcs" | "mid" | "midi" | "dawproject" | "als") {
            return Ok(false);
        }
        // Another file can be chosen if this one is refused.
        let own = wavetable::import(path, self.midi.inst.waves.layout())?;
        if picked.is_some() {
            self.midi.inst.waves.forget();
            self.panel.browser = None;
            self.panel.focus = None;
            self.panel.tools.clear();
        }
        self.waves_put(goal, Some(own))?;
        Ok(true)
    }
    /// Cut a table from a clip, or its marked region.
    pub(in crate::studio) fn waves_cut(
        &mut self,
        goal: Goal,
        track: usize,
        clip: usize,
    ) -> Result<()> {
        self.finish_write();
        let most = self.midi.inst.waves.cycles;
        let (own, key) = self.now.session.clip_waves(track, clip, most)?;
        self.waves_put(goal, Some(own))?;
        let cents = ((key - key.round()) * 100.).round();
        let near = key_name(key.round().clamp(0., 127.) as u8);
        self.status += &told!("   •   Cut at {near} {cents:+.0} cents", near, cents);
        Ok(())
    }
    /// Why the clip in the audio editor cannot become a table.
    pub(in crate::studio) fn wave_table_refusal(&self) -> Option<&'static str> {
        if self.now.session.tracks.len() >= session::MAX_TRACKS {
            return Some("Track limit reached");
        }
        let t = self.now.session.tracks.get(self.now.track);
        let clip = t.and_then(|t| t.lane.clips.get(self.now.clip));
        clip.is_none_or(|c| c.silent)
            .then_some("Select a clip that is not silenced")
    }
    /// A new track with a synth on a table from the clip in the audio editor.
    pub(in crate::studio) fn wave_table(&mut self) -> Result<()> {
        if let Some(why) = self.wave_table_refusal() {
            bail!(why);
        }
        let (track, clip, most) = (self.now.track, self.now.clip, CYCLES);
        self.wave_new_track("Making a wavetable", move |s| {
            s.wave_track(track, clip, most)
        })
    }
    /// Go back to the chain that asked for a table.
    fn waves_way(&mut self, track: usize, way: Way) -> Result<()> {
        ensure!(self.now.track == track, "Another track was selected");
        let there = self.now.session.tracks.get(track);
        let there = there.is_some_and(|t| t.lane.within(way.path()).is_some());
        ensure!(there, "This layer is gone");
        self.walk_to(way);
        Ok(())
    }
    /// Give a table to who asked for it, and show them. None takes it away.
    pub(in crate::studio) fn waves_put(&mut self, goal: Goal, own: Option<Own>) -> Result<()> {
        let said = match &own {
            None => say("The built-in tables play again").to_string(),
            Some(w) => told!(
                "{name}   •   {plural} of {size} samples",
                name = w.name,
                plural = plural(w.cycles(), "cycle"),
                size = w.size()
            ),
        };
        match goal {
            Goal::Oscillator(track, way, osc) => {
                self.waves_way(track, way)?;
                self.tab = Tab::Tools(3);
                self.midi.inst.open = true;
                self.midi.inst.last = None;
                self.patch_edit(&said, |p, _| {
                    ensure!(
                        p.kind.tables().len() > osc,
                        "This instrument reads no tables"
                    );
                    if p.kind == Kind::Parts && own.is_some() {
                        p.set("osc.type", crate::audio::instruments::TABLED);
                    }
                    p.waves[osc] = own;
                    Ok(())
                })?;
            }
            Goal::Module(track, way, home, node) => {
                self.waves_way(track, way)?;
                self.patch_waves(home, node, own)?;
            }
            Goal::Modulator(owner, way, id) => {
                self.show_modulator(owner, way, id)?;
                self.sway_waves(id, own)?;
            }
        }
        // The same cycles from another file, or from a preset, are kept once.
        self.now.session.share_waves();
        self.status = said.into();
        Ok(())
    }
}

#[cfg(test)]
#[path = "waves_tests.rs"]
mod tests;
