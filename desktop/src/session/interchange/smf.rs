// SPDX-License-Identifier: GPL-3.0-or-later
//! Standard MIDI files with everything around the notes: tempo and meter,
//! names, programs, controllers and pitch bend. `midi.rs` keeps the plain
//! reader and writer for single sequences.
use super::{
    super::{notefx::Plan, *},
    song::{self, Body, Builder, Clock, Goal, Line, Pace, Piece, Song, Strip, Tone},
    Report,
};
use crate::audio::automation::{self, Curve, Param, Shape};
use midly::{
    num::u28, Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind,
};
use std::collections::{BTreeMap, BTreeSet};
use stretch::Progress;

const MAX_FILE: u64 = 32 << 20;
const MAX_TONES: usize = 1_000_000;
/// Ticks of a quarter note in written files, twice as fine as TrackCraft's.
const TICKS: f64 = 960.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    /// A track for every channel that a MIDI track uses.
    #[default]
    Channels,
    /// A track for every MIDI track, whatever its channels are.
    Tracks,
}
/// A MIDI file as tracks for a project.
pub struct Music {
    pub tracks: Vec<Track>,
    /// Tempo, meter and sections of the file, if they were asked for.
    pub time: Option<(u32, u8, Vec<Marker>)>,
    pub report: Report,
}

fn text(b: &[u8]) -> String {
    let s = match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // Older programs wrote Latin-1.
        Err(_) => b.iter().map(|b| char::from(*b)).collect(),
    };
    s.trim_matches(|c: char| c.is_control() || c.is_whitespace())
        .into()
}
/// What a controller does, where TrackCraft has something like it.
fn goal(controller: u8) -> Option<Goal> {
    match controller {
        7 => Some(Goal::Volume),
        10 => Some(Goal::Pan),
        11 => Some(Goal::Gain),
        _ => None,
    }
}
/// The loudness that General MIDI gives a value: 40 dB per tenfold.
fn loud(v: u8) -> f64 {
    (f64::from(v) / 127.).powi(2)
}
fn norm(goal: Goal, v: u8) -> f64 {
    match goal {
        Goal::Pan => (((f64::from(v) - 64.) / 63.).clamp(-1., 1.) + 1.) / 2.,
        _ => loud(v) / 2.,
    }
}

struct Channel {
    tones: Vec<Tone>,
    /// Notes that sound: how far the pitch was bent at their start, and
    /// whether only the pedal still holds them.
    held: Vec<(Tone, f64, bool)>,
    pedal: bool,
    /// In cents.
    bend: f64,
    range: f64,
    /// Registered parameter that data entry changes.
    rpn: (u8, u8),
    timbre: u8,
    program: Option<u8>,
    moves: BTreeMap<u8, Vec<(f64, u8)>>,
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            tones: vec![],
            held: vec![],
            pedal: false,
            bend: 0.,
            range: 200.,
            rpn: (127, 127),
            timbre: 64,
            program: None,
            moves: BTreeMap::new(),
        }
    }
}
impl Channel {
    fn release(&mut self, at: f64, mut done: impl FnMut(&(Tone, f64, bool)) -> bool) {
        let tones = &mut self.tones;
        self.held.retain_mut(|h| {
            let end = done(h);
            if end {
                h.0.len = (at - h.0.at).max(1e-3);
                tones.push(h.0.clone());
            }
            !end
        });
    }
}

