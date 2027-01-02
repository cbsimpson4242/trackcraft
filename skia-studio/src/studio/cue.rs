// SPDX-License-Identifier: GPL-3.0-or-later
//! Listening ahead: which tracks and buses are on the cue, where the cue and
//! the beats are heard, and the crossfader of the master. Which outputs the cue
//! takes is kept with the settings of the audio device, where previews go the
//! same way. Where the beats go and whether solos cue belong to the program and
//! are kept with its settings, too. Everything else is part of the project.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        click::Style,
        io::Jack,
        phones::Beat,
        routing::{Law, Master, Side},
    },
    bridge::Tool,
};
use serde_json::json;

/// A step of the crossfader by key, from side to side in twenty.
const STEP: f32 = 0.05;
/// Rows of the page that follow the crossfader's and the cue's.
const PAGE: &str = "Cue";

#[derive(Default)]
pub(super) struct Listening {
    pub beat: Beat,
    /// Solo buttons put a track on the cue and leave the mix alone.
    pub solo: bool,
    /// Effects that are late are left out behind whatever is played live.
    pub lean: bool,
    /// How the metronome sounds, and which bar the page is about.
    pub style: Style,
    pub bar: metronome::Bar,
    path: Option<PathBuf>,
    /// The page is on show in place of the Session page.
    pub open: bool,
}
impl Listening {
    pub fn pass_on(&mut self, next: &mut Self) {
        next.beat = self.beat;
        next.style = self.style;
        next.solo = self.solo;
        next.lean = self.lean;
        next.path = self.path.take();
    }
}

/// The crossfader in words: how far it is towards a side.
pub fn place(at: f32) -> String {
    match ((at - 0.5) * 200.).round() as i32 {
        0 => "Centre".into(),
        n if n < 0 => format!("{} A", -n),
        n => format!("{n} B"),
    }
}
pub fn level(gain: f32) -> String {
    match gain < 1e-4 {
        true => "-inf dB".into(),
        false => format!("{:.1} dB", (200. * gain.log10()).round() / 10. + 0.),
    }
}
pub fn side_name(side: Option<Side>) -> &'static str {
    side.map_or("Neither", Side::name)
}
/// Another side: neither, A or B.
pub(super) fn side_step(now: Option<Side>, d: i32) -> Result<Option<Side>> {
    let all = [None, Some(Side::A), Some(Side::B)];
    choices::turn(&all, &now, d, |s| side_name(*s))
}
/// Tracks by place and buses by identifier that a key works on.
type Aim = (Vec<usize>, Vec<u16>);

impl Studio {
    // ------------------------------------------------------------ settings

