// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared processing for device and offline audio. The host supplies aligned,
//! interleaved, pre-insert track inputs (including clip fades and automation).
//! Neither file readers nor output sinks cross this boundary.

use crate::bail;
use crate::dsp::{pan_matrix, Effect};
use crate::glide::{rounded, Glide};
use crate::project::{Project, Track, EFFECTS};
use crate::room::{Kernel, Room};
use crate::util::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub volume: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
}

impl From<&Track> for Controls {
    fn from(track: &Track) -> Self {
        Self {
            volume: track.volume,
            pan: track.pan,
            mute: track.mute,
            solo: track.solo,
        }
    }
}

impl Controls {
    fn valid(self) -> bool {
        // Playlist volumeDb accepts gains up to +24 dB.
        (0.0..=16.0).contains(&self.volume) && (-1.0..=1.0).contains(&self.pan)
    }

    fn audible(self, any_solo: bool) -> bool {
        !self.mute && (!any_solo || self.solo) && self.volume > 0.0
    }
}

/// Frames in which a strip goes to what its controls were set to.
pub fn moment(rate: u32) -> usize {
    rate as usize / 200
}

pub fn audible_tracks(p: &Project) -> Vec<bool> {
    let solo = p.tracks.iter().any(|t| t.solo);
    p.tracks
        .iter()
        .map(|t| Controls::from(t).audible(solo))
        .collect()
}

/// One track's inserts, fader and room send.
pub struct Strip {
    controls: Controls,
    channels: usize,
    invert: bool,
    has_history: bool,
    effects: Vec<Effect>,
    room: Option<Room>,
    send: f32,
    input: Vec<f32>,
    // Stereo during processing, then compacted in place for mono stems.
    stem: Vec<f32>,
    /// The signal ahead of the fader, while somebody listens to it alone, and
    /// how far open that tap is.
    cue: Vec<f32>,
    listened: bool,
    open: f32,
    /// It closed in the last block.
    closing: bool,
    /// What the controls come to: the four gains of a stereo mix, and that of a
    /// mono one. All are zero where the strip is not heard.
    gains: Glide<5>,
    /// It was in the mix of the last block.
    sounds: bool,
    /// How much of it is there at the start and the end of the next block.
    veil: Option<[f32; 2]>,
    /// The signal behind the inserts, for a host that wants to have it.
    ear: Option<Vec<f32>>,
    spent: std::time::Duration,
}

impl Strip {
    /// Read and rendered although the mix may not have it.
    fn tapped(&self) -> bool {
        self.listened || self.open > 0.0
    }
    fn wanted(&self, any_solo: bool) -> bool {
        self.audible(any_solo) || self.tapped() || self.gains.open()
    }
    /// The tap opens and closes over one block.
    fn tap(&mut self, frames: usize) {
        let to = if self.listened { 1.0 } else { 0.0 };
        let from = std::mem::replace(&mut self.open, to);
        self.closing = to == 0.0;
        let input = self.input[..frames * self.channels].chunks_exact(self.channels);
        let pairs = self.cue[..frames * 2].chunks_exact_mut(2).zip(input);
        for (i, (y, x)) in pairs.enumerate() {
            let gain = from + (to - from) * (i + 1) as f32 / frames as f32;
            y[0] = x[0] * gain;
            y[1] = x[self.channels - 1] * gain;
        }
    }
    /// Take the block through a change of the whole strip.
    fn cover(&mut self, frames: usize) {
        let Some([from, to]) = self.veil.take() else {
            return;
        };
        for signal in [&mut self.stem, &mut self.cue] {
            for (i, f) in signal[..frames * 2].chunks_exact_mut(2).enumerate() {
                let gain = rounded(from + (to - from) * (i + 1) as f32 / frames as f32);
                f[0] *= gain;
                f[1] *= gain;
            }
        }
    }
    pub fn audible(&self, any_solo: bool) -> bool {
        self.controls.audible(any_solo)
    }

