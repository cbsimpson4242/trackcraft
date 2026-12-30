// SPDX-License-Identifier: GPL-3.0-or-later
//! Small things for the mixer, the transport and the view: soloing one strip
//! alone, strips that solos never silence, the tempo from taps, and views that
//! fit a selection.
use super::{
    roll::Mods,
    settings::{Pause, Stop},
    *,
};
use session::folders::Row;
use std::time::Duration;

/// Tempo that is being tapped.
#[derive(Default)]
pub struct Taps {
    at: Vec<Instant>,
    /// The state of the project that the taps made, for one undo step.
    made: Option<u64>,
}
/// What this file keeps for a project.
#[derive(Default)]
pub struct Manners {
    pub taps: Taps,
    /// Where playback was started from.
    pub origin: Option<u64>,
}
/// Most taps that count, and the pause that begins again.
const TAPS: usize = 12;
const PAUSE: Duration = Duration::from_millis(2100);
impl Taps {
    /// The tempo so far, once there is one.
    fn tap(&mut self, now: Instant) -> Option<f64> {
        if self.at.last().is_some_and(|t| now - *t > PAUSE) {
            self.at.clear();
            self.made = None;
        }
        self.at.push(now);
        if self.at.len() > TAPS {
            self.at.remove(0);
        }
        let n = self.at.len();
        if n < 2 {
            return None;
        }
        // A line through all taps, so that one early or late hardly matters.
        let first = self.at[0];
        let t: Vec<f64> = self.at.iter().map(|t| (*t - first).as_secs_f64()).collect();
        let middle = (n - 1) as f64 / 2.;
        let mean = t.iter().sum::<f64>() / n as f64;
        let (mut up, mut across) = (0., 0.);
        for (k, t) in t.iter().enumerate() {
            let k = k as f64 - middle;
            up += k * (t - mean);
            across += k * k;
        }
        let beat = up / across;
        (beat > 0.).then(|| 60. / beat)
    }
}

impl Studio {
    // -------------------------------------------------------------- tempo

    /// One tap of the tempo. From the second on, the section under the
    /// playhead follows, and all taps in a row are one step to undo.
    pub fn tap_tempo(&mut self) -> Result<()> {
        self.tap_at(Instant::now())
    }
    pub(super) fn tap_at(&mut self, now: Instant) -> Result<()> {
        ensure!(!self.tempo_led(), pace::FOLLOWING);
        let Some(bpm) = self.manners.taps.tap(now) else {
            self.status = "Tap on, at least once more".into();
            return Ok(());
        };
        let set = Bpm::neat(bpm);
        let s = &self.now.session;
        if s.points()[s.point_at(self.cursor)].bpm != set {
            let joins = self.manners.taps.made == Some(self.now.id) && !self.undo.is_empty();
            if joins {
                // The step before gives way to this one.
                self.step_history(true, 1);
            }
            let at = self.cursor;
            self.saying = Some("Tap tempo".into());
            let done = self.change(|s, _, _| s.set_bpm(at, set).map(|_| ()));
            self.saying = None;
            done?;
            self.manners.taps.made = Some(self.now.id);
        }
        self.status = format!(
            "{bpm:.2} BPM from {}   •   Set to {set}",
            arrange::count(self.manners.taps.at.len(), "tap")
        );
        Ok(())
    }

    // --------------------------------------------------------------- solo

