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
    session::{folders, rig::Way},
    studio::patch::Home,
};

/// Who asked for a table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// An oscillator from 0, of the instrument on a track or in one of its
    /// chains.
    Oscillator(usize, Way, usize),
    /// A module, by its track, chain, patch and number.
    Module(usize, Way, Home, u16),
    Modulator(Owner, Way, u16),
}
/// How a file says where its cycles end.
const HOLDS: [&str; 6] = [
    "Guess",
    "Rows of 2048",
    "Rows of 256",
    "Own length",
    "One cycle",
    "Its folder",
];
/// What an expression can use, for the page where it is typed.
pub(in crate::studio) const FORMULA: &str =
    "x is the phase and y the place in the table, both from 0 to 1. Try sin(tau * x) * (1 - y) + saw(x) * y";
#[derive(Clone)]
pub(in crate::studio) struct State {
    wants: Option<Goal>,
    /// What lay below the pointer where a file is dropped just now.
    over: Option<Goal>,
    holds: usize,
    /// Samples in a cycle, for files of an unusual length.
    row: usize,
    /// The oscillator on the page, from 0.
    pub(in crate::studio) osc: usize,
    pub(in crate::studio) clip: usize,
    pub(in crate::studio) cycles: usize,
    /// The expression that was typed last.
    pub(in crate::studio) formula: String,
}
impl Default for State {
    fn default() -> Self {
        Self {
            wants: None,
            over: None,
            holds: 0,
            row: 1024,
            osc: 0,
            clip: 0,
            cycles: CYCLES,
            formula: "sin(tau * x + 3 * y * sin(2 * tau * x))".into(),
        }
    }
}
impl State {
    /// Whether the next file would go where the last one was dropped.
    #[cfg(test)]
    pub(in crate::studio) fn recalls(&self) -> bool {
        self.over.is_some()
    }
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
fn dials(kind: Kind, osc: usize) -> Vec<String> {
    match kind {
        Kind::Parts => vec!["wave.position".into(), "wave.blend".into()],
        _ => vec![
            format!("osc{}.position", osc + 1),
            "waves.blend".into(),
            "waves.moves".into(),
        ],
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
/// What is said about a table whose cycles are not there, with its name.
pub(in crate::studio) fn lost(own: &Own) -> String {
    format!(
        "{} is damaged. The built-in table plays instead",
        own.name
    )
}
/// The pitch that a clip was cut at.
pub(in crate::studio) fn cut_at(key: f64) -> String {
    let cents = ((key - key.round()) * 100.).round();
    let near = key_name(key.round().clamp(0., 127.) as u8);
    format!("Cut at {near} {cents:+.0} cents")
}
/// The name of a table for one line of a card.
pub(in crate::studio) fn named(own: Option<&Own>) -> String {
    own.map_or_else(|| "Built in".into(), |w| short(&w.name))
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
        let clip = clip.map_or_else(|| "None".into(), |(_, _, name)| short(name));
        let which = match s.patch.kind {
            Kind::Wavetable => format!("{} of 2", s.osc + 1),
            _ => "1 of 1".into(),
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
        // The settings stand between the two halves of the page.
        let i = match i {
            0..=3 => i,
            _ => i - self.waves_params(s).len() + 2,
        };
        let e = &mut self.midi.inst.waves;
        match i {
            0 if kind == Kind::Wavetable => e.osc = choices::pick(osc, d, 2, |i| ["A", "B"][i])?,
            0 => self.status = "This instrument has one oscillator".into(),
            1 => self.inst_listen(),
            2 => return self.waves_step(goal, own.as_ref(), d),
            3 => {
                ensure!(own.is_some(), "This oscillator plays a built-in table");
                return self.waves_put(goal, None);
            }
            6 => return self.waves_browse(goal),
            7 => e.holds = choices::pick(e.holds, d, HOLDS.len(), |i| HOLDS[i])?,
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
                let row = |i: usize| choices::Row::new(&clips[i].2).id(i as u64);
                e.clip = choices::pick(e.clip % clips.len(), d, clips.len(), row)?;
                self.status = clips[e.clip].2.clone();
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
                out.extend(heard.map(|(k, _)| (i, k, format!("{} {}", t.lane.name, k + 1))));
            }
        }
        out
    }
    /// The built-in tables, then each of the project, one after the other.
    pub(in crate::studio) fn waves_next(&self, now: Option<&Own>, d: i32) -> Result<Option<Own>> {
        let all = self.now.session.waves();
        let at = now.and_then(|w| all.iter().position(|a| *a == w));
        let name = |i: usize| match i.checked_sub(1) {
            None => choices::Row::new("Built in"),
            Some(i) => choices::Row::new(&all[i].name).within("In this project").id(i as u64),
        };
        let next = choices::pick(at.map_or(0, |i| i + 1), d, all.len() + 1, name)?;
        Ok(next.checked_sub(1).map(|i| all[i].clone()))
    }
    /// Go on to the next table of the project for whoever asks.
    pub(in crate::studio) fn waves_step(
        &mut self,
        goal: Goal,
        now: Option<&Own>,
        d: i32,
    ) -> Result<()> {
        if self.now.session.waves().is_empty() {
            self.status = "This project has no table yet. Load one, or cut one from audio".into();
            return Ok(());
        }
        let next = self.waves_next(now, d)?;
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
        self.status = "Choose a file of single cycles, one after the other".into();
        Ok(())
    }
    /// Take a file as a table, if one was asked for or the page is in front.
    pub(super) fn waves_takes(&mut self, path: &Path) -> Result<bool> {
        let listed = self.panel.browser.is_some();
        let picked = self.midi.inst.waves.wants.filter(|_| listed);
        // What lies below the pointer comes before the page in front.
        let under = self.midi.inst.waves.over.take();
        let open = self.inst().filter(|s| s.page == Page::Waves);
        let open = open.map(|s| Goal::Oscillator(self.now.track, self.way(), s.osc));
        let Some(goal) = picked.or(under).or(open) else {
            return Ok(false);
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let ext = ext.to_ascii_lowercase();
        if matches!(ext.as_str(), "tcs" | "mid" | "midi" | "dawproject" | "als") {
            return Ok(false);
        }
        // Another file can be chosen if this one is refused.
        let (own, said) = self.waves_read(path)?;
        if picked.is_some() {
            self.midi.inst.waves.forget();
            self.panel.browser = None;
            self.panel.focus = None;
            self.panel.tools.clear();
        }
        self.waves_put(goal, Some(own))?;
        self.status += &said;
        Ok(true)
    }
    /// Remember what lies where a file is dropped.
    pub(in crate::studio) fn waves_over(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(x, y)| self.waves_under(x, y));
        self.midi.inst.waves.over = over.map(|o| o.0);
    }
    /// A table from a file or a folder, and what there is to say about that.
    fn waves_read(&self, path: &Path) -> Result<(Own, String)> {
        let folder = self.midi.inst.waves.holds == HOLDS.len() - 1;
        let from = match folder && !path.is_dir() {
            true => path.parent().context("This file has no folder")?,
            false => path,
        };
        let (own, found) = wavetable::load(from, self.midi.inst.waves.layout())?;
        let mut said = String::new();
        if let Some(f) = found {
            said = format!("   •   from {} of the folder", plural(f.used, "file"));
            if f.refused > 0 {
                said += &format!(", {} could not be read", plural(f.refused, "file"));
            }
            if f.left > 0 {
                said += &format!(", {} had no more room", plural(f.left, "file"));
            }
        }
        Ok((own, said))
    }
    /// Give a table from a file to what reads one.
    pub(in crate::studio) fn waves_file(&mut self, goal: Goal, path: &Path) -> Result<()> {
        let (own, said) = self.waves_read(path)?;
        self.waves_put(goal, Some(own))?;
        self.status += &said;
        Ok(())
    }
    /// What reads a table below a place of the window, and the part of the
    /// window that shows it.
    pub(in crate::studio) fn waves_under(&self, x: f32, y: f32) -> Option<(Goal, Hit)> {
        let hit = self.hit(x, y)?;
        let track = self.now.track;
        let goal = match hit.action {
            Action::Tables(part) if part != tables::Part::Back => {
                self.desk.bench.as_ref()?.goal
            }
            Action::Tool(i) if self.tab == Tab::Tools(3) => {
                let s = self.inst()?;
                let osc = match s.page {
                    Page::Waves => s.osc,
                    Page::Settings(_) => {
                        let layout = s.patch.kind.layout();
                        let id = layout.id(self.inst_setting(s, i)?);
                        let table = s.patch.kind.tables();
                        // Two oscillators have a group each. Another has several.
                        match id.split('.').next()? {
                            "osc1" | "osc" | "wave" | "more" => 0,
                            "osc2" => 1,
                            _ => return None,
                        }
                        .min(table.len().checked_sub(1)?)
                    }
                    _ => return None,
                };
                Goal::Oscillator(track, self.way(), osc)
            }
            Action::Patch(patch::Part::Canvas) if self.tab == Tab::Tools(11) => {
                let p = self.patch_now().ok()?;
                let id = self.patch.find(p, x, y).node()?;
                p.node(id)?.kind.tabled()?;
                Goal::Module(track, self.way(), self.patch_home(), id)
            }
            Action::Tool(_) | Action::Sway(_) => {
                use modulation::Part as S;
                let id = match hit.action {
                    Action::Sway(S::Chip(id) | S::Handle(id)) => id,
                    _ if self.tab == Tab::Tools(modulation::PAGE) => self.sway_chosen()?.id,
                    _ => return None,
                };
                let (owner, way) = (self.sway_owner()?, self.sway_way());
                let all = crate::audio::modulation::all_in(&self.now.session, owner, way)?;
                let reads = all.get(id)?.kind == crate::audio::modulation::Kind::Scan;
                reads.then_some(Goal::Modulator(owner, way, id))?
            }
            _ => return None,
        };
        Some((goal, hit))
    }
    /// A table from the library, for a place that plays one, for the instrument
    /// of a track, or on a track of its own. Says where it went.
    pub(in crate::studio) fn waves_land(
        &mut self,
        own: Own,
        name: &str,
        target: browser::Target,
    ) -> Result<String> {
        use browser::Target as T;
        let (track, way) = match target {
            T::Table => return self.tables_take(own),
            T::Wave(goal) => {
                self.waves_put(goal, Some(own))?;
                return Ok(self.tables_place(goal));
            }
            T::Track(i, _) | T::Slot(i, _) => (Some(i), Way::default()),
            T::Row(i, way, _) => (Some(i), way),
            T::Device(site, _) | T::Channel(site) => match site.owner {
                Owner::Track(i) => (Some(i), site.way),
                _ => (None, Way::default()),
            },
            T::New(..) => (None, Way::default()),
            T::Curve | T::Drawn => anyhow::bail!("Only a curve goes there"),
        };
        let osc = self.inst().filter(|s| s.page == Page::Waves);
        let osc = osc.map_or(0, |s| s.osc);
        if let Some(i) = track {
            let goal = Goal::Oscillator(i, way, osc);
            if self.tables_reads(goal) {
                self.now.track = i;
                self.waves_put(goal, Some(own))?;
                return Ok(self.tables_place(goal));
            }
        }
        // Whatever else is there plays no table.
        let to = match target {
            T::New(to, _) => to,
            _ => folders::Place {
                folder: 0,
                index: self.now.session.tracks.len(),
            },
        };
        self.waves_track(own, name, to)
    }
    /// A new track whose instrument plays this table and nothing beside it.
    fn waves_track(&mut self, own: Own, name: &str, to: folders::Place) -> Result<String> {
        let sound = wavetable_sound(own, name)?;
        let mut at = 0;
        self.arrange_change(&format!("Add {name}"), |s| {
            at = s.put_track(&sound, to)?.0;
            s.share_waves();
            Ok(())
        })?;
        self.now.track = at;
        self.midi_arm();
        Ok("a track of its own".into())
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
        self.status += &format!("   •   {}", cut_at(key));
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
            anyhow::bail!(why);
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
            None => "The built-in tables play again".to_string(),
            Some(w) => format!(
                "{}   •   {} of {} samples",
                w.name,
                plural(w.cycles(), "cycle"),
                w.size()
            ),
        };
        match goal {
            Goal::Oscillator(track, way, osc) => {
                self.waves_way(track, way)?;
                self.tab = Tab::Tools(3);
                self.midi.inst.open = true;
                self.midi.inst.last = None;
                self.patch_edit(&said, |p, _| tables::give(p, osc, own))?;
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
        self.status = said;
        Ok(())
    }
}

/// A track with the instrument that reads tables on this one alone, which goes
/// smoothly from one of its places to the next.
pub(in crate::studio) fn wavetable_sound(
    own: Own,
    name: &str,
) -> Result<session::preset::content::TrackSound> {
    use session::preset::{
        content::TrackSound,
        rack::{Rack, Voice},
    };
    let mut patch = Patch::new(Kind::Wavetable).with(&[("osc2.level", 0.), ("waves.moves", 1.)]);
    patch.waves[0] = Some(own);
    let rack = Rack {
        voice: Some(Voice::Collected(Box::new(patch), vec![])),
        ..Rack::default()
    };
    Ok(TrackSound::with(name, rack))
}

#[cfg(test)]
#[path = "waves_tests.rs"]
mod tests;