    /// Inserts, pan, fader and room, from the input to the stem. Tells whether
    /// the strip is heard, or None where nothing has ever passed through it.
    fn render(&mut self, frames: usize, outputs: usize, solo: bool) -> Option<bool> {
        let strip = self;
        let matrix = pan_matrix(strip.controls.pan, strip.channels);
        let wanted = strip.controls.audible(solo);
        let volume = if wanted { strip.controls.volume } else { 0.0 };
        strip.gains.aim(match wanted {
            true => {
                let [a, b, c, d] = matrix.map(|x| x * volume);
                [a, b, c, d, volume]
            }
            false => [0.0; 5],
        });
        // Still heard while it closes.
        let audible = strip.gains.open();
        strip.sounds = audible;
        let tapped = strip.tapped();
        strip.closing = false;
        // Let stateful processors decay through silence instead of freezing
        // an old delay line and replaying it when a channel is unmuted.
        if !audible && !tapped {
            strip.input.fill(0.0);
            if !strip.has_history {
                strip.veil = None;
                return None;
            }
        } else {
            strip.has_history = true;
            if strip.invert {
                strip.input.iter_mut().for_each(|x| *x = -*x);
            }
        }
        let input = &mut strip.input[..frames * strip.channels];
        if let Some([from, to]) = strip.veil.filter(|_| !strip.effects.is_empty()) {
            // An echo would say a step again later.
            for (i, f) in input.chunks_exact_mut(strip.channels).enumerate() {
                let gain = rounded(from + (to - from) * (i + 1) as f32 / frames as f32);
                f.iter_mut().for_each(|x| *x *= gain);
            }
        }
        for effect in &mut strip.effects {
            effect.process(input, strip.channels);
        }
        if tapped {
            strip.tap(frames);
        }
        let input = &mut strip.input[..frames * strip.channels];
        let stem = &mut strip.stem[..frames * 2];
        if let Some(ear) = &mut strip.ear {
            ear[..input.len()].copy_from_slice(input);
        }
        for (input, frame) in input
            .chunks_exact(strip.channels)
            .zip(stem.chunks_exact_mut(2))
        {
            let l = input[0] as f64;
            let r = if strip.channels == 2 {
                input[1] as f64
            } else {
                0.0
            };
            let (matrix, volume) = match strip.gains.moving() {
                true => {
                    let [a, b, c, d, mono] = strip.gains.next();
                    match outputs {
                        1 => (matrix, mono),
                        _ => ([a, b, c, d], 1.0),
                    }
                }
                false => (matrix, volume),
            };
            if outputs == 1 {
                // Mono mixes skip panning. Keep the room return stereo.
                let mono = if strip.channels == 1 {
                    l
                } else {
                    (l + r) * 0.5
                };
                frame.fill((mono * volume) as f32);
            } else {
                frame[0] = ((matrix[0] * l + matrix[1] * r) * volume) as f32;
                frame[1] = ((matrix[2] * l + matrix[3] * r) * volume) as f32;
            }
        }
        strip.input.fill(0.0);
        if tapped && !audible {
            // Only the tap has it. The room decays as it would without.
            stem.fill(0.0);
        }
        if let Some(room) = &mut strip.room {
            room.mix(stem, strip.send);
        }
        strip.cover(frames);
        Some(audible)
    }

    /// One block of this strip alone, for a host that shares the strips out
    /// between threads. `spans` are the pieces of the timeline it covers, and
    /// `read` fills the input from each. See `BlockMixer::strips`.
    pub fn play<E>(
        &mut self,
        solo: bool,
        spans: impl Iterator<Item = std::ops::Range<i64>>,
        mut read: impl FnMut(usize, std::ops::Range<i64>, &mut [f32]) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        let mut filled = 0;
        for (i, span) in spans.enumerate() {
            let end = filled + (span.end - span.start) as usize;
            if self.wanted(solo) {
                let ch = self.channels;
                if let Err(err) = read(i, span, &mut self.input[filled * ch..end * ch]) {
                    self.input.fill(0.0);
                    return Err(err);
                }
            }
            filled = end;
        }
        if self.render(filled, 2, solo) == Some(false) {
            self.stem.fill(0.0);
        }
        Ok(())
    }

