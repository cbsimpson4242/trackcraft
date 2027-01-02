// SPDX-License-Identifier: GPL-3.0-or-later
//! Only complete stereo frames cross the device boundary. Disk reads, mixing,
//! WAV writes and state changes happen away from both CPAL callbacks.
//!
//! The timeline always runs at 48 kHz. Playback is converted to the device
//! rate before it is queued, and takes are converted by their writers, so the
//! callbacks carry device frames. Only software monitoring converts inside a
//! callback, from the input's rate straight to the output's.
use crate::session::{self, launcher::road::Road, rest, rig::Way, tempo, Bpm, Fx, Rate, Session, MAX_FRAMES};
use anyhow::{anyhow, bail, ensure, Context, Result};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig,
    SupportedStreamConfigRange,
};
#[cfg(test)]
use hound::{WavReader, WavWriter};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed},
        mpsc, Arc, Once,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use trackcraft_native::{
    dsp::Effect,
    glide::Glide,
    mixer::{BlockMixer, Controls},
    project::{Device as Insert, Project, Track},
    transport::Transport,
};

const BLOCK: usize = 256;
type Frame = [f32; 2];

#[cfg(test)]
pub(crate) mod clip_tests;
#[cfg(test)]
mod cue_tests;
#[cfg(test)]
pub(crate) mod device_tests;
#[cfg(test)]
mod event_op_tests;
#[cfg(test)]
pub(crate) mod event_tests;
#[cfg(test)]
mod follow_tests;
#[cfg(test)]
pub(crate) mod graph_tests;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
pub(crate) mod pace;
#[cfg(test)]
pub mod simulated;
#[cfg(test)]
pub(crate) mod mixed_tests;
#[cfg(test)]
mod note_tools_tests;
#[cfg(test)]
mod repeat_tests;
#[cfg(test)]
mod rates_tests;
#[cfg(test)]
pub(crate) mod same_tests;
#[cfg(test)]
pub(crate) mod size_tests;
#[cfg(test)]
mod rows_tests;
#[cfg(test)]
mod strum_tests;
#[cfg(test)]
mod reshape_tests;
#[cfg(test)]
mod edited_tests;
#[cfg(test)]
mod turned_tests;
#[cfg(test)]
mod unmoved_tests;
#[cfg(test)]
mod shaped_tests;
#[cfg(test)]
pub(crate) mod older_tests;
#[cfg(test)]
pub(crate) mod stage_tests;
#[cfg(test)]
mod tail_tests;
#[cfg(test)]
mod tempo_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod stretch_live_tests;
#[cfg(test)]
mod warp_tests;

pub(crate) mod before;
pub mod audition;
pub mod automation;
pub mod bounce;
mod aside;
mod carry;
mod cells;
pub mod click;
mod crew;
pub mod curves;
mod deck;
pub mod exact;
mod graph;
mod guests;
mod handover;
mod live;
pub(crate) use live::pages;
pub mod hosted;
pub mod instruments;
pub mod io;
pub mod levels;
pub mod ears;
pub mod within;
pub mod load;
pub mod master;
pub mod mastering;
pub mod midiout;
pub mod modular;
pub mod modulation;
/// Automation clips in the slots of the launcher.
pub mod movers;
mod notes;
mod order;
mod patching;
pub mod performance;
pub mod phones;
pub mod plugins;
pub mod pool;
pub mod preview;
mod pulse;
pub mod rate;
pub mod resample;
pub mod rig;
pub mod routing;
mod scenes;
pub mod sound;
mod steer;
pub use steer::MOST as STEER;
mod stems;
pub mod takes;
pub mod trim;
pub mod typed;
pub mod warm;
pub mod wavetable;
pub use deck::Launch;
pub use handover::{Begin, BLEND};
pub use hosted::Sent;
pub use live::{
    board::{number as track_number, Board, Ear},
    urgent::granted as device_granted,
};
pub use performance::automation as curve_value;
use resample::{elapsed, Resampler, RATES};
/// The tests hear the engine at the rate of files.
#[cfg(test)]
pub use crate::session::RATE;
#[cfg(test)]
pub use tests::Listener;
/// The sound of a track ahead of its devices, as late as what they give.
struct Raw {
    wait: sound::Wait,
    pcm: Box<[f32; BLOCK * 2]>,
    /// How much of a block there is, and how much of that comes now.
    at: usize,
    part: usize,
}
impl Raw {
    fn new(late: usize) -> Self {
        Self {
            wait: sound::Wait::new(late),
            pcm: Box::new([0.; BLOCK * 2]),
            at: 0,
            part: 0,
        }
    }
    fn begin(&mut self, part: usize) {
        (self.at, self.part) = (self.at + self.part, part);
    }
    /// The last frames before the part is full are its own. Those ahead of them
    /// only fill the devices, and the wait.
    fn write(&mut self, new: &[f32]) {
        let all = &mut self.pcm[self.at..self.at + self.part];
        let new = &new[new.len().saturating_sub(all.len())..];
        all.copy_within(new.len().., 0);
        let from = all.len() - new.len();
        all[from..].copy_from_slice(new);
        self.wait.run(&mut all[from..]);
    }
    /// The whole block. A track that is off has not written it.
    fn take(&mut self, frames: usize) -> &[f32] {
        self.pcm[self.at + self.part..frames * 2].fill(0.);
        (self.at, self.part) = (0, 0);
        &self.pcm[..frames * 2]
    }
}
struct Source {
    rate: Rate,
    synth: modular::Engine,
    instrument: bool,
    /// An instrument outside of the computer plays the notes instead.
    external: Option<midiout::Tap>,
    /// So do hardware instruments among its devices.
    outboard: Vec<midiout::Tap>,
    notes: Option<notes::Notes>,
    rack: sound::Rack,
    host: Option<plugins::Host>,
    /// What the side inputs of that one hear, if it is an instrument.
    sides: Option<before::Asides>,
    /// Whoever looks at one of them.
    over: Option<sound::overheard::Over>,
    /// Plug-ins between the notes and the instrument, and further outputs of it.
    players: Vec<hosted::Player>,
    outs: Option<hosted::Outs>,
    /// Its sound comes from another track's instrument.
    feed: Option<hosted::Feed>,
    heard: hosted::Heard,
    /// Where the last frames ended, on the timeline and in the performance.
    next: Option<i64>,
    played: Option<u64>,
    lapped: bool,
    /// The notes of a hand go on from this frame over a jump.
    moved_on: Option<u64>,
    sections: Arc<[session::Section]>,
    /// Position in the graph's `groups`.
    group: usize,
    gain: f32,
    post: [f32; BLOCK],
    envelope: automation::Envelope,
    /// Devices whose settings move, taken over from the mixer.
    inserts: Option<automation::Inserts>,
    modulation: Option<Box<modulation::run::Engine>>,
    /// Tells others about its notes, if anybody listens.
    mouth: Option<Box<modulation::Mouth>>,
    deck: deck::Deck,
    /// What automation was told last: what plays, and how far the performance
    /// is ahead of the timeline.
    told: Option<(u64, u64)>,
    held: Option<performance::again::Held>,
    bus: bool,
    duck: bool,
    reel: deck::Reel,
    clips: Vec<session::Clip>,
    /// Clips of audio that come in behind its instrument or its devices. The
    /// chains of a container have none.
    aside: Option<Box<aside::Aside>>,
    /// Sound from outside that is heard in place of clips, for the monitor.
    outside: Option<Box<[Frame; BLOCK]>>,
    /// Deactivated, and never read.
    asleep: bool,
    /// Only its place: another graph plays it, see `live`.
    away: bool,
    /// Reads ahead for the source that is in its place there.
    scout: Option<Box<live::change::Scout>>,
    /// The instrument is deactivated: notes go on to whoever takes them, and
    /// make no sound of their own.
    hollow: bool,
    /// A bounce that wants what the instrument plays, ahead of the devices.
    ear: Option<Box<bounce::Ear>>,
    /// Chains with instruments of their own that play instead of one.
    rig: Option<rig::Engine>,
    /// Tracks whose notes it takes.
    guests: Vec<guests::Guest>,
    /// What it has ahead of its devices, if someone listens to that.
    raw: Option<Raw>,
    /// The key that its devices give to the strip, and how far it is heard.
    given_key: Option<Box<[Raw; 2]>>,
    /// Notes that a replacer found, for it to play right away, and how late
    /// they are.
    given: Vec<session::notefx::Told>,
    moved: Vec<live::hands::Moved>,
    base: usize,
    prompt: bool,
    /// Where its voltages wait for the mix.
    hubs: Vec<std::sync::Arc<io::volts::Hub>>,
    /// The inputs that it reads voltages from.
    gauges: Vec<std::sync::Arc<io::bay::Loop>>,
    /// Another pad has choked it.
    cut: rig::Cut,
    /// Without any length: how it begins where it goes on at another moment.
    soft: sound::Wait,
    /// What a hand plays here goes on from a graph before this one, and its
    /// strip has yet to do so.
    handed: bool,
}

