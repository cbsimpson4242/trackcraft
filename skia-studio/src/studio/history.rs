// SPDX-License-Identifier: GPL-3.0-or-later
//! Undo history. Every step keeps a whole state of the project, but steps next
//! to each other share the tracks that did not change, so a long history of a
//! large project costs little more than the edits themselves. Each step also
//! carries a few words about its change, found by comparing the two states.
use super::*;
use session::{folders::Row, Clip as Region, Track};
use std::{collections::VecDeque, sync::Arc};

/// Most steps back.
pub(super) const HISTORY: usize = 1000;
/// Steps that are kept whatever they weigh.
const LEAST: usize = 32;
/// Rough bytes of edit lists, and of audio, that older steps may hold on to.
const MOST_DATA: u64 = 256 << 20;
const MOST_AUDIO: u64 = 8 << 30;

struct Step {
    /// The project without its tracks.
    rest: Session,
    tracks: Vec<Arc<Track>>,
    track: usize,
    clip: usize,
    chosen: Vec<usize>,
    id: u64,
    label: String,
    data: u64,
    audio: u64,
}
#[derive(Default)]
pub(super) struct History {
    steps: VecDeque<Step>,
    data: u64,
    audio: u64,
}

fn same(a: &Track, b: &Track) -> bool {
    a.same_audio(b)
        && a.bank.len() == b.bank.len()
        && a.bank.iter().zip(&b.bank).all(|(x, y)| Arc::ptr_eq(x, y))
        && a.lane == b.lane
}
fn weigh(t: &Track) -> u64 {
    let l = &t.lane;
    let slots = l.slots.iter().flatten().flatten();
    let points = |c: &Region| c.curves.iter().map(|c| c.points.len()).sum::<usize>();
    let clips = l.clips.iter().chain(slots);
    // Events weigh as much as the clips they would be.
    let clips = clips.flat_map(|c| [c].into_iter().chain(c.events().unwrap_or(&[])));
    let clips: usize = clips
        .map(|c| std::mem::size_of::<Region>() + points(c) * 16)
        .sum();
    let swept = session::launcher::sweeps::curves(&l.sweeps);
    let curves = l.curves.iter().chain(swept);
    let curves: usize = curves.map(|c| c.points.len()).sum();
    let notes = l.sequence.as_ref().map_or(0, |s| s.notes.len());
    // Settings and names of a node or a sound device, roughly.
    let devices = (l.modular.nodes.len() + l.sound.len()) * 256;
    let hosted = l.hosted().iter().map(|x| x.2.params().len()).sum::<usize>() * 160;
    (devices
        + hosted
        + std::mem::size_of::<Track>()
        + clips
        + (curves + l.automation.len()) * 16
        + notes * 48) as u64
}