    /// Post-fader, as `BlockMixer::stem`.
    pub fn stem(&self, frames: usize) -> &[f32] {
        &self.stem[..frames * 2]
    }
}

pub struct BlockMixer {
    strips: Vec<Strip>,
    master: Vec<f32>,
    gain: f32,
    outputs: usize,
    valid_frames: usize,
    timed: bool,
}

impl BlockMixer {
    /// Prepare off the audio thread. Each input bus has one or two channels.
    /// The convolution partition and processing quantum are fixed for the
    /// lifetime of this instance, even across a mid-block timeline wrap.
    pub fn prepare(
        p: &Project,
        rate: u32,
        frames: usize,
        buses: &[usize],
        outputs: usize,
        trim: f64,
    ) -> Result<Self> {
        if !(8000..=384000).contains(&rate)
            || !(1..=65536).contains(&frames)
            || !(1..=2).contains(&outputs)
        {
            bail!("invalid mixer rate, block size or output layout");
        }
        if buses.len() != p.tracks.len() || buses.iter().any(|&ch| !(1..=2).contains(&ch)) {
            bail!("expected one mono or stereo input bus per track");
        }
        let gain = (p.master * trim) as f32;
        if !gain.is_finite() || gain < 0.0 {
            bail!("invalid master gain");
        }
        let mut kernel = None;
        let mut strips = Vec::with_capacity(buses.len());
        for (track, &channels) in p.tracks.iter().zip(buses) {
            let controls = Controls::from(track);
            if !controls.valid() || !(0.0..=1.0).contains(&track.send) {
                bail!("invalid mixer controls for track '{}'", track.name);
            }
            let mut effects = Vec::new();
            for device in &track.devices {
                if !device.enabled {
                    continue;
                }
                if !EFFECTS.contains(&device.kind.as_str()) {
                    bail!(
                        "track '{}': unsupported effect type '{}'",
                        track.name,
                        device.kind
                    );
                }
                effects.push(Effect::new(device, rate, p.bpm, channels));
            }
            let room = (track.send > 0.0).then(|| {
                let impulse = kernel.get_or_insert_with(|| Kernel::new(rate, frames));
                Room::new(impulse.clone())
            });
            strips.push(Strip {
                controls,
                channels,
                invert: track.phase,
                has_history: false,
                effects,
                room,
                send: track.send as f32,
                input: vec![0.0; channels * frames],
                stem: vec![0.0; 2 * frames],
                cue: vec![0.0; 2 * frames],
                listened: false,
                open: 0.0,
                closing: false,
                gains: Glide::new(moment(rate)),
                sounds: false,
                veil: None,
                ear: None,
                spent: Default::default(),
            });
        }
        Ok(Self {
            strips,
            master: vec![0.0; 2 * frames],
            gain,
            outputs,
            valid_frames: 0,
            timed: false,
        })
    }

    /// Report DSP differences at setup time, never from the audio thread.
    pub(crate) fn approximations(&self, p: &Project) -> Vec<String> {
        let mut messages = Vec::new();
        let audible = audible_tracks(p);
        for (i, strip) in self.strips.iter().enumerate() {
            if audible[i] {
                for reason in strip.effects.iter().filter_map(Effect::approximation) {
                    let message = format!("track '{}': {reason}", p.tracks[i].name);
                    if !messages.contains(&message) {
                        messages.push(message);
                    }
                }
            }
        }
        messages
    }

    pub fn controls(&self, track: usize) -> Option<Controls> {
        self.strips.get(track).map(|s| s.controls)
    }

    /// Apply at a block boundary. Invalid edits leave the strip unchanged.
    pub fn set_controls(&mut self, track: usize, controls: Controls) -> bool {
        let Some(strip) = self.strips.get_mut(track) else {
            return false;
        };
        if !controls.valid() {
            return false;
        }
        strip.controls = controls;
        true
    }

