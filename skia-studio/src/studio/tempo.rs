// SPDX-License-Identifier: GPL-3.0-or-later
//! Tempo and meter of the project: the lane below the ruler, the two values in
//! the transport, and every command that changes them. The curve itself is
//! edited by `envelope.rs`, as any other, under the address of the project. What is
//! special about it is here: its points are the points of the tempo map, and an
//! edit moves everything else in the project along with its beats.
use super::{entry::What, envelope::Key, *};
use crate::{
    audio::automation::{self as auto, song, Owner, Param, Point},
    session::flow::Moved,
};
use std::time::Duration;

/// Height of the lane, and of the strip with meters in it.
pub const LANE: f32 = 54.;
pub const STRIP: f32 = 15.;
/// Beats per minute a pointer moves for every point of height.
const DRAG: f64 = 0.5;
/// How much slower everything is with Ctrl.
const FINE: f64 = 0.05;
pub const KEPT: &str = "What is printed or recorded keeps its tempo. Stop it first";
pub const NO_LATER: &str = "No later change of tempo or meter";
pub const NO_EARLIER: &str = "No earlier change of tempo or meter";
/// Repeated steps that come sooner than this are one step to undo.
const RECENT: Duration = Duration::from_millis(900);
/// The tempos at the two ends of a controller that has just been learned.
pub const LEARNED: [f64; 2] = [60., 240.];
/// How long a controller rests before the project is moved to its tempo.
const REST: Duration = Duration::from_millis(250);

/// What takes a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The curve in the lane.
    Graph,
    /// The strip above it, and one of the meters there.
    Strip,
    Meter(u16),
    /// The name of the lane.
    Head,
    /// Tempo and meter in the transport.
    Speed,
    Signature,
}

/// Steps that are one to undo while they follow each other quickly.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Speed,
    Meter,
    Curve(Key),
    /// The tempo of others, as it changes.
    Others,
}

/// What the lane and the transport show, brought up to date once per frame.
#[derive(Default)]
pub struct Lane {
    /// Shown or hidden by hand, as the project says. Without that it is there
    /// once anything changes on the way.
    pub shown: bool,
    /// Height of the lane while it is shown.
    tall: f32,
    pub points: Vec<Point>,
    pub selected: Vec<u64>,
    /// Range of the graph, as values of the parameter.
    pub range: (f32, f32),
    /// A meter that is dragged, and where it would begin.
    held: Option<(usize, u64)>,
    /// Place, name and position of every meter.
    pub meters: Vec<(u64, String)>,
    /// Tempo of the clock that is followed.
    pub followed: Option<f64>,
    /// A tempo that is being dragged in the transport.
    pub speed: Option<Bpm>,
    /// One that a controller has turned to, and since when.
    pub(super) turned: Option<(Bpm, Instant)>,
    /// Points as they are being dragged.
    pub(super) draft: Option<Vec<Point>>,
    /// Where playback has to go on after the last change.
    moved: Option<Moved>,
    /// Where points of the last edit are now.
    edited: Option<Moved>,
    step: Option<(u64, Step, Instant)>,
}
impl Lane {
    /// Room the lane takes below the ruler.
    pub fn height(&self) -> f32 {
        match self.shown {
            true => self.tall,
            false => 0.,
        }
    }
}

/// "7/8", "7 8" or just "7", which keeps the note value.
fn signature(text: &str, under: u8) -> Option<(u8, u8)> {
    let mut parts = text
        .split(|c: char| c == '/' || c.is_whitespace())
        .filter(|p| !p.is_empty());
    let over = parts.next()?.parse().ok()?;
    let under = match parts.next() {
        Some(p) => p.parse().ok()?,
        None => under,
    };
    let m = tempo::Meter { at: 0, over, under };
    (parts.next().is_none() && m.valid()).then_some((over, under))
}