impl Source {
    /// Prepare what track `i` plays, or, as `inner`, a chain in its place.
    fn made(
        s: &Session,
        i: usize,
        when: deck::When,
        map: &Arc<[session::Section]>,
        mut own: (Vec<automation::Line>, Option<Box<modulation::run::Engine>>),
        inner: bool,
    ) -> Result<Box<Self>> {
        let lane = &s.tracks[i].lane;
        // The chains come first, while little is on the stack: there may be
        // many inside of each other.
        let rig = match lane.rig_played().is_some() {
            true => rig::Engine::new(s, i, when, map, &mut own.0)?,
            false => None,
        };
        Self::around(s, i, when, map, own, inner, rig)
    }
    /// Everything but the chains that it has.
    #[inline(never)]
    fn around(
        s: &Session,
        i: usize,
        when: deck::When,
        map: &Arc<[session::Section]>,
        (mut lines, modulation): (Vec<automation::Line>, Option<Box<modulation::run::Engine>>),
        inner: bool,
        rig: Option<rig::Engine>,
    ) -> Result<Box<Self>> {
        let t = &s.tracks[i];
        let lane = &t.lane;
        let media = t
            .media
            .reader_at(s.rate)
            .with_context(|| format!("Source changed: {}", lane.name))?;
        let tape = t.tape.as_ref().filter(|_| !inner).map(|m| m.reader_at(s.rate));
        let tape = tape.transpose().context("The audio of a track with notes has changed")?;
        // Only the track's own instrument has outputs for other tracks.
        let further = if inner { 0 } else { s.outs_of(i) };
        let rigged = lane.rig_played().is_some_and(|r| !r.kind.beside());
        let mut host = lane
            .plugin
            .as_ref()
            .filter(|_| !lane.bypass)
            .map(|p| plugins::Host::for_mix(p, further, s.rate))
            .transpose()?;
        let players = hosted::Player::all(s, lane, &mut lines)?;
        let heard = hosted::Heard::new(i, lane, &mut lines, s.rate);
        if let (Some(host), Some(plugin)) = (&mut host, &lane.plugin) {
            use automation::Param::Plugin;
            host.bind(
                automation::take(&mut lines, |p| matches!(p, Plugin { .. })),
                plugin,
            );
        }
        let sides = host.as_ref().zip(lane.plugin.as_ref());
        let sides = sides.filter(|(_, p)| p.instrument());
        let sides = sides.map(|(host, p)| before::Asides::new(s, p, host));
        ensure!(
            host.as_ref().is_none_or(|p| p.latency() <= s.rate.hz() * 2),
            "Plugin latency exceeds two seconds"
        );
        let instrument = !lane.bypass
            && !rigged
            && lane
                .plugin
                .as_ref()
                .is_some_and(plugins::Plugin::instrument);
        if instrument {
            ensure!(
                t.sequence().is_ok(),
                "Choose a MIDI track for {}",
                lane.name
            );
        }
        let out = lane.midi.output.as_ref().filter(|_| t.sequence().is_ok());
        let outboard = midiout::Tap::outboard(i, t, s.rate);
        // Note effects hand their notes to a plug-in or a patch.
        let hollow = lane.hollow();
        let hosted = instrument || rigged || out.is_some() || hollow || !outboard.is_empty();
        ensure!(
            players.is_empty() || !rigged,
            "Note plug-ins cannot play into a container. Put them into its chains instead"
        );
        ensure!(
            players.is_empty() || hosted || lane.modular.active(),
            hosted::NOBODY
        );
        let mut notes = notes::Notes::prepare(s, t, hosted, map.clone())?;
        let live = performance::moving(s, i, hosted, &mut notes, &mut lines)?;
        let external = out.map(|o| {
            let control = |p: &automation::Param| matches!(p, automation::Param::Control(_));
            midiout::Tap::new(i, o, automation::take(&mut lines, control), s.rate)
        });
        let outside = external.is_some() || !outboard.is_empty();
        if let Some(notes) = notes.as_mut().filter(|_| outside) {
            notes.whole = true;
        }
        if let Some(notes) = notes.as_mut() {
            notes.ends = sound::volts::score::asked(&lane.sound).then(|| Vec::with_capacity(1024));
        }
        let envelope = automation::Envelope::new(s, i, &mut lines);
        let mut synth = modular::Engine::wide(&lane.modular, s.bpm, s.rate, patching::pans(t))?;
        let node = |p: &automation::Param| matches!(p, automation::Param::Node { .. });
        synth.bind(automation::take(&mut lines, node));
        synth.keyed(s.tonal.line());
        synth.seek_sides(s);
        let mut rack = sound::Rack::at(&lane.sound, s.bpm, s.rate)?;
        rack.bind(lines);
        rack.follow_near(modulation.iter().flat_map(|m| m.near()));
        Ok(Box::new(Source {
            rate: s.rate,
            players,
            outs: host.as_ref().and_then(|h| hosted::Outs::new(h, further)),
            feed: s.feeder(i).filter(|_| !inner).map(hosted::Feed::new),
            heard,
            instrument,
            external,
            outboard,
            synth,
            envelope,
            inserts: None,
            modulation,
            mouth: None,
            notes,
            rack,
            host,
            sides,
            over: None,
            next: None,
            played: None,
            lapped: false,
            moved_on: None,
            deck: deck::Deck::new(i, s, when, map.clone()),
            sections: map.clone(),
            group: 0,
            gain: 1.,
            post: [1.; BLOCK],
            bus: false,
            duck: false,
            told: None,
            held: None,
            reel: deck::Reel::new(media, live).with(tape),
            clips: s.spelled(t).laid().into_owned(),
            aside: (!inner).then(|| Box::new(aside::Aside::new())),
            outside: None,
            asleep: lane.rest.track,
            hollow,
            ear: None,
            rig,
            guests: guests::Guest::all(s, i, when, map)?,
            raw: None,
            given_key: None,
            away: false,
            scout: None,
            given: Vec::with_capacity(live::hands::room(BLOCK)),
            moved: Vec::with_capacity(if live::hands::Open::now() { live::hands::MOVES } else { 0 }),
            base: 0,
            prompt: false,
            hubs: vec![],
            gauges: vec![],
            cut: rig::Cut::default(),
            soft: sound::Wait::default(),
            handed: false,
        }))
    }
    /// Everything that follows the song does so with the sound that is there:
    /// behind an instrument or a device with a latency it comes later.
    fn settle(&mut self) {
        self.inner().for_each(|c| c.source.settle());
        self.line_aside();
        let rig = self.rig.as_ref().map_or(0, |r| r.late) + self.base;
        if rig > 0 {
            self.envelope.behind(rig);
            self.synth.visit(&mut |l| l.behind(rig));
            self.rack.behind(rig);
        }
        // What comes from another track is late to begin with.
        let fed = if self.feed.is_some() { BLOCK } else { 0 };
        if fed > 0 {
            self.envelope.behind(fed);
            self.rack.behind(fed);
        }
        let held = self.rack.delay() - self.rack.ahead() + fed + rig;
        if let Some(inserts) = &mut self.inserts {
            inserts.visit(&mut |l| l.behind(held));
        }
        let Some(host) = &mut self.host else { return };
        if self.instrument {
            let late = host.latency() as usize + self.base;
            self.envelope.behind(late);
            self.synth.visit(&mut |l| l.behind(late));
            self.rack.behind(late);
        } else {
            let late = self.rack.delay() + fed + rig;
            host.visit(&mut |l| l.behind(late));
        }
    }
    /// Have clips of audio wait for as long as what they are added to.
    fn line_aside(&mut self) {
        let host = self.host.as_ref().map_or(0, |h| h.latency() as usize);
        let rig = self.rig.as_ref().map_or((0, true), |r| (r.late, r.beside));
        let played = match self.instrument {
            true => host,
            false if !rig.1 => rig.0,
            false => 0,
        };
        let whole = host + rig.0 + self.rack.delay();
        self.aside.iter_mut().for_each(|a| a.late(played, whole));
    }
    /// Whether the patch plays the notes. One that listens to the sound of the
    /// track is there for that, like the devices behind it.
    fn patched(&self) -> bool {
        !self.instrument && self.notes.is_some() && self.synth.plays()
    }
    /// A track's signal as the mixer takes it.
    fn pull(&mut self, span: std::ops::Range<i64>, dst: &mut [f32]) -> Result<()> {
        let start = span.start as u64;
        self.outs.iter_mut().for_each(hosted::Outs::begin);
        self.raw.iter_mut().for_each(|r| r.begin(dst.len()));
        let given = self.given_key.iter_mut().flat_map(|g| &mut g[..]);
        given.for_each(|r| r.begin(dst.len()));
        self.aside.iter_mut().for_each(|a| a.ask(dst.len()));
        self.begin_spouts(dst.len());
        self.read(span, dst)?;
        self.outs.iter_mut().for_each(|o| o.finish(dst.len()));
        if let Some(inserts) = &mut self.inserts {
            inserts.process(dst, start);
        }
        if let Some(aside) = &mut self.aside {
            aside.finish(dst);
        }
        self.soft.run(dst);
        Ok(())
    }
    /// What its plug-ins ahead of the sound hear.
    fn asides(&self) -> impl Iterator<Item = &before::Asides> {
        self.players.iter().map(|p| &p.sides).chain(&self.sides)
    }
    fn asides_mut(&mut self) -> impl Iterator<Item = &mut before::Asides> {
        let players = self.players.iter_mut().map(|p| &mut p.sides);
        players.chain(&mut self.sides)
    }
    /// Something on this track listens to another one.
    fn tied(&self) -> bool {
        self.outboards()
            || self.prompts()
            || self.synth.apart()
            || self.asides().any(|a| a.apart())
            || self.modulation.as_ref().is_some_and(|m| m.tied())
    }
    fn visit(&mut self, f: automation::Visit) {
        self.envelope.visit(f);
        self.synth.visit(f);
        self.rack.visit(f);
        if let Some(host) = &mut self.host {
            host.visit(f);
        }
        self.players.iter_mut().for_each(|p| p.visit(f));
        self.heard.visit(f);
        if let Some(inserts) = &mut self.inserts {
            inserts.visit(f);
        }
        self.reel.visit(f);
        if let Some(notes) = &mut self.notes {
            notes.visit(f);
        }
        if let Some(tap) = &mut self.external {
            tap.visit(f);
        }
        if let Some(m) = &mut self.modulation {
            m.visit(f);
        }
        if let Some(rig) = &mut self.rig {
            rig.visit(f);
        }
    }
}

/// How many settings of the first track modulators move in the engine.
#[cfg(test)]
pub(crate) fn swayed(s: &Session) -> Result<usize> {
    let mut count = 0;
    let mut g = Graph::new(s, 0, false)?;
    g.sources[0].visit(&mut |l| count += usize::from(l.sways()));
    Ok(count)
}

pub struct Graph {
    rate: Rate,
    router: Option<routing::Router>,
    spans: Vec<routing::Stretch>,
    sections: Vec<session::Section>,
    end: u64,
    /// Where the cursor stops, and performance frames rendered so far.
    limit: u64,
    now: u64,
    /// The numbered groups in use, so unused ones cost nothing per sample.
    groups: Vec<Group>,
    /// How far they follow with every frame, up and down.
    ease: [f32; 2],
    routed: bool,
    mixer: BlockMixer,
    cursor: Transport,
    sources: Vec<Source>,
    master: f32,
    /// That on its way from one value to the next.
    lift: Glide<1>,
    /// Something is faded in this step.
    veiled: bool,
    /// Those that listen to other tracks have their last block already.
    heard: bool,
    /// Blocks run ahead to make up for latency on buses.
    ahead: routing::align::Ahead,
    /// Threads that share the work, how they do, and what each part costs.
    pool: Option<pool::Pool>,
    plan: graph::Plan,
    costs: Option<Arc<load::Costs>>,
    /// Frames that plug-ins may ring on for past the end.
    tail: u64,
    /// The crossfader and the levels of the cue.
    desk: master::Desk,
    /// What is cued, in step with the block that was finished last.
    cue: Box<[Frame; BLOCK]>,
    /// The scene that plays and what follows it.
    scenes: scenes::Scenes,
    /// What plays automation clips from slots.
    movers: Vec<movers::Mover>,
    /// What of each track and bus is deactivated.
    marks: rest::Marks,
    /// Hardware among the devices, if it can be reached.
    crane: Option<io::bay::Crane>,
    /// Frames of the last step.
    stepped: usize,
    /// It is one part of a project, and meets the other one here.
    joint: Option<Box<live::Joint>>,
}

/// A numbered group's sum over one block, and what it does to ducked tracks.
#[derive(Clone)]
struct Group {
    sum: [Frame; BLOCK],
    duck: [f32; BLOCK],
    envelope: f32,
}
impl Group {
    const EMPTY: Self = Self {
        sum: [[0.; 2]; BLOCK],
        duck: [1.; BLOCK],
        envelope: 0.,
    };
    /// Turn the ducked tracks down while the group is loud.
    fn follow(&mut self, frames: usize, [up, down]: [f32; 2]) {
        let envelope = &mut self.envelope;
        for (sum, duck) in self.sum[..frames].iter().zip(&mut self.duck) {
            let peak = sum[0].abs().max(sum[1].abs());
            let rate = if peak > *envelope { up } else { down };
            *envelope += rate * (peak - *envelope);
            *duck = 1. / (1. + 6. * *envelope);
        }
    }
}
impl Source {
    fn add_to(&self, groups: &mut [Group], stem: &[f32]) {
        let sum = groups[self.group].sum.iter_mut();
        for (sum, x) in sum.zip(stem.chunks_exact(2)) {
            sum[0] += x[0] * self.gain;
            sum[1] += x[1] * self.gain;
        }
    }
    fn take_gain(&mut self, groups: &[Group], frames: usize) {
        if self.bus {
            self.post[..frames].fill(self.gain);
        } else if self.duck {
            self.post[..frames].copy_from_slice(&groups[self.group].duck[..frames]);
        } else {
            self.post[..frames].fill(1.);
        }
    }
}

/// Numbered groups and their ducking, from post-fader track signals.
fn group_gains<'a>(
    sources: &mut [Source],
    groups: &mut [Group],
    ease: [f32; 2],
    frames: usize,
    stem: impl Fn(usize) -> &'a [f32],
) {
    for group in groups.iter_mut() {
        group.sum[..frames].fill([0.; 2]);
    }
    for (j, source) in sources.iter().enumerate().filter(|(_, s)| s.bus) {
        source.add_to(groups, &stem(j)[..frames * 2]);
    }
    groups.iter_mut().for_each(|g| g.follow(frames, ease));
    for source in sources.iter_mut() {
        source.take_gain(groups, frames);
    }
}

impl Graph {
    /// Go on at another tempo from here on, in a graph that never jumps.
    pub(in crate::audio) fn pace(&mut self, bpm: session::Bpm) {
        let at = self.cursor.position().max(0) as u64;
        let last = *session::tempo::at(&self.sections, at);
        if last.bpm == bpm {
            return;
        }
        // Delayed parts may still ask for what was some seconds ago.
        let while_ago = 8 * last.rate.u64();
        self.sections
            .retain(|s| s.end + while_ago > at && s.frame < at);
        if let Some(s) = self.sections.last_mut() {
            s.end = at;
        }
        let beats = last.beat_at(at as f64);
        self.sections.push(session::Section {
            beats,
            lead: last.lead + beats - last.beats,
            frame: at,
            exact: at as f64,
            bpm,
            to: bpm,
            ..last
        });
        let map: Arc<[session::Section]> = self.sections.clone().into();
        self.sources
            .iter_mut()
            .for_each(|s| s.sections = map.clone());
    }
}
/// Split the next frames at loops and tempo sections.
fn stretches(
    spans: &mut Vec<routing::Stretch>,
    sections: &[session::Section],
    mut clock: Transport,
    mut now: u64,
    frames: usize,
) {
    spans.clear();
    let mut left = frames;
    while let Some(mut span) = clock.next_span(left) {
        left -= (span.end - span.start) as usize;
        while span.start < span.end {
            let at = span.start as u64;
            let section = sections[sections.partition_point(|s| s.frame <= at) - 1];
            let end = (span.end as u64).min(section.end);
            spans.push((at, (end - at) as usize, section, now - at));
            now += end - at;
            span.start = end as i64;
        }
    }
}

