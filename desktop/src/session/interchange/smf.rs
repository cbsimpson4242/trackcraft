// SPDX-License-Identifier: GPL-3.0-or-later
//! Standard MIDI files with everything around the notes: tempo and meter,
//! names, markers, programs, controllers, and what single notes do while they
//! sound. `midi.rs` keeps the plain reader and writer for single sequences.
use super::{
    super::{
        expression::{Lane as Move, Trail},
        mpe::{Channels, Resolver, Spreader, Use, Zone, Zones},
        notefx::Plan,
        *,
    },
    song::{self, Body, Builder, Clock, Goal, Line, Pace, Piece, Song, Strip, Tone},
    Report,
};
use crate::audio::automation::{self, Curve, Foreseen, Param, Shape};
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
/// Tempo and meter of a project, in whichever form it keeps them.
#[derive(Clone, Debug)]
pub struct Tempos {
    pub bpm: Bpm,
    pub meter: u8,
    pub markers: Vec<Marker>,
    pub tempo: tempo::Tempo,
}
impl Tempos {
    pub fn of(s: &Session) -> Self {
        Self {
            bpm: s.bpm,
            meter: s.meter,
            markers: s.markers.clone(),
            tempo: s.tempo.clone(),
        }
    }
    pub fn give(self, s: &mut Session) {
        (s.bpm, s.meter) = (self.bpm, self.meter);
        (s.markers, s.tempo) = (self.markers, self.tempo);
    }
}
/// A MIDI file as tracks for a project.
pub struct Music {
    pub tracks: Vec<Track>,
    /// Tempo, meter and sections of the file, if they were asked for.
    pub time: Option<Tempos>,
    /// Its named places, where the tempo map that is used has them.
    pub cues: Vec<range::Flag>,
    /// Its key signatures, on the tempo map that is used.
    pub tonal: Box<key::Tonal>,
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

/// Lanes of a note that MIDI has messages for.
const LANES: [Move; 3] = [Move::Pitch, Move::Pressure, Move::Timbre];
/// A note that sounds.
struct Held {
    tone: Tone,
    /// How far the pitch was bent at its start, in cents.
    bent: f64,
    /// Only the pedal still holds it.
    pedal: bool,
    trails: [Trail; 3],
}
impl Held {
    fn push(&mut self, at: f64, k: usize, value: i16) {
        // In ticks of a sequence, which is what a trail counts in.
        let since = ((at - self.tone.at) * f64::from(PPQ)).round().max(0.) as u32;
        self.trails[k].push(since, value);
    }
    fn finish(mut self, at: f64) -> Tone {
        self.tone.len = (at - self.tone.at).max(1e-3);
        let len = (self.tone.len * f64::from(PPQ)).round() as u32;
        let e = &mut self.tone.expression;
        for (lane, trail) in LANES.into_iter().zip(&self.trails) {
            let points = trail.curve(lane, len);
            // Two cents are not heard, and the rest comes in 127 steps.
            if !points.is_empty() && !song::follows_line(e, lane, &points, 5.) {
                e.curves = e.curves.with(lane, points);
            }
        }
        self.tone
    }
}
struct Channel {
    tones: Vec<Tone>,
    held: Vec<Held>,
    pedal: bool,
    /// In cents.
    bend: f64,
    range: f64,
    /// Registered parameter that data entry changes.
    rpn: (u8, u8),
    timbre: u8,
    /// Thousandths, of the whole channel.
    pressure: i16,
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
            pressure: 0,
            program: None,
            moves: BTreeMap::new(),
        }
    }
}
impl Channel {
    fn release(&mut self, at: f64, mut done: impl FnMut(&Held) -> bool) {
        for h in std::mem::take(&mut self.held) {
            match done(&h) {
                true => self.tones.push(h.finish(at)),
                false => self.held.push(h),
            }
        }
    }
    /// A lane of every note on the channel, or of one key.
    fn all(&mut self, at: f64, key: Option<u8>, k: usize, value: i16) {
        let mine = |h: &&mut Held| key.is_none_or(|key| key == h.tone.key);
        let held = self.held.iter_mut().filter(mine);
        held.for_each(|h| h.push(at, k, value));
    }
    /// Notes that began on another channel of the same zone.
    fn join(&mut self, mut other: Self) {
        self.tones.append(&mut other.tones);
        self.program = self.program.or(other.program);
        for (n, moves) in other.moves {
            self.moves.entry(n).or_insert(moves);
        }
    }
}