impl Studio {
    /// The project with tempo changes that still wait for their audio.
    pub(super) fn time_base(&self) -> &Session {
        let waiting = self.wave.coming_tempo(self.now.id);
        waiting.map_or(&self.now.session, |r| &r.session)
    }
    /// The curve is in the hand of the pointer.
    fn tempo_held(&self) -> bool {
        self.drag.is_some() || self.arrange.strands.how().is_some()
    }
    /// Points that were being dragged.
    pub(super) fn tempo_drafted(&mut self) -> Option<Vec<Point>> {
        self.tempo.draft.take()
    }
    pub(super) fn tempo_points(&self) -> Vec<Point> {
        match &self.tempo.draft {
            Some(p) if self.tempo_held() => p.clone(),
            _ => auto::points(self.time_base(), Owner::PROJECT, &Param::Tempo).unwrap_or_default(),
        }
    }
    /// The value of the tempo curve at a frame, also while it is dragged.
    pub(super) fn tempo_value(&self, frame: u64) -> f32 {
        if self.tempo.draft.is_none() || !self.tempo_held() {
            return song::at(&self.now.session, frame);
        }
        let map = self.now.session.sections();
        song::along(&map, &self.tempo_points(), frame).unwrap_or(0.)
    }
    /// Range of the graph of a tempo curve. It stands while something is held.
    pub(super) fn tempo_range(&self) -> (f32, f32) {
        self.tempo.range
    }
    pub(super) fn tempo_refresh(&mut self) {
        let points = self.tempo_points();
        self.tempo.tall = self.strand_tempo();
        if !self.tempo_held() {
            self.tempo.draft = None;
            self.tempo.speed = self.tempo.turned.map(|t| t.0);
            let speeds = points.iter().map(|p| song::plain(p.value));
            let (low, high) = speeds.fold((f64::MAX, 0f64), |(a, b), x| (a.min(x), b.max(x)));
            self.tempo.range = (song::norm(low / 1.25), song::norm(high * 1.25));
        }
        let s = &self.now.session;
        let map = s.sections();
        let meters = s.meters();
        let place = |at: u64| tempo::frame(&map, tempo::beat_of(at));
        self.tempo.meters = (meters.iter())
            .map(|m| (place(m.at), format!("{}/{}", m.over, m.under)))
            .collect();
        match (self.tempo.held, self.drag.is_some()) {
            // It is on show where it would go.
            (Some((i, at)), true) => {
                if let Some(m) = self.tempo.meters.get_mut(i) {
                    m.0 = at;
                }
            }
            _ => self.tempo.held = None,
        }
        let moves = points.len() > 1 || meters.len() > 1;
        self.tempo.shown = s.strands.tempo.unwrap_or(moves);
        self.tempo.selected = match self.on_tempo() {
            true => self.envelope.selected.clone(),
            false => {
                let chosen = &self.arrange.strands;
                chosen.times(Owner::PROJECT, &Param::Tempo).to_vec()
            }
        };
        self.tempo.points = points;
        self.tempo.followed = self.sync.follower.as_ref().and_then(sync::Follower::bpm);
    }
    pub(super) fn tempo_lane(&self) -> &Lane {
        &self.tempo
    }
    /// Everything on show keeps to its beats when they move.
    pub(super) fn time_follow(&mut self, old: &Session) {
        if self.now.session.time_same(old) {
            return;
        }
        let m = Moved::between(old, &self.now.session);
        if !m.changed() {
            return;
        }
        let end = m.to(self.start.saturating_add(self.span).min(MAX_FRAMES));
        self.start = m.to(self.start);
        self.span = end.saturating_sub(self.start).max(480);
        self.cursor = m.to(self.cursor);
        for at in [&mut self.panel.punch_in, &mut self.panel.punch_out] {
            *at = at.map(|x| m.to(x));
        }
        let span = |r: Option<(u64, u64)>| {
            let r = r.map(|(a, b)| (m.to(a), m.to(b)));
            r.filter(|(a, b)| a < b)
        };
        self.arrange.range = span(self.arrange.range);
        self.arrange.cycle = span(self.arrange.cycle);
        self.arrange.flag = self.arrange.flag.map(|x| m.to(x));
        for at in &mut self.envelope.selected {
            *at = m.to(*at);
        }
        self.strand_retime(&|x| m.to(x));
        self.tempo.moved = self.play.is_some().then_some(m);
    }
    /// Playback stopped at this frame of the project before its tempo changed.
    pub(super) fn time_resume(&mut self) {
        if let Some(m) = self.tempo.moved.take() {
            self.cursor = m.to(self.cursor);
        }
    }