/// Every track streams from its own file, and an edit during playback opens
/// the next graph beside the current one. The usual soft limit of 1024 open
/// files is too low for that in a large session, so use what the system allows.
fn allow_open_files() {
    static ONCE: Once = Once::new();
    #[repr(C)]
    struct Limit {
        soft: u64,
        hard: u64,
    }
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    ONCE.call_once(|| {
        extern "C" {
            fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
            fn setrlimit(resource: i32, limit: *const Limit) -> i32;
        }
        const NOFILE: i32 = 7;
        const WANTED: u64 = 1 << 16;
        let mut limit = Limit { soft: 0, hard: 0 };
        // SAFETY: both calls take a pointer to a live value of the C layout.
        unsafe {
            if getrlimit(NOFILE, &mut limit) == 0 && limit.soft < WANTED {
                limit.soft = WANTED.min(limit.hard);
                setrlimit(NOFILE, &limit);
            }
        }
    });
}

impl Graph {
    fn set_controls(&mut self, track: usize, controls: Controls) {
        match &mut self.router {
            Some(router) => router.set_controls(&mut self.mixer, track, controls),
            None => {
                self.mixer.set_controls(track, controls);
            }
        }
    }
    /// Reach the running lines of one parameter.
    fn line(
        &mut self,
        owner: automation::Owner,
        param: &automation::Param,
        mut act: impl FnMut(&mut automation::Line),
    ) {
        // What is laid over a setting is part of its line.
        let param = param.base();
        if let automation::Owner::Track(i) = owner {
            if let Some(s) = self.sources.get_mut(i) {
                s.reach(param, &mut act);
            }
            self.copies(i, &mut |s| s.reach(param, &mut act));
        }
        let mut f = |l: &mut automation::Line| {
            if l.param == *param {
                act(l);
            }
        };
        if let automation::Param::Global(_) = param {
            return self.knobs(&mut f);
        }
        if owner == automation::Owner::PROJECT {
            self.desk.visit(&mut f);
        } else if let Some(router) = &mut self.router {
            router.visit(owner, &mut f);
        }
    }
    /// Hear these tracks and buses on the cue, and no others.
    fn listen_to(&mut self, tracks: &[bool], buses: &[(u16, bool)]) {
        for (i, on) in tracks.iter().enumerate() {
            self.mixer.listen(i, *on);
        }
        if let Some(router) = &mut self.router {
            buses.iter().for_each(|(id, on)| router.cue(*id, *on));
        }
    }
    /// Take the next block of what is about to change, or just has, from one
    /// gain to another.
    fn veil(&mut self, turning: &rest::Turning, gains: [f32; 2]) {
        self.veil_for(turning, gains, BLOCK);
    }
    /// The same for a step of so many frames. What goes into the devices is
    /// faded as well, or a new echo would begin with a step.
    fn veil_for(&mut self, turning: &rest::Turning, gains: [f32; 2], frames: usize) {
        for &i in &turning.tracks {
            self.mixer.veil(i, gains[0], gains[1]);
            if let Some(source) = self.sources.get_mut(i) {
                source.all(&mut |s| {
                    s.rack.brim(Some((gains, frames)));
                    s.inserts.iter_mut().for_each(|x| x.brim(Some(gains)));
                });
            }
        }
        if let Some(router) = &mut self.router {
            let buses = turning.buses.iter();
            buses.for_each(|id| router.veil(*id, gains, frames));
        }
        self.veiled |= !turning.is_empty();
    }
    /// The step is over, also for whoever had nothing to play in it.
    fn unveil(&mut self) {
        if std::mem::take(&mut self.veiled) {
            for source in &mut self.sources {
                source.all(&mut |s| {
                    s.rack.brim(None);
                    s.inserts.iter_mut().for_each(|x| x.brim(None));
                });
            }
            self.router.iter_mut().for_each(|r| r.unveil());
        }
    }
    fn track_peak(&self, track: usize) -> f32 {
        if let Some(router) = &self.router {
            let [l, r] = router.level(track);
            return l.max(r);
        }
        let stem = self.mixer.stem(track).unwrap();
        stem.iter().fold(0f32, |max, v| max.max(v.abs()))
    }
    pub fn new(s: &Session, start: u64, cycle: bool) -> Result<Self> {
        Self::leading(s, start, cycle, (0, 0))
    }
    /// The same with a mix at least `lead` frames behind the cursor, for taking
    /// over from a graph that has already run so far ahead. With `spare` it is
    /// that much further behind than it has to be.
    fn leading(
        s: &Session,
        start: u64,
        cycle: bool,
        ahead: (usize, usize),
    ) -> Result<Self> {
        Self::open_at(s, start, cycle, ahead, false)
    }
    /// The same, which may begin `past` the arrangement where launched clips go
    /// on there.
    fn open_at(
        s: &Session,
        start: u64,
        cycle: bool,
        ahead: (usize, usize),
        past: bool,
    ) -> Result<Self> {
        hosted::neighbours(s);
        Self::cut(s, start, cycle, ahead, past, None)
    }
    /// The same for one part of a project.
    fn cut(
        s: &Session,
        start: u64,
        cycle: bool,
        (lead, spare): (usize, usize),
        past: bool,
        part: Option<&live::Part>,
    ) -> Result<Self> {
        let mut marks = rest::Marks::of(s);
        before::mark(s, &mut marks);
        let s = &*s.awake();
        let _begun = plugins::begin::Begun::at(s, start);
        let end = s.end();
        let tail = hosted::longest(s, cycle);
        let own = part.map(|p| p.split.part(s, p.side));
        let s = own.as_ref().unwrap_or(s);
        ensure!(start < end || past, "Move the cursor inside the arrangement");
        let reach = end.max(start + 1);
        s.check_posts()?;
        allow_open_files();
        // Tracks outside the groups share the first entry without reading it.
        let mut numbers: Vec<_> = s
            .tracks
            .iter()
            .filter(|t| t.lane.bus || t.lane.duck)
            .map(|t| t.lane.group)
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut cursor = Transport::new(0..reach as i64).unwrap();
        cursor.seek(start as i64).unwrap();
        if cycle {
            let (from, to) = s.cycle_range();
            cursor.set_loop(Some(from as i64..to as i64)).unwrap();
        }
        let mut tracks = vec![];
        let mut sources = vec![];
        let map: Arc<[session::Section]> = s.sections().into();
        let when = deck::When::of(s, start, cycle);
        let movers = movers::all(s, when, &map);
        for (i, t) in s.tracks.iter().enumerate() {
            let _hands = live::hands::Open::enter(part.is_some_and(|p| p.plays(i)));
            let lane = &t.lane;
            let owner = automation::Owner::Track(i);
            let mut lines = automation::lines(s, owner);
            let modulation = modulation::run::Engine::new(s, owner, &mut lines);
            let mut devices = vec![];
            let mut ids = vec![];
            if lane.fx != Fx::Dry {
                let mut params = serde_json::Map::new();
                params.insert("cutoff".into(), lane.cutoff.into());
                let kind = match lane.fx {
                    Fx::Filter => "filter",
                    Fx::Drive => "drive",
                    Fx::Delay => "delay",
                    Fx::Dry => unreachable!(),
                };
                devices.push(Insert {
                    kind: kind.into(),
                    enabled: true,
                    params,
                });
                ids.push((0, lane.fx));
            }
            for (id, device) in automation::devices(lane).filter(|(_, d)| d.enabled) {
                let mut params = serde_json::Map::new();
                let kind = match device.fx {
                    Fx::Dry => continue,
                    Fx::Filter => {
                        params.insert("cutoff".into(), device.amount.into());
                        "filter"
                    }
                    Fx::Drive => {
                        params.insert("drive".into(), device.amount.into());
                        "drive"
                    }
                    Fx::Delay => {
                        params.insert("time".into(), device.amount.into());
                        params.insert("feedback".into(), device.feedback.into());
                        params.insert("mix".into(), device.mix.into());
                        "delay"
                    }
                };
                devices.push(Insert {
                    kind: kind.into(),
                    enabled: true,
                    params,
                });
                ids.push((id, device.fx));
            }
            let effects = || {
                let made = devices.iter().map(|d| Effect::new(d, s.rate.hz(), s.bpm.f64(), 2));
                ids.iter().zip(made).map(|(d, e)| (d.0, d.1, e)).collect()
            };
            // A project in the older form keeps the delays that it was heard
            // with, all at its first tempo.
            let older = s.tempo.is_default();
            let beats = if older { &map[..1] } else { &map[..] };
            let inserts = automation::Inserts::new(lane, effects, beats, &mut lines);
            if inserts.is_some() {
                devices.clear();
            }
            let room = lines.iter().any(|l| l.param == automation::Param::Room);
            tracks.push(Track {
                name: lane.name.clone(),
                volume: lane.volume,
                pan: lane.pan,
                mute: lane.mute,
                solo: lane.solo,
                devices,
                clips: vec![],
                phase: false,
                mono: false,
                automation: vec![],
                // A room send that moves is the router's to do.
                send: if room { 0. } else { lane.send },
            });
            sources.push(Source {
                inserts,
                group: numbers.binary_search(&lane.group).unwrap_or(0),
                gain: s.group_gain(lane.group),
                bus: lane.bus,
                duck: lane.duck,
                ..*Source::made(s, i, when, &map, (lines, modulation), false)?
            });
        }
        let p = Project {
            name: String::new(),
            bpm: s.bpm.f64(),
            master: 1.,
            sources: vec![],
            tracks,
            warnings: vec![],
            sample_rate: Some(s.rate.hz()),
            channels: Some(2),
            normalize_lufs: None,
            ceiling_db: None,
            range: None,
        };
        let channels = vec![2; s.tracks.len()];
        let mut mixer = BlockMixer::prepare(&p, s.rate.hz(), BLOCK, &channels, 2, 1.)?;
        // Others may have to wait for a track that cannot be read ahead.
        let tied = |s: &Source| s.tied() && s.rack.latency() > 0 || s.tardy().1 > 0 || s.prompts();
        let fed = |s: &Source| s.feed.is_some();
        // So is a strip with a stem type, for the trim of that type.
        let wanted = lead + spare > 0 || s.typed() || sources.iter().any(|s| tied(s) || fed(s));
        let mut router = routing::Router::wanted(s, s.bpm, wanted, part)?;
        let mut ahead = Default::default();
        if let Some(router) = &mut router {
            router.prepare(&mut mixer);
            router.spare = spare;
            router.exact = part.is_some_and(|p| p.side == live::Side::Live);
            router.floor = part.map_or(vec![], |p| p.floor.clone());
            ahead = router.line_up(&mut sources, lead);
        }
        sources.iter_mut().for_each(Source::settle);
        for s in &mut sources {
            // The outputs leave in time with the rack that the main one goes to.
            let ahead = s.rack.ahead();
            s.outs.iter_mut().for_each(|o| o.hold(ahead));
        }
        for (i, s) in sources.iter_mut().enumerate() {
            let host = s.host.as_ref().map_or(0, |h| h.latency() as usize);
            let host = host + s.tardiness();
            marks.pace(i, [s.rack.delay(), s.rack.ahead(), host]);
        }
        if tail > 0 {
            cursor = Transport::new(0..reach.max(end + tail) as i64).unwrap();
            cursor.seek(start as i64).unwrap();
        }
        for (i, t) in s.tracks.iter().enumerate() {
            mixer.listen(i, t.lane.routing.cue);
        }
        let late = router.as_ref().map_or(0, |r| r.lead);
        let mut graph = Self {
            rate: s.rate,
            desk: master::Desk::new(s, late),
            cue: Box::new([[0.; 2]; BLOCK]),
            scenes: scenes::Scenes::new(s),
            movers,
            marks,
            pool: None,
            plan: graph::Plan::new(&sources, router.as_ref())?,
            costs: None,
            router,
            spans: Vec::with_capacity(BLOCK),
            end,
            limit: end,
            now: start,
            sections: s.sections(),
            groups: vec![Group::EMPTY; numbers.len()],
            ease: [0.01, 0.0002].map(|k| s.rate.ease(k)),
            routed: sources.iter().any(|s| s.bus),
            mixer,
            cursor,
            sources,
            master: s.master,
            lift: Glide::new(trackcraft_native::mixer::moment(s.rate.hz())),
            veiled: false,
            heard: false,
            ahead,
            tail,
            crane: None,
            stepped: 0,
            joint: None,
        };
        graph.plug_in();
        graph.limit += tail;
        graph.tie();
        graph.tell_transport(s, cycle);
        Ok(graph)
    }