struct Parsed {
    song: Song,
    report: Report,
}
/// How a track of the file uses its channels. Tracks can say so themselves, or
/// one ahead of them does for all.
fn zones_of(track: &[TrackEvent]) -> (Zones, bool) {
    let mut r = Resolver::new(Zones::default());
    let mut notes = false;
    for e in track {
        if let TrackEventKind::Midi { channel, message } = e.kind {
            notes |= matches!(message, MidiMessage::NoteOn { .. });
            if let Some(m) = live(channel.as_int(), message) {
                r.feed(m, |_| {});
            }
        }
    }
    let zones = match r.announced && r.zones.valid() {
        true => r.zones,
        false => Zones::default(),
    };
    (zones, notes)
}
/// Many programs write notes on channels of their own without saying so. They
/// are told by a track whose notes take turns on several channels, one at a
/// time on each and none on the first, and that move by themselves.
fn looks_zoned(track: &[TrackEvent]) -> bool {
    let (mut held, mut used, mut moved) = ([0i32; 16], [0u32; 16], [false; 16]);
    let mut programs = BTreeSet::new();
    for e in track {
        let TrackEventKind::Midi { channel, message } = e.kind else {
            continue;
        };
        let c = usize::from(channel.as_int());
        match message {
            MidiMessage::NoteOn { vel, .. } if vel.as_int() > 0 => {
                held[c] += 1;
                used[c] += 1;
                if held[c] > 1 {
                    return false;
                }
            }
            MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. } => {
                held[c] = (held[c] - 1).max(0);
            }
            MidiMessage::PitchBend { .. } | MidiMessage::ChannelAftertouch { .. } => {
                moved[c] = true;
            }
            MidiMessage::Controller { controller, .. } if controller.as_int() == 74 => {
                moved[c] = true;
            }
            MidiMessage::ProgramChange { .. } => {
                programs.insert(c);
            }
            _ => {}
        }
    }
    let count = |f: &dyn Fn(usize) -> bool| (0..16).filter(|c| f(*c)).count();
    used[0] == 0
        && count(&|c| used[c] > 0) >= 3
        && count(&|c| used[c] > 0 && moved[c]) >= 2
        && programs.iter().all(|c| used[*c] == 0)
}
/// Channel messages in the form that ports have them.
fn live(channel: u8, message: MidiMessage) -> Option<LiveMidi> {
    Some(match message {
        MidiMessage::NoteOn { key, vel } => LiveMidi::On {
            channel,
            key: key.as_int(),
            velocity: vel.as_int(),
        },
        MidiMessage::NoteOff { key, .. } => LiveMidi::Off {
            channel,
            key: key.as_int(),
        },
        MidiMessage::PitchBend { bend } => LiveMidi::Bend {
            channel,
            value: bend.as_int(),
        },
        MidiMessage::Aftertouch { key, vel } => LiveMidi::Pressure {
            channel,
            key: Some(key.as_int()),
            value: vel.as_int(),
        },
        MidiMessage::ChannelAftertouch { vel } => LiveMidi::Pressure {
            channel,
            key: None,
            value: vel.as_int(),
        },
        MidiMessage::Controller { controller, value } => LiveMidi::Control {
            channel,
            control: controller.as_int(),
            value: value.as_int(),
        },
        MidiMessage::ProgramChange { .. } => return None,
    })
}
/// The marker that `write` leaves where a section changes nothing.
fn is_section(name: &str) -> bool {
    let n = name.strip_prefix(SECTION);
    n.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}