    /// Read how one listens. The settings of the audio device have been read
    /// before, and take over the outputs that an older version kept here. Only the program itself calls this, so tests
    /// never touch a real settings folder. What cannot be read counts as not
    /// set.
    pub fn load_listening(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 4096);
        let data = small.then(|| std::fs::read(&path).ok()).flatten();
        let value = data.and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok());
        let value = value.unwrap_or_default();
        // The first of a pair, counted from one, or nothing.
        let first = value.get("outputs").and_then(|v| v.as_u64()).unwrap_or(0);
        let fits = |n: &u64| *n % 2 == 1 && (3..64).contains(n);
        let old = Some(first).filter(fits).map(|n| Jack::Pair(n as u8 - 1));
        let beat = value.get("metronome").cloned();
        let beat = beat.and_then(|b| serde_json::from_value(b).ok());
        self.phones.beat = beat.unwrap_or_default();
        let style = value.get("click").cloned();
        let style = style.and_then(|s| serde_json::from_value::<Style>(s).ok());
        self.phones.style = style.unwrap_or_default().sane();
        self.phones.solo = value.get("solo").and_then(|v| v.as_bool()).unwrap_or(false);
        let late = value.get("late effects").and_then(|v| v.as_bool());
        self.phones.lean = late == Some(false);
        self.phones.path = Some(path);
        if old.is_some() {
            self.cue_adopt(old);
            let _ = self.listening_store();
        }
    }
    pub(super) fn listening_store(&self) -> Result<()> {
        let Some(path) = &self.phones.path else {
            return Ok(());
        };
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            let mut data = json!({
                "version": 1,
                "metronome": self.phones.beat,
                "solo": self.phones.solo,
            });
            if self.phones.lean {
                data["late effects"] = json!(false);
            }
            if self.phones.style != Style::default() {
                data["click"] = json!(self.phones.style);
            }
            session::swap_file(path, |f| Ok(serde_json::to_writer_pretty(f, &data)?))
        };
        write().with_context(|| {
            let path = path.display();
            format!("Changed until you close TrackCraft, but not saved in {path}")
        })
    }
    /// A playback has just been opened.
    pub(super) fn listening_play(&self, p: &Playback) {
        p.click_to(self.phones.beat);
        p.click_dress(self.phones.style);
    }
    pub(super) fn beat_step(&mut self, d: i32) -> Result<()> {
        self.phones.beat = choices::turn(&Beat::ALL, &self.phones.beat, d, |b| b.name())?;
        if let Some(p) = &self.play {
            p.click_to(self.phones.beat);
        }
        self.status = match self.phones.beat {
            Beat::Main => "The metronome is heard with the mix",
            Beat::Cue => "The metronome is heard on the cue only",
            Beat::Both => "The metronome is heard with the mix and on the cue",
        }
        .into();
        self.listening_store()
    }
    pub(super) fn solo_cues(&mut self) -> Result<()> {
        self.phones.solo ^= true;
        self.status = match self.phones.solo {
            true => "Solo buttons put a strip on the cue now, and leave the mix alone",
            false => "Solo buttons silence the other strips again",
        }
        .into();
        self.listening_store()
    }
    /// Whether late effects are played behind live tracks. It counts from the
    /// next start, and at once while the song stands and nothing is held.
    pub(super) fn late_step(&mut self) -> Result<()> {
        self.phones.lean = choices::either(self.phones.lean, ["Played", "Left out"])?;
        let what = match self.phones.lean {
            true => "Effects that are late are left out behind tracks that you play",
            false => "Effects that are late are played behind every track",
        };
        self.status = match self.play.is_some() {
            true => format!("{what}   •   From the next start on"),
            false => what.into(),
        };
        self.listening_store()
    }
    /// The next outputs that the device has, or the cue along with the mix. It
    /// is the same choice as on the audio page, and heard at once.
    pub(super) fn outputs_step(&mut self, d: i32) -> Result<()> {
        self.cue_step(d)?;
        self.status = match self.cue_jack() {
            None => "The cue shares the output of the mix. Cue mix sets how much".into(),
            Some(jack) => format!(
                "The cue, previews and keys that you play go to {}",
                self.jack_name(false, jack)
            ),
        };
        Ok(())
    }

    // ------------------------------------------------- strips on the cue

    /// What is selected where the keys are.
    pub(super) fn aim_strips(&self) -> Result<Aim> {
        use mixer::Lane;
        let s = &self.now.session;
        let folder = |k: usize, bus: u16| -> Aim {
            match (bus, s.folders.get(k)) {
                (0, Some(f)) => (s.folder_tracks(f.id).collect(), vec![]),
                (id, _) => (vec![], vec![id]),
            }
        };
        let aim = if self.mixer_ready() && !self.mixer.strips.is_empty() {
            let strip = self.mixer.strips.get(self.mixer.at);
            match strip.context("Select a strip first")?.lane {
                Lane::Track(_) | Lane::Layer(..) | Lane::Pad(..) => (self.chosen().0, vec![]),
                Lane::Folder(k, id) => folder(k, id),
                Lane::Bus(id) => (vec![], vec![id]),
                Lane::Stem(k) => {
                    let group = self.mixer.stems.group(k);
                    let m = group.context("This stem type is gone")?.members.clone();
                    (m.tracks, m.buses)
                }
            }
        } else {
            match self.focus_row() {
                session::folders::Row::Folder(k) => folder(k, s.folders[k].bus),
                _ => (self.chosen().0, vec![]),
            }
        };
        let some = aim.0.iter().any(|i| *i < s.tracks.len()) || !aim.1.is_empty();
        ensure!(some, commands::NO_TRACKS);
        Ok(aim)
    }
    /// Change something of every one of these strips in one step, also while
    /// clips play.
    pub(super) fn strips_change(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Session),
    ) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        let base = self.now.clone();
        change(&mut self.now.session);
        self.saying = Some(label.into());
        self.commit(base);
        self.saying = None;
        self.update_mix();
        self.rebuild()
    }
    /// Hear these on the cue, or no longer. They all follow the first.
    pub(super) fn cue_these(&mut self, (tracks, buses): &Aim) -> Result<()> {
        let s = &self.now.session;
        let first = tracks.first().and_then(|i| s.tracks.get(*i));
        let first = first.map(|t| (t.lane.routing.cue, &t.lane.name));
        let bus = buses.first().and_then(|id| s.routing.bus(*id));
        let (on, name) = first
            .or(bus.map(|b| (b.cue, &b.name)))
            .context("Select a strip first")?;
        let (on, mut name) = (!on, name.clone());
        if tracks.len() > 1 {
            name = arrange::count(tracks.len(), "track");
        }
        self.strips_change("Cue", |s| {
            for i in tracks {
                if let Some(t) = s.tracks.get_mut(*i) {
                    t.lane.routing.cue = on;
                }
            }
            let mine = |b: &&mut audio::routing::Bus| buses.contains(&b.id);
            s.routing
                .buses
                .iter_mut()
                .filter(mine)
                .for_each(|b| b.cue = on);
        })?;
        self.status = match on {
            true => format!("{name} on the cue   •   The mix goes on as it is"),
            false => format!("{name} off the cue"),
        };
        Ok(())
    }
    pub(super) fn cue_here(&mut self) -> Result<()> {
        let aim = self.aim_strips()?;
        self.cue_these(&aim)
    }
    /// Hear only these on the cue, or nothing if that is so already.
    pub(super) fn cue_only(&mut self, tracks: &[usize], bus: Option<u16>) -> Result<()> {
        let s = &self.now.session;
        let own = |id: u16| Some(id) == bus;
        let mut all = s.tracks.iter().enumerate();
        let alone = all.all(|(i, t)| t.lane.routing.cue == tracks.contains(&i))
            && s.routing.buses.iter().all(|b| b.cue == own(b.id));
        self.strips_change("Cue", |s| {
            for (i, t) in s.tracks.iter_mut().enumerate() {
                t.lane.routing.cue = !alone && tracks.contains(&i);
            }
            for b in &mut s.routing.buses {
                b.cue = !alone && own(b.id);
            }
        })?;
        self.status = match alone {
            true => "Nothing is on the cue".into(),
            false => "Alone on the cue   •   The mix goes on as it is".into(),
        };
        Ok(())
    }
    /// Whether a solo button is lit, for a strip with this solo and this cue.
    pub fn solo_lit(&self, solo: bool, cue: bool) -> bool {
        solo || self.phones.solo && cue
    }
    pub(super) fn cued(&self) -> bool {
        let s = &self.now.session;
        s.tracks.iter().any(|t| t.lane.routing.cue) || s.routing.buses.iter().any(|b| b.cue)
    }
    pub(super) fn cues_clear(&mut self) -> Result<()> {
        ensure!(self.cued(), "Nothing is on the cue");
        self.strips_change("Clear cues", |s| {
            s.tracks.iter_mut().for_each(|t| t.lane.routing.cue = false);
            s.routing.buses.iter_mut().for_each(|b| b.cue = false);
        })?;
        self.status = "Nothing is on the cue".into();
        Ok(())
    }
    /// The next side of the crossfader for these. They all follow the first.
    pub(super) fn side_these(&mut self, (tracks, buses): &Aim, d: i32) -> Result<()> {
        let s = &self.now.session;
        let first = tracks.first().and_then(|i| s.tracks.get(*i));
        let first = first.map(|t| t.lane.routing.side);
        let bus = buses.first().and_then(|id| s.routing.bus(*id));
        let now = first.or(bus.map(|b| b.side));
        let side = side_step(now.context("Select a strip first")?, d)?;
        self.side_set((tracks, buses), side)
    }
    /// Put these on a side of the crossfader, or on neither.
    pub(super) fn side_set(
        &mut self,
        (tracks, buses): (&[usize], &[u16]),
        side: Option<Side>,
    ) -> Result<()> {
        self.strips_change("Crossfader side", |s| {
            for i in tracks {
                if let Some(t) = s.tracks.get_mut(*i) {
                    t.lane.routing.side = side;
                }
            }
            let mine = |b: &&mut audio::routing::Bus| buses.contains(&b.id);
            s.routing
                .buses
                .iter_mut()
                .filter(mine)
                .for_each(|b| b.side = side);
        })?;
        self.status = match side {
            Some(side) => format!("On side {} of the crossfader", side.name()),
            None => "On neither side of the crossfader".into(),
        };
        Ok(())
    }
    pub(super) fn side_here(&mut self, d: i32) -> Result<()> {
        let aim = self.aim_strips()?;
        self.side_these(&aim, d)
    }

    // -------------------------------------------- controls of the master

    pub(super) fn desk_value(&self, param: &Param) -> String {
        let m = &self.now.session.routing.master;
        match param {
            Param::Crossfade => place(m.fade),
            Param::CueLevel => level(m.cue),
            Param::Trim(of) => stemview::told(m.trims.gain(of)),
            _ => format!("{:.0}% cue", m.blend * 100.),
        }
    }
    /// What the three controls of the master say.
    pub(super) fn desk_says(&self, param: &Param) -> String {
        let name = match param {
            Param::Trim(of) => &format!("{} trim", of.name()),
            Param::Crossfade => "Crossfader",
            Param::CueLevel => "Cue level",
            _ => "Cue mix",
        };
        format!("{name} • {}", self.desk_value(param))
    }
    /// Move one of them, as one step to undo.
    pub(super) fn desk_set(&mut self, param: &Param, value: f32) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        let base = self.now.clone();
        auto::write(
            &mut self.now.session,
            Owner::PROJECT,
            param,
            value.clamp(0., 1.),
        )?;
        if base.session.routing.master != self.now.session.routing.master {
            self.commit(base);
            self.update_mix();
        }
        self.status = self.desk_says(param);
        Ok(())
    }
    /// The same by a step: a twentieth of the way, or a decibel.
    pub(super) fn desk_turn(&mut self, param: &Param, d: i32, fine: bool) -> Result<()> {
        let by = if fine { 0.1 } else { 1. } * d as f32;
        let m = &self.now.session.routing.master;
        let next = match param {
            Param::CueLevel | Param::Trim(_) => {
                let now = m.value(param).context("This control is gone")?;
                let db = 20. * now.max(1e-4).xlog10() + by;
                let gain = if db < -72. { 0. } else { 10f32.xpowf(db / 20.) };
                gain.min(2.) / 2.
            }
            _ => {
                let now = m.value(param).context("This control is gone")?;
                // Steps meet the middle and the ends.
                let step = if fine { STEP / 10. } else { STEP };
                ((now / step).round() + d as f32) * step
            }
        };
        self.desk_set(param, next)
    }
    pub(super) fn desk_reset(&mut self, param: &Param) -> Result<()> {
        let rest = match param {
            // It is stored as half of its gain.
            Param::CueLevel => Master::default().cue / 2.,
            Param::Trim(_) => 1. / audio::trim::MOST,
            p => Master::default().value(p).unwrap_or(0.),
        };
        self.desk_set(param, rest)
    }
    pub(super) fn law_step(&mut self, d: i32) -> Result<()> {
        let now = self.now.session.routing.master.law;
        let law = choices::turn(&Law::ALL, &now, d, |l| l.name())?;
        self.strips_change("Crossfader curve", |s| s.routing.master.law = law)?;
        let law = self.now.session.routing.master.law;
        self.status = match law {
            Law::Power => "Constant power: as loud in the middle as at the ends",
            Law::Linear => "Linear: both sides at half their level in the middle",
            Law::Cut => "Sharp cut: both sides open but for the last bit of the way",
        }
        .into();
        Ok(())
    }

    /// Where a control is now, as it is drawn: by its curve or a hand on it.
    pub fn value_now(&self, a: Action) -> Option<f32> {
        let (owner, param) = self.parameter(a)?;
        self.param_now(owner, &param)
    }

    // ---------------------------------------------------------------- page

    pub(super) fn open_cue(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.phones.open = true;
        self.status = "Crossfader and cue   •   F1 returns to Session".into();
        Ok(())
    }
    pub(super) fn cue_tools(&self) -> Vec<Tool> {
        let m = &self.now.session.routing.master;
        let bar = |label: &str, value: String, level: f32, active: bool| Tool {
            level,
            ..tool(PAGE, label, value, active)
        };
        let fader = |label: &str, value: String, level: f32| Tool {
            level,
            ..tool("Crossfader", label, value, false)
        };
        let (cue, side) = match self.aim_strips() {
            Ok((tracks, buses)) => {
                let s = &self.now.session;
                let t = tracks.first().and_then(|i| s.tracks.get(*i));
                let b = buses.first().and_then(|id| s.routing.bus(*id));
                let cue = t.map(|t| t.lane.routing.cue).or(b.map(|b| b.cue));
                let side = t.map(|t| t.lane.routing.side).or(b.map(|b| b.side));
                (cue.unwrap_or(false), side.flatten())
            }
            Err(_) => (false, None),
        };
        let on = |on: bool| if on { "On" } else { "Off" };
        let listens = |label: &str, value: String, active| tool("Listening", label, value, active);
        let mut all = vec![
            fader("Position", place(m.fade), m.fade),
            tool("Crossfader", "Curve", m.law.name(), m.law != Law::Power),
            tool(
                "Crossfader",
                "Side of track",
                side_name(side),
                side.is_some(),
            ),
            tool("Crossfader", "Centre", "Reset", false),
            tool(PAGE, "Track on cue", on(cue), cue),
            bar("Level", level(m.cue), m.cue / 2., false),
            bar("Mix", format!("{:.0}% cue", m.blend * 100.), m.blend, false),
            tool(PAGE, "Clear cues", self.key_text("cue.clear"), self.cued()),
            listens(
                "Outputs",
                self.cue_jack()
                    .map_or("With the mix".into(), |j| self.jack_name(false, j)),
                self.cue_jack().is_some(),
            ),
            listens(
                "Metronome",
                self.phones.beat.name().into(),
                self.phones.beat != Beat::Main,
            ),
            listens("Solo cues", on(self.phones.solo).into(), self.phones.solo),
            listens(
                "Late effects",
                if self.phones.lean { "Left out" } else { "Played" }.into(),
                self.phones.lean,
            ),
            listens("Back to session", self.key_text("go.session"), false),
        ];
        all.extend(self.click_rows());
        all
    }
    /// The parameter behind a row of the page.
    pub(super) fn cue_param(&self, i: usize) -> Option<(Owner, Param)> {
        let k = match i {
            0 => 0,
            5 => 1,
            6 => 2,
            _ => return None,
        };
        let shown = self.sheet() == Some(controls::Sheet::Cue);
        shown.then(|| (Owner::PROJECT, Master::PARAMS[k].clone()))
    }
    pub(super) fn cue_tool(&mut self, i: usize, d: i32) -> Result<()> {
        if let Some((_, param)) = self.cue_param(i) {
            return self.desk_turn(&param, d, false);
        }
        match i {
            1 => self.law_step(d),
            2 => self.side_here(d),
            3 => self.desk_reset(&Param::Crossfade),
            4 => self.cue_here(),
            7 => self.cues_clear(),
            8 => self.outputs_step(d),
            9 => self.beat_step(d),
            10 => self.solo_cues(),
            11 => self.late_step(),
            metronome::FIRST.. => self.click_tool(i - metronome::FIRST, d),
            _ => self.action(Tab(Tab::Tools(0))),
        }
    }
}

#[cfg(test)]
#[path = "cue_tests.rs"]
mod tests;