    /// Render one block at the cursor. `block` lines it up with the song.
    fn step(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        if self.pool.is_some() || self.joint.is_some() {
            return self.spread(out);
        }
        self.open_end();
        self.turn_scenes();
        self.turn_movers();
        // The mixer still has what every track played in the last block.
        patching::feed(&mut self.sources, &self.mixer, self.router.as_ref());
        self.overhear();
        hosted::pass_outs(&mut self.sources);
        let mut laps = performance::Laps::new(self.now);
        let now = self.now;
        let costs = self.costs.as_deref();
        let sources = &mut self.sources;
        // Past the end the sources and buses run on until nothing is under way.
        let mut beyond = self.ahead.run_on(&mut self.cursor, BLOCK);
        let cursor = beyond.as_mut().map_or(&mut self.cursor, |b| &mut b.0);
        let clock = cursor.clone();
        let pcm = self
            .mixer
            .process_timeline(cursor, |track, span, dst| -> Result<()> {
                let began = costs.map(|_| std::time::Instant::now());
                sources[track].deck.shift = laps.shift(track, &span);
                let done = sources[track].pull(span, dst);
                if let Some((costs, began)) = costs.zip(began) {
                    costs.add(track, began);
                }
                done
            })?;
        let frames = pcm.len() / 2;
        performance::finish_block(&mut self.now, frames, sources);
        // Bus effects and the crossfader follow the same loops and tempo
        // sections as tracks.
        stretches(&mut self.spans, &self.sections, clock, now, frames);
        self.desk.run(&self.spans, frames);
        if let Some(router) = &mut self.router {
            for (i, source) in sources.iter_mut().enumerate() {
                for s in source.spouts() {
                    if let Some(raw) = &mut s.late {
                        router.load_spout(i, s.to, raw.take(frames));
                    }
                }
            }
            for (i, source) in sources.iter_mut().enumerate() {
                if let Some(given) = &mut source.given_key {
                    router.load_given(i, given.each_mut().map(|g| g.take(frames)));
                }
            }
            router.load(&self.mixer, &self.spans, frames);
            for (i, source) in sources.iter_mut().enumerate() {
                if let Some(raw) = &mut source.raw {
                    router.load_raw(i, raw.take(frames));
                }
            }
            if self.routed {
                group_gains(sources, &mut self.groups, self.ease, frames, |i| router.track(i));
                for (i, source) in sources.iter().enumerate() {
                    router.scale(i, &source.post);
                }
            }
            router.run(&self.desk, &self.spans, frames, costs);
            router.pass_keys(sources, frames);
            router.pass_ears(sources, frames);
            router.trouble()?;
            for (i, dst) in out.iter_mut().take(frames).enumerate() {
                *dst = [0.; 2];
                for j in (0..router.len()).filter(|&j| router.direct(j)) {
                    let stem = router.stem(j);
                    dst[0] += stem[2 * i];
                    dst[1] += stem[2 * i + 1];
                }
            }
            graph::lift(&mut self.lift, self.master, &mut out[..frames]);
            graph::listen(&mut self.cue, frames, &self.mixer, Some(router));
            self.desk.hear(&out[..frames]);
            return Ok(beyond.map_or(frames, |b| b.1));
        }
        if !self.routed {
            for (dst, src) in out.iter_mut().zip(pcm.chunks_exact(2)) {
                *dst = [src[0], src[1]];
            }
            graph::lift(&mut self.lift, self.master, &mut out[..frames]);
            graph::listen(&mut self.cue, frames, &self.mixer, None);
            self.desk.hear(&out[..frames]);
            return Ok(frames);
        }
        // Post-fader key sums and gains are shared with the stem writer.
        let mixer = &self.mixer;
        group_gains(sources, &mut self.groups, self.ease, frames, |i| {
            mixer.stem(i).unwrap()
        });
        for (i, dst) in out.iter_mut().take(frames).enumerate() {
            *dst = [0.; 2];
            for (j, source) in sources.iter().enumerate() {
                let stem = mixer.stem(j).unwrap();
                for ch in 0..2 {
                    dst[ch] += stem[2 * i + ch] * source.post[i];
                }
            }
        }
        graph::lift(&mut self.lift, self.master, &mut out[..frames]);
        graph::listen(&mut self.cue, frames, &self.mixer, None);
        self.desk.hear(&out[..frames]);
        Ok(frames)
    }
}

/// The mix as the engine makes it, 48 kHz float up to the last clip, or a
/// folder of stems. Any arrangement fits: long files turn into RF64.
#[allow(dead_code)] // Only Classic exports without a choice of format.
pub fn export(s: &Session, path: &Path) -> Result<()> {
    if path.extension().is_some_and(|x| x == "stems") {
        return stems::write(s, path);
    }
    ensure!(
        path.extension().is_some_and(|x| x == "wav"),
        "Use .wav for the mix or .stems for separate tracks"
    );
    mastering::render(s, path, Default::default(), &Default::default()).map(drop)
}