impl History {
    pub fn len(&self) -> usize {
        self.steps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn labels(&self) -> impl DoubleEndedIterator<Item = &str> + ExactSizeIterator {
        self.steps.iter().map(|s| s.label.as_str())
    }
    pub fn push(&mut self, r: Revision, label: String) {
        let mut r = r;
        let tracks = std::mem::take(&mut r.session.tracks);
        let last = self.steps.back().map_or(&[][..], |s| &s.tracks);
        // Tracks mostly stay where they are, or all move by the same amount.
        let mut shift = 0i64;
        let (mut data, mut audio) = (0, 0);
        let packed = tracks
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let near = [shift, shift - 1, shift + 1, 0];
                let found = near.iter().find_map(|d| {
                    let old = last.get(usize::try_from(i as i64 + d).ok()?)?;
                    same(old, &t).then_some((*d, old))
                });
                if let Some((d, old)) = found {
                    shift = d;
                    return old.clone();
                }
                data += weigh(&t);
                if !last.iter().any(|x| Arc::ptr_eq(&x.media, &t.media)) {
                    audio += t.media.frames * 8;
                }
                if let Some(own) = &t.tape {
                    let same = |x: &Arc<Track>| x.tape.as_ref().is_some_and(|x| Arc::ptr_eq(x, own));
                    if !last.iter().any(same) {
                        audio += own.frames * 8;
                    }
                }
                Arc::new(t)
            })
            .collect();
        self.steps.push_back(Step {
            rest: r.session,
            tracks: packed,
            track: r.track,
            clip: r.clip,
            chosen: r.chosen,
            id: r.id,
            label,
            data,
            audio,
        });
        self.data += data;
        self.audio += audio;
        while self.steps.len() > HISTORY
            || self.steps.len() > LEAST && (self.data > MOST_DATA || self.audio > MOST_AUDIO)
        {
            if let Some(s) = self.steps.pop_front() {
                self.data -= s.data;
                self.audio -= s.audio;
            }
        }
    }
    fn unpack(s: &Step) -> Revision {
        let mut session = s.rest.clone();
        session.tracks = s.tracks.iter().map(|t| Track::clone(t)).collect();
        Revision {
            session,
            track: s.track,
            clip: s.clip,
            chosen: s.chosen.clone(),
            id: s.id,
        }
    }
    pub fn last(&self) -> Option<Revision> {
        self.steps.back().map(Self::unpack)
    }
    /// Go `count` steps from this list to the other one, and return the state
    /// that is reached. Steps between are handed over as they are.
    fn hand_over(&mut self, to: &mut Self, now: Revision, count: usize) -> (Revision, String) {
        let mut label = String::new();
        let mut now = Some(now);
        let mut at: Option<Step> = None;
        for _ in 0..count.min(self.steps.len()) {
            let mut s = self.steps.pop_back().unwrap();
            self.data -= s.data;
            self.audio -= s.audio;
            // The words belong to the change, which now lies on the other side.
            label = std::mem::take(&mut s.label);
            match (now.take(), at.take()) {
                (Some(now), _) => to.push(now, label.clone()),
                (None, Some(mut old)) => {
                    old.label = label.clone();
                    to.data += old.data;
                    to.audio += old.audio;
                    to.steps.push_back(old);
                }
                _ => {}
            }
            at = Some(s);
        }
        (Self::unpack(&at.expect("a step")), label)
    }
    /// The last state, and what was done after it.
    pub fn take(&mut self) -> Option<(Revision, String)> {
        let s = self.steps.pop_back()?;
        self.data -= s.data;
        self.audio -= s.audio;
        Some((Self::unpack(&s), s.label))
    }
    pub fn pop(&mut self) -> Option<Revision> {
        self.take().map(|s| s.0)
    }
    /// Let go of decoded audio.
    pub fn rest(&self) {
        let tracks = self.steps.iter().flat_map(|s| &s.tracks);
        tracks.for_each(|t| t.rest());
    }
    /// Rough bytes held for edits, as bounded above.
    #[cfg(test)]
    pub fn data(&self) -> u64 {
        self.data
    }
}

