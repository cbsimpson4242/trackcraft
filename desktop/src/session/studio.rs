// SPDX-License-Identifier: GPL-3.0-or-later
use crate::lang::say;
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Voice {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Stable automation address. Zero until something on it is automated.
    #[serde(default, skip_serializing_if = "unused")]
    pub id: u16,
    pub fx: Fx,
    pub enabled: bool,
    pub amount: f64,
    pub feedback: f64,
    pub mix: f64,
    /// Pages of remote controls, where they are not the usual one.
    #[serde(default, skip_serializing_if = "super::control::Book::is_empty")]
    pub remotes: super::control::Book,
    /// Deactivated.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

fn unused(id: &u16) -> bool {
    *id == 0
}
impl Device {
    pub fn new(fx: Fx) -> Self {
        Self {
            id: 0,
            fx,
            enabled: true,
            amount: match fx {
                Fx::Filter => 2400.,
                Fx::Drive => 5.,
                Fx::Delay => 0.75,
                Fx::Dry => 0.,
            },
            feedback: 32.,
            mix: 24.,
            remotes: Default::default(),
            off: false,
        }
    }
    fn valid(&self) -> bool {
        let range = match self.fx {
            Fx::Filter => 30.0..=20000.,
            Fx::Drive => 0.0..=24.,
            Fx::Delay => 0.0625..=2.,
            Fx::Dry => return false,
        };
        self.remotes.valid()
            && range.contains(&self.amount)
            && (0.0..=85.).contains(&self.feedback)
            && (0.0..=100.).contains(&self.mix)
    }
}
impl Lane {
    pub fn slot_count(&self) -> usize {
        self.slots.as_ref().map_or(self.clips.len(), Vec::len)
    }
    pub fn slot(&self, i: usize) -> Option<&Clip> {
        match &self.slots {
            None => self.clips.get(i).filter(|c| !c.is_blank()),
            Some(bank) => bank.get(i)?.as_ref(),
        }
    }
    /// The clip of a slot as it is launched. One that stands in for a slot may
    /// follow the tempo of the arrangement, while slots are at one tempo.
    pub fn launched(&self, i: usize) -> Option<Cow<'_, Clip>> {
        let c = self.slot(i)?;
        if self.slots.is_none() && c.notes.is_some() {
            return Some(Cow::Owned(self.for_slot(c)));
        }
        Some(match &self.sequence {
            Some(seq) if c.flow.is_some() => Cow::Owned(c.loose(seq.bpm, self.swing)),
            _ => Cow::Borrowed(c),
        })
    }
    /// All that can be launched.
    pub(super) fn launches(&self) -> Vec<Option<Clip>> {
        let all = 0..self.slot_count();
        all.map(|i| self.launched(i).map(Cow::into_owned)).collect()
    }
    /// The clips that stand in for slots, for a track to keep as its own.
    pub(super) fn stand_ins(&self, count: usize) -> Vec<Option<Clip>> {
        let slots = 0..self.clips.len().min(count);
        slots
            .map(|i| self.launched(i).map(Cow::into_owned))
            .collect()
    }
    pub(super) fn valid_studio_settings(&self) -> bool {
        self.follow <= 2
            && usize::from(self.group) < MAX_GROUPS
            && self
                .slots
                .as_ref()
                .is_none_or(|bank| bank.len() <= launcher::MAX_SCENES)
            && self.chain.len() <= 8
            && self.chain.iter().all(Device::valid)
            && (0.0..=1.).contains(&self.depth)
            && (0.0..=1.).contains(&self.pan_depth)
            && (0.125..=16.).contains(&self.period)
            && self.swing <= 60
            && self
                .sequence
                .as_ref()
                .is_none_or(|s| self.notes.is_empty() && s.valid())
    }
}