#[derive(Default)]
struct Stats {
    pulse: pulse::Pulse,
    /// Frames of the mix or the take, at the device's own rate.
    frames: AtomicU64,
    /// How much faster than its own rate to play, in billionths.
    steer: AtomicI32,
    peak: AtomicU32,
    failed: AtomicBool,
    finished: AtomicBool,
    underruns: AtomicU64,
    /// A take has reached the longest file it can be kept in.
    #[allow(dead_code)] // Only Classic records without a shared device.
    full: AtomicBool,
    /// Device frames between a callback and the sound, as the device tells.
    late: AtomicU32,
    /// The frame of a shared device at which frame 0 was played or heard, and
    /// `BIAS` more. `zero` moves on with every frame that was missing since.
    born: AtomicU64,
    zero: AtomicU64,
}
impl Stats {
    /// Frame `gone` of it is frame `at` of the device. Counts only once.
    fn sit(&self, at: u64, gone: u64) {
        if self.born.load(Relaxed) == 0 {
            let zero = (at + Self::BIAS).saturating_sub(gone).max(1);
            self.zero.store(zero, Relaxed);
            self.born.store(zero, Relaxed);
        }
    }
    /// All that has been played until now ends ahead of frame `at`.
    fn moved(&self, at: u64) {
        let zero = (at + Self::BIAS).saturating_sub(self.frames.load(Relaxed));
        self.zero.store(zero.max(1), Relaxed);
    }
    /// A playback that began late has its first frame before the device had.
    const BIAS: u64 = 1 << 40;
    fn born(&self) -> Option<i64> {
        let born = self.born.load(Relaxed);
        (born > 0).then(|| born as i64 - Self::BIAS as i64)
    }
    fn zero(&self) -> Option<i64> {
        let zero = self.zero.load(Relaxed);
        (zero > 0).then(|| zero as i64 - Self::BIAS as i64)
    }
    fn advance(&self, n: usize, peak: f32) {
        self.frames.fetch_add(n as u64, Relaxed);
        self.peak.fetch_max(peak.to_bits(), Relaxed);
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
pub struct AudioConfig {
    pub input: Option<String>,
    pub output: Option<String>,
    /// In frames up to 48 kHz. Doubles with the rate above that, so a setting
    /// keeps its duration.
    pub buffer: u32,
    pub channels: u16,
    /// Device rate in Hz. Zero prefers that of the project, then the best rate
    /// on offer.
    #[serde(default)]
    pub rate: u32,
    /// The rate of the project, which is no setting of the device.
    #[serde(skip)]
    pub near: Rate,
    /// How the device is reached.
    #[serde(default, skip_serializing_if = "io::Kind::is_direct")]
    pub system: io::Kind,
    /// Channels to open each way. Zero takes all that the device has.
    #[serde(default, skip_serializing_if = "io::whole")]
    pub outs: u16,
    #[serde(default, skip_serializing_if = "io::whole")]
    pub ins: u16,
    /// The devices that make one together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<io::joint::Part>,
}
impl AudioConfig {
    pub fn valid_rate(&self) -> bool {
        self.rate == 0 || RATES.contains(&self.rate)
    }
}
pub fn devices(input: bool) -> Result<Vec<String>> {
    let h = cpal::default_host();
    let list = if input {
        h.input_devices()?
    } else {
        h.output_devices()?
    };
    Ok(list.filter_map(|d| d.name().ok()).collect())
}
pub fn khz(rate: u32) -> String {
    format!("{} kHz", rate as f64 / 1000.)
}
/// How many times faster than 44.1 or 48 kHz a device runs.
fn speed(rate: u32) -> usize {
    (rate / RATES[0]).max(1) as usize
}
fn find(input: bool, config: &AudioConfig) -> Result<(Device, Vec<SupportedStreamConfigRange>)> {
    let (d, mut options) = find_any(input, config)?;
    let split = config.channels;
    options.retain(|r| {
        if input && split > 0 {
            r.channels() == split && split <= 16
        } else {
            r.channels() == 2 || (input && r.channels() == 1)
        }
    });
    Ok((d, options))
}
/// The chosen device and all it offers that can be used.
fn find_any(
    input: bool,
    config: &AudioConfig,
) -> Result<(Device, Vec<SupportedStreamConfigRange>)> {
    let host = cpal::default_host();
    let name = if input { &config.input } else { &config.output };
    let d = if let Some(name) = name {
        let mut options = if input {
            host.input_devices()?
        } else {
            host.output_devices()?
        };
        Some(
            options
                .find(|d| d.name().ok().as_ref() == Some(name))
                .context("Selected device missing; reselect in Session")?,
        )
    } else if input {
        host.default_input_device()
    } else {
        host.default_output_device()
    }
    .context("No default audio device")?;
    let mut options: Vec<_> = if input {
        d.supported_input_configs()?.collect()
    } else {
        d.supported_output_configs()?.collect()
    };
    options.retain(|r| {
        matches!(
            r.sample_format(),
            SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32
        )
    });
    Ok((d, options))
}
fn offers(r: &SupportedStreamConfigRange, rate: u32) -> bool {
    (r.min_sample_rate().0..=r.max_sample_rate().0).contains(&rate)
}
/// The rates of devices in the order in which a project at some rate asks for
/// them: its own and whole multiples of that first, then whatever keeps all of
/// its bandwidth, and at last those that give up something at the top.
fn best(own: Rate) -> [u32; 6] {
    let own = own.hz();
    let mut all = RATES;
    all.sort_by_key(|&rate| match rate {
        _ if rate < own => (2, own - rate),
        _ if rate % own == 0 => (0, rate),
        _ => (1, rate),
    });
    all
}
/// The rate to open and the layout to open it with.
fn negotiate(
    input: bool,
    options: &[SupportedStreamConfigRange],
    (rate, near): (u32, Rate),
) -> Result<(u32, &SupportedStreamConfigRange)> {
    let wanted = [rate];
    let best = best(near);
    let order = if rate == 0 { &best[..] } else { &wanted[..] };
    order
        .iter()
        .find_map(|&rate| {
            options
                .iter()
                .filter(|r| offers(r, rate))
                .max_by_key(|r| (r.channels(), r.sample_format() == SampleFormat::F32))
                .map(|r| (rate, r))
        })
        .with_context(|| {
            let side = if input { "input" } else { "output" };
            if rate == 0 {
                format!("The {side} needs PCM at 44.1 to 192 kHz; select a compatible device in Linux audio settings")
            } else {
                let rate = khz(rate);
                format!("The {side} does not run at {rate}. Set Rate to Auto or change the device")
            }
        })
}
/// What a selected device can do, without opening a stream on it.
pub struct Offer {
    input: bool,
    options: Vec<SupportedStreamConfigRange>,
    near: Rate,
}
impl Offer {
    pub fn of(input: bool, config: &AudioConfig) -> Result<Self> {
        let (_, options) = find(input, config)?;
        let near = config.near;
        Ok(Self { input, options, near })
    }
    pub fn rates(&self) -> Vec<u32> {
        let offered = |rate: &u32| self.options.iter().any(|r| offers(r, *rate));
        RATES.into_iter().filter(offered).collect()
    }
    /// The rate a stream would open with for this setting.
    pub fn negotiate(&self, rate: u32) -> Result<u32> {
        negotiate(self.input, &self.options, (rate, self.near)).map(|x| x.0)
    }
}
#[allow(dead_code)] // Only Classic opens a device for each stream.
fn device(input: bool, config: &AudioConfig) -> Result<(Device, StreamConfig, SampleFormat)> {
    let (d, options) = find(input, config)?;
    let (rate, range) = negotiate(input, &options, (config.rate, config.near))?;
    let (stream, format) = settle(range, rate, config);
    Ok((d, stream, format))
}
/// How a stream is opened at a rate that was agreed on.
fn settle(
    range: &SupportedStreamConfigRange,
    rate: u32,
    config: &AudioConfig,
) -> (StreamConfig, SampleFormat) {
    let mut stream = range.with_sample_rate(cpal::SampleRate(rate)).config();
    if let cpal::SupportedBufferSize::Range { min, max } = *range.buffer_size() {
        let frames = if config.buffer == 0 {
            512
        } else {
            config.buffer
        };
        stream.buffer_size = cpal::BufferSize::Fixed((frames * speed(rate) as u32).clamp(min, max));
    }
    (stream, range.sample_format())
}

/// The output callback's state. Everything it uses was allocated beforehand.
struct Speaker {
    rx: Consumer<Frame>,
    stats: Arc<Stats>,
    keys: Option<audition::Reader>,
    /// Something that is listened to before it is chosen.
    guest: Option<preview::Port>,
    /// Set when the queue runs at another device's rate.
    convert: Option<Resampler>,
    steer: steer::Steer,
    drained: bool,
    /// The strand that notes played by hand and previews join.
    cue: usize,
    /// Tells hardware returns where silence took the place of the queue.
    holes: Vec<io::rig::Holes>,
    /// Frames of it that are late when it begins.
    late: usize,
    /// It has to begin at some moment, and others may follow it.
    gate: Option<handover::Gate>,
    relay: Option<Box<handover::Relay>>,
    /// Goes with the device, not with the playback.
    counter: pulse::Counter,
    /// What makes the last of the mix here, while something is played live.
    front: Option<Box<live::front::Front>>,
    /// Where it comes from if something begins to be live later.
    fronts: Option<Consumer<Box<live::front::Front>>>,
}
impl Speaker {
    /// `width` strands lie side by side in the queue.
    fn new(rx: Consumer<Frame>, stats: Arc<Stats>, width: usize) -> Self {
        Self {
            rx,
            stats,
            keys: None,
            guest: None,
            convert: None,
            steer: steer::Steer::new(width, Rate::default()),
            drained: false,
            cue: 0,
            holes: vec![],
            late: 0,
            gate: None,
            relay: None,
            counter: Default::default(),
            front: None,
            fronts: None,
        }
    }
    /// Work out what is missing for the next `left` frames, if that is done
    /// here. The first of them is frame `sat` of the device.
    fn make(&mut self, speed: f64, left: usize, sat: u64) {
        let Some(front) = &mut self.front else { return };
        let wanted = match self.convert {
            Some(_) => 1,
            None => self.steer.wants(speed),
        };
        let width = self.steer.width();
        while self.rx.slots() < wanted * width && front.make(left.max(wanted), sat) {}
    }
    /// The next frame of every strand, and how many of the mix it moves on by.
    fn pull(&mut self, speed: f64, out: &mut [Frame]) -> Option<usize> {
        let Some(convert) = &mut self.convert else {
            return self.steer.next(speed, &mut self.rx, out);
        };
        loop {
            if let Some(frame) = convert.pull() {
                out[0] = frame;
                return Some(1);
            }
            convert.push(self.rx.pop().ok()?);
        }
    }
    /// Hardware gives back what it was sent frame by frame, so the song stays
    /// at the speed of the device then.
    fn speed(&self) -> f64 {
        match self.holes.is_empty() {
            true => f64::from(self.stats.steer.load(Relaxed)) * 1e-9,
            false => 0.,
        }
    }
    /// What is played by hand or listened to joins its strand. A preview begins
    /// at a frame of the mix, however fast that goes.
    fn join(&mut self, now: u64, strands: &mut [Frame]) {
        let keys = self.keys.as_mut().map(|k| k.frame());
        let guest = self.guest.as_mut().map(|g| g.frame(now));
        for own in keys.into_iter().chain(guest) {
            let s = &mut strands[self.cue];
            *s = [s[0] + own[0], s[1] + own[1]];
        }
    }
    /// Before a stretch of a callback, with the frames of the mix until then.
    fn attend(&mut self, total: u64) {
        if let Some(k) = &mut self.keys {
            k.drain();
        }
        if let Some(g) = &mut self.guest {
            g.drain(total);
        }
    }
    /// Some frames in a row, over what is on its way out. `each` gets every
    /// strand of one after another. Their first is frame `sat` of the device.
    /// True if the queue ran dry before its end.
    fn sound(
        &mut self,
        frames: usize,
        at: std::time::Instant,
        sat: u64,
        mut fade: Option<handover::Fade>,
        each: &mut dyn FnMut(&[Frame]),
    ) -> bool {
        let stats = self.stats.clone();
        stats.sit(sat, 0);
        let total = stats.frames.load(Relaxed);
        stats.pulse.set(total, at);
        self.attend(total);
        let speed = self.speed();
        if self.front.is_none() {
            self.front = self.fronts.as_mut().and_then(|f| f.pop().ok());
        }
        if let Some(front) = &mut self.front {
            front.call(frames, sat, at);
        }
        let width = self.steer.width();
        let mut strands = [[0f32; 2]; io::wiring::STRANDS];
        let (mut n, mut moved, mut dry) = (0, 0, false);
        let mut peak = 0f32;
        for i in 0..frames {
            strands[..=width].fill([0.; 2]);
            let now = total + moved as u64;
            // What arrives in the middle of a block that ran dry is for the next.
            if !dry {
                self.make(speed, frames - i, sat + i as u64);
                match self.pull(speed, &mut strands[..width]) {
                    Some(by) => (n, moved) = (n + 1, moved + by),
                    None => dry = true,
                }
            }
            if let Some(fade) = &mut fade {
                fade.mix(&mut strands[..width]);
            }
            self.join(now, &mut strands);
            let [l, r] = strands[0];
            peak = peak.max(l.abs()).max(r.abs());
            each(&strands[..=width]);
        }
        stats.advance(moved, peak);
        if let Some(fade) = fade {
            fade.end();
        }
        if dry && self.rx.is_abandoned() && self.rx.slots() < width {
            if self.drained {
                stats.finished.store(true, Relaxed);
            }
            self.drained = true;
            return false;
        }
        if self.front.as_ref().is_some_and(|f| f.ended()) {
            stats.finished.store(true, Relaxed);
        }
        // Everything after a gap is heard so much later.
        stats.moved(sat + frames as u64);
        if dry {
            stats.underruns.fetch_add(1, Relaxed);
            for hole in &mut self.holes {
                let _ = hole.push((sat + n as u64, (frames - n) as u64));
            }
        }
        dry
    }
    /// One callback of a device with two channels.
    #[allow(dead_code)] // Only Classic plays without a shared device.
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T]) {
        self.fill_at(data, std::time::Instant::now());
    }
    #[allow(dead_code)] // Only Classic plays without a shared device.
    fn fill_at<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], at: std::time::Instant) {
        let mut pairs = data.chunks_exact_mut(2);
        let frames = pairs.len();
        self.turn(frames, at, None, &mut |strands| {
            let pair = pairs.next().into_iter().flatten();
            for (x, s) in pair.zip(strands[0]) {
                *x = T::from_sample(s.clamp(-1., 1.));
            }
        });
    }
    #[allow(dead_code)] // Only Classic plays without a shared device.
    fn open(self, d: &Device, c: &StreamConfig, format: SampleFormat) -> Result<Stream> {
        match format {
            SampleFormat::F32 => self.build::<f32>(d, c),
            SampleFormat::I16 => self.build::<i16>(d, c),
            _ => self.build::<i32>(d, c),
        }
    }
    #[allow(dead_code)] // Only Classic plays without a shared device.
    fn build<T: SizedSample + FromSample<f32>>(
        mut self,
        d: &Device,
        c: &StreamConfig,
    ) -> Result<Stream> {
        let error = self.stats.clone();
        let rate = c.sample_rate.0 as f64;
        Ok(d.build_output_stream(
            c,
            move |data: &mut [T], info| {
                live::urgent::serves();
                let t = info.timestamp();
                if let Some(late) = t.playback.duration_since(&t.callback) {
                    let late = (late.as_secs_f64() * rate).round() as u32;
                    self.stats.late.store(late, Relaxed);
                }
                self.fill(data)
            },
            move |_| error.failed.store(true, Relaxed),
            None,
        )?)
    }
}