    /// Hear one strip alone: a track, or a bus by its identifier. Once more
    /// lets everything be heard again.
    pub(super) fn solo_only(&mut self, track: Option<usize>, bus: Option<u16>) -> Result<()> {
        let tracks: Vec<usize> = track.into_iter().collect();
        self.solo_these(&tracks, bus)
    }
    /// The same for several tracks at once, as in a folder without a bus.
    pub(super) fn solo_these(&mut self, tracks: &[usize], bus: Option<u16>) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        if self.phones.solo {
            return self.cue_only(tracks, bus);
        }
        let s = &self.now.session;
        let want = |i: usize| tracks.contains(&i);
        let own = |id: u16| Some(id) == bus;
        let alone = s
            .tracks
            .iter()
            .enumerate()
            .all(|(i, t)| t.lane.solo == want(i))
            && s.routing.buses.iter().all(|b| b.solo == own(b.id));
        let name = match (tracks, bus) {
            (&[i], _) => s.tracks.get(i).map(|t| t.lane.name.clone()),
            (&[_, ..], _) => Some(arrange::count(tracks.len(), "track")),
            (_, Some(id)) => s.routing.bus(id).map(|b| b.name.clone()),
            _ => None,
        }
        .context("Select a strip first")?;
        self.levels("Solo", |s| {
            for (i, t) in s.tracks.iter_mut().enumerate() {
                t.lane.solo = !alone && want(i);
            }
            for b in &mut s.routing.buses {
                b.solo = !alone && own(b.id);
            }
        })?;
        self.status = match alone {
            true => "Nothing is soloed".into(),
            false => format!("{name} alone"),
        };
        Ok(())
    }
    pub fn solo_here(&mut self) -> Result<()> {
        self.solo_only(Some(self.now.track), None)
    }
    pub fn solos_clear(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        self.levels("Clear solos", |s| {
            s.tracks.iter_mut().for_each(|t| t.lane.solo = false);
            s.routing.buses.iter_mut().for_each(|b| b.solo = false);
        })?;
        self.status = "Nothing is soloed".into();
        Ok(())
    }
    pub fn mutes_clear(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        self.levels("Clear mutes", |s| {
            s.tracks.iter_mut().for_each(|t| t.lane.mute = false);
            s.routing.buses.iter_mut().for_each(|b| b.mute = false);
        })?;
        self.status = "Nothing is muted".into();
        Ok(())
    }
    pub(super) fn soloed(&self) -> bool {
        let s = &self.now.session;
        s.tracks.iter().any(|t| t.lane.solo) || s.routing.buses.iter().any(|b| b.solo)
    }
    pub(super) fn muted(&self) -> bool {
        let s = &self.now.session;
        s.tracks.iter().any(|t| t.lane.mute) || s.routing.buses.iter().any(|b| b.mute)
    }
    /// Change mutes and solos of several strips in one step.
    pub(super) fn levels(&mut self, label: &str, change: impl FnOnce(&mut Session)) -> Result<()> {
        let base = self.now.clone();
        change(&mut self.now.session);
        let state = |s: &Session| -> Vec<(bool, bool)> {
            let tracks = s.tracks.iter().map(|t| (t.lane.mute, t.lane.solo));
            let buses = s.routing.buses.iter().map(|b| (b.mute, b.solo));
            tracks.chain(buses).collect()
        };
        if state(&base.session) == state(&self.now.session) {
            return Ok(());
        }
        let buses = base.session.routing != self.now.session.routing;
        self.saying = Some(label.into());
        self.commit(base);
        self.update_mix();
        match buses {
            // Buses change with the graph, which goes on without a gap.
            true => self.rebuild(),
            false => Ok(()),
        }
    }
    /// Keep a strip heard whatever is soloed, or let solos silence it again.
    pub(super) fn solo_safe(&mut self, track: Option<usize>, bus: Option<u16>) -> Result<()> {
        let tracks: Vec<usize> = track.into_iter().collect();
        self.safe_these(&tracks, bus)
    }
    /// The same for several tracks, which all follow the first one.
    pub(super) fn safe_these(&mut self, tracks: &[usize], bus: Option<u16>) -> Result<()> {
        let track = tracks.first().copied();
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        let base = self.now.clone();
        let s = &mut self.now.session;
        let on = match (track.and_then(|i| s.tracks.get(i)), bus) {
            (Some(t), _) => !t.lane.routing.safe,
            (_, Some(id)) => !s.routing.bus(id).context("This bus is gone")?.safe,
            _ => anyhow::bail!("Select a strip first"),
        };
        for (i, t) in s.tracks.iter_mut().enumerate() {
            if tracks.contains(&i) {
                t.lane.routing.safe = on;
            }
        }
        for b in s.routing.buses.iter_mut().filter(|b| Some(b.id) == bus) {
            b.safe = on;
        }
        self.saying = Some("Solo safe".into());
        self.commit(base);
        self.rebuild()?;
        self.status = match on {
            true => "Solo safe   •   Solos of others no longer silence it",
            false => "Solos of others silence it again",
        }
        .into();
        Ok(())
    }
    pub fn solo_safe_here(&mut self) -> Result<()> {
        self.solo_safe(Some(self.now.track), None)
    }

    // ----------------------------------------------------------- playhead

    /// Stop with Space, and put the playhead where that is set to.
    pub(super) fn pause_here(&mut self) -> Result<()> {
        let from = self.began_at();
        self.pause()?;
        if self.prefs.set.pause == Pause::Return {
            self.return_to(from);
        }
        Ok(())
    }
    /// The Stop key and button.
    pub(super) fn stop_here(&mut self) -> Result<()> {
        match self.prefs.set.stop {
            Stop::Song => return self.home(),
            Stop::Return => {
                let from = self.began_at();
                self.pause()?;
                self.return_to(from);
            }
            Stop::Stay => self.pause()?,
        }
        self.status = "Stopped".into();
        Ok(())
    }
    fn began_at(&self) -> u64 {
        self.manners.origin.unwrap_or(self.cursor)
    }
    fn return_to(&mut self, from: u64) {
        self.cursor = from.min(self.now.session.end());
        self.show_frame(self.cursor);
    }

    // --------------------------------------------------------------- view

    /// What is selected fills the view: notes in the piano roll, the region of
    /// an audio clip, or time and clips of the arrangement.
    pub fn zoom_selection(&mut self) -> Result<()> {
        let below = !self.arrange.focus && !self.inspector.focus && !self.layout.mixing();
        if below && self.roll_ready() && self.midi.roll.count() > 0 {
            self.roll_show_selection();
            self.status = "Selected notes".into();
            return Ok(());
        }
        if below && self.wave_ready() && self.wave_region_marked() {
            self.view_keep(tools::Editor::Audio, false);
            self.wave_show_region();
            self.status = "Marked region".into();
            return Ok(());
        }
        let (a, b) = self
            .selected_time()
            .context("Select clips or mark time first")?;
        self.show_time(a, b);
        self.status = "Zoomed to the selection".into();
        Ok(())
    }
    pub(super) fn zoom_refusal(&self) -> Option<&'static str> {
        let below = !self.arrange.focus && !self.inspector.focus && !self.layout.mixing();
        let own = below
            && (self.roll_ready() && self.midi.roll.count() > 0
                || self.wave_ready() && self.wave_region_marked());
        (!own && self.selected_time().is_none()).then_some("Select clips or mark time first")
    }
    pub(super) fn selected_time(&self) -> Option<(u64, u64)> {
        let s = &self.now.session;
        let time = self.arrange.range.or_else(|| s.clip_span(&self.picked()));
        time.filter(|(a, b)| a < b)
    }
    /// Every row of the arrangement at once, if they can be that small.
    pub fn rows_fit(&mut self) -> Result<()> {
        ensure!(!self.arrange.rows.is_empty(), commands::NO_TRACKS);
        let all: f32 = self.arrange.heights.iter().sum();
        let want = self.arrange.zoom * self.arrange.room / all.max(1.);
        self.arrange.zoom = want.clamp(arrange::ZOOM.0, arrange::ZOOM.1);
        self.first = 0;
        self.arrange_refresh();
        // Rows have a least height, so what is there is measured again.
        for _ in 0..4 {
            let all: f32 = self.arrange.heights.iter().sum();
            if all <= self.arrange.room {
                break;
            }
            let by = (self.arrange.room / all).min(0.97);
            self.arrange.zoom = (self.arrange.zoom * by).max(arrange::ZOOM.0);
            self.arrange_refresh();
        }
        self.reveal_row(Row::Track(self.now.track));
        self.status = format!("Row height {:.0}%", self.arrange.zoom * 100.);
        Ok(())
    }
    /// Zoom time around a point of the arrangement or of an automation curve.
    /// False if it is elsewhere.
    pub fn arrange_zoom(&mut self, x: f32, y: f32, factor: f64) -> bool {
        // The graph of the automation page shows the same time.
        let over = self.hits.iter().find(|h| {
            let lanes = matches!(
                h.action,
                Seek | Curve
                    | Action::Arrange(arrange::Part::Field | arrange::Part::Time)
                    | Action::Arrange(arrange::Part::Strand(strands::Part::Graph(_)))
                    | Action::Tempo(pace::Part::Graph | pace::Part::Strip)
            );
            lanes && x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
        });
        let Some(h) = over.copied() else {
            return false;
        };
        self.view_keep(tools::Editor::Arrange, true);
        let share = ((x - h.x) / h.w).clamp(0., 1.) as f64;
        let at = self.start as f64 + share * self.span as f64;
        let song = self.song();
        self.span = ((self.span as f64 * factor).round() as u64).clamp(480.min(song), song);
        let start = (at - share * self.span as f64).max(0.);
        self.start = (start.round() as u64).min(song - self.span);
        true
    }
    /// Two fingers spread or drawn together over whatever is below them.
    /// `spread` is above one when they part.
    pub fn pinch(&mut self, x: f32, y: f32, spread: f32) -> Result<()> {
        if self.overlay() || !spread.is_finite() || spread <= 0. {
            return Ok(());
        }
        let factor = 1. / spread.clamp(0.25, 4.) as f64;
        if self.arrange_zoom(x, y, factor) {
            return Ok(());
        }
        match self.hit(x, y).map(|h| h.action) {
            Some(Roll(p)) if !matches!(p, Part::Do(_)) => self.roll_pinch(factor, x),
            Some(Wave(p)) if !matches!(p, clip::Part::Do(_) | clip::Part::Knob(_)) => {
                self.wave_pinch(factor, x)
            }
            Some(Action::Event(events::Part::Area | events::Part::Ruler | events::Part::Marks)) => {
                self.events_zoom(factor, x)
            }
            Some(Action::Patch(patch::Part::Canvas)) => {
                self.patch.zoom(1. / factor as f32, x, y);
            }
            _ => {}
        }
        Ok(())
    }
    /// Bring the playhead into view while it moves.
    pub(super) fn follow_playhead(&mut self) {
        use settings::Follow;
        if self.view_away() {
            return;
        }
        let last = self.now.session.end().saturating_sub(self.span);
        match self.prefs.set.follow {
            Follow::Off => {}
            Follow::Page => {
                if self.cursor < self.start || self.cursor >= self.start + self.span {
                    self.start = self.cursor.min(last);
                }
            }
            Follow::Smooth => {
                if self.drag.is_none() && !self.arrange_active() {
                    self.start = self.cursor.saturating_sub(self.span / 2).min(last);
                }
            }
        }
    }

    // ------------------------------------------------------- double-clicks

    /// The second click of two on a clip. True if it did something.
    pub(super) fn clip_twice(&mut self, i: usize, j: usize) -> Result<bool> {
        use settings::OnClip;
        let here = self.wave.twice() && self.midi.roll.mods == Mods::default();
        let there = self.now.session.tracks.get(i).map(|t| &t.lane.clips);
        if !here || there.is_none_or(|c| j >= c.len()) {
            return Ok(false);
        }
        let key = match self.prefs.set.on_clip {
            OnClip::Nothing => return Ok(false),
            OnClip::Open => arrange::Key::Open,
            OnClip::Name => arrange::Key::Name,
        };
        self.wave_clicks(1);
        self.now.track = i;
        self.now.clip = j;
        self.pick_clips(vec![(i, j)]);
        self.arrange.focus = true;
        self.arrange_do(key)?;
        Ok(true)
    }
    /// The same on the name of a track.
    pub(super) fn track_twice(&mut self, i: usize) -> Result<bool> {
        use settings::OnTrack;
        if !self.wave.twice()
            || self.midi.roll.mods != Mods::default()
            || i >= self.now.session.tracks.len()
        {
            return Ok(false);
        }
        self.wave_clicks(1);
        match self.prefs.set.on_track {
            OnTrack::Nothing => return Ok(false),
            OnTrack::Name => {
                self.show_track(i)?;
                self.rename_row()?;
            }
            OnTrack::Devices => {
                self.show_track(i)?;
                self.action(Action::Tab(Tab::Devices))?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "manners_tests.rs"]
mod tests;