    /// Tap a track ahead of its fader, or no longer. It is read and rendered
    /// for that even where the mix does without it, and the mix stays as it is.
    pub fn listen(&mut self, track: usize, on: bool) {
        if let Some(strip) = self.strips.get_mut(track) {
            strip.listened = on;
        }
    }
    /// What the tap of a track had in the last block, if it is open.
    pub fn cue(&self, track: usize) -> Option<&[f32]> {
        let strip = self.strips.get(track)?;
        // The last block of a tap that has closed is still to be heard.
        (strip.open > 0.0 || strip.closing).then(|| &strip.cue[..self.valid_frames * 2])
    }
    /// Go on with the tap and the gains that a track had in another mixer.
    pub fn follow_track(&mut self, track: usize, old: &Self) {
        if let (Some(new), Some(old)) = (self.strips.get_mut(track), old.strips.get(track)) {
            new.open = old.open;
            new.gains.follow(&old.gains);
        }
    }
    /// The gains that a track has reached: those of the stereo mix, and that of
    /// a mono one.
    pub fn gains(&self, track: usize) -> Option<[f64; 5]> {
        self.strips.get(track)?.gains.place()
    }
    /// Let a track go on from other gains, or begin where its controls are.
    pub fn stand(&mut self, track: usize, at: Option<[f64; 5]>) {
        if let Some(strip) = self.strips.get_mut(track) {
            match at {
                Some(at) => strip.gains.hold(at),
                None => strip.gains.forget(),
            }
        }
    }
    /// What the inserts and the room of a track still hold sounds on in this
    /// one, where both have them.
    pub fn follow_sound(&mut self, track: usize, old: &mut Self) {
        let strips = self.strips.get_mut(track).zip(old.strips.get_mut(track));
        let Some((new, old)) = strips else { return };
        new.has_history |= old.has_history;
        if let (Some(new), Some(old)) = (&mut new.room, &mut old.room) {
            std::mem::swap(new, old);
        }
        let pairs = new.effects.iter_mut().zip(&mut old.effects);
        pairs.for_each(|(new, old)| new.follow(old));
    }
    /// Take the next block of a track from one share of its sound to another, as
    /// `rounded` has the way from nothing to all of it.
    pub fn veil(&mut self, track: usize, from: f32, to: f32) {
        if let Some(strip) = self.strips.get_mut(track) {
            strip.veil = Some([from, to]);
        }
    }

    /// Inputs start at zero and are cleared after processing. Fill only the
    /// valid prefix of a partial final block and discard its output padding.
    pub fn input_mut(&mut self, track: usize) -> Option<&mut [f32]> {
        self.strips.get_mut(track).map(|s| s.input.as_mut_slice())
    }

    /// Post-fader, including room return and master gain, like the CLI export.
    pub fn stem(&self, track: usize) -> Option<&[f32]> {
        self.strips
            .get(track)
            .map(|s| &s.stem[..self.valid_frames * self.outputs])
    }

    /// Keep what comes out of the inserts of a track, ahead of its fader, from
    /// the next block on.
    pub fn keep(&mut self, track: usize) {
        if let Some(strip) = self.strips.get_mut(track) {
            strip.ear = Some(vec![0.0; strip.input.len()]);
        }
    }

    /// The last block of a track that was asked for with `keep`.
    pub fn heard(&self, track: usize) -> Option<&[f32]> {
        let strip = self.strips.get(track)?;
        let ear = strip.ear.as_ref()?;
        Some(&ear[..self.valid_frames * strip.channels])
    }