/// What changed between two states, in a few words.
pub(super) fn describe(a: &Session, b: &Session) -> String {
    // The first edit of an old project also gives its notes to clips. That is
    // not what the step is about.
    let phrased = |s: &Session| {
        let mut all = s.tracks.iter().filter_map(|t| t.lane.sequence.as_ref());
        all.any(|q| !q.phrases.is_empty())
    };
    let own = (phrased(b) && !phrased(a)).then(|| a.phrased().ok());
    let a = own.as_ref().and_then(Option::as_ref).unwrap_or(a);
    let (x, y) = (a.tracks.len(), b.tracks.len());
    if x != y {
        // The first place where the two lists part.
        let at = (0..x.min(y)).find(|&i| !a.tracks[i].same_audio(&b.tracks[i]));
        let at = at.unwrap_or(x.min(y));
        let s = if y > x { b } else { a };
        let name = &s.tracks[at.min(s.tracks.len() - 1)].lane.name;
        return match (y > x, x.abs_diff(y)) {
            (true, 1) => told!("Add track {name}", name),
            (true, n) => told!("Add tracks: {n}", n),
            (false, 1) => told!("Remove track {name}", name),
            (false, n) => told!("Remove tracks: {n}", n),
        };
    }
    if a.folders != b.folders {
        return match (a.folders.len(), b.folders.len()) {
            (m, n) if m < n => say("Add folder").into(),
            (m, n) if m > n => say("Remove folder").into(),
            _ => say("Change folder").into(),
        };
    }
    let changed: Vec<usize> = (0..x)
        .filter(|&i| !same(&a.tracks[i], &b.tracks[i]))
        .collect();
    let moved = |i: &usize| {
        let t = &b.tracks[*i];
        a.tracks.iter().any(|o| {
            o.same_audio(t)
                && o.lane.name == t.lane.name
                && o.lane.clips == t.lane.clips
        }) && !a.tracks[*i].same_audio(t)
    };
    if changed.len() > 1 && changed.iter().all(moved) {
        return say("Reorder tracks").into();
    }
    let kinds: Vec<&str> = changed
        .iter()
        .map(|&i| kind(&a.tracks[i], &b.tracks[i]))
        .collect();
    if let Some(first) = kinds.first() {
        let all = kinds.iter().all(|k| k == first);
        return match changed.len() {
            1 => told!("{first}, {name}", first, name = b.tracks[changed[0]].lane.name),
            n if all => told!("{first} on {n} tracks", first, n),
            n => told!("Edit {n} tracks", n),
        };
    }
    if a.bpm != b.bpm {
        return told!("Tempo to {bpm:.2}", bpm = b.bpm).replace(".00", "").replace(",00", "");
    }
    for (is, words) in [
        (!a.time_same(b), "Tempo and meter"),
        (a.cues.len() < b.cues.len(), "Add marker"),
        (a.cues.len() > b.cues.len(), "Remove marker"),
        (a.cues != b.cues, "Change marker"),
        (a.master != b.master, "Master volume"),
        (
            a.bus_gain != b.bus_gain || a.extra_groups != b.extra_groups,
            "Group gain",
        ),
        (a.routing != b.routing, "Buses"),
        (
            a.launcher != b.launcher || a.quantum != b.quantum,
            "Scenes and launching",
        ),
        (a.play != b.play, "Groove"),
        (a.info != b.info, "Project notes"),
        (a.mappings != b.mappings, "Controller mappings"),
        (a.globals != b.globals, "Project knobs"),
    ] {
        if is {
            return say(words).into();
        }
    }
    say("Change").into()
}
fn kind(a: &Track, b: &Track) -> &'static str {
    let (l, m) = (&a.lane, &b.lane);
    if l.clips != m.clips {
        let count = l.clips.len().cmp(&m.clips.len());
        let pairs = || l.clips.iter().zip(&m.clips);
        let differ = |f: fn(&Region, &Region) -> bool| pairs().any(|(x, y)| f(x, y));
        return match count {
            std::cmp::Ordering::Less => "Add clips",
            std::cmp::Ordering::Greater => "Remove clips",
            _ if l.is_blank() != m.is_blank() => "Edit clips",
            _ if differ(|x, y| x.events() != y.events()) => "Edit events",
            _ if differ(|x, y| x.elastic != y.elastic) => "Stretch clip",
            _ if differ(|x, y| (x.len, x.offset) != (y.len, y.offset)) => "Trim clip",
            _ if differ(|x, y| x.start != y.start) => "Move clip",
            _ if differ(|x, y| (x.fade_in, x.fade_out) != (y.fade_in, y.fade_out)) => "Fade clip",
            _ if differ(|x, y| x.level != y.level) => "Clip level",
            _ if differ(|x, y| x.curves != y.curves) => "Clip automation",
            _ if differ(|x, y| x.silent != y.silent) => "Mute clip",
            _ => "Clip settings",
        };
    }
    let checks = [
        (l.name != m.name, "Rename track"),
        (l.volume != m.volume, "Volume"),
        (l.pan != m.pan, "Pan"),
        (l.mute != m.mute, "Mute"),
        (l.solo != m.solo, "Solo"),
        (l.chain != m.chain, "Devices"),
        (l.sound != m.sound, "Sound"),
        (l.modular != m.modular, "Modular patch"),
        (l.rig != m.rig, "Instrument container"),
        (l.plugin != m.plugin || l.bypass != m.bypass, "Plug-in"),
        (l.players != m.players, "Note effects"),
        (l.routing != m.routing, "Routing"),
        (l.midi != m.midi, "MIDI connections"),
        (
            l.automation != m.automation || l.pan_curve != m.pan_curve || l.curves != m.curves,
            "Automation",
        ),
        (l.look.color != m.look.color, "Track color"),
        (l.look != m.look, "Track height"),
        (
            l.slots != m.slots || l.sweeps != m.sweeps,
            "Launcher slots",
        ),
        (
            l.sequence.as_ref().map(|s| &s.patch) != m.sequence.as_ref().map(|s| &s.patch),
            "Instrument",
        ),
        (l.sequence != m.sequence || l.notes != m.notes, "Edit notes"),
        (
            l.group != m.group || l.bus != m.bus || l.duck != m.duck,
            "Group",
        ),
        (!a.same_audio(b), "Edit audio"),
    ];
    let found = checks.iter().find(|c| c.0);
    found.map_or("Track settings", |c| c.1)
}