enum Update {
    Line(automation::Owner, automation::Param, automation::Data),
    /// A hand on a parameter, or off it again.
    Touch(automation::Owner, automation::Param, Option<f32>),
    /// Another graph. The last part is known once the old one has faded out.
    Replace(Box<Graph>, Box<Session>, Option<rest::Turning>),
    /// The same in two parts, of which one is played live.
    Parts(Box<live::worker::Parts>),
    /// The song stops, and what is played live sounds on.
    Rest,
    Live(performance::Command),
    Patch(usize, Way, patching::Change),
    Strip(usize, Controls),
    Master(f32),
    Sound(routing::Place, Way, Vec<(u16, usize, f32)>),
    Watch(routing::Watched),
    Look(routing::Looked),
    Click(bool),
    /// Where the metronome is heard.
    Beat(phones::Beat),
    /// How it sounds.
    Dress(click::Style),
    /// Hear these tracks and buses on the cue.
    Cue(Vec<bool>, Vec<(u16, bool)>),
    /// The controls of the whole mix.
    Desk(master::Rests),
    Trims(Vec<(crate::session::stemtypes::Type, f32)>),
    /// Other threads to share the mix with, or none.
    Crew(Option<pool::Pool>),
    /// A setting of a modulator, or the amount of a route.
    Tweak(automation::Owner, automation::Param, f32),
    /// Record these parts of the mix from the next block on, or none.
    Taps(Vec<takes::Tap>),
    /// The same for what leaves the master, beside those.
    Mix(Option<takes::Tap>),
    /// Played by hand on the plug-in instrument of a track.
    Midi(usize, [u8; 3]),
}
pub struct Playback {
    /// Device rate. `stats` counts frames of it.
    rate: u32,
    /// The rate of the engine. What it counts in frames of its own is told in
    /// those of the project, see `Gauge`.
    own: Rate,
    pub cue: audition::Cue,
    /// What is listened to while the song plays.
    pub preview: preview::Booth,
    patches: patching::Bench,
    feedback: performance::Feedback,
    board: Arc<performance::Board>,
    slots: std::cell::RefCell<Vec<Vec<bool>>>,
    /// The rows with automation clips.
    rows: std::cell::RefCell<Vec<movers::Row>>,
    sections: Vec<session::Section>,
    peaks: Arc<[AtomicU32]>,
    routing: Arc<routing::Meters>,
    levels: Arc<levels::Levels>,
    scope: Arc<modulation::Scope>,
    bpm: Bpm,
    stream: Option<Stream>,
    /// Its place on a shared device.
    plug: Option<io::rig::Plug>,
    desk: io::desk::Desk,
    stats: Arc<Stats>,
    worker: Option<JoinHandle<Result<()>>>,
    changes: mpsc::Sender<Update>,
    start: u64,
    /// Outside of a loop a song may get longer or shorter while it plays.
    end: std::cell::Cell<u64>,
    /// The frame of the engine where it begins, and those of the count-in
    /// before it.
    first: u64,
    intro: u64,
    /// What the sounds that are still being written go by.
    haste: session::stretch::Haste,
    cycle: bool,
    /// What repeats while `cycle` is set.
    range: (u64, u64),
    /// Frames the mix is behind the cursor. It never gets shorter, since what
    /// has been played cannot be taken back.
    lead: std::cell::Cell<usize>,
    crew: crew::Crew,
    /// Tells its plug-in instances from those of other playbacks.
    tenant: u64,
    /// Lets another one follow on the same device, whose errors the first one
    /// of all is told.
    hand: Option<handover::Hand>,
    origin: Option<Arc<Stats>>,
    /// Converts audio ahead of it.
    warm: std::cell::RefCell<Option<warm::Warm>>,
    /// Where notes by hand go in, while tracks are played live.
    keys: live::board::Line,
    /// Those tracks, and what other graphs have to keep of these.
    live: std::cell::RefCell<Vec<u16>>,
    hold: std::cell::RefCell<live::change::Hold>,
    /// What is late is left out behind them.
    lean: bool,
}
impl Playback {
    #[allow(dead_code)] // Only Classic plays without a shared device.
    pub fn start(s: &Session, start: u64, cycle: bool) -> Result<Self> {
        Self::configured(s, start, cycle, &AudioConfig::default())
    }
    /// Start with clips that launch on the first frame, if there are any.
    #[allow(dead_code)] // Only Classic plays without a shared device.
    pub fn opened(
        s: &Session,
        start: u64,
        cycle: bool,
        config: &AudioConfig,
        opening: performance::Opening,
    ) -> Result<Self> {
        Self::rolling(s, start, cycle, config, opening, Default::default())
    }
    /// The same with what a recording needs.
    #[allow(dead_code)] // Only Classic plays without a shared device.
    pub fn rolling(
        s: &Session,
        start: u64,
        cycle: bool,
        config: &AudioConfig,
        opening: performance::Opening,
        roll: takes::Roll,
    ) -> Result<Self> {
        let (d, c, format) = device(false, config)?;
        let buffer = match c.buffer_size {
            cpal::BufferSize::Fixed(n) => n as usize,
            cpal::BufferSize::Default => 0,
        };
        let (mut p, mut speaker) =
            Self::prime(s, start, cycle, c.sample_rate.0, buffer, opening, roll)?;
        p.hand = Some(speaker.relayed(p.rate, buffer));
        // ALSA can invoke the callback during construction, before play().
        p.stream = Some(speaker.open(&d, &c, format)?);
        p.stream.as_ref().unwrap().play()?;
        Ok(p)
    }
    /// Everything but the device: start rendering and fill the queue.
    #[allow(dead_code)] // Only Classic plays without a shared device.
    fn prime(
        s: &Session,
        start: u64,
        cycle: bool,
        rate: u32,
        buffer: usize,
        opening: performance::Opening,
        roll: takes::Roll,
    ) -> Result<(Self, Speaker)> {
        let mut desk = io::desk::Desk::plain(s);
        if roll.phones.apart {
            desk.part_cue();
        }
        Self::prime_on(s, start, cycle, rate, buffer, opening, roll, desk)
    }
    /// The same for a device that `desk` knows.
    #[allow(clippy::too_many_arguments)]
    fn prime_on(
        s: &Session,
        start: u64,
        cycle: bool,
        rate: u32,
        buffer: usize,
        opening: performance::Opening,
        roll: takes::Roll,
        mut desk: io::desk::Desk,
    ) -> Result<(Self, Speaker)> {
        let stand = roll.stand;
        let first = if cycle && start >= s.cycle_range().1 {
            s.cycle_range().0
        } else {
            start
        };
        let takes::Roll {
            intro,
            taps,
            mix,
            notes,
            phones: mut setup,
            click: beating,
            beat,
            style,
            begin,
            among,
            live: played,
            tenant: shared_by,
            lean,
            carried,
            ..
        } = roll;
        let tenant = shared_by.unwrap_or_else(plugins::live::fresh);
        let on_stage = plugins::live::Stage::enter(tenant);
        // Whatever takes longer joins in when it is ready.
        let _loaded = hosted::load(&s.awake());
        let bay = desk.enter();
        // Gear cannot be asked to play sooner once it plays, so a plug-in that
        // gets later under it needs time that is there already.
        let shifts = desk.bound() && !s.awake().seats().is_empty();
        // From here on everything is for the engine, at its own rate.
        let (project, own) = (s, s.chosen);
        let map: Arc<[session::Section]> = project.sections().into();
        let warm = warm::Warm::new(project, first).into();
        let cast = project.at_own();
        let s = &*cast;
        let road = Road::of(s, cycle, &map);
        let from = first;
        let (start, first, intro) = (road.gauge.own(start), road.gauge.own(first), own.long(intro));
        let spare = if shifts { io::bay::SPARE * own.fold() } else { 0 };
        let past = carried.is_some();
        let (mut graph, mut front) = match played.is_empty() || desk.bound() {
            true => (Graph::open_at(s, start, cycle, (0, spare), past)?, None),
            false => {
                let hold = live::change::Hold {
                    past,
                    ..Default::default()
                };
                let s = match lean {
                    true => s.without_late(&played, &hold)?,
                    false => std::borrow::Cow::Borrowed(s),
                };
                let [rest, live] = Graph::parted(&s, start, cycle, &played, &hold)?;
                (rest, Some(live))
            }
        };
        // The live part plays what the rest makes of such sound.
        let haste = session::stretch::Haste::default();
        graph.play_live(&haste)?;
        drop((on_stage, bay));
        let lead = front.as_ref().unwrap_or(&graph).lead();
        let both = front.iter_mut().chain([&mut graph]);
        both.for_each(|g| g.seed(s.launcher.seed));
        // Hardware needs the time that the mix is behind, before the start.
        let (wait, whole) = desk.begin(&mut graph, intro);
        let strands = desk.strands(rate);
        setup.apart = strands.apart();
        let width = desk.feeds.len();
        let queue = desk.room(rate, buffer) * width;
        let (tx, rx) = RingBuffer::new(queue);
        let stats = desk.stats.clone();
        let health = stats.clone();
        let (events, news) = mpsc::channel();
        let (tell, feedback) = mpsc::channel();
        let board = Arc::new(performance::Board::new(road));
        board.recording.store(notes, Relaxed);
        let shared = board.clone();
        match among.zip(opening) {
            Some((rows, (_, slot))) => graph.open_among(rows, slot, &events),
            None => graph.open_with(opening, &events),
        }
        if let Some(carried) = &carried {
            graph.carry_on(carried, &(&events).into());
        }
        let patches = patching::Bench::default();
        let both = front.iter_mut().chain([&mut graph]);
        both.for_each(|g| patches.connect(&mut g.sources));
        let (crew, mut meter, hand) = crew::Crew::hire(&mut graph);
        let (changes, updates) = mpsc::channel();
        let (ready, primed) = mpsc::sync_channel(1);
        let peaks: Arc<[AtomicU32]> = (0..s.tracks.len()).map(|_| AtomicU32::new(0)).collect();
        let routing = Arc::new(routing::Meters::new(s.tracks.len(), s.routing.buses.len()));
        let levels = Arc::new(levels::Levels::new(s.tracks.len(), s.routing.buses.len(), own));
        let scope = Arc::new(modulation::Scope::default());
        let shown = scope.clone();
        graph.show(&shown);
        let snapshot = s.clone();
        let mut click = click::Click::new(s, cycle);
        let mut heard = phones::Phones::new(setup);
        // What is told later is too late for all that is made beforehand.
        (click.on, heard.beat) = (beating, beat);
        click.dress(style);
        let tail = live::tail::Tail {
            tx,
            convert: Resampler::new(own.hz(), rate),
            strands,
            click,
            heard,
            mix,
            ears: live::tail::Ears {
                own,
                gauge: *board.gauge(),
                taps,
                peaks: peaks.clone(),
                routes: routing.clone(),
                levels: levels::Tap::new(levels.clone(), own),
                made: first,
            },
            hand,
        };
        let room = tail.block();
        let hold = live::change::Hold::of(&graph, front.as_ref().unwrap_or(&graph));
        let live_now = front.as_ref().map(|g| g.held(s));
        let hold = live::change::Hold {
            live: live_now.unwrap_or_default(),
            ..hold
        };
        let (struck, keys) = RingBuffer::new(live::front::KEYS);
        let line = live::board::Line::default();
        let (mut fronts, arriving) = RingBuffer::new(1);
        let (apart, mut front) = match front {
            Some(graph) => {
                line.set(live::front::Keys(struck));
                let open = |g: &mut Graph, tx: &live::report::Report| {
                    match among.zip(opening) {
                        Some((rows, (_, slot))) => g.open_among(rows, slot, tx),
                        None => g.open_with(opening, tx),
                    }
                    if let Some(carried) = &carried {
                        g.carry_on(carried, tx);
                    }
                };
                let media = (Arc::new(s.clone()), &played[..]);
                let (apart, front) =
                    live::worker::join(graph, media, tail, (rate, whole), keys, None, !stand, open);
                (Ok(apart), Some(front))
            }
            None => (Err(tail), None),
        };
        // The name is what the check of the system looks for.
        let named = thread::Builder::new().name("playback".into());
        let pressed = haste.clone();
        let worker = named.spawn(move || -> Result<()> {
            let mut _media = Box::new(snapshot);
            let mut tail = match apart {
                Ok(apart) => {
                    let rest = live::worker::Rest {
                        graph,
                        media: Arc::from(_media),
                        apart,
                        meter,
                        board: shared,
                        updates,
                        events,
                        fresh: news,
                        tell,
                        ready: Some(ready),
                        next: None,
                        watched: vec![],
                        looked: vec![],
                        shown,
                        idle: stand,
                        haste: pressed,
                        made: 0,
                    };
                    return rest.run();
                }
                Err(tail) => tail,
            };
            let mut buf = [[0.; 2]; BLOCK];
            let mut startup = Some(ready);
            let mut watched = routing::Watched::new();
            let mut looked = routing::Looked::new();
            // What is left of the count-in.
            let mut counting = whole;
            // A graph that takes over once this one has faded out where the two
            // differ.
            let mut next: Option<(Box<Graph>, Box<Session>, rest::Turning)> = None;
            // The same where a part of it is played live from then on.
            let mut parted: Option<(Box<live::worker::Parts>, rest::Turning)> = None;
            while !tail.tx.is_abandoned() && !shared.halted.load(Relaxed) {
                if tail.tx.slots() < room {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                if counting <= wait && graph.wanting() {
                    let low = queue - tail.tx.slots() < io::bay::LOW * speed(rate) * width;
                    if !low && !health.failed.load(Relaxed) {
                        thread::sleep(Duration::from_micros(500));
                        continue;
                    }
                }
                if let Some((mut parts, turning)) = parted.take() {
                    parts.open(&mut graph, &turning)?;
                    let live::worker::Parts {
                        rest,
                        live: graph,
                        media,
                        played,
                        keys,
                    } = *parts;
                    let Some(keys) = keys else {
                        bail!("Nothing can be played into this mix");
                    };
                    let (apart, front) = live::worker::join(
                        *graph,
                        (media.clone(), &played),
                        tail,
                        (rate, counting),
                        keys,
                        Some(turning),
                        true,
                        |_, _| {},
                    );
                    let _ = fronts.push(Box::new(front));
                    let rest = live::worker::Rest {
                        graph: rest,
                        media,
                        apart,
                        meter,
                        board: shared,
                        updates,
                        events,
                        fresh: news,
                        tell,
                        ready: None,
                        next: None,
                        watched,
                        looked,
                        shown,
                        idle: false,
                        haste: pressed,
                        made: 0,
                    };
                    return rest.run();
                }
                loop {
                    let msg = match next.take() {
                        Some((graph, media, turning)) => {
                            Update::Replace(graph, media, Some(turning))
                        }
                        None => match updates.try_recv() {
                            Ok(msg) => msg,
                            Err(_) => break,
                        },
                    };
                    match msg {
                        Update::Crew(pool) => meter.swap(&mut graph, pool),
                        Update::Watch(all) => {
                            graph.watch(&all);
                            watched = all;
                        }
                        Update::Look(all) => {
                            graph.look(&all);
                            looked = all;
                        }
                        Update::Click(on) => tail.click.on = on,
                        Update::Beat(beat) => tail.heard.beat = beat,
                        Update::Dress(style) => tail.click.dress(style),
                        Update::Taps(new) => tail.ears.taps = new,
                        Update::Mix(new) => tail.mix = new,
                        Update::Parts(mut parts) => {
                            let turning = parts.close(&mut graph);
                            for g in [&mut parts.rest, &mut parts.live] {
                                g.watch(&watched);
                                g.look(&looked);
                                g.show(&shown);
                            }
                            parted = Some((parts, turning));
                            break;
                        }
                        Update::Replace(mut replacement, media, faded) => {
                            let turning = match faded {
                                Some(turning) => turning,
                                None => {
                                    let turning = replacement.marks.against(&graph.marks);
                                    let leaps = startup.is_none() && graph.finish(&mut replacement);
                                    if startup.is_none() && !turning.is_empty() || leaps {
                                        graph.veil(&turning, [1., 0.]);
                                        next = Some((replacement, media, turning));
                                        break;
                                    }
                                    turning
                                }
                            };
                            let frame = graph.cursor.position();
                            // The last moments of a song are left as they are.
                            let busy = graph.busy();
                            let on = busy || frame < replacement.end as i64;
                            if on
                                && (replacement.adopt(&mut graph) || frame < replacement.end as i64)
                            {
                                replacement
                                    .cursor
                                    .seek(frame)
                                    .map_err(|_| anyhow!("Replacement cursor outside project"))?;
                                replacement.adopt_router(&mut graph);
                                replacement.inherit(&graph);
                                replacement.watch(&watched);
                                replacement.look(&looked);
                                replacement.crew_from(&mut graph);
                                replacement.show(&shown);
                                replacement.follow_strips(&graph);
                                replacement.follow_inserts(&mut graph);
                                if startup.is_none() {
                                    replacement.veil(&turning, [0., 1.]);
                                }
                                replacement.crane = graph.crane.take();
                                graph = *replacement;
                                _media = media;
                            }
                        }
                        other => graph.heed(other, &events),
                    }
                }
                let count = counting > 0;
                let n = if count {
                    let apart = counting.checked_sub(wait).filter(|n| *n > 0);
                    if apart.is_none() {
                        graph.prime()?;
                    }
                    let most = apart.unwrap_or(counting).min(BLOCK as u64) as usize;
                    let n = tail.click.count(tail.ears.made, counting, &mut buf[..most]);
                    // The hardware has begun, but nobody counts yet.
                    let early = counting.saturating_sub(intro).min(n as u64);
                    buf[..early as usize].fill([0.; 2]);
                    n
                } else {
                    // What is made before anything is heard may take its time.
                    if startup.is_none() {
                        pressed.live(queue - tail.tx.slots() < queue / 3);
                    }
                    meter.block(&mut graph, &mut buf, startup.is_none())?
                };
                shared.publish(&graph, &news, &tell);
                shared.collect(&mut graph);
                shared.collect_heard(&mut graph);
                if count {
                    counting -= n as u64;
                    tail.count(&mut graph, &mut buf[..n]);
                } else {
                    tail.hear(&mut graph, &mut buf[..n]);
                }
                tail.send(&buf[..n]);
                let over = n < BLOCK && !count;
                // The filter still holds the last moments of the song.
                while over && tail.convert.is_some() {
                    while tail.tx.slots() < width && !tail.tx.is_abandoned() {
                        thread::sleep(Duration::from_millis(1));
                    }
                    if !tail.flush() {
                        break;
                    }
                }
                if tail.tx.slots() <= queue / 2 || n < BLOCK {
                    if let Some(r) = startup.take() {
                        let _ = r.send(());
                    }
                }
                if over {
                    break;
                }
            }
            Ok(())
        })?;
        crew.raise(&worker);
        let (cue, keys) = audition::Cue::pair(rate, own);
        let (preview, port) = preview::Booth::pair(rate);
        let mut p = Self {
            rate,
            own,
            cue,
            preview,
            patches,
            feedback: performance::Feedback::new(feedback),
            peaks,
            routing,
            levels,
            scope,
            sections: map.to_vec(),
            board,
            slots: project
                .tracks
                .iter()
                .map(|t| performance::filled_slots(&t.lane))
                .collect::<Vec<_>>()
                .into(),
            rows: movers::rows(project).into(),
            bpm: project.bpm,
            stream: None,
            plug: None,
            desk,
            stats,
            worker: Some(worker),
            changes,
            start: from,
            end: project.end().into(),
            first,
            intro: whole,
            cycle,
            haste,
            range: project.cycle_range(),
            lead: lead.into(),
            crew,
            tenant,
            hand: None,
            origin: None,
            warm,
            keys: line,
            hold: hold.into(),
            lean,
            live: live::board::numbers(s, &played).into(),
        };
        // A song at a high rate has as much more to work out first.
        let patience = Duration::from_secs(3 * own.fold() as u64);
        let until = std::time::Instant::now() + patience;
        let mut ready = primed.recv_timeout(patience).is_ok();
        if let Some(front) = front.as_mut().filter(|_| shared_by.is_some()) {
            // Its plug-ins are still played by the one before.
            front.wait();
        }
        if let Some(front) = front.as_mut().filter(|_| ready && shared_by.is_none()) {
            // The live part catches up with what is late in it.
            while !front.warm() && ready {
                ready = std::time::Instant::now() < until;
                thread::sleep(Duration::from_micros(200));
            }
        }
        if !ready {
            drop(rx);
            p.stop()?;
            bail!("Could not prime playback");
        }
        let mut speaker = Speaker::new(rx, p.stats.clone(), width);
        speaker.steer.at(own);
        speaker.keys = Some(keys);
        speaker.guest = Some(port);
        speaker.gate = begin.map(handover::Gate::new);
        speaker.front = front.map(Box::new);
        speaker.fronts = Some(arriving);
        Ok((p, speaker))
    }
    /// Replace a prepared render graph on the next block without reopening the device.
    pub fn replace_graph(&self, s: &Session, cycle: bool) -> Result<bool> {
        self.replace_live(s, cycle, &self.played(s))
    }
    /// Which tracks of this project are played live here.
    pub fn played(&self, s: &Session) -> Vec<usize> {
        let (all, live) = (0..s.tracks.len(), self.live.borrow());
        let mine = |i: &usize| live.contains(&live::board::number(s, *i));
        all.filter(mine).collect()
    }
    /// The same while these tracks are played live. What was live before stays
    /// so until the song is started again.
    pub fn replace_live(&self, s: &Session, cycle: bool, played: &[usize]) -> Result<bool> {
        if self.done()
            || self.cycle != cycle
            || cycle && self.range != s.cycle_range()
            || !cycle && self.cut_short(s)
            || self.own != s.chosen
            || self.bpm != s.bpm
            || self.sections != s.sections()
            || self.slots.borrow().len() != s.tracks.len()
            || !self.desk.fits(s)
        {
            return Ok(false);
        }
        *self.warm.borrow_mut() = warm::Warm::new(s, self.position());
        let on_stage = plugins::live::Stage::enter(self.tenant);
        let bay = self.desk.enter();
        // Both ways are made from the copy at the rate of the engine.
        let cast = s.at_own();
        let apart = self.keys.open() || !played.is_empty() && !self.desk.bound();
        let (mut next, mut parts) = match apart {
            true => {
                let (rest, live) = self.parts(&cast, cycle, played)?;
                (live, Some(rest))
            }
            false => {
                let next = Graph::leading(&cast, 0, cycle, (self.lead.get(), 0))?;
                *self.hold.borrow_mut() = live::change::Hold::of(&next, &next);
                (next, None)
            }
        };
        let reads = parts.as_mut().unwrap_or(&mut next);
        reads.play_live(&self.haste)?;
        self.prepare_graph(reads)?;
        drop((on_stage, bay));
        if self.desk.bound() && next.lead() != self.lead.get() {
            // The hardware is that far ahead already.
            return Ok(false);
        }
        self.lead.set(next.lead());
        // Room for more buses is there before the graph that needs it.
        let buses = s.routing.buses.len();
        self.routing.grow(buses);
        self.levels.grow(buses);
        self.crew.grow(s.tracks.len(), buses);
        let filled = s.tracks.iter().map(|t| performance::filled_slots(&t.lane));
        *self.slots.borrow_mut() = filled.collect();
        *self.rows.borrow_mut() = movers::rows(s);
        *self.feedback.banked.borrow_mut() = (0..s.tracks.len()).collect();
        let cast = cast.into_owned();
        let update = match parts {
            Some(rest) => self.parted(cast, [rest, next], played),
            None => Update::Replace(Box::new(next), Box::new(cast), None),
        };
        self.end.set(s.end());
        Ok(self.changes.send(update).is_ok())
    }
    /// Send the points of one curve without preparing a new graph. The curve
    /// must have been there when the graph was made, if only without points.
    pub fn curve(&self, s: &Session, owner: automation::Owner, param: &automation::Param) {
        let owner = owner.host();
        // What is not listened to is sent without points. That is known without
        // a copy of the project that leaves them out.
        let data = match s.reads(owner, param) {
            true => automation::Data::of(&s.woken(), owner, param).at_rate(self.own),
            false => automation::Data::off(s, owner, param),
        };
        let _ = self.changes.send(Update::Line(owner, param.clone(), data));
    }
    /// Hold a parameter at a value, 0 to 1, until released with None.
    pub fn touch(&self, owner: automation::Owner, param: &automation::Param, value: Option<f32>) {
        let _ = self
            .changes
            .send(Update::Touch(owner, param.clone(), value));
    }
    /// Hear the beats, on this output only.
    pub fn click(&self, on: bool) {
        let _ = self.changes.send(Update::Click(on));
    }
    /// Where the beats are heard.
    pub fn click_to(&self, beat: phones::Beat) {
        let _ = self.changes.send(Update::Beat(beat));
    }
    /// How the beats sound.
    pub fn click_dress(&self, style: click::Style) {
        let _ = self.changes.send(Update::Dress(style));
    }
    /// What is heard on the cue, and the crossfader with the levels of the cue.
    pub fn update_desk(&self, s: &Session) {
        let s = s.awake();
        let tracks = s.tracks.iter().map(|t| t.lane.routing.cue).collect();
        let buses = s.routing.buses.iter().map(|b| (b.id, b.cue)).collect();
        let _ = self.changes.send(Update::Cue(tracks, buses));
        let rests = master::rests(&s.routing.master);
        let _ = self.changes.send(Update::Desk(rests));
        if s.typed() {
            let _ = self.changes.send(Update::Trims(trim::rests(&s)));
        }
    }
    pub fn update(&self, s: &Session) {
        let s = &*s.awake();
        self.update_desk(s);
        let _ = self.changes.send(Update::Master(s.master));
        for (i, t) in s.tracks.iter().enumerate() {
            let l = &t.lane;
            let _ = self.changes.send(Update::Strip(
                i,
                Controls {
                    volume: l.volume,
                    pan: l.pan,
                    mute: l.mute,
                    solo: l.solo,
                },
            ));
        }
    }
    /// The rate the output device actually runs at.
    pub fn rate(&self) -> u32 {
        self.rate
    }
    /// The timeline frame at the device. Conversion adds nothing to it: the
    /// queue is filled ahead and its frames are centred on their own instant.
    pub fn position(&self) -> u64 {
        let at = self.begun();
        if self.cycle {
            let (from, to) = self.range;
            if at < to {
                at
            } else {
                from + (at - from) % (to - from)
            }
        } else {
            self.limited(at)
        }
    }
    /// Performance frames that have been played, from where it began.
    fn begun(&self) -> u64 {
        let played = elapsed(self.stats.frames.load(Relaxed), self.rate, self.own.hz());
        let at = self.first + played.saturating_sub(self.intro);
        self.board.gauge().back(at)
    }
    /// Play this much faster than written, or slower, to stay with another
    /// clock. It is reached little by little and is too small to be heard.
    pub fn steer(&self, by: f64) {
        let by = by.clamp(-steer::MOST, steer::MOST);
        self.stats.steer.store((by * 1e9) as i32, Relaxed);
    }
    /// Timeline frames of the count-in that are still to come.
    pub fn counting(&self) -> u64 {
        let played = elapsed(self.stats.frames.load(Relaxed), self.rate, self.own.hz());
        self.own.back(self.intro.saturating_sub(played))
    }
    /// Timeline frames between a frame leaving the program and being heard, as
    /// the device tells.
    pub fn latency(&self) -> f64 {
        self.stats.late.load(Relaxed) as f64 * Rate::FILE.f64() / self.rate as f64
    }
    /// Record parts of the mix from the next block on, or stop doing so.
    pub fn record_from(&self, taps: Vec<takes::Tap>) {
        let _ = self.changes.send(Update::Taps(taps));
    }
    /// The same for what leaves the master, whatever else is recorded.
    pub fn record_mix(&self, tap: Option<takes::Tap>) {
        let _ = self.changes.send(Update::Mix(tap));
    }
    pub fn done(&self) -> bool {
        self.stats.finished.load(Relaxed) || self.broken()
    }
    fn broken(&self) -> bool {
        let first = self.origin.as_ref();
        if first.is_some_and(|s| s.failed.load(Relaxed)) {
            self.stats.failed.store(true, Relaxed);
        }
        self.stats.failed.load(Relaxed)
    }
    pub fn track_peak(&self, i: usize) -> f32 {
        self.peaks
            .get(i)
            .map_or(0., |p| f32::from_bits(p.swap(0, Relaxed)))
    }
    /// Bus levels and sidechain gain reduction.
    pub fn routing(&self) -> &routing::Meters {
        &self.routing
    }
    /// Average levels, and the loudness of the mix since playback began.
    pub fn levels(&self) -> &levels::Levels {
        &self.levels
    }
    pub fn meter(&self) -> (f32, u64) {
        (
            f32::from_bits(self.stats.peak.swap(0, Relaxed)),
            self.stats.underruns.load(Relaxed),
        )
    }
    /// The song stops here. What is played live sounds on, until another
    /// playback takes over from this one.
    pub fn rest(&mut self) -> Result<()> {
        self.board.halted.store(true, Relaxed);
        if let Some(w) = self.worker.take() {
            w.join().map_err(|_| anyhow!("Playback worker failed"))??;
        }
        ensure!(!self.broken(), "Audio output interrupted");
        Ok(())
    }
    pub fn stop(&mut self) -> Result<()> {
        self.stream.take();
        self.plug.take();
        self.rest()
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// The input callback's state: one queue for a stereo take, or one for each
/// discrete channel.
#[allow(dead_code)] // Only Classic records without a shared device.
struct Capture {
    tx: Vec<Producer<Frame>>,
    /// The one channel that is monitored, instead of the first pair.
    only: Option<usize>,
    monitor: Option<Producer<Frame>>,
    channels: usize,
    stats: Arc<Stats>,
}
#[allow(dead_code)] // Only Classic records without a shared device.
impl Capture {
    fn take<T: SizedSample>(&mut self, data: &[T])
    where
        f32: FromSample<T>,
    {
        let (tx, stats, ch) = (&mut self.tx, &self.stats, self.channels);
        if stats.failed.load(Relaxed) {
            return;
        }
        let mut peak = 0f32;
        for frame in data.chunks_exact(ch) {
            let (left, right) = match self.only.filter(|i| *i < ch) {
                Some(i) => (i, i),
                None => (0, ch.min(2) - 1),
            };
            let l = f32::from_sample(frame[left]);
            let r = f32::from_sample(frame[right]);
            if !l.is_finite() || !r.is_finite() || tx.iter().any(|out| out.slots() == 0) {
                stats.failed.store(true, Relaxed);
                return;
            }
            if tx.len() == 1 {
                let _ = tx[0].push([l, r]);
            } else {
                for (out, &sample) in tx.iter_mut().zip(frame) {
                    let x = f32::from_sample(sample);
                    if !x.is_finite() {
                        stats.failed.store(true, Relaxed);
                        return;
                    }
                    peak = peak.max(x.abs());
                    let _ = out.push([x, x]);
                }
            }
            if let Some(queue) = &mut self.monitor {
                // Monitor dropouts must never interrupt the recorded take.
                let _ = queue.push([l * 0.5, r * 0.5]);
            }
            peak = peak.max(l.abs()).max(r.abs());
        }
        stats.advance(data.len() / ch, peak);
        stats.pulse.beat(stats.frames.load(Relaxed));
    }
    fn open(self, d: &Device, c: &StreamConfig, format: SampleFormat) -> Result<Stream> {
        match format {
            SampleFormat::F32 => self.build::<f32>(d, c),
            SampleFormat::I16 => self.build::<i16>(d, c),
            _ => self.build::<i32>(d, c),
        }
    }
    fn build<T: SizedSample>(mut self, d: &Device, c: &StreamConfig) -> Result<Stream>
    where
        f32: FromSample<T>,
    {
        let error = self.stats.clone();
        Ok(d.build_input_stream(
            c,
            move |data: &[T], _| self.take(data),
            move |_| error.failed.store(true, Relaxed),
            None,
        )?)
    }
}

/// Frames of a take between moments when all of it can be read.
#[allow(dead_code)] // Only Classic records without a shared device.
const FLUSH: u64 = 2048;
#[allow(dead_code)] // Only Classic records without a shared device.
struct TakeFile<'a> {
    file: &'a File,
    rate: Rate,
    wav: session::wave::Writer,
    /// Most frames to keep.
    limit: u64,
    stats: &'a Stats,
}
#[allow(dead_code)] // Only Classic records without a shared device.
impl TakeFile<'_> {
    fn put(&mut self, [l, r]: Frame) -> Result<()> {
        if self.wav.frames() >= self.limit {
            // Keep what fits. The queue still drains, so the take ends whole.
            self.stats.full.store(true, Relaxed);
            return Ok(());
        }
        self.wav.write_sample(l)?;
        self.wav.write_sample(r)?;
        if self.wav.frames().is_multiple_of(FLUSH) {
            // The launcher may already be playing the start of this take.
            self.wav.flush()?;
        }
        if self.wav.frames().is_multiple_of(self.rate.u64()) {
            self.wav.flush()?;
            self.file.sync_data()?;
        }
        Ok(())
    }
}
/// Write the queue at the timeline rate. Frame zero of the file is the first
/// device frame, whatever the conversion, and the length covers the last one.
#[allow(dead_code)] // Only Classic records without a shared device.
fn write_take(
    file: File,
    mut rx: Consumer<Frame>,
    stats: &Stats,
    mut convert: Option<Resampler>,
    limit: u64,
    rate: Rate,
) -> Result<()> {
    let mut out = TakeFile {
        limit,
        rate,
        wav: session::wave::Writer::steady(file.try_clone()?)?,
        file: &file,
        stats,
    };
    loop {
        match (rx.pop(), &mut convert) {
            (Ok(frame), None) => out.put(frame)?,
            (Ok(frame), Some(convert)) => {
                convert.push(frame);
                while let Some(frame) = convert.pull() {
                    out.put(frame)?;
                }
            }
            (Err(_), _)
                if (rx.is_abandoned() || stats.finished.load(Relaxed)) && rx.slots() == 0 =>
            {
                break
            }
            (Err(_), _) => thread::sleep(Duration::from_millis(2)),
        }
    }
    while let Some(frame) = convert.as_mut().and_then(Resampler::flush) {
        out.put(frame)?;
    }
    out.wav.finalize()?;
    file.sync_all()?;
    Ok(())
}

#[allow(dead_code)] // Only Classic records without a shared device.
struct Monitor {
    stream: Stream,
    stats: Arc<Stats>,
    /// Conversion delay in timeline frames.
    delay: u64,
}
/// The path from an input at rate `from` to an output at rate `to`. The delay is
/// counted at the rate `own` of the timeline.
fn monitor(from: u32, to: u32, own: Rate) -> (Producer<Frame>, Speaker, u64) {
    let (tx, rx) = RingBuffer::new(2048 * speed(from));
    let mut speaker = Speaker::new(rx, Default::default(), 1);
    speaker.convert = Resampler::new(from, to);
    let delay = speaker.convert.as_ref().map_or(0, Resampler::delay) as u64;
    (tx, speaker, (delay * own.u64()).div_ceil(from as u64))
}
#[allow(dead_code)] // Only Classic records without a shared device.
impl Monitor {
    fn open(config: &AudioConfig, from: u32, own: Rate) -> Result<(Self, Producer<Frame>)> {
        let (d, c, format) = device(false, config)?;
        let (tx, speaker, delay) = monitor(from, c.sample_rate.0, own);
        let stats = speaker.stats.clone();
        let stream = speaker
            .open(&d, &c, format)
            .context("Monitor output unavailable. Disable monitoring or use a shared output")?;
        Ok((
            Self {
                stream,
                stats,
                delay,
            },
            tx,
        ))
    }
}
#[allow(dead_code)] // Only Classic records without a shared device.
pub struct Recording {
    /// Device rate. `stats` counts frames of it.
    rate: u32,
    /// The rate of the timeline and of the files.
    own: Rate,
    monitor: Option<Monitor>,
    pub start: u64,
    pub path: PathBuf,
    pub paths: Vec<PathBuf>,
    stream: Option<Stream>,
    workers: Vec<JoinHandle<Result<()>>>,
    stats: Arc<Stats>,
}
#[allow(dead_code)] // Only Classic records without a shared device.
impl Recording {
    pub fn start(dir: &Path, start: u64, listen: bool, own: Rate) -> Result<Self> {
        Self::configured(dir, start, listen, &AudioConfig::default(), own)
    }
    /// Files are written at the rate `own` of the timeline.
    pub fn configured(
        dir: &Path,
        start: u64,
        listen: bool,
        config: &AudioConfig,
        own: Rate,
    ) -> Result<Self> {
        let (d, c, format) = device(true, config)?;
        let rate = c.sample_rate.0;
        let (monitor, feed) = if listen {
            let (m, tx) = Monitor::open(config, rate, own)?;
            (Some(m), Some(tx))
        } else {
            (None, None)
        };
        let (capture, receivers) = Self::capture(rate, config.channels, c.channels as usize, feed);
        let stats = capture.stats.clone();
        let stream = capture.open(&d, &c, format)?;
        std::fs::create_dir_all(dir)?;
        let (paths, workers) = Self::write(dir, receivers, (rate, own), &stats)?;
        let take = Self {
            rate,
            own,
            monitor,
            start,
            path: paths[0].clone(),
            paths,
            stream: Some(stream),
            workers,
            stats,
        };
        if let Some(m) = &take.monitor {
            m.stream.play()?;
        }
        take.stream.as_ref().unwrap().play()?;
        Ok(take)
    }
    fn capture(
        rate: u32,
        split: u16,
        channels: usize,
        monitor: Option<Producer<Frame>>,
    ) -> (Capture, Vec<Consumer<Frame>>) {
        let (tx, receivers) = (0..split.max(1))
            .map(|_| RingBuffer::new(rate as usize * 2))
            .unzip();
        let capture = Capture {
            tx,
            only: None,
            monitor,
            channels,
            stats: Default::default(),
        };
        (capture, receivers)
    }
    #[allow(clippy::type_complexity)]
    fn write(
        dir: &Path,
        receivers: Vec<Consumer<Frame>>,
        (rate, own): (u32, Rate),
        stats: &Arc<Stats>,
    ) -> Result<(Vec<PathBuf>, Vec<JoinHandle<Result<()>>>)> {
        let files = (0..receivers.len())
            .map(|i| {
                tempfile::Builder::new()
                    .prefix(&format!("Take-{}-", i + 1))
                    .suffix(".wav")
                    .tempfile_in(dir)
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        let mut workers = Vec::new();
        let mut paths = Vec::new();
        for (temp, rx) in files.into_iter().zip(receivers) {
            let (file, path) = temp.keep()?;
            paths.push(path);
            let state = stats.clone();
            workers.push(thread::spawn(move || {
                write_take(file, rx, &state, Resampler::new(rate, own.hz()), own.most(), own)
            }));
        }
        Ok((paths, workers))
    }
    pub fn position(&self) -> u64 {
        let taken = elapsed(self.stats.frames.load(Relaxed), self.rate, self.own.hz());
        self.start + taken.min(self.own.most())
    }
    pub fn peak(&self) -> f32 {
        f32::from_bits(self.stats.peak.swap(0, Relaxed))
    }
    pub fn monitor_failed(&self) -> bool {
        self.monitor
            .as_ref()
            .is_some_and(|m| m.stats.failed.load(Relaxed))
    }
    /// The file limit was reached. Everything up to it is kept.
    pub fn full(&self) -> bool {
        self.stats.full.load(Relaxed)
    }
    pub fn failed(&self) -> bool {
        self.stats.failed.load(Relaxed) || self.workers.iter().any(|w| w.is_finished())
    }
    pub fn stop(&mut self) -> Result<()> {
        self.stream.take();
        self.stats.finished.store(true, Relaxed);
        let mut result = Ok(());
        for w in self.workers.drain(..) {
            let finished = w
                .join()
                .unwrap_or_else(|_| Err(anyhow!("Take writer failed")));
            result = result.and(finished);
        }
        result?;
        ensure!(
            !self.stats.failed.load(Relaxed),
            "Input interrupted or overrun. Check the partial take."
        );
        Ok(())
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