    /// Pull one device quantum from prepared, random-access media. `read`
    /// must not block or consume a queue: a miss retries the whole quantum.
    /// On a miss the caller should output silence and count an underrun. The
    /// cursor and DSP history only advance after *all* inputs are available.
    /// A short slice means EOF; the device host must silence its remainder.
    pub fn process_timeline<E>(
        &mut self,
        clock: &mut crate::transport::Transport,
        mut read: impl FnMut(usize, std::ops::Range<i64>, &mut [f32]) -> std::result::Result<(), E>,
    ) -> std::result::Result<&[f32], E> {
        let solo = self.strips.iter().any(|s| s.controls.solo);
        let mut next = clock.clone();
        let mut filled = 0;
        let frames = self.master.len() / 2;
        while let Some(span) = next.next_span(frames - filled) {
            let end = filled + (span.end - span.start) as usize;
            for (index, strip) in self.strips.iter_mut().enumerate() {
                // Unavailable media on a muted track must not stall playback.
                if !strip.wanted(solo) {
                    continue;
                }
                let ch = strip.channels;
                let dst = &mut strip.input[filled * ch..end * ch];
                if let Err(err) = read(index, span.clone(), dst) {
                    for bus in &mut self.strips {
                        bus.input.fill(0.0);
                    }
                    return Err(err);
                }
            }
            filled = end;
        }
        if filled == 0 {
            return Ok(&[]);
        }
        *clock = next;
        Ok(self.process_frames(filled))
    }

    /// Take the time of every strip from the next block on.
    pub fn time(&mut self) {
        self.timed = true;
    }

    /// What the inserts, fader and room of a track took in the last block,
    /// without reading its input.
    pub fn spent(&self, track: usize) -> std::time::Duration {
        self.strips
            .get(track)
            .map_or_else(Default::default, |s| s.spent)
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.strips.len()
    }

    pub fn soloed(&self) -> bool {
        self.strips.iter().any(|s| s.controls.solo)
    }

    /// The strips one by one, so that a host can `play` them on several
    /// threads and add them up with `sum`. Only a stereo mix at unity gain can
    /// be taken apart like this and still match `process_timeline` bit by bit.
    pub fn strips(&mut self) -> Option<&mut [Strip]> {
        (self.gain == 1.0 && self.outputs == 2).then_some(&mut self.strips)
    }

    /// Say how many frames every strip has played.
    pub fn played(&mut self, frames: usize) {
        self.valid_frames = frames;
    }

    /// Add up the strips in their order, after `played`.
    pub fn sum(&mut self) -> &[f32] {
        let master = &mut self.master[..self.valid_frames * 2];
        master.fill(0.0);
        for strip in self.strips.iter().filter(|s| s.sounds) {
            for (sum, sample) in master.iter_mut().zip(&strip.stem) {
                *sum += *sample;
            }
        }
        master
    }

    /// Consume exactly one quantum. No allocation, locking, decoding or I/O.
    pub fn process(&mut self) -> &[f32] {
        self.process_frames(self.master.len() / 2)
    }

    // A partial quantum is only valid at EOF. Stop inserts at the exact end
    // frame so padded filter tails never enter the last room FFT partition.
    pub(crate) fn process_frames(&mut self, frames: usize) -> &[f32] {
        self.valid_frames = frames;
        let solo = self.strips.iter().any(|s| s.controls.solo);
        let master = &mut self.master[..frames * 2];
        master.fill(0.0);
        for strip in &mut self.strips {
            let began = self.timed.then(std::time::Instant::now);
            let rendered = strip.render(frames, self.outputs, solo);
            strip.spent = began.map_or(strip.spent, |t| t.elapsed());
            let Some(audible) = rendered else {
                continue;
            };
            let stem = &mut strip.stem[..frames * 2];
            if audible {
                for (sum, sample) in master.iter_mut().zip(stem.iter()) {
                    *sum += *sample;
                }
                if self.outputs == 1 {
                    // Preserve the original stem tap: downmix before master gain.
                    for i in 0..frames {
                        stem[i] = (stem[2 * i] + stem[2 * i + 1]) * 0.5 * self.gain;
                    }
                } else {
                    stem.iter_mut().for_each(|x| *x *= self.gain);
                }
            } else {
                strip.stem.fill(0.0);
            }
        }
        master.iter_mut().for_each(|x| *x *= self.gain);
        if self.outputs == 1 {
            for i in 0..frames {
                master[i] = (master[2 * i] + master[2 * i + 1]) * 0.5;
            }
        }
        &master[..frames * self.outputs]
    }
}