impl Session {
    pub fn set_slot(&mut self, track: usize, slot: usize, clip: Option<usize>) -> Result<()> {
        let lane = &self.tracks.get(track).context("Choose a track")?.lane;
        let entry = clip
            .map(|i| {
                let clip = lane.clips.get(i).cloned();
                clip.context("Select a clip on this track")
            })
            .transpose()?;
        self.put_slot(track, slot, entry)
    }

    #[allow(dead_code)] // Only Classic changes sounds this way.
    pub fn revoice(
        &mut self,
        track: usize,
        notes: Vec<(u8, u8, u8)>,
        voice: Voice,
        swing: u8,
    ) -> Result<()> {
        let t = self.tracks.get_mut(track).context("Select a synth lane")?;
        ensure!(!t.lane.notes.is_empty(), "Select a synth lane");
        ensure!(
            !t.lane.has_appended_audio
                && t.lane.effect_print.is_none()
                && t.media.frames <= u64::from(RATE) * 8,
            "Source has extra or printed audio. Render a new synth lane instead"
        );
        // Preserve the original bar duration, even after grid tempo changes.
        let rendered = render_bar(t.media.frames as usize, notes, voice, swing)?;
        t.media = rendered.media;
        t.lane.notes = rendered.lane.notes;
        t.lane.voice = voice;
        t.lane.swing = swing;
        t.lane.effect_print = None;
        Ok(())
    }
}

pub fn synth(
    bpm: impl Into<Bpm>,
    notes: Vec<(u8, u8, u8)>,
    voice: Voice,
    swing: u8,
) -> Result<Track> {
    let bpm = bpm.into();
    ensure!(bpm.valid(), "Tempo outside range");
    let mut t = render_bar(Sequence::new(bpm, 1).frames() as usize, notes, voice, swing)?;
    t.lane.name = told!("Synth • {bpm} BPM", bpm);
    Ok(t)
}

// Smooth discontinuities over one sample either side of a wrap (polyBLEP).
fn edge(p: f32, step: f32) -> f32 {
    if p < step {
        -(p / step - 1.).powi(2)
    } else if p > 1. - step {
        ((p - 1.) / step + 1.).powi(2)
    } else {
        0.
    }
}
pub(super) fn oscillator(voice: Voice, p: f32, delta: f32) -> f32 {
    match voice {
        Voice::Sine => (std::f32::consts::TAU * p).xsin(),
        Voice::Triangle => 1. - 4. * (p - 0.5).abs(),
        Voice::Saw => 2. * p - 1. - edge(p, delta),
        Voice::Square => {
            (if p < 0.5 { 1. } else { -1. }) + edge(p, delta) - edge((p + 0.5).fract(), delta)
        }
    }
}
fn render_bar(frames: usize, notes: Vec<(u8, u8, u8)>, voice: Voice, swing: u8) -> Result<Track> {
    ensure!(
        frames >= 16 && swing <= 60 && !notes.is_empty() && edits::valid_notes(&notes),
        "Choose valid notes and swing"
    );
    let boundary = |step: usize| (frames * (step * 100 + (step % 2) * swing as usize) + 800) / 1600;
    let mut bar = vec![0f32; frames];
    for &(step, key, velocity) in &notes {
        let delta = 440. * 2f32.xpowf((key as f32 - 69.) / 12.) / RATE as f32;
        let samples = &mut bar[boundary(step as usize)..boundary(step as usize + 1)];
        let len = samples.len();
        for (i, x) in samples.iter_mut().enumerate() {
            let p = (i as f32 * delta).fract();
            let value = oscillator(voice, p, delta);
            let env = (i as f32 / 96.).min(1.) * ((len - i - 1) as f32 / 480.).min(1.);
            *x += value * env * velocity as f32 / 400.;
        }
    }
    let mut t = create(say("Synth").into(), |out| {
        for x in bar {
            let y = x.xtanh();
            out.write_sample(y)?;
            out.write_sample(y)?;
        }
        Ok(())
    })?;
    t.lane.notes = notes;
    t.lane.voice = voice;
    t.lane.swing = swing;
    Ok(t)
}