struct Parsed {
    song: Song,
    report: Report,
}
fn parse(path: &Path, split: Split) -> Result<Parsed> {
    ensure!(path.is_file(), "Select a regular MIDI file");
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_FILE,
        "Choose a MIDI file up to {} MiB",
        MAX_FILE >> 20
    );
    let file = Smf::parse(&data).map_err(|e| anyhow::anyhow!("Invalid MIDI: {e}"))?;
    ensure!(
        file.header.format != Format::Sequential,
        "Select type 0 or 1 MIDI. Type 2 holds separate songs"
    );
    let mut report = Report::default();
    let mut song = Song::default();
    let (ticks, metrical) = match file.header.timing {
        Timing::Metrical(ppq) => (f64::from(ppq.as_int()), true),
        Timing::Timecode(fps, sub) => {
            report.rough("The file counts in film frames and was placed at 120 BPM");
            (f64::from(fps.as_f32()) * f64::from(sub) / 2., false)
        }
    };
    ensure!(ticks > 0., "Invalid MIDI resolution");
    let single = file.header.format == Format::SingleTrack;
    let mut count = 0;
    let mut end = 0f64;
    let mut strips: Vec<(String, u8, Channel)> = vec![];
    for track in &file.tracks {
        let mut raw = 0u64;
        let mut name = String::new();
        let mut channels: BTreeMap<u8, Channel> = BTreeMap::new();
        for event in track {
            raw += u64::from(event.delta.as_int());
            let at = raw as f64 / ticks;
            match event.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(b)) if name.is_empty() => {
                    name = text(b);
                }
                TrackEventKind::Meta(MetaMessage::Tempo(t)) if metrical && t.as_int() > 0 => {
                    let bpm = 60e6 / f64::from(t.as_int());
                    // Microseconds round most whole tempos a little off.
                    let whole = (bpm - bpm.round()).abs() < 0.005;
                    song.tempo.push(Pace {
                        beat: at,
                        bpm: if whole { bpm.round() } else { bpm },
                        ramp: false,
                    });
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => {
                    song.meter.push((at, n.max(1).into(), 1 << d.min(7)));
                }
                TrackEventKind::Meta(MetaMessage::Marker(b) | MetaMessage::CuePoint(b)) => {
                    song.cues.push((at, text(b)));
                }
                TrackEventKind::Meta(MetaMessage::Lyric(_)) => report.lost("Lyrics"),
                TrackEventKind::SysEx(_) | TrackEventKind::Escape(_) => {
                    report.lost("System messages");
                }
                TrackEventKind::Midi { channel, message } => {
                    let number = channel.as_int();
                    let c = channels.entry(number).or_default();
                    message_in(c, number, at, message, &mut report);
                    count += usize::from(matches!(message, MidiMessage::NoteOn { .. }));
                    ensure!(count <= MAX_TONES, "This MIDI file has too many notes");
                    end = end.max(at);
                }
                _ => {}
            }
        }
        let last = raw as f64 / ticks;
        let many = channels
            .values()
            .filter(|c| !c.tones.is_empty() || !c.held.is_empty());
        let many = many.count() > 1;
        let whole = split == Split::Tracks && !single;
        let mut merged: Option<(u8, Channel)> = None;
        for (number, mut c) in channels {
            c.release(last, |_| true);
            if c.tones.is_empty() {
                continue;
            }
            if whole {
                match &mut merged {
                    None => merged = Some((number, c)),
                    Some((_, m)) => {
                        m.tones.append(&mut c.tones);
                        if !c.moves.is_empty() {
                            report.lost(
                                "Controllers of further channels in tracks that were kept whole",
                            );
                        }
                    }
                }
                continue;
            }
            let own = match (many, name.is_empty()) {
                (false, _) => name.clone(),
                (true, true) => format!("Channel {}", number + 1),
                (true, false) => format!("{name} {}", number + 1),
            };
            strips.push((own, number, c));
        }
        if let Some((number, c)) = merged {
            strips.push((name.clone(), number, c));
        }
    }
    ensure!(!strips.is_empty(), "No notes in this MIDI file");
    song.meter.sort_by(|a, b| a.0.total_cmp(&b.0));
    let stem = decode::stem(path);
    let alone = strips.len() == 1;
    for (name, number, mut c) in strips {
        let name = match name.as_str() {
            "" if number == 9 => format!("Drums {stem}"),
            "" if alone => stem.clone(),
            "" => format!("Channel {}", number + 1),
            _ => name,
        };
        let mut strip = Strip::new(song::clean(&name));
        strip.volume = 0.75;
        strip.notes = true;
        strip.program = c.program.filter(|_| number != 9);
        c.tones
            .sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
        let stop = c.tones.iter().map(|t| t.at + t.len).fold(1., f64::max);
        for (controller, moves) in c.moves {
            let Some(goal) = goal(controller) else {
                continue;
            };
            // One value before anything sounds is a setting, not a movement.
            let first = c.tones.first().map_or(0., |t| t.at);
            let still = moves.iter().all(|m| m.0 <= first) || moves.len() == 1;
            let last = moves.iter().rev().find(|m| m.0 <= first).or(moves.first());
            let Some(&(_, value)) = last else { continue };
            match goal {
                Goal::Volume => strip.volume = loud(value),
                Goal::Pan => strip.pan = norm(goal, value) * 2. - 1.,
                _ => {}
            }
            if !still || goal == Goal::Gain && value != 127 {
                let points = moves.iter().map(|m| (m.0, norm(goal, m.1), Shape::Hold));
                strip.lines.push(Line {
                    goal,
                    points: points.collect(),
                });
            }
        }
        let piece = Piece::new(0., (stop / 4.).ceil() * 4., Body::Notes(Arc::new(c.tones)));
        strip.clips.push(piece);
        song.strips.push(strip);
    }
    Ok(Parsed { song, report })
}
fn message_in(c: &mut Channel, number: u8, at: f64, message: MidiMessage, report: &mut Report) {
    match message {
        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
            let key = key.as_int();
            // The same key again ends what the pedal held of it.
            c.release(at, |h| h.2 && h.0.key == key);
            c.held.push((
                Tone {
                    at,
                    len: 0.,
                    key,
                    velocity: vel.as_int(),
                    channel: number,
                    expression: sequence::Expression {
                        cents: c.bend.round().clamp(-200., 200.) as i16,
                        timbre: ((i32::from(c.timbre) - 64) * 100 / 63).clamp(-100, 100) as i8,
                        ..Default::default()
                    },
                    ops: Default::default(),
                },
                c.bend,
                false,
            ));
            if c.bend.abs() > 200. {
                report.rough("Notes that start bent by more than two semitones start closer");
            }
        }
        MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
            let key = key.as_int();
            if let MidiMessage::NoteOff { vel, .. } = message {
                if !matches!(vel.as_int(), 0 | 64) {
                    report.lost("Release velocities of notes");
                }
            }
            let found = c.held.iter().position(|h| !h.2 && h.0.key == key);
            if let Some(i) = found {
                if c.pedal {
                    c.held[i].2 = true;
                } else {
                    let mut n = 0;
                    c.release(at, |_| {
                        n += 1;
                        n == i + 1
                    });
                }
            }
        }
        MidiMessage::PitchBend { bend } => {
            c.bend = f64::from(bend.as_int()) / 8192. * c.range;
            for (tone, from, _) in &mut c.held {
                let slide = c.bend - *from;
                if slide.abs() > 1200. {
                    report.rough("Slides of more than an octave end sooner");
                }
                tone.expression.slide = slide.round().clamp(-1200., 1200.) as i16;
            }
        }
        MidiMessage::Aftertouch { key, vel } => {
            let v = (i32::from(vel.as_int()) * 100 / 127) as i8;
            let key = key.as_int();
            let mine = c.held.iter_mut().filter(|h| h.0.key == key);
            mine.for_each(|h| h.0.expression.touch = v);
        }
        MidiMessage::ChannelAftertouch { vel } => {
            let v = (i32::from(vel.as_int()) * 100 / 127) as i8;
            c.held.iter_mut().for_each(|h| h.0.expression.touch = v);
        }
        MidiMessage::ProgramChange { program } => {
            let program = program.as_int();
            if c.program.is_some_and(|p| p != program) {
                report.lost("Program changes after the first of a channel");
            } else {
                c.program = Some(program);
            }
        }
        MidiMessage::Controller { controller, value } => {
            let value = value.as_int();
            match controller.as_int() {
                64 => {
                    c.pedal = value >= 64;
                    if !c.pedal {
                        c.release(at, |h| h.2);
                    }
                }
                120 | 123 => c.release(at, |_| true),
                121 => (c.pedal, c.bend) = (false, 0.),
                101 => c.rpn.0 = value,
                100 => c.rpn.1 = value,
                98 | 99 => c.rpn = (127, 127),
                6 if c.rpn == (0, 0) => c.range = f64::from(value) * 100.,
                38 if c.rpn == (0, 0) => {
                    c.range = (c.range / 100.).floor() * 100. + f64::from(value)
                }
                6 | 38 | 96 | 97 => {}
                74 => {
                    c.timbre = value;
                    let v = ((i32::from(value) - 64) * 100 / 63).clamp(-100, 100) as i8;
                    // Notes here keep one brightness, the one they begin with.
                    let new = c.held.iter_mut().filter(|h| at - h.0.at < 0.02);
                    new.for_each(|h| h.0.expression.timbre = v);
                }
                0 | 32 => {}
                n if goal(n).is_some() => c.moves.entry(n).or_default().push((at, value)),
                n => {
                    let name = match n {
                        1 => "modulation wheel".into(),
                        2 => "breath".into(),
                        5 | 65 => "glide".into(),
                        91 => "reverb".into(),
                        93 => "chorus".into(),
                        n => format!("controller {n}"),
                    };
                    report.lost(format!(
                        "Movements of the {name}, which nothing here follows"
                    ));
                }
            }
        }
    }
}

