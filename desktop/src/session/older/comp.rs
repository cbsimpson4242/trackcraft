// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes that lie on tracks of their own, with one number for all of them. What
//! was not chosen is silenced. They become one track, whose clips have the takes
//! and the same comp of them.
//!
//! That sounds the same only where every track of a group does the same to its
//! sound, and nothing in it minds which track the sound comes from. Elsewhere
//! the tracks stay as they are.
use super::*;
use crate::audio::routing::Key;
use crate::session::{
    control::strips::Whose,
    events::{List, Reel, Tag, LEAD},
    takes::{Input, Region, Take, Takes, MAX_REGIONS, MAX_TAKES},
};

pub(super) fn uses(s: &Session, i: usize) -> bool {
    s.tracks[i].lane.comp_group != 0
}
/// Stretches of a track that are silenced, as far as a group chose them.
pub(super) fn chosen(l: &Lane) -> (u8, Vec<(u64, u64)>) {
    let mut out: Vec<(u64, u64)> = vec![];
    if l.comp_group != 0 {
        for c in l.clips.iter().filter(|c| c.silent && !c.is_blank()) {
            match out.last_mut() {
                Some(last) if last.1 == c.start => last.1 = c.end(),
                _ => out.push((c.start, c.end())),
            }
        }
    }
    (l.comp_group, out)
}

/// What is left of a track without its clips and what it is called.
fn strip(t: &Track) -> Lane {
    let mut l = t.lane.clone();
    l.clips.clear();
    (l.name, l.comment) = Default::default();
    (l.look, l.record) = Default::default();
    (l.comp_group, l.has_appended_audio, l.routing.id) = (0, false, 0);
    l
}
/// A clip that is nothing but a stretch of audio with its edges and level.
fn plain(c: &Clip) -> bool {
    let bare = Clip {
        start: c.start,
        offset: c.offset,
        len: c.len,
        fade_in: c.fade_in,
        fade_out: c.fade_out,
        silent: c.silent,
        level: c.level.clone(),
        ..Clip::default()
    };
    let mut c = c.clone();
    c.set_cue(|q| (q.name, q.color) = Default::default());
    c == bare
}

/// Why a group cannot be one track.
fn refusal(s: &Session, all: &[usize]) -> Option<String> {
    let lane = |i: usize| &s.tracks[i].lane;
    let name = |i: usize| lane(i).name.clone();
    let first = strip(&s.tracks[all[0]]);
    for &i in all {
        let l = lane(i);
        if s.tracks[i].takes_notes() {
            return Some(told!("{name} has notes, which an instrument of its own plays", name = name(i)));
        }
        if strip(&s.tracks[i]) != first {
            return Some(told!("{first} and {second} are not mixed alike", first = name(all[0]), second = name(i)));
        }
        let still = l.sound.is_empty()
            && !l.modular.enabled
            && l.plugin.is_none()
            && l.players.is_empty()
            && l.feed.is_none()
            && l.rig.is_none()
            && l.chain.is_empty()
            && l.fx == Fx::Dry
            && l.routing.dynamics.key == Key::None
            && l.modulation.is_empty();
        if !still {
            return Some(told!("{name} has effects, which would hear all takes in a row", name = name(i)));
        }
        if l.slots.iter().flatten().flatten().next().is_some() || !l.sweeps.is_empty() {
            return Some(told!("{name} has clips in the launcher", name = name(i)));
        }
        let id = l.routing.id;
        let heard = id != 0
            && (s.listeners().iter().any(|x| x.tap.key == Key::Track(id))
                || s.tracks.iter().any(|t| t.lane.record.input == Input::Track(id)));
        if heard {
            return Some(told!("something listens to {name}", name = name(i)));
        }
        for c in l.clips.iter().filter(|c| !c.is_blank()) {
            let level = c.level.is_default() && c.fade_in.is_none() && c.fade_out.is_none();
            if !plain(c) || c.silent && !level {
                return Some(told!("a clip of {name} has settings that a take cannot keep", name = name(i)));
            }
        }
    }
    let heard = |i: &usize| lane(*i).clips.iter().filter(|c| !c.silent).map(|c| (c.start, c.end()));
    let mut heard: Vec<_> = all.iter().flat_map(heard).collect();
    heard.sort_unstable();
    heard
        .windows(2)
        .any(|w| w[1].0 < w[0].1)
        .then(|| say("two of its takes sound at once").into())
}