impl Studio {
    /// Steps of the history, oldest first, and the one the project is at.
    pub fn history(&self) -> (Vec<String>, usize) {
        let back = self.undo.labels().map(String::from);
        let ahead = self.redo.labels().rev().map(String::from);
        let mut all = vec![say("Start of history").to_string()];
        all.extend(back.chain(ahead));
        (all, self.undo.len())
    }
    /// Go to a step, numbered as in `history`.
    pub fn history_jump(&mut self, step: usize) -> Result<()> {
        let count = self.undo.len() + self.redo.len();
        ensure!(step <= count, "This step is no longer there");
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        self.finish_write();
        self.envelope.mode = 0;
        self.wave_cancel();
        if step == self.undo.len() {
            return Ok(());
        }
        let back = self.undo.len() > step;
        self.step_history(back, self.undo.len().abs_diff(step));
        self.settle_history()?;
        let (all, at) = self.history();
        self.status = said!("Step {at} of {count}   •   {what}", at, count, what = all[at]);
        Ok(())
    }
    /// Steps through the history, without telling anyone yet. Returns what the
    /// last of them did.
    pub(super) fn step_history(&mut self, back: bool, count: usize) -> Option<String> {
        let (from, to) = match back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        if from.is_empty() || count == 0 {
            return None;
        }
        let old = self.now.clone();
        let shown = old.session.seat_of(self.hosted.uid);
        let (mut r, label) = from.hand_over(to, old.clone(), count);
        // Folding is a view, not an edit, and stays as it is.
        for f in &mut r.session.folders {
            if let Some(now) = old.session.folder(f.id) {
                f.folded = now.folded;
            }
        }
        self.now = r;
        // Another plug-in may be in the place that the page shows, such as the
        // same one in its other format. The page goes on with that place.
        let s = &self.now.session;
        if let (Some(seat), None) = (shown, s.seat_of(self.hosted.uid)) {
            self.hosted.uid = s.plugin(seat).map_or(0, |p| p.uid());
        }
        self.arrange_follow(&old.session);
        Some(label)
    }
    pub(super) fn settle_history(&mut self) -> Result<()> {
        self.tidy();
        self.events_recall();
        self.reveal_row(Row::Track(self.now.track));
        self.rebuild()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_history_shares_what_did_not_change() -> Result<()> {
        let mut a = Studio::new(None)?;
        for t in 0..250 {
            let mut t = a.now.session.tracks[t % 6].clone();
            t.lane.name = "Copy".into();
            a.now.session.tracks.push(t);
        }
        let one: u64 = a.now.session.tracks.iter().map(weigh).sum();
        for i in 0..HISTORY + 20 {
            let base = a.now.clone();
            a.now.session.tracks[i % 256].lane.volume = i as f64 / 2000.;
            a.commit(base);
        }
        assert_eq!(a.undo.len(), HISTORY);
        // A thousand whole copies would take four hundred times as much.
        assert!(a.undo.data() < one * 6, "{} {one}", a.undo.data());
        let shared = |a: &History, k: usize| {
            let (x, y) = (&a.steps[k].tracks, &a.steps[k + 1].tracks);
            x.iter().zip(y).filter(|(x, y)| Arc::ptr_eq(x, y)).count()
        };
        assert!(shared(&a.undo, 500) >= 255);
        // All the way back and ahead again.
        let last = a.now.session.tracks.clone();
        a.history_jump(0)?;
        assert_eq!((a.undo.len(), a.redo.len()), (0, HISTORY));
        a.history_jump(HISTORY)?;
        assert!(a
            .now
            .session
            .tracks
            .iter()
            .zip(&last)
            .all(|(x, y)| same(x, y)));
        Ok(())
    }
    #[test]
    fn steps_have_names_and_jumps_go_both_ways() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Mute(1))?;
        a.cursor = 48_000;
        a.action(Split)?;
        a.change(|s, _, _| {
            s.bpm = 97.into();
            Ok(())
        })?;
        a.action(Solo(2))?;
        let (all, at) = a.history();
        assert_eq!(at, 4);
        assert_eq!(
            all,
            [
                "Start of history",
                "Mute, Deep Kick",
                "Add clips, Prism Arp",
                "Tempo to 97",
                "Solo, Sub Bass"
            ]
        );
        let id = a.now.id;
        a.history_jump(1)?;
        assert!(a.now.session.tracks[1].lane.mute && a.now.session.bpm == 120);
        assert!(!a.now.session.tracks[2].lane.solo);
        // The list stays whole, so the way ahead is open.
        assert_eq!(a.history().0, all);
        a.history_jump(3)?;
        assert_eq!(
            (a.now.session.bpm, a.undo.len(), a.redo.len()),
            (97.into(), 3, 1)
        );
        a.action(Redo)?;
        assert_eq!(a.now.id, id);
        a.history_jump(0)?;
        assert!(!a.dirty());
        assert!(a.history_jump(9).is_err());
        // An edit from here forgets the steps ahead.
        a.action(Mute(0))?;
        assert_eq!(a.history().0, ["Start of history", "Mute, Prism Arp"]);
        Ok(())
    }
}