/// Read a file as tracks. With `tempo`, they keep the file's tempo map, which
/// the project has to take over with them. Otherwise notes move to the beats
/// of `s`.
pub fn read(
    path: &Path,
    s: &Session,
    tempo: bool,
    split: Split,
    progress: &Progress,
) -> Result<Music> {
    let Parsed { song, mut report } = parse(path, split)?;
    let mut base = Session {
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        ..Session::default()
    };
    let clock = if tempo {
        base = Session::default();
        song::settle(&mut base, &song, &mut report)?
    } else {
        let steps = song.tempo.windows(2).any(|w| w[0].bpm != w[1].bpm);
        let first = song.tempo.first().map(|p| p.bpm);
        if steps {
            report.rough("Tempo changes in the file were not used. Notes follow the project");
        } else if let Some(own) = first.filter(|b| *b != f64::from(s.bpm)) {
            let own = (own * 100.).round() / 100.;
            report.rough(format!("The file says {own} BPM. Notes follow the project"));
        }
        if song.meter.iter().any(|m| (m.1, m.2) != (s.meter.into(), 4)) {
            report.lost("Time signatures of the file");
        }
        Clock::of(s)
    };
    let mut none = |_: &str| bail!("MIDI files hold no audio");
    Builder {
        fetch: &mut none,
        progress,
        report: &mut report,
        pieces: 0,
    }
    .build_on(&mut base, &clock, song)?;
    ensure!(!base.tracks.is_empty(), "No notes could be used");
    // The older automatic behaviour of slots suits new tracks.
    base.tracks.iter_mut().for_each(|t| t.lane.slots = None);
    let notes = base.tracks.iter().flat_map(|t| &t.lane.sequence);
    let notes: usize = notes.map(|q| q.notes.len()).sum();
    report.kept(format!("{} tracks with {notes} notes", base.tracks.len()));
    report.sort();
    Ok(Music {
        time: tempo.then(|| (base.bpm, base.meter, base.markers.clone())),
        tracks: base.tracks,
        report,
    })
}