    // ------------------------------------------------------------- the edits

    /// Change tempo or meter as an undo step. Steps of one kind that follow
    /// each other quickly are one.
    fn tempo_edit(
        &mut self,
        step: Option<Step>,
        label: &str,
        edit: impl FnOnce(&mut Session) -> Result<()>,
    ) -> Result<()> {
        self.tempo_still()?;
        self.finish_write();
        let recent = self.tempo.step.as_ref().is_some_and(|(id, kind, at)| {
            Some(*kind) == step && *id == self.now.id && at.elapsed() < RECENT
        });
        let joins = recent && self.saved != self.now.id && !self.busy();
        let before = (self.now.id, self.undo.len());
        self.saying = Some(label.into());
        let done = self.change(|s, _, _| edit(s));
        self.saying = None;
        done?;
        let fresh = self.now.id != before.0;
        if joins && fresh && self.undo.len() == before.1 + 1 && before.1 > 0 {
            // The state between the two steps is of no interest.
            self.undo.pop();
        }
        self.tempo.step = step.map(|k| (self.now.id, k, Instant::now()));
        Ok(())
    }
    /// Follow a step with what there is now, unless audio is still being
    /// fitted, which says so itself.
    fn tempo_says(&mut self, text: String) {
        self.status = match self.wave.coming_tempo(self.now.id) {
            Some(_) => said!("{text}   •   Fitting audio", text),
            None => said!("{text}   •   Ctrl+Z to undo", text),
        };
    }
    /// Nothing is recorded or performed.
    fn tempo_still(&self) -> Result<()> {
        let why = self.tempo_bound();
        ensure!(why.is_none(), why.unwrap_or_default());
        Ok(())
    }
    /// Why the tempo has to stay as it is. Clips that were launched go along with
    /// it, unless what is heard is being kept.
    pub(super) fn tempo_bound(&self) -> Option<&'static str> {
        let live = &self.live;
        let kept = live.capture || live.take.is_some() || live.overdubbing();
        let kept = live.running && (kept || self.master_rolling());
        let taking = self.capturing().then_some(commands::TAKING);
        taking.or(kept.then_some(KEPT))
    }
    /// Take over the tempo of a shared session. All in a row are one step.
    pub(super) fn tempo_taken(&mut self, bpm: Bpm) -> Result<()> {
        let one = tempo::Point {
            at: 0,
            bpm,
            ramp: false,
        };
        self.tempo_edit(Some(Step::Others), "Tempo of the session", |s| {
            s.retime(&[one], &s.meters()).map(drop)
        })
    }
    pub(super) fn tempo_free(&self) -> Result<()> {
        ensure!(!self.tempo_led(), FOLLOWING);
        Ok(())
    }
    /// Set the tempo in force at a frame.
    fn tempo_set(&mut self, step: Option<Step>, at: u64, bpm: Bpm) -> Result<()> {
        self.tempo_free()?;
        ensure!(bpm.valid(), "Choose a tempo from 20 to 666 BPM");
        let s = self.time_base();
        let i = s.point_at(at);
        let points = s.points();
        if points[i].bpm != bpm {
            self.tempo_edit(step, "Tempo", |s| s.set_bpm(at, bpm).map(|_| ()))?;
        }
        let place = match points.len() {
            1 => String::new(),
            _ => {
                let s = self.time_base();
                let frame = tempo::frame(&s.sections(), tempo::beat_of(points[i].at));
                let (bar, beat, _) = s.section(frame).spell(frame);
                told!(" from {bar}.{beat}", bar, beat)
            }
        };
        self.tempo_says(told!("{bpm} BPM{place}", bpm, place));
        Ok(())
    }
    /// The tempo that a controller moves: the one in force at the playhead.
    pub(super) fn tempo_now(&self) -> Option<f32> {
        let s = self.time_base();
        let bpm = match self.tempo.turned {
            Some((bpm, _)) => bpm,
            None => s.points()[s.point_at(self.cursor)].bpm,
        };
        Some(song::norm(bpm.f64()))
    }
    /// A controller moves it. Everything else in the project goes along once the
    /// controller rests, as that may take new audio.
    pub(super) fn tempo_turned(&mut self, value: f32) -> Result<()> {
        self.tempo_still()?;
        self.tempo_free()?;
        let bpm = song::plain(value).clamp(Bpm::MIN.f64(), Bpm::MAX.f64());
        let bpm = Bpm::near((bpm * 10.).round() / 10.);
        self.tempo.turned = Some((bpm, Instant::now()));
        self.status = said!("{bpm} BPM", bpm);
        Ok(())
    }
    pub(super) fn tempo_settled(&mut self, now: Instant) -> Result<()> {
        match self.tempo.turned {
            Some((bpm, at)) if now >= at + REST => {
                self.tempo.turned = None;
                self.tempo_set(Some(Step::Speed), self.cursor, bpm)
            }
            _ => Ok(()),
        }
    }
    /// Raise or lower the tempo in force at the playhead.
    pub fn tempo_nudge(&mut self, by: f64) -> Result<()> {
        let s = self.time_base();
        let now = s.points()[s.point_at(self.cursor)].bpm;
        let next = Bpm::near((now.f64() + by).clamp(Bpm::MIN.f64(), Bpm::MAX.f64()));
        self.tempo_set(Some(Step::Speed), self.cursor, next)
    }
    pub fn tempo_ask(&mut self) -> Result<()> {
        self.tempo_still()?;
        self.tempo_free()?;
        let s = self.time_base();
        let now = s.points()[s.point_at(self.cursor)].bpm;
        let note = "Beats per minute, from 20 to 666. Decimals are kept";
        self.enter(What::Tempo(self.cursor), "Tempo", now.to_string(), note);
        Ok(())
    }
    pub(super) fn tempo_typed(&mut self, at: u64, text: &str) -> Result<()> {
        let bpm = Bpm::parse(text).filter(|b| b.valid());
        let bpm = bpm.context("Type a tempo from 20 to 666, such as 124.5")?;
        self.tempo_set(None, at, bpm)
    }
    /// Ask for a meter: the one in force at a frame, or a new one from its bar
    /// on.
    pub(super) fn meter_ask(&mut self, at: u64, new: bool) -> Result<()> {
        self.tempo_still()?;
        let s = self.time_base();
        let map = s.sections();
        let now = tempo::at(&map, at).signature();
        let bar = tempo::last_line(&map, at, Section::measure);
        let number = tempo::at(&map, bar).count(bar).0;
        let title = match new {
            true => told!("Meter from bar {number}", number),
            false => say("Meter").into(),
        };
        let note = "Such as 7/8. From 1 to 32 beats of 1, 2, 4, 8, 16 or 32";
        self.enter(What::Meter(at, new), &title, now, note);
        Ok(())
    }
    pub(super) fn meter_typed(&mut self, at: u64, new: bool, text: &str) -> Result<()> {
        let now = self.time_base().section(at).under;
        let (over, under) = signature(text, now)
            .context("Type a meter such as 7/8, with 1 to 32 beats of 1, 2, 4, 8, 16 or 32")?;
        self.meter_set(None, at, new, over, under)
    }
    fn meter_set(
        &mut self,
        step: Option<Step>,
        at: u64,
        new: bool,
        over: u8,
        under: u8,
    ) -> Result<()> {
        let b = tempo::snapped(&self.time_base().sections(), at as i64);
        self.tempo_edit(step, "Meter", |s| match new {
            true => s.add_meter(at, over, under).map(|_| ()),
            false => s.set_meter(at, over, under).map(|_| ()),
        })?;
        let now = self.time_base();
        let map = now.sections();
        let from = &now.meters()[now.meter_at(tempo::frame(&map, b))];
        let frame = tempo::frame(&map, tempo::beat_of(from.at));
        let bar = tempo::at(&map, frame).bar;
        self.tempo_says(told!("{over}/{under} from bar {bar}", over, under, bar));
        Ok(())
    }
    /// The meter of the section at the playhead, in more beats or shorter ones.
    pub(super) fn section_step(&mut self, more: i32, shorter: i32) -> Result<()> {
        let at = self.cursor;
        let s = self.time_base().section(at);
        let over = (i32::from(s.meter) + more).clamp(1, 32) as u8;
        let under = Self::unit_step(s.under, shorter);
        self.tempo_edit(Some(Step::Meter), "Meter", |s| {
            s.section_meter(at, over, under).map(|_| ())
        })?;
        self.tempo_says(told!("{over}/{under} from the start of this section", over, under));
        Ok(())
    }
    fn unit_step(under: u8, by: i32) -> u8 {
        let all = tempo::UNDER;
        let i = all.iter().position(|u| *u == under).unwrap_or(2) as i32;
        all[(i + by).clamp(0, all.len() as i32 - 1) as usize]
    }
    /// More or fewer beats in the bars at a frame.
    pub fn meter_step(&mut self, at: u64, by: i32) -> Result<()> {
        let s = self.time_base();
        let m = s.meters()[s.meter_at(at)];
        let over = (i32::from(m.over) + by).clamp(1, 32) as u8;
        self.meter_set(Some(Step::Meter), at, false, over, m.under)
    }
    /// The next shorter or longer note value of a beat.
    pub fn meter_unit(&mut self, at: u64, by: i32) -> Result<()> {
        let s = self.time_base();
        let m = s.meters()[s.meter_at(at)];
        let under = Self::unit_step(m.under, by);
        self.meter_set(Some(Step::Meter), at, false, m.over, under)
    }
    /// Move the meter change that is in force at a frame by bars of the one
    /// before it.
    pub fn meter_move(&mut self, at: u64, by: i64) -> Result<()> {
        let s = self.time_base();
        let (i, meters) = (s.meter_at(at), s.meters());
        ensure!(i > 0, "The meter at the start stays there");
        let bar = f64::from(meters[i - 1].over) * 4. / f64::from(meters[i - 1].under);
        let to = tempo::beat_of(meters[i].at) + bar * by as f64;
        let to = tempo::frame(&s.sections(), to.max(0.));
        self.meter_to(i, to)
    }
    fn meter_to(&mut self, i: usize, frame: u64) -> Result<()> {
        let s = self.time_base();
        let to = s.meter_place(i, frame)?;
        ensure!(s.meters()[i].at != to, "There is no other bar line for it");
        self.tempo_edit(Some(Step::Meter), "Move meter", |s| {
            s.move_meter(i, to).map(|_| ())
        })?;
        let s = self.time_base();
        let m = s.meters()[i];
        let bar = s
            .section(tempo::frame(&s.sections(), tempo::beat_of(m.at)))
            .bar;
        self.tempo_says(told!("{over}/{under} from bar {bar}", over = m.over, under = m.under, bar));
        Ok(())
    }
    pub fn meter_remove(&mut self, at: u64) -> Result<()> {
        self.tempo_edit(None, "Remove meter", |s| s.remove_meter(at).map(|_| ()))?;
        self.tempo_says(say("Meter change removed").into());
        Ok(())
    }
    /// A point at the playhead, on the curve.
    pub fn tempo_point(&mut self) -> Result<()> {
        self.tempo_free()?;
        let at = self.cursor;
        self.tempo_edit(None, "Add tempo point", |s| s.add_point(at).map(|_| ()))?;
        let bpm = self.time_base().bpm_at(at);
        self.envelope_song();
        self.envelope.selected = vec![at];
        self.tempo_says(told!("{bpm} BPM from here on", bpm));
        Ok(())
    }
    pub fn tempo_remove(&mut self) -> Result<()> {
        self.tempo_free()?;
        let at = self.cursor;
        self.tempo_edit(None, "Remove tempo point", |s| {
            s.remove_point(at).map(|_| ())
        })?;
        self.tempo_says(say("Tempo point removed").into());
        Ok(())
    }
    /// Move to the next tempo in a line, or jump there.
    pub fn tempo_ramp(&mut self) -> Result<()> {
        self.tempo_free()?;
        let at = self.cursor;
        let s = self.time_base();
        let ramp = !s.points()[s.point_at(at)].ramp;
        self.tempo_edit(None, "Tempo ramp", |s| s.set_ramp(at, ramp).map(|_| ()))?;
        self.tempo_says(match ramp {
            true => say("The tempo moves smoothly to the next point").into(),
            false => say("The tempo stands still until the next point").into(),
        });
        Ok(())
    }
    /// Begin a section at the playhead: a tempo point and a meter that can be
    /// changed without what comes before.
    pub(super) fn section_add(&mut self) -> Result<()> {
        self.tempo_free()?;
        let at = self.cursor;
        self.tempo_edit(None, "Add section", |s| s.add_section(at))?;
        self.tempo_says(say("A section begins here").into());
        Ok(())
    }
    /// Take the changes of tempo and meter away that began the one here.
    pub(super) fn section_remove(&mut self) -> Result<()> {
        self.tempo_free()?;
        let at = self.cursor;
        self.tempo_edit(None, "Remove section", |s| s.remove_section(at))?;
        self.tempo_says(say("The section before goes on").into());
        Ok(())
    }
    /// To the next change of tempo or meter, or the one before.
    pub fn tempo_step(&mut self, by: i32) -> Result<()> {
        self.tempo_still()?;
        let map = self.now.session.sections();
        let mut all = map.iter().map(|s| s.frame);
        let at = match by > 0 {
            true => all.find(|f| *f > self.cursor),
            false => all.rfind(|f| *f < self.cursor),
        };
        let at = at.context(match by > 0 {
            true => NO_LATER,
            false => NO_EARLIER,
        })?;
        let on = self.play.is_some();
        self.pause()?;
        self.cursor = at;
        if at < self.start || at >= self.start + self.span {
            self.start = at.saturating_sub(self.span / 2);
        }
        if on {
            self.start_playing()?;
        }
        let s = self.now.session.section(at);
        self.status = said!("Bar {count}   •   {words}", count = s.count(at).0, words = s.words());
        Ok(())
    }
    pub fn tempo_lane_toggle(&mut self) -> Result<()> {
        let on = !self.tempo.shown;
        self.strand_mark("Tempo lane", |s| {
            s.strands.tempo = Some(on);
            Some(())
        })?;
        self.status = match on {
            true => "Tempo and meter shown below the ruler",
            _ => "Tempo and meter hidden. They still count",
        }
        .into();
        Ok(())
    }
    /// The curve on the automation page, with all of its keys.
    pub fn tempo_page(&mut self) -> Result<()> {
        self.automate(Owner::PROJECT, Param::Tempo)
    }

    // ------------------------------------------------------------- the curve

    /// The automation page and its keys mean the tempo from now on.
    pub(super) fn envelope_song(&mut self) {
        if !self.on_tempo() {
            self.finish_write();
            self.envelope.mode = 0;
            self.envelope.selected.clear();
        }
        self.envelope.bus = Some(0);
        self.envelope.param = Param::Tempo;
    }
    /// Take over other points for the curve, as they are placed on the time that
    /// is on show.
    pub(super) fn tempo_curve(&mut self, key: Option<Key>, points: &[Point]) -> Result<bool> {
        self.tempo_free()?;
        let old = self.time_base().clone();
        if auto::points(&old, Owner::PROJECT, &Param::Tempo).as_deref() == Some(points) {
            return Ok(false);
        }
        let next = song::mapped(&old, points);
        let meters = old.meters();
        self.tempo_edit(key.map(Step::Curve), "Tempo curve", |s| {
            s.retime(&next, &meters).map(|_| ())
        })?;
        self.tempo.edited = Some(Moved::between(&old, self.time_base()));
        Ok(true)
    }
    /// Points that are being dragged. They are stored on letting go.
    pub(super) fn tempo_draft(&mut self, points: Vec<Point>) {
        self.tempo.draft = Some(points);
    }
    /// The pointer let go of the curve.
    pub(super) fn tempo_drop(&mut self) -> Result<()> {
        let Some(points) = self.tempo.draft.take() else {
            return Ok(());
        };
        let chosen = self.envelope.selected.clone();
        self.tempo_curve(None, &points)?;
        self.tempo_pick(chosen);
        Ok(())
    }
    /// Select points at places from before the last edit.
    pub(super) fn tempo_pick(&mut self, times: Vec<u64>) {
        let edited = self.tempo.edited.take();
        let all = self.tempo_points();
        let near = |t: u64| {
            let t = edited.as_ref().map_or(t, |m| m.to(t));
            let p = all.iter().min_by_key(|p| p.at.abs_diff(t))?;
            (p.at.abs_diff(t) <= 2).then_some(p.at)
        };
        let mut times: Vec<u64> = times.into_iter().filter_map(near).collect();
        times.sort_unstable();
        times.dedup();
        self.envelope.selected = times;
    }
    /// Points moved by a pointer, `up` in values of the parameter and `dt` in
    /// time. Whole beats per minute, or hundredths with Ctrl.
    pub(super) fn tempo_dragged(
        &self,
        all: &[Point],
        chosen: &[u64],
        held: Point,
        (dt, up): (i64, f32),
    ) -> Vec<Point> {
        let from = song::plain(held.value);
        // Beyond the edge of the graph it goes on.
        let to = (f64::from(held.value + up)).clamp(0., 1.) as f32;
        let by = song::plain(to) - from;
        let by = match self.midi.roll.mods.ctrl {
            true => (by * FINE * 100.).round() / 100.,
            false => (from + by).round() - from,
        };
        let by = if up == 0. { 0. } else { by };
        // The tempo at the start has nowhere to go.
        let dt = if chosen.contains(&0) { 0 } else { dt };
        let mut out: Vec<Point> = vec![];
        let picked = |p: &&Point| chosen.contains(&p.at);
        let moved: Vec<Point> = (all.iter().filter(picked))
            .map(|p| Point {
                at: match p.at {
                    0 => 0,
                    at => (at as i64 + dt).clamp(1, MAX_FRAMES as i64) as u64,
                },
                value: match by == 0. {
                    true => p.value,
                    false => song::norm((song::plain(p.value) + by).clamp(20., 666.)),
                },
                ..*p
            })
            .collect();
        let taken = |at: u64| moved.iter().any(|p| p.at == at);
        out.extend(all.iter().filter(|p| !picked(p) && !taken(p.at)).copied());
        out.extend(moved.iter().copied());
        out.sort_by_key(|p| p.at);
        out
    }
    /// Raise points by beats per minute.
    pub(super) fn tempo_raised(&self, all: &[Point], chosen: &[u64], by: f64) -> Vec<Point> {
        let mut out = all.to_vec();
        for p in out.iter_mut().filter(|p| chosen.contains(&p.at)) {
            let to = ((song::plain(p.value) + by) * 100.).round() / 100.;
            p.value = song::norm(to.clamp(20., 666.));
        }
        out
    }

    // --------------------------------------------------------------- pointer

    pub(super) fn tempo_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Graph => {
                if self.strand_on_tempo(x, y)? {
                    return Ok(());
                }
                self.envelope_song();
                self.curve_press(hit, x, y, false)
            }
            Part::Strip if self.wave.twice() => {
                self.wave_clicks(1);
                let at = self.tempo_bar(hit, x);
                self.meter_ask(at, true)
            }
            Part::Strip => {
                self.status = say("Double-click adds a meter change at this bar").into();
                Ok(())
            }
            Part::Head => self.tempo_page(),
            Part::Signature => self.meter_ask(self.cursor, false),
            Part::Speed | Part::Meter(_) => {
                self.drag = Some(Drag {
                    hit,
                    x,
                    y,
                    base: self.now.clone(),
                    changed: false,
                });
                Ok(())
            }
        }
    }
    /// The bar line closest to the pointer.
    fn tempo_bar(&self, hit: Hit, x: f32) -> u64 {
        let t = ((x - hit.x) / hit.w.max(1.)).clamp(0., 1.) as f64;
        let at = (self.start as f64 + self.span as f64 * t) as u64;
        tempo::nearest_line(&self.now.session.sections(), at, Section::measure)
    }
    pub(super) fn tempo_secondary(
        &mut self,
        part: Part,
        hit: Hit,
        x: f32,
        y: f32,
        d: i32,
    ) -> Result<()> {
        match part {
            Part::Graph if d < 0 => {
                self.envelope_song();
                self.curve_press(hit, x, y, true)
            }
            Part::Meter(i) => {
                let at = self.tempo.meters.get(i as usize).map(|m| m.0);
                self.meter_remove(at.context("This meter is gone")?)
            }
            Part::Speed => self.tempo_ask(),
            Part::Signature => self.meter_ask(self.cursor, true),
            Part::Head => self.tempo_lane_toggle(),
            _ => Ok(()),
        }
    }
    /// A meter is held. It goes along the bar lines of the one before it.
    fn meter_motion(&mut self, i: usize, x: f32) {
        let Some(d) = &self.drag else { return };
        if !d.changed && (x - d.x).abs() < 4. {
            return;
        }
        let strip = |h: &&Hit| h.action == Action::Tempo(Part::Strip);
        let Some(strip) = self.hits.iter().find(strip).copied() else {
            return;
        };
        let t = f64::from((x - strip.x) / strip.w.max(1.)).clamp(0., 1.);
        let at = (self.start as f64 + self.span as f64 * t) as u64;
        let s = self.time_base();
        match s.meter_place(i, at) {
            Ok(to) => {
                let to = tempo::frame(&s.sections(), tempo::beat_of(to));
                self.tempo.held = Some((i, to));
                self.status = say("Let go to begin the meter at this bar").into();
            }
            Err(e) => self.status = said!("{e:#}", e),
        }
        self.drag.as_mut().unwrap().changed = true;
    }
    /// The tempo in the transport is held, or a meter in the lane. True if so.
    pub(super) fn tempo_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(d) = &self.drag else { return false };
        if let Action::Tempo(Part::Meter(i)) = d.hit.action {
            self.meter_motion(i.into(), x);
            return true;
        }
        if d.hit.action != Action::Tempo(Part::Speed) {
            return false;
        }
        let up = f64::from(d.y - y);
        if (!d.changed && up.abs() < 2.) || self.tempo_led() {
            return true;
        }
        let s = &d.base.session;
        let from = s.points()[s.point_at(self.cursor)].bpm.f64();
        let to = match self.midi.roll.mods.ctrl {
            true => from + (up * DRAG * FINE * 100.).round() / 100.,
            false => from + (up * DRAG).round(),
        };
        let to = Bpm::near(to.clamp(Bpm::MIN.f64(), Bpm::MAX.f64()));
        self.tempo.speed = Some(to);
        self.status = said!("{to} BPM   •   Ctrl moves by hundredths", to);
        self.drag.as_mut().unwrap().changed = true;
        true
    }
    pub(super) fn tempo_release(&mut self, d: Drag) -> Result<()> {
        if let Action::Tempo(Part::Meter(i)) = d.hit.action {
            let at = self.tempo.meters.get(usize::from(i)).map(|m| m.0);
            let at = at.context("This meter is gone")?;
            return match (d.changed, self.tempo.held.take()) {
                (false, _) => self.meter_ask(at, false),
                (_, Some((i, to))) => {
                    let s = self.time_base();
                    if s.meter_place(i, to)? == s.meters()[i].at {
                        return Ok(());
                    }
                    self.meter_to(i, to)
                }
                _ => Ok(()),
            };
        }
        match (d.changed, self.tempo.speed.take()) {
            (true, Some(bpm)) => self.tempo_set(None, self.cursor, bpm),
            (true, None) => Ok(()),
            _ => {
                self.tempo_free()?;
                self.tap_tempo()
            }
        }
    }
    /// The wheel over a tempo or a meter. False if it is over neither.
    pub(super) fn tempo_wheel(&mut self, x: f32, y: f32, up: f32) -> Result<bool> {
        let Some(Action::Tempo(part)) = self.hit(x, y).map(|h| h.action) else {
            return Ok(false);
        };
        let by = if up > 0. { 1 } else { -1 };
        let small = self.midi.roll.mods.ctrl;
        match part {
            _ if up == 0. => {}
            Part::Speed => self.tempo_nudge(f64::from(by) * if small { 0.01 } else { 1. })?,
            Part::Signature => self.meter_step(self.cursor, by)?,
            Part::Meter(i) => {
                if let Some(m) = self.tempo.meters.get(i as usize) {
                    self.meter_step(m.0, by)?;
                }
            }
            Part::Graph | Part::Strip => return Ok(false),
            Part::Head => {}
        }
        Ok(true)
    }
}
pub(super) const FOLLOWING: &str = "The external clock sets the tempo. Turn off Clock in first";

#[cfg(test)]
#[path = "tempo_tests.rs"]
mod tests;