const SECTION: &str = "Section ";

/// The words that `write` leaves beside a key signature, which itself only
/// knows major and minor.
fn key_said(text: &str) -> Option<Option<key::Key>> {
    match text.strip_prefix(KEY)? {
        "none" => Some(None),
        label => key::Key::parse(label).map(Some),
    }
}
const KEY: &str = "Key: ";

/// `zones` takes the place of what the file says about its channels.
fn parse(path: &Path, split: Split, zones: Option<Zones>) -> Result<Parsed> {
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
    // Every track may repeat the signature.
    let (mut signatures, mut said) = (vec![], vec![]);
    // Zones that a track without notes sets up for those after it.
    let mut shared = Zones::default();
    for track in &file.tracks {
        let (own, notes) = zones_of(track);
        if !notes && !own.plain() {
            shared = own;
        }
        let mut resolver = Resolver::new(match zones {
            Some(z) => z,
            None if !own.plain() => own,
            None if !shared.plain() => shared,
            None if looks_zoned(track) => {
                report.rough(
                    "Notes with channels of their own were read as MPE that bends 48 semitones. \
                     \"Read as MPE\" on the MIDI ports page can change that",
                );
                Zones::mpe()
            }
            None => Zones::default(),
        });
        let zoned = resolver.zones;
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
                    // Microseconds round most tempos a little off.
                    let bpm = midi::written(t.as_int()).f64();
                    song.tempo.push(Pace {
                        beat: at,
                        bpm,
                        ramp: false,
                    });
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => {
                    song.meter.push((at, n.max(1).into(), 1 << d.min(7)));
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(fifths, minor)) => {
                    signatures.push((at, Some(key::Key::signed(fifths, minor))));
                }
                TrackEventKind::Meta(MetaMessage::Text(b)) => {
                    // Which scale it is, where the signature cannot say.
                    if let Some(key) = key_said(&text(b)) {
                        said.push((at, key));
                    }
                }
                TrackEventKind::Meta(MetaMessage::CuePoint(b)) if is_section(&text(b)) => {
                    song.breaks.push(at);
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
                    if let MidiMessage::NoteOff { key, vel } = message {
                        if let Some(m) = LiveMidi::lift(number, key.as_int(), vel.as_int()) {
                            let c = channels.entry(number).or_default();
                            // In a zone the part goes by another channel.
                            resolver.feed(m, |m| message_in(c, at, m, &mut report));
                        }
                    }
                    if let MidiMessage::ProgramChange { program } = message {
                        let c = channels.entry(number).or_default();
                        let program = program.as_int();
                        if c.program.is_some_and(|p| p != program) {
                            report.lost("Program changes after the first of a channel");
                        } else {
                            c.program = Some(program);
                        }
                    }
                    if let Some(m) = live(number, message) {
                        // Zones have been read already, or were chosen.
                        resolver.feed(m, |m| {
                            let c = channels.entry(m.channel() & 15).or_default();
                            message_in(c, at, m, &mut report);
                        });
                        resolver.zones.lower = zoned.lower.and(resolver.zones.lower);
                        resolver.zones.upper = zoned.upper.and(resolver.zones.upper);
                    }
                    count += usize::from(matches!(message, MidiMessage::NoteOn { .. }));
                    ensure!(count <= MAX_TONES, "This MIDI file has too many notes");
                    end = end.max(at);
                }
                _ => {}
            }
        }
        let last = raw as f64 / ticks;
        // All channels of a zone play one part.
        for upper in [false, true] {
            let mine =
                |c: &u8| [Use::Master(upper), Use::Member(upper)].contains(&zoned.channel(*c));
            let list: Vec<u8> = channels.keys().copied().filter(mine).collect();
            let mut whole = Channel::default();
            for number in &list {
                let mut c = channels.remove(number).unwrap_or_default();
                c.release(last, |_| true);
                c.tones.iter_mut().for_each(|t| t.channel = 0);
                whole.join(c);
            }
            if !list.is_empty() {
                // The part goes by its master, which never plays drums.
                channels.insert(if upper { 15 } else { 0 }, whole);
            }
        }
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
    signatures.retain(|k| !said.iter().any(|s| s.0 == k.0));
    signatures.extend(said);
    signatures.sort_by(|a, b| a.0.total_cmp(&b.0));
    song.keys = signatures;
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
/// `m` comes from a resolver, so the notes of a zone hear of their own
/// movements one by one.
fn message_in(c: &mut Channel, at: f64, m: LiveMidi, report: &mut Report) {
    let side = |v: u8| ((i32::from(v) - 64) * 100 / 63).clamp(-100, 100) as i8;
    let fine = |v: u8| Move::Timbre.fit((f32::from(v) - 64.) / 63. * 1000.);
    let share = |v: u8| (i32::from(v.min(127)) * 1000 / 127) as i16;
    match m {
        LiveMidi::On {
            channel,
            key,
            velocity: velocity @ 1..,
        } => {
            // The same key again ends what the pedal held of it.
            c.release(at, |h| h.pedal && h.tone.key == key);
            let mut h = Held {
                tone: Tone {
                    at,
                    len: 0.,
                    key,
                    velocity,
                    channel: channel & 15,
                    expression: sequence::Expression {
                        cents: c.bend.round().clamp(-200., 200.) as i16,
                        timbre: side(c.timbre),
                        ..Default::default()
                    },
                    ops: Default::default(),
                },
                bent: c.bend,
                pedal: false,
                trails: Default::default(),
            };
            let lanes = [Move::Pitch.fit(c.bend as f32), c.pressure, fine(c.timbre)];
            for (k, value) in lanes.into_iter().enumerate() {
                if value != 0 {
                    h.push(at, k, value);
                }
            }
            c.held.push(h);
        }
        LiveMidi::Lift { key, velocity, .. } => {
            let mut all = c.held.iter_mut();
            if let Some(h) = all.find(|h| !h.pedal && h.tone.key == key) {
                h.tone.expression.lift = Some(velocity);
            }
        }
        LiveMidi::Off { key, .. } | LiveMidi::On { key, .. } => {
            let found = c.held.iter().position(|h| !h.pedal && h.tone.key == key);
            if let Some(i) = found {
                if c.pedal {
                    c.held[i].pedal = true;
                } else {
                    let h = c.held.remove(i);
                    c.tones.push(h.finish(at));
                }
            }
        }
        LiveMidi::Bend { value, .. } => {
            c.bend = f64::from(value) / 8192. * c.range;
            for h in &mut c.held {
                let slide = (c.bend - h.bent).round().clamp(-1200., 1200.);
                h.tone.expression.slide = slide as i16;
            }
            c.all(at, None, 0, Move::Pitch.fit(c.bend as f32));
        }
        LiveMidi::Pressure { key, value, .. } => {
            if key.is_none() {
                c.pressure = share(value);
            }
            let v = (i32::from(value) * 100 / 127) as i8;
            let mine = |h: &&mut Held| key.is_none_or(|key| key == h.tone.key);
            let held = c.held.iter_mut().filter(mine);
            held.for_each(|h| h.tone.expression.touch = v);
            c.all(at, key, 1, share(value));
        }
        LiveMidi::Express {
            key, lane, value, ..
        } => {
            if let Some(k) = LANES.iter().position(|l| *l == lane) {
                c.all(at, Some(key), k, value);
            }
        }
        LiveMidi::Control { control, value, .. } => {
            match control {
                64 => {
                    c.pedal = value >= 64;
                    if !c.pedal {
                        c.release(at, |h| h.pedal);
                    }
                }
                120 | 123 => c.release(at, |_| true),
                121 => {
                    (c.pedal, c.bend, c.pressure) = (false, 0., 0);
                    c.release(at, |h| h.pedal);
                    c.all(at, None, 0, 0);
                    c.all(at, None, 1, 0);
                }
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
                    // The brightness that a note begins with.
                    let new = c.held.iter_mut().filter(|h| at - h.tone.at < 0.02);
                    new.for_each(|h| h.tone.expression.timbre = side(value));
                    c.all(at, None, 2, fine(value));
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
#[cfg(test)]
pub fn read(
    path: &Path,
    s: &Session,
    tempo: bool,
    split: Split,
    progress: &Progress,
) -> Result<Music> {
    read_as(path, s, tempo, split, None, progress)
}
/// The same, with these zones in place of whatever the file says.
pub fn read_as(
    path: &Path,
    s: &Session,
    tempo: bool,
    split: Split,
    zones: Option<Zones>,
    progress: &Progress,
) -> Result<Music> {
    let Parsed { song, mut report } = parse(path, split, zones)?;
    let mut base = Session {
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        tempo: s.tempo.clone(),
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
        } else if let Some(own) = first.filter(|b| s.bpm != *b) {
            let own = (own * 100.).round() / 100.;
            report.rough(format!("The file says {own} BPM. Notes follow the project"));
        }
        if song
            .meter
            .iter()
            .any(|m| (m.1, m.2) != (s.meter.into(), s.tempo.under.into()))
        {
            report.lost("Time signatures of the file");
        }
        let clock = Clock::of(s);
        song::flags(&mut base, &song, &clock, &mut report);
        clock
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
    let mut held = format!("{} tracks with {notes} notes", base.tracks.len());
    match base.cues.len() {
        0 => {}
        1 => held += " and 1 marker",
        n => held += &format!(" and {n} markers"),
    }
    report.kept(held);
    report.sort();
    Ok(Music {
        time: tempo.then(|| Tempos::of(&base)),
        tracks: base.tracks,
        cues: base.cues,
        tonal: base.tonal,
        report,
    })
}

// -------------------------------------------------------------- writing

/// Events of one track with their place in ticks. Releases come before
/// attacks, and settings before both.
#[derive(Default)]
struct Events<'a>(Vec<(u64, u32, TrackEventKind<'a>)>);
impl<'a> Events<'a> {
    fn midi(&mut self, at: u64, order: u32, channel: u8, message: MidiMessage) {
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
/// The same with what it does meanwhile, and the frames over which that lasts.
struct Sung {
    note: Heard,
    expression: sequence::Expression,
    from: u64,
    life: u64,
}

/// The notes of a track's arrangement. With `effects`, chance, repeats, note
/// effects and groove are played, and otherwise the notes are as written.
#[cfg(test)]
fn heard(s: &Session, t: &Track, effects: bool) -> Result<Vec<Heard>> {
    Ok(sung(s, t, effects)?.into_iter().map(|n| n.note).collect())
}
fn sung(s: &Session, t: &Track, effects: bool) -> Result<Vec<Sung>> {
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
    // Curves of note effects are followed. What modulators do to them is only
    // known as they play.
    let foreseen = Foreseen::new(s, t).filter(|_| effects);
    let look = |k: usize, frame: u64| {
        let at = frame.saturating_sub(SHIFT);
        foreseen.as_ref().map_or(0., |f| f.at(k, at))
    };
    let look = foreseen.as_ref().map(|_| &look as notefx::Look);
    let mut out: Vec<Sung> = vec![];
    for part in Plan::parts(&t.laid()).iter().filter(|p| !p.silent) {
        let span = part.span(SHIFT);
        let (begin, end) = (part.begin + SHIFT, part.end + SHIFT);
        let mut pass = plan.pass_over(span, part.flow(), part.rings());
        let mut held: BTreeMap<u64, Sung> = BTreeMap::new();
        let mut take = |cue: notefx::Cue| {
            let at = cue.frame.max(begin);
            if cue.on {
                let note = Sung {
                    note: (at, u64::MAX, cue.key, cue.velocity),
                    expression: cue.expression,
                    from: cue.frame,
                    life: cue.glide.max(1),
                };
                held.insert(cue.id, note);
            } else if let Some(mut n) = held.remove(&cue.id) {
                n.note.1 = at;
                out.push(n);
            }
        };
        pass.led(end, look, &mut take, |_| {});
        if end < span.end() {
            pass.close_led(end, look);
        }
        let more = if part.rings() { plan.longest_note() } else { 0 };
        pass.led(end + plan.tail() + more, look, &mut take, |_| {});
        let rest = std::mem::take(&mut held);
        out.extend(rest.into_values().map(|mut n| {
            n.note.1 = end.max(n.note.0 + 1);
            n
        }));
    }
    for n in &mut out {
        let (on, off) = (n.note.0 - SHIFT, n.note.1 - SHIFT);
        (n.note.0, n.note.1) = (on, off.max(on + 1));
        // It may have begun ahead of the song, where a clip cuts it.
        n.from = n.from.wrapping_sub(SHIFT);
    }
    out.sort_by_key(|n| n.note);
    Ok(out)
}

/// The notes of a part that moves its notes one by one, spread over a zone.
/// Frames between two values of a curve: 5 ms, as fine as the older writer.
fn spread(e: &mut Events, notes: &[Sung], zone: Zone, tick: impl Fn(u64) -> u64, port: Option<u8>) {
    const STEP: u64 = 240;
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Step {
        /// A key and how fast it comes up.
        Off(u8, u8),
        Move(u8, Move, i16),
        On(usize),
    }
    if let Some(port) = port {
        // Zones of several parts would share the channels of one port.
        e.meta(0, MetaMessage::MidiPort(port.into()));
    }
    let mut spread = Spreader::new(Channels::Spread { upper: false, zone });
    let mut bytes = vec![];
    spread.setup(&mut bytes);
    let mut order = 0;
    let mut emit = |e: &mut Events, at: u64, bytes: &mut Vec<u8>| {
        for message in midi::messages(bytes) {
            // Everything in the order in which it was said.
            order += 1;
            e.0.push((at, 1 + order, message));
        }
        bytes.clear();
    };
    emit(e, 0, &mut bytes);
    let mut steps: Vec<(u64, Step)> = vec![];
    for (i, n) in notes.iter().enumerate() {
        let (on, off, key, _) = n.note;
        // The same key again ends the one before.
        let next = notes[i + 1..].iter().find(|x| x.note.2 == key);
        let off = off.min(next.map_or(u64::MAX, |x| x.note.0));
        let (a, b) = (tick(on), tick(off).max(tick(on) + 1));
        steps.push((a, Step::On(i)));
        steps.push((b, Step::Off(key, n.expression.lift.unwrap_or(0))));
        for lane in LANES {
            let mut last = lane.fit(value(n, lane, on));
            for at in (on + STEP..off).step_by(STEP as usize) {
                let v = lane.fit(value(n, lane, at));
                if v != last && (a + 1..b).contains(&tick(at)) {
                    steps.push((tick(at), Step::Move(key, lane, v)));
                    last = v;
                }
            }
        }
    }
    steps.sort_unstable();
    for (at, step) in steps {
        match step {
            Step::Off(key, velocity) => spread.lift(key, velocity, &mut bytes),
            Step::Move(key, lane, v) => spread.express(key, lane, v, &mut bytes),
            Step::On(i) => {
                let n = &notes[i];
                let start = LANES.map(|l| (l, l.fit(value(n, l, n.note.0))));
                spread.on(n.note.2, n.note.3, &start, &mut bytes);
            }
        }
        emit(e, at, &mut bytes);
    }
}
/// What a note does in a lane at a frame.
fn value(n: &Sung, lane: Move, at: u64) -> f32 {
    let since = at.wrapping_sub(n.from) as f64;
    n.expression.at(lane, since / n.life as f64)
}
/// Whether a lane leaves its rest anywhere.
fn moves_in(e: &sequence::Expression, lane: Move) -> bool {
    e.points(lane).iter().any(|p| p.1 != lane.rest())
}

/// Steps of a tempo ramp in every quarter note, and in one ramp at most.
const RAMP: f64 = 4.;
const MAX_STEPS: u64 = 2048;

/// Write every track of notes, with tempo, meter, markers, names, programs,
/// levels and pan. Parts with notes that bend, or change pressure or timbre,
/// use MPE. An existing file is kept.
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
    let (count, bytes) = bytes(s, title, None, effects, report)?;
    atomic_file(path, false, |out| Ok(out.write_all(&bytes)?))?;
    Ok(count)
}
/// The same file in memory. With a place for its end it is exactly so long,
/// and does not say what the project does behind that.
pub(super) fn bytes(
    s: &Session,
    title: &str,
    until: Option<u64>,
    effects: bool,
    report: &mut Report,
) -> Result<(usize, Vec<u8>)> {
    let landed = s.without_ranges();
    let s = landed.as_ref().unwrap_or(s);
    let plain = s.flattened();
    let s = plain.as_ref().unwrap_or(s);
    let clock = Clock::of(s);
    let tick = |frame: u64| (clock.beat(frame as f64) * TICKS).round().max(0.) as u64;
    let end = tick(s.end());
    let map = s.sections();
    let mut lead = Events::default();
    lead.meta(0, MetaMessage::TrackName(title.as_bytes()));
    let names: Vec<String> = (0..map.len())
        .map(|i| format!("{SECTION}{}", i + 1))
        .collect();
    let mut told = None;
    for (i, x) in map.iter().enumerate() {
        let at = (x.beats * TICKS).round() as u64;
        // Files only know tempos that stand still, so a ramp is many of them.
        let steps = match x.steady() {
            true => 1,
            false => ((x.span * RAMP).ceil() as u64).clamp(1, MAX_STEPS),
        };
        for k in 0..steps {
            let (from, to) = (k as f64, (k + 1) as f64);
            // The last section has no end.
            let place = |n: f64| match n > 0. {
                true => x.beats + x.span * n / steps as f64,
                false => x.beats,
            };
            let bpm = match steps {
                1 => x.bpm,
                // The one that takes as long as this part of the ramp.
                _ => {
                    let (a, b) = (place(from), place(to));
                    Bpm::from((b - a) * RATE as f64 * 60. / (clock.frame(b) - clock.frame(a)))
                }
            };
            let old = told.replace(bpm);
            if old != Some(bpm) {
                let at = (place(from) * TICKS).round() as u64;
                lead.meta(at, MetaMessage::Tempo(midi::micros(bpm).into()));
            }
        }
        let old = i.checked_sub(1).map(|i| map[i]);
        let same = old.is_some_and(|o| (o.meter, o.under) == (x.meter, x.under));
        // A meter that comes back in the middle of a bar begins a new one.
        if !same || !s.tempo.is_default() && x.lead == 0. {
            let under = x.under.trailing_zeros() as u8;
            // A click on every beat of the meter.
            let click = (96 / x.under).max(1);
            lead.meta(at, MetaMessage::TimeSignature(x.meter, under, click, 8));
        }
        if s.tempo.is_default() && same && old.is_some_and(|o| o.bpm == x.bpm) {
            lead.meta(at, MetaMessage::CuePoint(names[i].as_bytes()));
        }
    }
    for f in &s.cues {
        lead.meta(tick(f.frame), MetaMessage::Marker(f.name.as_bytes()));
    }
    let start = key::Mark {
        frame: 0,
        key: s.tonal.key,
    };
    let keys = [start].into_iter().chain(s.tonal.marks.iter().copied());
    let keys: Vec<_> = keys
        .filter(|m| m.frame > 0 || m.key.is_some())
        .map(|m| {
            let label = m.key.map_or("none".into(), |k| k.label());
            (tick(m.frame), m.key, format!("{KEY}{label}"))
        })
        .collect();
    for (at, key, words) in &keys {
        if let Some(k) = key {
            lead.meta(*at, MetaMessage::KeySignature(k.fifths(), k.minor()));
        }
        lead.meta(*at, MetaMessage::Text(words.as_bytes()));
    }
    let end = end.max(keys.last().map_or(0, |k| k.0));
    let end = end.max(s.cues.last().map_or(0, |f| tick(f.frame)));
    let end = match until.map(tick) {
        Some(until) => {
            lead.0.retain(|e| e.0 == 0 || e.0 < until);
            until
        }
        None => end,
    };
    let header = Header::new(Format::Parallel, Timing::Metrical((TICKS as u16).into()));
    let mut file = Smf::new(header);
    file.tracks.push(lead.finish(end));
    let mut next = 0u8;
    let mut rich = BTreeSet::new();
    let (mut parts, mut zoned, mut channels) = (0, 0u8, false);
    for t in &s.tracks {
        let Ok(seq) = t.sequence() else { continue };
        let notes = sung(s, t, effects)?;
        if notes.is_empty() {
            continue;
        }
        parts += 1;
        let drums = seq.percussive();
        let has = |lane| notes.iter().any(|n| moves_in(&n.expression, lane));
        // Drums keep their channel, where only pressure belongs to a key.
        let zone = !drums && LANES.into_iter().any(has);
        let channel = if drums {
            9
        } else if zone {
            // The master of the zone.
            0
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
        if effects && l.changed_by_plugins() {
            report.rough(
                "What note plug-ins make of the notes is not in the file. \
                 \"Record plug-in notes\" notes it down",
            );
        }
        if zone {
            let pitches = notes.iter().flat_map(|n| n.expression.points(Move::Pitch));
            let far = pitches.map(|p| p.1.unsigned_abs()).max().unwrap_or(0);
            let bend = if far > 4800 { 96 } else { 48 };
            let zone = Zone {
                bend,
                ..Zone::default()
            };
            zoned = zoned.saturating_add(1);
            // Port 1 is for the parts with a channel each.
            let port = Some(zoned.min(127)).filter(|_| s.tracks.len() > 1);
            spread(&mut e, &notes, zone, tick, port);
        }
        for n in notes.iter().filter(|_| !zone) {
            let (on, off, key, velocity) = &n.note;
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
                    vel: n.expression.lift.unwrap_or(64).into(),
                },
            );
            if drums && moves_in(&n.expression, Move::Pressure) {
                let mut last = 0;
                for at in (*on..*off).step_by(240) {
                    let v = (value(n, Move::Pressure, at) * 127. / 1000.) as u8;
                    if v != last {
                        let vel = v.min(127).into();
                        e.midi(tick(at), 4, channel, MidiMessage::Aftertouch { key, vel });
                        last = v;
                    }
                }
            }
        }
        let mut left = vec![Move::Gain, Move::Pan];
        if drums {
            left.extend([Move::Pitch, Move::Timbre]);
        }
        left.retain(|l| has(*l));
        if !left.is_empty() {
            let names: Vec<_> = left.iter().map(|l| l.name().to_lowercase()).collect();
            rich.insert((l.name.clone(), names.join(" and ")));
        }
        channels |= seq.notes.iter().any(|n| !n.ops.mute && n.ops.channel > 0);
        let last = notes.iter().map(|n| tick(n.note.1)).max().unwrap_or(0);
        file.tracks.push(e.finish(end.max(last)));
    }
    let count = parts;
    ensure!(count > 0, "Add notes before exporting MIDI");
    for (name, lanes) in rich {
        report.lost(format!(
            "The {lanes} of single notes on {name:?}, which MIDI has no messages for"
        ));
    }
    if channels {
        report.lost("MIDI channels of single notes, as every track of the file has one of its own");
    }
    if zoned > 0 {
        report.kept(format!(
            "{zoned} of them with bends, pressure and timbre of single notes, as MPE"
        ));
    }
    report.kept(format!("{count} tracks of notes with tempo and meter"));
    report.sort();
    let mut out = vec![];
    file.write_std(&mut out)?;
    Ok((count, out))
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