/// Clips of one track that follow each other in the recording as in the song.
struct Run {
    track: usize,
    a: u64,
    b: u64,
    clips: Vec<Clip>,
}
fn runs(track: usize, clips: Vec<Clip>) -> Vec<Run> {
    let mut out: Vec<Run> = vec![];
    for c in clips {
        let by = |c: &Clip| c.offset as i64 - c.start as i64;
        let (a, b) = (c.start, c.end());
        match out.last_mut() {
            Some(r) if r.b == a && r.clips.last().is_some_and(|x| by(x) == by(&c)) => {
                r.b = b;
                r.clips.push(c);
            }
            _ => out.push(Run { track, a, b, clips: vec![c] }),
        }
    }
    out
}

/// One clip for runs that lie over each other.
fn stack(runs: &[Run], names: &[String]) -> Result<Clip> {
    let a = runs.iter().map(|r| r.a).min().context("No takes")?;
    let b = runs.iter().map(|r| r.b).max().context("No takes")?;
    ensure!(runs.len() <= MAX_TAKES, "a clip keeps up to {MAX_TAKES} takes", MAX_TAKES);
    let mut takes = vec![];
    let mut events = vec![];
    for (k, r) in runs.iter().enumerate() {
        let same = runs[..k].iter().filter(|x| x.track == r.track).count();
        let name = &names[r.track];
        let name = if same > 0 { format!("{name} {}", same + 1) } else { name.clone() };
        takes.push(Take {
            name: name.chars().take(80).collect(),
            start: r.a - a,
            len: r.b - r.a,
            from: Some(r.clips[0].offset),
            ..Take::default()
        });
        for c in r.clips.iter().filter(|c| !c.silent) {
            events.push(Clip {
                start: LEAD + c.start - a,
                tag: Some(Box::new(Tag {
                    name: c.cue().name.clone(),
                    color: c.cue().color,
                    take: Some(k as u16),
                    ..Tag::default()
                })),
                launch: None,
                ..c.clone()
            });
        }
    }
    events.sort_by_key(|e| e.start);
    let mut comp: Vec<Region> = vec![];
    let mut end = 0;
    for e in &events {
        let (from, take) = (e.start - LEAD, e.tag.as_ref().and_then(|t| t.take));
        if from > end || comp.is_empty() && from > 0 {
            comp.push(Region { from: end, take: None });
        }
        if from > end || comp.last().is_none_or(|r| r.take != take) {
            comp.push(Region { from, take });
        }
        end = from + e.len;
    }
    if end < b - a {
        comp.push(Region { from: end, take: None });
    }
    ensure!(comp.len() <= MAX_REGIONS, "the comp has too many regions");
    let first = takes.first().cloned().context("No takes")?;
    let count = takes.len() as u32;
    let mut all = Takes::of(LEAD, b - a, first);
    (all.takes, all.comp, all.count) = (takes, comp, count);
    let mut reel = Reel::new(vec![]);
    reel.set(List::new(events));
    Ok(Clip {
        start: a,
        offset: LEAD,
        len: b - a,
        reel: Some(Box::new(reel)),
        takes: Some(Box::new(all)),
        ..Clip::default()
    })
}

/// Frames of files that take a whole number of frames at every rate.
const TURN: u64 = 160;
/// Silence between two recordings, longer than any filter between two rates.
const GAP: u64 = 10 * TURN;