// -------------------------------------------------------------- writing

/// Events of one track with their place in ticks. Releases come before
/// attacks, and settings before both.
#[derive(Default)]
struct Events<'a>(Vec<(u64, u8, TrackEventKind<'a>)>);
impl<'a> Events<'a> {
    fn midi(&mut self, at: u64, order: u8, channel: u8, message: MidiMessage) {
        self.0.push((
            at,
            order,
            TrackEventKind::Midi {
                channel: channel.into(),
                message,
            },
        ));
    }
    fn meta(&mut self, at: u64, m: MetaMessage<'a>) {
        self.0.push((at, 0, TrackEventKind::Meta(m)));
    }
    fn finish(mut self, end: u64) -> Vec<TrackEvent<'a>> {
        self.0.sort_by_key(|e| (e.0, e.1));
        let mut last = 0;
        let mut out: Vec<TrackEvent> = vec![];
        for (at, _, kind) in self.0 {
            // Beyond four weeks of ticks nothing can be written in one step.
            let delta = u28::from_int_lossy(u32::try_from(at - last).unwrap_or(u32::MAX));
            out.push(TrackEvent { delta, kind });
            last = at;
        }
        let delta = u32::try_from(end.saturating_sub(last)).unwrap_or(u32::MAX);
        out.push(TrackEvent {
            delta: u28::from_int_lossy(delta),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out
    }
}
/// A note as it is heard: start and end frame, key and velocity.
type Heard = (u64, u64, u8, u8);

/// The notes of a track's arrangement. With `effects`, chance, repeats, note
/// effects and groove are played, and otherwise the notes are as written.
fn heard(s: &Session, t: &Track, effects: bool) -> Result<Vec<Heard>> {
    const SHIFT: u64 = 1 << 40;
    let mut seq = t.sequence()?;
    if !effects {
        seq.notes.retain(|n| !n.ops.mute);
    }
    let sections: Arc<[Section]> = s.sections().into();
    let written = || Plan::written(&seq, t.lane.swing, sections.clone());
    let plan = match effects {
        true => Plan::of(s, t, sections.clone()).unwrap_or_else(written),
        false => written(),
    };
    let mut out: Vec<Heard> = vec![];
    for part in Plan::parts(&t.lane.clips).iter().filter(|p| !p.silent) {
        let span = part.span(SHIFT);
        let (begin, end) = (part.begin + SHIFT, part.end + SHIFT);
        let mut pass = plan.pass(span);
        let mut held: BTreeMap<u64, Heard> = BTreeMap::new();
        let mut take = |cue: notefx::Cue| {
            let at = cue.frame.max(begin);
            if cue.on {
                held.insert(cue.id, (at, u64::MAX, cue.key, cue.velocity));
            } else if let Some(mut n) = held.remove(&cue.id) {
                n.1 = at;
                out.push(n);
            }
        };
        pass.advance(end, &mut take);
        if end < span.end() {
            pass.close(end);
        }
        pass.advance(end + plan.tail(), &mut take);
        let rest = std::mem::take(&mut held);
        out.extend(
            rest.into_values()
                .map(|n| (n.0, end.max(n.0 + 1), n.2, n.3)),
        );
    }
    for n in &mut out {
        n.0 -= SHIFT;
        n.1 = (n.1 - SHIFT).max(n.0 + 1);
    }
    out.sort_unstable();
    Ok(out)
}

/// Write every track of notes, with tempo, meter, names, programs, levels and
/// pan. An existing file is kept.
pub fn write(
    s: &Session,
    title: &str,
    path: &Path,
    effects: bool,
    report: &mut Report,
) -> Result<usize> {
    let known =
        |e: &std::ffi::OsStr| e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi");
    ensure!(path.extension().is_some_and(known), "Use .mid or .midi");
    let clock = Clock::of(s);
    let tick = |frame: u64| (clock.beat(frame as f64) * TICKS).round().max(0.) as u64;
    let end = tick(s.end());
    let map = s.sections();
    let mut lead = Events::default();
    lead.meta(0, MetaMessage::TrackName(title.as_bytes()));
    let names: Vec<String> = (0..map.len())
        .map(|i| format!("Section {}", i + 1))
        .collect();
    for (i, x) in map.iter().enumerate() {
        let at = (x.beats * TICKS).round() as u64;
        let old = i.checked_sub(1).map(|i| (map[i].bpm, map[i].meter));
        if old.map(|o| o.0) != Some(x.bpm) {
            let tempo = (60_000_000 + x.bpm / 2) / x.bpm;
            lead.meta(at, MetaMessage::Tempo(tempo.into()));
        }
        if old.map(|o| o.1) != Some(x.meter) {
            lead.meta(at, MetaMessage::TimeSignature(x.meter, 2, 24, 8));
        }
        if old == Some((x.bpm, x.meter)) {
            lead.meta(at, MetaMessage::Marker(names[i].as_bytes()));
        }
    }
    let header = Header::new(Format::Parallel, Timing::Metrical((TICKS as u16).into()));
    let mut file = Smf::new(header);
    file.tracks.push(lead.finish(end));
    let mut next = 0u8;
    let mut rich = BTreeSet::new();
    for t in &s.tracks {
        let Ok(seq) = t.sequence() else { continue };
        let notes = heard(s, t, effects)?;
        if notes.is_empty() {
            continue;
        }
        let channel = if seq.percussive() {
            9
        } else {
            // Channel 10 belongs to drums.
            let c = next % 15;
            next = next.wrapping_add(1);
            if c >= 9 {
                c + 1
            } else {
                c
            }
        };
        let l = &t.lane;
        let mut e = Events::default();
        e.meta(0, MetaMessage::TrackName(l.name.as_bytes()));
        if let Some(p) = seq.program {
            let program = p.min(127).into();
            e.midi(0, 1, channel, MidiMessage::ProgramChange { program });
        }
        for (n, param, value) in [
            (7u8, Param::Volume, l.volume / 2.),
            (10, Param::Balance, (l.pan + 1.) / 2.),
        ] {
            let c = l
                .curves
                .iter()
                .find(|c| c.param == param && !c.points.is_empty());
            let set = |norm: f64| match n {
                7 => ((norm * 2.).max(0.).sqrt() * 127.).round().min(127.) as u8,
                _ => ((norm * 2. - 1.) * 63. + 64.).round().clamp(0., 127.) as u8,
            };
            let first = c.and_then(|c| automation::value(&c.points, 0));
            let first = set(first.map_or(value, f64::from));
            controller(&mut e, 0, channel, n, first);
            if let Some(c) = c {
                moves(&mut e, c, channel, n, first, set, tick, s.end());
            }
        }
        if l.volume > 1. {
            report.rough("Levels above unity are written as the loudest MIDI has");
        }
        for (on, off, key, velocity) in &notes {
            let (a, b) = (tick(*on), tick(*off).max(tick(*on) + 1));
            let key = (*key).into();
            let vel = (*velocity).clamp(1, 127).into();
            e.midi(a, 3, channel, MidiMessage::NoteOn { key, vel });
            e.midi(
                b,
                2,
                channel,
                MidiMessage::NoteOff {
                    key,
                    vel: 64.into(),
                },
            );
        }
        if seq.notes.iter().any(|n| n.expression != Default::default()) {
            rich.insert(l.name.clone());
        }
        let last = notes.iter().map(|n| tick(n.1)).max().unwrap_or(0);
        file.tracks.push(e.finish(end.max(last)));
    }
    let count = file.tracks.len() - 1;
    ensure!(count > 0, "Add notes before exporting MIDI");
    for name in rich {
        report.lost(format!(
            "Slides, pan and pressure of single notes on {name:?}"
        ));
    }
    report.kept(format!("{count} tracks of notes with tempo and meter"));
    report.sort();
    atomic_file(path, false, |out| {
        file.write_std(BufWriter::new(out))?;
        Ok(())
    })?;
    Ok(count)
}
fn controller(e: &mut Events, at: u64, channel: u8, n: u8, value: u8) {
    let (controller, value) = (n.into(), value.into());
    e.midi(
        at,
        1,
        channel,
        MidiMessage::Controller { controller, value },
    );
}
/// A curve as controller messages, one for each value it passes, but no more
/// than one every 10 ms.
#[allow(clippy::too_many_arguments)]
fn moves(
    e: &mut Events,
    c: &Curve,
    channel: u8,
    n: u8,
    first: u8,
    set: impl Fn(f64) -> u8,
    tick: impl Fn(u64) -> u64,
    end: u64,
) {
    let mut last = first;
    for (i, p) in c.points.iter().enumerate() {
        let to = c.points.get(i + 1).map_or(p.at + 1, |n| n.at);
        let step = if p.shape == Shape::Hold {
            to - p.at
        } else {
            480
        };
        for at in (p.at..to).step_by(step.max(1) as usize) {
            if at > end {
                return;
            }
            let v = set(automation::value(&c.points, at).unwrap_or(0.).into());
            if v != last {
                controller(e, tick(at), channel, n, v);
                last = v;
            }
        }
    }
}

#[cfg(test)]
mod tests;
