// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared processing for device and offline audio. The host supplies aligned,
//! interleaved, pre-insert track inputs (including clip fades and automation).
//! Neither file readers nor output sinks cross this boundary.

use crate::bail;
use crate::dsp::{pan_matrix, Effect};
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

pub fn audible_tracks(p: &Project) -> Vec<bool> {
    let solo = p.tracks.iter().any(|t| t.solo);
    p.tracks
        .iter()
        .map(|t| Controls::from(t).audible(solo))
        .collect()
}

struct Strip {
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
}

pub struct BlockMixer {
    strips: Vec<Strip>,
    master: Vec<f32>,
    gain: f32,
    outputs: usize,
    valid_frames: usize,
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
            });
        }
        Ok(Self {
            strips,
            master: vec![0.0; 2 * frames],
            gain,
            outputs,
            valid_frames: 0,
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
                if !strip.controls.audible(solo) {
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
            let audible = strip.controls.audible(solo);
            // Let stateful processors decay through silence instead of freezing
            // an old delay line and replaying it when a channel is unmuted.
            if !audible {
                strip.input.fill(0.0);
                if !strip.has_history {
                    continue;
                }
            } else {
                strip.has_history = true;
                if strip.invert {
                    strip.input.iter_mut().for_each(|x| *x = -*x);
                }
            }
            let input = &mut strip.input[..frames * strip.channels];
            let stem = &mut strip.stem[..frames * 2];
            for effect in &mut strip.effects {
                effect.process(input, strip.channels);
            }
            let matrix = pan_matrix(strip.controls.pan, strip.channels);
            let volume = strip.controls.volume;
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
                if self.outputs == 1 {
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
            if let Some(room) = &mut strip.room {
                room.mix(stem, strip.send);
            }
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