/// Lay a recording behind the audio of a track, so that an engine at any rate
/// converts it as it did where it was. Returns where it begins.
fn behind(t: &mut Track, media: &Arc<Media>) -> Result<u64> {
    let gap = (t.media.frames + GAP).next_multiple_of(TURN) - t.media.frames;
    let mut from = media.reader()?;
    let at = t.append_audio(gap + media.frames, |k, out| {
        let quiet = gap.saturating_sub(k).min(out.len() as u64 / 2);
        let (rest, sound) = out.split_at_mut(quiet as usize * 2);
        rest.fill(0.);
        match sound.is_empty() {
            true => Ok(()),
            false => from.read(k + quiet - gap, sound),
        }
    })?;
    let to = Arc::get_mut(&mut t.media).context("This audio is in use")?;
    to.bring(media, (0, media.frames), at + gap);
    Ok(at + gap)
}
/// Lay all tracks of a group into the first one.
fn merge(s: &mut Session, all: &[usize]) -> Result<()> {
    let names: Vec<String> = s.tracks.iter().map(|t| t.lane.name.clone()).collect();
    let mut t = s.tracks[all[0]].clone();
    let mut list = runs(all[0], std::mem::take(&mut t.lane.clips));
    for &i in &all[1..] {
        let mut other = s.tracks[i].clone();
        if other.lane.is_blank() {
            continue;
        }
        // All of the recording comes along, so that a take can be made longer.
        let at = behind(&mut t, &other.media)?;
        other.relaid(&|x| x + at);
        list.extend(runs(i, other.lane.clips));
    }
    list.retain(|r| r.clips.iter().any(|c| !c.is_blank()));
    // What touches in time shares a clip.
    let order = |i: usize| all.iter().position(|x| *x == i);
    list.sort_by_key(|r| (r.a, order(r.track)));
    let mut groups: Vec<(u64, Vec<Run>)> = vec![];
    for r in list {
        match groups.last_mut() {
            Some((end, g)) if r.a < *end => {
                *end = r.b.max(*end);
                g.push(r);
            }
            _ => groups.push((r.b, vec![r])),
        }
    }
    let mut clips = vec![];
    for (_, mut g) in groups {
        g.sort_by_key(|r| (order(r.track), r.a));
        match &mut g[..] {
            [one] => clips.append(&mut one.clips),
            more => clips.push(stack(more, &names)?),
        }
    }
    clips.sort_by_key(|c| c.start);
    t.lane.clips = clips;
    t.lane.settle_clips();
    t.lane.comp_group = 0;
    // Whatever moved one of them moves the one that is left.
    let id = |i: &usize| Some(s.tracks[*i].lane.routing.id).filter(|id| *id != 0);
    let ids: Vec<u16> = all.iter().filter_map(id).collect();
    if let Some(&own) = ids.first() {
        t.lane.routing.id = own;
        for m in &mut s.mappings {
            if let Goal::Track(to, _) = &mut m.to {
                if ids.contains(to) && *to != own {
                    *to = own;
                    m.label.clear();
                }
            }
        }
        for slot in s.far_slots().flatten() {
            if let Some(Whose::Track(to)) = &mut slot.of {
                if ids.contains(to) {
                    *to = own;
                }
            }
        }
        let mut seen: Vec<control::Mapping> = vec![];
        s.mappings.retain(|m| {
            let new = !seen.contains(m);
            seen.push(m.clone());
            new
        });
    }
    s.tracks[all[0]] = t;
    s.remove_rows(&all[1..], &[])
}

pub(super) fn renew(s: &mut Session, out: &mut Report) {
    let mut used: Vec<u8> = s.tracks.iter().map(|t| t.lane.comp_group).filter(|g| *g != 0).collect();
    used.sort_unstable();
    used.dedup();
    for g in used {
        let all: Vec<usize> = (0..s.tracks.len()).filter(|i| s.tracks[*i].lane.comp_group == g).collect();
        let name = s.tracks[all[0]].lane.name.clone();
        if all.len() < 2 {
            // Nothing belonged to it.
            s.tracks[all[0]].lane.comp_group = 0;
            out.done.push(told!("{name}: it was the only track with its number for takes", name));
            continue;
        }
        let what = told!("Takes on tracks with the number {number}", number = g);
        if let Some(why) = refusal(s, &all) {
            out.keep(what, why);
            continue;
        }
        let mut new = s.clone();
        match merge(&mut new, &all) {
            Ok(()) => {
                *s = new;
                out.merged.push(all.clone());
                out.done.push(told!("{what}: {count} takes in the clips of {name}", what, count = all.len(), name));
            }
            Err(e) => out.keep(what, format!("{e:#}")),
        }
    }
}
