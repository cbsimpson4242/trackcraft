// SPDX-License-Identifier: GPL-3.0-or-later
//! Factory patches. The first eight came with the first release and stay as
//! they were; songs refer to nothing but the nodes they copied from here.
use super::*;

/// Instruments and effects by their position, which never changes.
pub const PRESETS: [&str; 41] = [
    "Poly saw",
    "FM keys",
    "Mono bass",
    "Soft pad",
    "Filter echo",
    "Ducked hall",
    "Auto pan",
    "Fold drive",
    "Ladder poly",
    "FM bell",
    "Plucked string",
    "Drifting pad",
    "Deep kick",
    "Crack snare",
    "Closed hat",
    "Step bass",
    "Swarm lead",
    "Drawbar organ",
    "Vowel choir",
    "Phase bass",
    "Glass keys",
    "Dice melody",
    "Ping delay",
    "Ensemble",
    "Gated bloom",
    "Rhythm gate",
    "Ring tremolo",
    "Envelope wah",
    "Slow phaser",
    "Worn tape",
    "Tuned combs",
    "Drawn glass",
    "Sync growl",
    "Struck wood",
    "Warped keys",
    "Shifted echo",
    "Three colours",
    "Bar in reverse",
    "Key wanderer",
    "Rippling keys",
    "Moving light",
];
/// Whether a factory patch works on the track's own sound.
pub fn effect(i: usize) -> bool {
    (4..8).contains(&i) || (22..31).contains(&i) || (35..38).contains(&i)
}
/// Whether it is a note effect, which only plays notes for an instrument.
pub fn notes(i: usize) -> bool {
    (38..PRESETS.len()).contains(&i)
}

/// Builds a patch by the names of settings and ports.
struct Build(Patch);
impl Build {
    fn new(voices: u8) -> Self {
        Self(Patch {
            enabled: true,
            voices,
            ..Patch::default()
        })
    }
    fn node(&mut self, kind: Kind, set: &[(&str, f32)]) -> u16 {
        let mut n = Node::new(kind);
        for (name, v) in set {
            let at = kind.info().params.iter().position(|s| s.name == *name);
            debug_assert!(at.is_some(), "{} has no {name}", kind.name());
            if let Some(at) = at {
                n.params[at] = *v;
            }
        }
        n.id = self.0.nodes.len() as u16;
        let id = n.id;
        self.0.nodes.push(n);
        id
    }
    /// From an output to an input, both by name.
    fn wire(&mut self, from: (u16, &str), to: (u16, &str), amount: f32) {
        let find = |ports: &[Port], name: &str| ports.iter().position(|p| p.name == name);
        let kind = |id: u16| self.0.nodes[id as usize].kind.info();
        let (a, b) = (find(kind(from.0).outs, from.1), find(kind(to.0).ins, to.1));
        debug_assert!(a.is_some() && b.is_some(), "{from:?} to {to:?}");
        if let (Some(a), Some(b)) = (a, b) {
            self.0.cables.push(Cable {
                from: from.0,
                output: a as u8,
                to: to.0,
                input: b as u8,
                amount,
            });
        }
    }
    /// Audio through several nodes in a row.
    fn chain(&mut self, ids: &[u16]) {
        for w in ids.windows(2) {
            self.wire((w[0], "Audio"), (w[1], "Audio"), 1.);
        }
    }
    fn name(&mut self, id: u16, name: &str) {
        self.0.nodes[id as usize].name = name.into();
    }
}

pub(super) fn preset(i: usize) -> Patch {
    match i {
        0..8 => first(i),
        8..22 => instrument(i),
        22..31 => work(i),
        _ => second(i),
    }
}

/// Patches that show the second part of the modules.
fn second(i: usize) -> Patch {
    use Kind::*;
    let mut b = Build::new(8);
    // The points of a drawn curve.
    let draw = |b: &mut Build, id: u16, points: &[[f32; POINT]]| {
        let n = &mut b.0.nodes[id as usize];
        if let Some(from) = n.kind.drawn() {
            n.params[from] = points.len() as f32;
            for (k, q) in points.iter().enumerate() {
                n.params[from + 1 + k * POINT..][..POINT].copy_from_slice(q);
            }
        }
    };
    match i {
        31 => {
            let wave = b.node(DrawnWave, &[("Level", 0.5)]);
            draw(
                &mut b,
                wave,
                &[
                    [0., 0., 0.5],
                    [0.12, 1., 0.],
                    [0.3, 0.1, -0.4],
                    [0.5, 0.45, 0.],
                    [0.62, -0.9, 0.3],
                    [0.8, -0.2, 0.],
                    [1., 0., 0.],
                ],
            );
            let env = b.node(
                DrawnEnv,
                &[("Length", 2400.), ("Held", 1.), ("Hold at", 4.)],
            );
            draw(
                &mut b,
                env,
                &[
                    [0., 0., 0.],
                    [0.01, 1., 0.6],
                    [0.12, 0.55, 0.3],
                    [0.5, 0.35, 0.5],
                    [1., 0., 0.],
                ],
            );
            let filter = b.node(WarmLadder, &[("Cutoff", 900.), ("Resonance", 0.2)]);
            let vca = b.node(Vca, &[]);
            let wide = b.node(Chorus, &[("Style", 1.), ("Rate", 0.4), ("Mix", 0.4)]);
            let out = b.node(Output, &[]);
            b.chain(&[wave, filter, vca, wide, out]);
            b.wire((env, "Out"), (vca, "Level"), 1.);
            b.wire((env, "Out"), (filter, "Cutoff"), 2.5);
        }
        32 => {
            b.0.voices = 1;
            b.0.glide_ms = 60.;
            let pair = b.node(
                Duo,
                &[
                    ("Tune", -12.),
                    ("A shape", 2.),
                    ("B shape", 2.),
                    ("Sync", 1.),
                    ("A level", 0.2),
                    ("B level", 0.6),
                    ("B offset", 5.),
                ],
            );
            let sweep = b.node(Ad, &[("Attack", 2.), ("Decay", 700.)]);
            let filter = b.node(
                PoleMix,
                &[
                    ("Cutoff", 700.),
                    ("Resonance", 0.4),
                    ("Mode", 10.),
                    ("Drive", 6.),
                ],
            );
            let bite = b.node(
                Character,
                &[("Colour", 1.), ("Drive", 0.25), ("Smooth", 1.)],
            );
            let loud = b.node(Adsr, &[("Attack", 3.), ("Sustain", 0.8), ("Release", 120.)]);
            let vca = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -4.)]);
            b.chain(&[pair, filter, bite, vca, out]);
            b.wire((sweep, "Out"), (pair, "B pitch"), 1.8);
            b.wire((sweep, "Out"), (filter, "Cutoff"), 2.);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
        }
        33 => {
            let hit = b.node(Burst, &[("Length", 6.), ("Darkness", 0.45), ("Level", 1.)]);
            let ring = b.node(Comb, &[("Feedback", 0.93), ("Damping", 0.45)]);
            let body = b.node(PhaseWarp, &[("Way", 4.), ("Warp", 0.2), ("Level", 0.35)]);
            let velo = b.node(VeloGain, &[]);
            let gate = b.node(PassGate, &[("Decay", 420.), ("Attack", 0.3)]);
            let tick = b.node(Trigger, &[("Length", 12.)]);
            let hold = b.node(GateIn, &[]);
            let out = b.node(Output, &[("Level", -6.)]);
            b.chain(&[hit, ring, velo, gate, out]);
            b.wire((body, "Audio"), (velo, "Audio"), 1.);
            b.wire((hold, "Gate"), (tick, "Gate"), 1.);
            b.wire((tick, "Trigger"), (gate, "Level"), 1.);
        }
        34 => {
            let keys = b.node(PhaseWarp, &[("Way", 0.), ("Warp", 0.05), ("Level", 0.55)]);
            let bright = b.node(Pluck, &[("Decay", 900.)]);
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 1.),
                    ("Decay", 2500.),
                    ("Sustain", 0.),
                    ("Release", 160.),
                ],
            );
            let hit = b.node(Velocity, &[("Low", 0.1), ("High", 0.8)]);
            let vca = b.node(Vca, &[]);
            let gain = b.node(VeloGain, &[("Amount", 0.7)]);
            let phase = b.node(Phaser, &[("Mix", 0.35), ("Depth", 0.4)]);
            let out = b.node(Output, &[]);
            b.chain(&[keys, vca, gain, phase, out]);
            b.wire((hit, "Out"), (bright, "Velocity"), 1.);
            b.wire((bright, "Out"), (keys, "Warp"), 0.9);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
        }
        35 => {
            // Every echo comes back a little higher and duller.
            let input = b.node(Input, &[]);
            let into = b.node(LineIn, &[]);
            let from = b.node(LineOut, &[("Clock", 1.), ("Length", 0.75)]);
            let shift = b.node(FreqShift, &[("Range", 1.), ("Shift", 0.18), ("Sides", 0.3)]);
            let dull = b.node(Slopes, &[("Cutoff", 3500.), ("Slope", 0.)]);
            let out = b.node(Output, &[]);
            b.chain(&[input, into]);
            b.wire((from, "Audio"), (shift, "Audio"), 1.);
            b.wire((shift, "Up"), (dull, "Audio"), 1.);
            b.wire((dull, "Audio"), (into, "Audio"), 0.6);
            b.wire((dull, "Audio"), (out, "Audio"), 0.7);
            b.wire((input, "Audio"), (out, "Audio"), 1.);
        }
        36 => {
            let input = b.node(Input, &[]);
            let bands = b.node(ThreeBands, &[("Lower", 180.), ("Upper", 2400.)]);
            let low = b.node(DiodeClip, &[("Drive", 12.), ("Output", -3.), ("Mix", 0.7)]);
            let mid = b.node(
                Character,
                &[
                    ("Colour", 0.),
                    ("Drive", 0.35),
                    ("Smooth", 1.),
                    ("Mix", 0.8),
                ],
            );
            let high = b.node(Smear, &[("Centre", 5000.), ("Stages", 16.)]);
            let mix = b.node(Mixer, &[("Level 2", 0.6), ("Level 3", 0.9)]);
            let out = b.node(Output, &[("Level", -3.)]);
            b.wire((input, "Audio"), (bands, "Audio"), 1.);
            for (band, to, slot) in [
                ("Low", low, "In 1"),
                ("Middle", mid, "In 2"),
                ("High", high, "In 3"),
            ] {
                b.wire((bands, band), (to, "Audio"), 1.);
                b.wire((to, "Audio"), (mix, slot), 1.);
            }
            b.chain(&[mix, out]);
        }
        37 => {
            // A bar goes round in the recorder, read against its direction.
            let input = b.node(Input, &[]);
            let bar = b.node(BarPhase, &[]);
            let on = b.node(Constant, &[]);
            let keep = b.node(Recorder, &[("Mode", 2.), ("Length", 2000.)]);
            let back = b.node(Reverse, &[]);
            let play = b.node(TakeOut, &[("Level", 1.)]);
            let blend = b.node(Blend, &[("Blend", 0.5), ("Law", 1.)]);
            let out = b.node(Output, &[]);
            b.wire((input, "Audio"), (keep, "Audio"), 1.);
            b.wire((on, "Out"), (keep, "Record"), 1.);
            b.wire((bar, "Phase"), (back, "Phase"), 1.);
            b.wire((back, "Phase"), (play, "Place"), 1.);
            b.wire((input, "Audio"), (blend, "A"), 1.);
            b.wire((play, "Audio"), (blend, "B"), 1.);
            b.chain(&[blend, out]);
        }
        38 => {
            // Steps through the held keys and rests now and then.
            let clock = b.node(Clock, &[("Length", 0.25)]);
            let held = b.node(KeysHeld, &[]);
            let both = b.node(And, &[]);
            let some = b.node(Chance, &[("Chance", 0.75)]);
            let dice = b.node(Dice, &[("Low", -0.5), ("High", 1.5)]);
            let low = b.node(Add, &[]);
            let pick = b.node(NotePick, &[("Notes", 1.)]);
            let loud = b.node(Dice, &[("Low", 0.45), ("High", 1.)]);
            let out = b.node(NoteOut, &[("Keys", 1.)]);
            b.wire((clock, "Gate"), (both, "A"), 1.);
            b.wire((held, "Any"), (both, "B"), 1.);
            b.wire((both, "Gate"), (some, "Gate"), 1.);
            b.wire((both, "Gate"), (dice, "Trigger"), 1.);
            b.wire((both, "Gate"), (loud, "Trigger"), 1.);
            b.wire((held, "Lowest"), (low, "A"), 1.);
            b.wire((dice, "Out"), (low, "B"), 1.);
            b.wire((low, "Out"), (pick, "Pitch"), 1.);
            b.wire((some, "Gate"), (out, "Gate"), 1.);
            b.wire((pick, "Pitch"), (out, "Pitch"), 1.);
            b.wire((loud, "Out"), (out, "Velocity"), 1.);
        }
        39 => {
            // Held keys repeat, and every other hit is an octave up.
            let note = b.node(NoteIn, &[]);
            let again = b.node(
                GateRepeat,
                &[("Clock", 1.), ("Length", 0.25), ("Width", 0.6)],
            );
            let turns = b.node(Turns, &[("Outputs", 3.)]);
            let up = b.node(PitchSum, &[]);
            let out = b.node(NoteOut, &[]);
            b.wire((note, "Gate"), (again, "Gate"), 1.);
            b.wire((again, "Gate"), (turns, "Trigger"), 1.);
            b.wire((note, "Pitch"), (up, "In 1"), 1.);
            b.wire((turns, "Gate 2"), (up, "In 2"), 1.);
            b.wire((turns, "Gate 3"), (up, "In 3"), 7. / 12.);
            b.wire((again, "Gate"), (out, "Gate"), 1.);
            b.wire((up, "Pitch"), (out, "Pitch"), 1.);
            b.wire((note, "Velocity"), (out, "Velocity"), 1.);
        }
        40 => {
            // Notes pass, and a drawn wave of two bars moves their brightness
            // and controller 74.
            let note = b.node(NoteIn, &[]);
            let out = b.node(NoteOut, &[]);
            let wave = b.node(DrawnLfo, &[("Clock", 1.), ("Length", 8.), ("Smooth", 40.)]);
            let send = b.node(ControlOut, &[("CC", 74.), ("Range", 1.)]);
            for port in ["Gate", "Pitch", "Velocity", "Channel"] {
                b.wire((note, port), (out, port), 1.);
            }
            b.wire((wave, "Out"), (out, "Timbre"), 0.8);
            b.wire((wave, "Out"), (send, "Value"), 1.);
        }
        _ => return Patch::default(),
    }
    b.0
}

fn instrument(i: usize) -> Patch {
    use Kind::*;
    let mut b = Build::new(8);
    match i {
        8 => {
            let pulse = b.node(Pulse, &[("Fine", -6.), ("Level", 0.35), ("Width", 0.42)]);
            let saw = b.node(Saw, &[("Fine", 5.), ("Level", 0.35)]);
            let sub = b.node(Sub, &[("Shape", 1.), ("Level", 0.3)]);
            let lfo = b.node(Drift, &[("Rate", 0.6)]);
            let mix = b.node(Merge, &[]);
            let cut = b.node(Macro, &[("Value", 0.45), ("Range", 1.)]);
            b.name(cut, "Brightness");
            let filter = b.node(
                Ladder,
                &[("Cutoff", 520.), ("Resonance", 0.35), ("Drive", 3.)],
            );
            let sweep = b.node(
                Adsr,
                &[
                    ("Attack", 3.),
                    ("Decay", 550.),
                    ("Sustain", 0.2),
                    ("Release", 400.),
                ],
            );
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 4.),
                    ("Decay", 900.),
                    ("Sustain", 0.7),
                    ("Release", 350.),
                ],
            );
            let pitch = b.node(PitchIn, &[]);
            let vca = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.25), ("High", 0.8)]);
            let amp = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -3.)]);
            b.wire((lfo, "Out"), (pulse, "Width"), 0.15);
            b.wire((pulse, "Audio"), (mix, "In 1"), 1.);
            b.wire((saw, "Audio"), (mix, "In 2"), 1.);
            b.wire((sub, "Audio"), (mix, "In 3"), 1.);
            b.wire((mix, "Out"), (filter, "Audio"), 1.);
            b.wire((sweep, "Out"), (filter, "Cutoff"), 3.2);
            b.wire((pitch, "Pitch"), (filter, "Cutoff"), 0.5);
            b.wire((cut, "Out"), (filter, "Cutoff"), 2.);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.wire((hit, "Out"), (amp, "Level"), 1.);
            b.chain(&[filter, vca, amp, out]);
        }
        9 => {
            let ring = b.node(Sine, &[("Level", 1.)]);
            let pitch = b.node(PitchIn, &[]);
            let ratio = b.node(Ratio, &[("Times", 7.), ("Over", 2.)]);
            let tilt = b.node(Ad, &[("Attack", 0.1), ("Decay", 1800.), ("Curve", 0.7)]);
            let index = b.node(Vca, &[]);
            let bell = b.node(Sine, &[("Level", 0.6)]);
            let high = b.node(Sine, &[("Tune", 24.), ("Fine", 4.), ("Level", 0.15)]);
            let body = b.node(Ad, &[("Attack", 0.5), ("Decay", 4500.), ("Curve", 0.8)]);
            let ping = b.node(Ad, &[("Attack", 0.2), ("Decay", 900.), ("Curve", 0.8)]);
            let a = b.node(Vca, &[]);
            let c = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.3)]);
            let gain = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -6.)]);
            b.wire((pitch, "Pitch"), (ratio, "Pitch"), 1.);
            b.wire((ratio, "Pitch"), (ring, "Pitch"), 1.);
            b.wire((ring, "Audio"), (index, "Audio"), 1.);
            b.wire((tilt, "Out"), (index, "Level"), 0.45);
            b.wire((index, "Audio"), (bell, "Phase"), 1.);
            b.chain(&[bell, a, gain, out]);
            b.wire((body, "Out"), (a, "Level"), 1.);
            b.wire((high, "Audio"), (c, "Audio"), 1.);
            b.wire((ping, "Out"), (c, "Level"), 1.);
            b.wire((c, "Audio"), (gain, "Audio"), 1.);
            b.wire((hit, "Out"), (gain, "Level"), 1.);
        }
        10 => {
            let noise = b.node(Colour, &[("Colour", 1.), ("Level", 1.), ("Sides", 1.)]);
            let burst = b.node(Ad, &[("Attack", 0.1), ("Decay", 9.), ("Curve", 0.2)]);
            let vca = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.2), ("High", 1.)]);
            let soft = b.node(OnePole, &[("Cutoff", 2500.)]);
            let string = b.node(Comb, &[("Feedback", 0.992), ("Damping", 0.35), ("Mix", 1.)]);
            let block = b.node(DcBlock, &[]);
            let ring = b.node(Pluck, &[("Decay", 9000.), ("Damping", 180.)]);
            let gate = b.node(Vca, &[]);
            let pan = b.node(Pan, &[]);
            let place = b.node(VoiceInfo, &[]);
            let out = b.node(Output, &[("Level", -7.)]);
            b.chain(&[noise, vca, soft]);
            b.wire((burst, "Out"), (vca, "Level"), 1.);
            b.wire((hit, "Out"), (soft, "Cutoff"), 2.);
            b.wire((soft, "Low"), (string, "Audio"), 1.);
            b.chain(&[string, block, gate, pan, out]);
            b.wire((ring, "Out"), (gate, "Level"), 1.);
            b.wire((place, "Random"), (pan, "Pan"), 0.35);
        }
        11 => {
            b.0.stack = 2;
            b.0.detune = 7.;
            b.0.spread = 0.8;
            let wave = b.node(Wavetable, &[("Table", 1.), ("Level", 0.45)]);
            let drift = b.node(Drift, &[("Rate", 0.12), ("Smooth", 1.), ("Range", 1.)]);
            let low = b.node(Wavetable, &[("Tune", -12.), ("Table", 3.), ("Level", 0.3)]);
            let slow = b.node(Lfo, &[("Rate", 0.07), ("Range", 1.)]);
            let filter = b.node(Svf, &[("Cutoff", 1800.), ("Resonance", 0.1), ("Slope", 1.)]);
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 900.),
                    ("Decay", 2000.),
                    ("Sustain", 0.8),
                    ("Release", 1800.),
                    ("Curve", 0.2),
                ],
            );
            let vca = b.node(Vca, &[]);
            let chorus = b.node(ShortDelay, &[("Time", 12.), ("Depth", 3.), ("Mix", 0.5)]);
            let wob = b.node(Lfo, &[("Rate", 0.31)]);
            let hall = b.node(Reverb, &[("Size", 0.8), ("Mix", 0.35)]);
            let out = b.node(Output, &[("Level", -4.)]);
            b.wire((drift, "Out"), (wave, "Position"), 0.9);
            b.wire((slow, "Out"), (low, "Position"), 1.);
            b.wire((wave, "Audio"), (filter, "Audio"), 1.);
            b.wire((low, "Audio"), (filter, "Audio"), 1.);
            b.wire((drift, "Out"), (filter, "Cutoff"), 1.);
            b.wire((filter, "Low"), (vca, "Audio"), 1.);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.wire((wob, "Out"), (chorus, "Time"), 1.);
            b.chain(&[vca, chorus, hall, out]);
        }
        12 => {
            b.0.voices = 1;
            let drop = b.node(Ad, &[("Attack", 0.1), ("Decay", 70.), ("Curve", 1.)]);
            let tune = b.node(Macro, &[("Value", 0.5), ("Range", 1.)]);
            b.name(tune, "Tune");
            let body = b.node(Sine, &[("Tune", -28.), ("Level", 1.), ("Keys", 1.)]);
            let loud = b.node(Ad, &[("Attack", 0.5), ("Decay", 420.), ("Curve", 0.4)]);
            let gate = b.node(GateIn, &[]);
            let vca = b.node(Vca, &[]);
            let click = b.node(Colour, &[("Level", 0.35), ("Sides", 1.)]);
            let tick = b.node(Ad, &[("Attack", 0.1), ("Decay", 5.)]);
            let tap = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.4)]);
            let warm = b.node(Shape, &[("Drive", 7.), ("Output", -1.)]);
            let gain = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -2.)]);
            b.wire((drop, "Out"), (body, "Pitch"), 3.2);
            b.wire((tune, "Out"), (body, "Pitch"), 0.5);
            b.wire((gate, "Trigger"), (body, "Reset"), 1.);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.wire((tick, "Out"), (tap, "Level"), 1.);
            b.chain(&[body, vca, warm, gain, out]);
            b.chain(&[click, tap, warm]);
            b.wire((hit, "Out"), (gain, "Level"), 1.);
        }
        13 => {
            b.0.voices = 4;
            let fall = b.node(Ad, &[("Attack", 0.1), ("Decay", 40.), ("Curve", 0.9)]);
            let body = b.node(Triangle, &[("Tune", -5.), ("Level", 0.8), ("Keys", 1.)]);
            let tone = b.node(Ad, &[("Attack", 0.2), ("Decay", 130.), ("Curve", 0.6)]);
            let a = b.node(Vca, &[]);
            let wires = b.node(Colour, &[("Level", 0.8)]);
            let band = b.node(Svf, &[("Cutoff", 1900.), ("Resonance", 0.1)]);
            let rattle = b.node(Ad, &[("Attack", 0.2), ("Decay", 230.), ("Curve", 0.6)]);
            let c = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.3)]);
            let crack = b.node(Shape, &[("Curve", 2.), ("Drive", 6.)]);
            let gain = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -8.)]);
            b.wire((fall, "Out"), (body, "Pitch"), 1.);
            b.wire((tone, "Out"), (a, "Level"), 0.8);
            b.wire((rattle, "Out"), (c, "Level"), 0.7);
            b.wire((wires, "Audio"), (band, "Audio"), 1.);
            b.wire((band, "High"), (c, "Audio"), 1.);
            b.chain(&[body, a, crack, gain, out]);
            b.wire((c, "Audio"), (crack, "Audio"), 1.);
            b.wire((hit, "Out"), (gain, "Level"), 1.);
        }
        14 => {
            b.0.voices = 2;
            b.0.oversample = 2;
            // Six squares that do not fit together, as in old drum machines.
            let mix = b.node(Merge, &[]);
            for (k, (tune, fine)) in [
                (-4., 0.),
                (0., 33.),
                (3., -21.),
                (7., 48.),
                (11., -12.),
                (12., 70.),
            ]
            .into_iter()
            .enumerate()
            {
                let set = [("Tune", tune), ("Fine", fine), ("Level", 0.3), ("Keys", 1.)];
                let osc = b.node(Pulse, &set);
                let input = ["In 1", "In 2", "In 3", "In 4", "In 5", "In 6"][k];
                b.wire((osc, "Audio"), (mix, input), 1.);
            }
            let ring = b.node(Constant, &[("Value", 1.)]);
            let noise = b.node(Noise, &[("Level", 0.5)]);
            let sum = b.node(Merge, &[]);
            let high = b.node(
                Svf,
                &[("Cutoff", 7500.), ("Resonance", 0.25), ("Slope", 1.)],
            );
            let length = b.node(Macro, &[("Value", 0.2)]);
            b.name(length, "Open");
            let shut = b.node(Ad, &[("Attack", 0.1), ("Decay", 60.), ("Curve", 0.6)]);
            let open = b.node(Ad, &[("Attack", 0.1), ("Decay", 420.), ("Curve", 0.6)]);
            let blend = b.node(Blend, &[("Blend", 0.)]);
            let vca = b.node(Vca, &[]);
            let hit = b.node(Velocity, &[("Low", 0.3)]);
            let gain = b.node(Vca, &[]);
            let out = b.node(Output, &[]);
            b.wire((mix, "Out"), (sum, "In 1"), 0.7);
            b.wire((noise, "Audio"), (sum, "In 2"), 1.);
            b.wire((sum, "Out"), (high, "Audio"), 1.);
            b.wire((ring, "Out"), (high, "Cutoff"), 0.1);
            b.wire((high, "High"), (vca, "Audio"), 1.);
            b.wire((shut, "Out"), (blend, "A"), 1.);
            b.wire((open, "Out"), (blend, "B"), 1.);
            b.wire((length, "Out"), (blend, "Blend"), 1.);
            b.wire((blend, "Audio"), (vca, "Level"), 0.8);
            b.chain(&[vca, gain, out]);
            b.wire((hit, "Out"), (gain, "Level"), 1.);
        }
        15 => {
            b.0.voices = 1;
            b.0.glide_ms = 40.;
            let notes = [
                0., 0., 12., 0., 3., 0., 10., 12., 0., 0., 7., 0., 3., 5., 0., -2.,
            ];
            let gates = [
                1., 0., 1., 1., 0., 1., 2., 1., 1., 0., 1., 1., 0., 1., 1., 1.,
            ];
            let tune = b.node(PitchSteps, &[("Glide", 18.)]);
            let gate = b.node(GateSteps, &[("Width", 0.55)]);
            for (id, steps) in [(tune, notes), (gate, gates)] {
                b.0.nodes[id as usize].params[STEP_HEAD..][..16].copy_from_slice(&steps);
            }
            let pitch = b.node(PitchIn, &[]);
            let held = b.node(GateIn, &[]);
            let both = b.node(And, &[]);
            let saw = b.node(Saw, &[("Tune", -12.), ("Level", 0.6)]);
            let sub = b.node(Sub, &[("Shape", 2.), ("Down", 2.), ("Level", 0.3)]);
            let filter = b.node(
                Ladder,
                &[("Cutoff", 260.), ("Resonance", 0.7), ("Drive", 9.)],
            );
            let pluck = b.node(Ad, &[("Attack", 1.), ("Decay", 210.), ("Curve", 0.6)]);
            let bright = b.node(Macro, &[("Value", 0.5)]);
            b.name(bright, "Bite");
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 2.),
                    ("Decay", 160.),
                    ("Sustain", 0.7),
                    ("Release", 60.),
                ],
            );
            let vca = b.node(Vca, &[]);
            let out = b.node(Output, &[("Level", -3.)]);
            for osc in [saw, sub] {
                b.wire((pitch, "Pitch"), (osc, "Pitch"), 1.);
                b.wire((tune, "Pitch"), (osc, "Pitch"), 1.);
                b.wire((osc, "Audio"), (filter, "Audio"), 1.);
            }
            b.wire((held, "Gate"), (both, "A"), 1.);
            b.wire((gate, "Gate"), (both, "B"), 1.);
            b.wire((both, "Gate"), (pluck, "Gate"), 1.);
            b.wire((both, "Gate"), (loud, "Gate"), 1.);
            b.wire((pluck, "Out"), (filter, "Cutoff"), 2.4);
            b.wire((bright, "Out"), (filter, "Cutoff"), 1.5);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.chain(&[filter, vca, out]);
        }
        16 => {
            let wide = b.node(Macro, &[("Value", 0.35)]);
            b.name(wide, "Detune");
            let saws = b.node(Swarm, &[("Level", 0.5), ("Detune", 0.05), ("Spread", 0.9)]);
            let low = b.node(Saw, &[("Tune", -12.), ("Level", 0.2)]);
            let filter = b.node(
                Svf,
                &[("Cutoff", 3500.), ("Resonance", 0.15), ("Slope", 1.)],
            );
            let sweep = b.node(Adsr, &[("Attack", 5.), ("Decay", 700.), ("Sustain", 0.5)]);
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 6.),
                    ("Decay", 400.),
                    ("Sustain", 0.85),
                    ("Release", 260.),
                ],
            );
            let vca = b.node(Vca, &[]);
            let echo = b.node(
                LongDelay,
                &[
                    ("Clock", 1.),
                    ("Length", 0.75),
                    ("Style", 1.),
                    ("Feedback", 0.35),
                    ("Mix", 0.22),
                ],
            );
            let out = b.node(Output, &[("Level", -3.)]);
            b.wire((wide, "Out"), (saws, "Detune"), 0.8);
            b.wire((saws, "Audio"), (filter, "Audio"), 1.);
            b.wire((low, "Audio"), (filter, "Audio"), 1.);
            b.wire((sweep, "Out"), (filter, "Cutoff"), 1.8);
            b.wire((filter, "Low"), (vca, "Audio"), 1.);
            b.wire((loud, "Out"), (vca, "Level"), 0.8);
            b.chain(&[vca, echo, out]);
        }
        17 => {
            let bars = b.node(Macro, &[("Value", 0.6)]);
            b.name(bars, "Drawbars");
            let pipe = b.node(Wavetable, &[("Table", 4.), ("Tune", -12.), ("Level", 0.45)]);
            let click = b.node(Colour, &[("Level", 0.2)]);
            let tick = b.node(Ad, &[("Attack", 0.1), ("Decay", 8.)]);
            let tap = b.node(Vca, &[]);
            let loud = b.node(Ar, &[("Attack", 3.), ("Release", 45.)]);
            let vca = b.node(Vca, &[]);
            let turn = b.node(Lfo, &[("Rate", 6.4)]);
            let speed = b.node(ShortDelay, &[("Time", 4.), ("Depth", 0.35), ("Mix", 0.6)]);
            let pan = b.node(Pan, &[]);
            let warm = b.node(Shape, &[("Curve", 2.), ("Drive", 5.), ("Output", -2.)]);
            let out = b.node(Output, &[("Level", -4.)]);
            b.wire((bars, "Out"), (pipe, "Position"), 1.);
            b.wire((loud, "Out"), (vca, "Level"), 0.6);
            b.wire((tick, "Out"), (tap, "Level"), 1.);
            b.chain(&[pipe, vca, warm, speed, pan, out]);
            b.chain(&[click, tap, warm]);
            b.wire((turn, "Out"), (speed, "Time"), 1.);
            b.wire((turn, "Out"), (pan, "Pan"), 0.35);
        }
        18 => {
            b.0.stack = 3;
            b.0.detune = 9.;
            b.0.spread = 1.;
            let sing = b.node(Drift, &[("Rate", 5.2), ("Smooth", 1.)]);
            let fold = b.node(Saw, &[("Level", 0.6)]);
            let breath = b.node(Colour, &[("Colour", 1.), ("Level", 0.08)]);
            let word = b.node(Lfo, &[("Rate", 0.11), ("Shape", 1.), ("Range", 1.)]);
            let mouth = b.node(Vowel, &[("Sharpness", 0.45)]);
            let loud = b.node(
                Adsr,
                &[
                    ("Attack", 320.),
                    ("Decay", 600.),
                    ("Sustain", 0.85),
                    ("Release", 700.),
                    ("Curve", 0.2),
                ],
            );
            let vca = b.node(Vca, &[]);
            let hall = b.node(Reverb, &[("Size", 0.7), ("Mix", 0.3)]);
            let out = b.node(Output, &[]);
            b.wire((sing, "Out"), (fold, "FM"), 0.006);
            b.wire((fold, "Audio"), (mouth, "Audio"), 1.);
            b.wire((breath, "Audio"), (mouth, "Audio"), 1.);
            b.wire((word, "Out"), (mouth, "Vowel"), 4.);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.chain(&[mouth, vca, hall, out]);
        }
        19 => {
            b.0.voices = 1;
            b.0.glide_ms = 30.;
            b.0.oversample = 2;
            let phase = b.node(Phasor, &[("Tune", -12.)]);
            let bend = b.node(Bend, &[("Bend", 0.1)]);
            let pinch = b.node(Pinch, &[("Pinch", 0.2)]);
            let wave = b.node(PhaseSine, &[("Level", 0.7)]);
            let push = b.node(
                Adsr,
                &[
                    ("Attack", 2.),
                    ("Decay", 350.),
                    ("Sustain", 0.25),
                    ("Release", 120.),
                ],
            );
            let grit = b.node(Macro, &[("Value", 0.5)]);
            b.name(grit, "Grit");
            let depth = b.node(Vca, &[]);
            let loud = b.node(Adsr, &[("Attack", 2.), ("Decay", 500.), ("Release", 90.)]);
            let vca = b.node(Vca, &[]);
            let warm = b.node(Shape, &[("Drive", 6.), ("Output", -2.)]);
            let out = b.node(Output, &[("Level", -2.)]);
            b.wire((phase, "Phase"), (bend, "Phase"), 1.);
            b.wire((bend, "Phase"), (pinch, "Phase"), 1.);
            b.wire((pinch, "Phase"), (wave, "Phase"), 1.);
            b.wire((push, "Out"), (depth, "Audio"), 1.);
            b.wire((grit, "Out"), (depth, "Level"), 1.);
            b.wire((depth, "Audio"), (bend, "Bend"), 1.4);
            b.wire((loud, "Out"), (vca, "Level"), 1.);
            b.chain(&[wave, vca, warm, out]);
        }
        20 => {
            let tone = b.node(Sine, &[("Level", 1.)]);
            let ring = b.node(Pluck, &[("Decay", 2600.), ("Damping", 260.)]);
            let hit = b.node(Velocity, &[("Low", 0.35)]);
            let drive = b.node(Vca, &[]);
            let glass = b.node(
                Harmonics,
                &[("1st", 0.8), ("2nd", 0.15), ("4th", 0.25), ("7th", 0.12)],
            );
            let pan = b.node(Pan, &[]);
            let place = b.node(KeyTrack, &[("Amount", 0.3)]);
            let room = b.node(Diffuser, &[("Time", 31.), ("Gain", 0.5)]);
            let more = b.node(Diffuser, &[("Time", 47.), ("Gain", 0.4)]);
            let out = b.node(Output, &[("Level", -9.)]);
            b.wire((hit, "Out"), (ring, "Velocity"), 1.);
            b.wire((ring, "Out"), (drive, "Level"), 1.);
            b.chain(&[tone, drive, glass, pan, room, more, out]);
            b.wire((place, "Out"), (pan, "Pan"), 1.);
        }
        _ => {
            b.0.voices = 4;
            let clock = b.node(Clock, &[("Length", 0.25), ("Swing", 0.2)]);
            let held = b.node(GateIn, &[]);
            let maybe = b.node(Chance, &[("Chance", 0.75)]);
            let both = b.node(And, &[]);
            let dice = b.node(Dice, &[("Low", 0.), ("High", 2.), ("Sides", 25.)]);
            let pitch = b.node(PitchIn, &[]);
            let sum = b.node(Add, &[]);
            let scale = b.node(Scale, &[("Scale", 9.)]);
            let osc = b.node(Triangle, &[("Level", 0.7)]);
            let ring = b.node(Pluck, &[("Decay", 700.), ("Damping", 300.)]);
            let vca = b.node(Vca, &[]);
            let echo = b.node(
                LongDelay,
                &[
                    ("Clock", 1.),
                    ("Length", 0.75),
                    ("Style", 1.),
                    ("Feedback", 0.45),
                    ("Mix", 0.3),
                ],
            );
            let out = b.node(Output, &[("Level", -3.)]);
            b.wire((clock, "Gate"), (both, "A"), 1.);
            b.wire((held, "Gate"), (both, "B"), 1.);
            b.wire((both, "Gate"), (maybe, "Gate"), 1.);
            b.wire((maybe, "Gate"), (dice, "Trigger"), 1.);
            b.wire((maybe, "Gate"), (ring, "Gate"), 1.);
            b.wire((pitch, "Pitch"), (sum, "A"), 1.);
            b.wire((dice, "Out"), (sum, "B"), 1.);
            b.wire((sum, "Out"), (scale, "Pitch"), 1.);
            b.wire((scale, "Pitch"), (osc, "Pitch"), 1.);
            b.wire((ring, "Out"), (vca, "Level"), 0.8);
            b.chain(&[osc, vca, echo, out]);
        }
    }
    b.0
}

fn work(i: usize) -> Patch {
    use Kind::*;
    let mut b = Build::new(1);
    match i {
        22 => {
            // The echo path darkens and moves with every round.
            let input = b.node(Input, &[]);
            let back = b.node(Return, &[]);
            let sum = b.node(Mixer2, &[("Level 2", 0.62)]);
            let echo = b.node(
                LongDelay,
                &[
                    ("Clock", 1.),
                    ("Length", 0.75),
                    ("Feedback", 0.),
                    ("Damping", 0.),
                    ("Style", 1.),
                    ("Mix", 1.),
                ],
            );
            let sway = b.node(Lfo, &[("Clock", 1.), ("Length", 8.)]);
            let filter = b.node(Svf, &[("Cutoff", 1600.), ("Resonance", 0.35)]);
            let send = b.node(Send, &[]);
            let wet = b.node(Macro, &[("Value", 0.4)]);
            b.name(wet, "Mix");
            let blend = b.node(Blend, &[("Blend", 0.)]);
            let out = b.node(Output, &[]);
            b.wire((input, "Audio"), (sum, "In 1"), 1.);
            b.wire((back, "Audio"), (sum, "In 2"), 1.);
            b.wire((sum, "Audio"), (echo, "Audio"), 1.);
            b.wire((echo, "Audio"), (filter, "Audio"), 1.);
            b.wire((sway, "Out"), (filter, "Cutoff"), 1.2);
            b.wire((filter, "Low"), (send, "Audio"), 1.);
            b.wire((input, "Audio"), (blend, "A"), 1.);
            b.wire((filter, "Low"), (blend, "B"), 1.);
            b.wire((wet, "Out"), (blend, "Blend"), 1.);
            b.wire((blend, "Audio"), (out, "Audio"), 1.);
        }
        23 => {
            let input = b.node(Input, &[]);
            let mix = b.node(
                Mixer,
                &[
                    ("Level 1", 0.6),
                    ("Level 2", 0.5),
                    ("Level 3", 0.5),
                    ("Level 4", 0.5),
                ],
            );
            b.wire((input, "Audio"), (mix, "In 1"), 1.);
            for (k, (time, pan)) in [(11., -0.9), (14., 0.), (17., 0.9)].into_iter().enumerate() {
                let slow = b.node(Lfo, &[("Rate", 0.62), ("Phase", k as f32 / 3.)]);
                let quick = b.node(Lfo, &[("Rate", 5.6), ("Phase", k as f32 / 3.)]);
                let line = b.node(ShortDelay, &[("Time", time), ("Depth", 2.4)]);
                let place = b.node(Pan, &[("Pan", pan)]);
                b.wire((slow, "Out"), (line, "Time"), 1.);
                b.wire((quick, "Out"), (line, "Time"), 0.08);
                b.chain(&[input, line, place]);
                b.wire((place, "Audio"), (mix, ["In 2", "In 3", "In 4"][k]), 1.);
            }
            let out = b.node(Output, &[]);
            b.wire((mix, "Audio"), (out, "Audio"), 1.);
        }
        24 => {
            // All-passes in a loop bloom, and the gate cuts the tail short.
            let input = b.node(Input, &[]);
            let back = b.node(Return, &[]);
            let sum = b.node(Mixer2, &[("Level 1", 0.5), ("Level 2", 0.78)]);
            let mut last = sum;
            b.wire((input, "Audio"), (sum, "In 1"), 1.);
            b.wire((back, "Audio"), (sum, "In 2"), 1.);
            for (time, gain) in [(13.1, 0.65), (23.7, 0.62), (37.3, 0.6), (53.9, 0.55)] {
                let d = b.node(Diffuser, &[("Time", time), ("Gain", gain)]);
                b.chain(&[last, d]);
                last = d;
            }
            let swap = b.node(ShortDelay, &[("Time", 61.), ("Depth", 0.4)]);
            let sway = b.node(Lfo, &[("Rate", 0.4)]);
            let soft = b.node(OnePole, &[("Cutoff", 5200.)]);
            let send = b.node(Send, &[]);
            let watch = b.node(
                Follower,
                &[("Attack", 0.5), ("Release", 40.), ("Gain", 12.)],
            );
            let open = b.node(Schmitt, &[("High", 0.25), ("Low", 0.1)]);
            let hold = b.node(GateLength, &[("Length", 320.)]);
            let either = b.node(Or, &[]);
            let edge = b.node(Slope, &[("Rise", 2.), ("Fall", 14.)]);
            let gate = b.node(Vca, &[]);
            let wet = b.node(Macro, &[("Value", 0.45)]);
            b.name(wet, "Mix");
            let blend = b.node(Blend, &[("Blend", 0.)]);
            let out = b.node(Output, &[]);
            b.wire((sway, "Out"), (swap, "Time"), 1.);
            b.chain(&[last, swap]);
            b.wire((swap, "Audio"), (soft, "Audio"), 1.);
            b.wire((soft, "Low"), (send, "Audio"), 1.);
            b.wire((input, "Audio"), (watch, "Audio"), 1.);
            b.wire((watch, "Out"), (open, "In"), 1.);
            b.wire((open, "Gate"), (hold, "Trigger"), 1.);
            b.wire((open, "Gate"), (either, "A"), 1.);
            b.wire((hold, "Gate"), (either, "B"), 1.);
            b.wire((either, "Gate"), (edge, "In"), 1.);
            b.wire((edge, "Out"), (gate, "Level"), 1.4);
            b.wire((last, "Audio"), (gate, "Audio"), 1.);
            b.wire((input, "Audio"), (blend, "A"), 1.);
            b.wire((gate, "Audio"), (blend, "B"), 1.);
            b.wire((wet, "Out"), (blend, "Blend"), 1.);
            b.wire((blend, "Audio"), (out, "Audio"), 1.);
        }
        25 => {
            let input = b.node(Input, &[]);
            let steps = b.node(GateSteps, &[("Width", 0.6)]);
            let pattern = [
                1., 0., 1., 1., 0., 1., 0., 1., 2., 1., 0., 1., 1., 0., 1., 0.,
            ];
            b.0.nodes[steps as usize].params[STEP_HEAD..][..16].copy_from_slice(&pattern);
            let edge = b.node(Slope, &[("Rise", 2.), ("Fall", 18.)]);
            let depth = b.node(Macro, &[("Value", 1.)]);
            b.name(depth, "Depth");
            let one = b.node(Constant, &[("Value", 1.)]);
            let mix = b.node(Lerp, &[]);
            let amp = b.node(Amp, &[]);
            let out = b.node(Output, &[]);
            b.wire((steps, "Gate"), (edge, "In"), 1.);
            b.wire((one, "Out"), (mix, "A"), 1.);
            b.wire((edge, "Out"), (mix, "B"), 1.);
            b.wire((depth, "Out"), (mix, "At"), 1.);
            b.wire((mix, "Out"), (amp, "Gain"), 1.);
            b.chain(&[input, amp, out]);
        }
        26 => {
            let input = b.node(Input, &[]);
            let rate = b.node(Macro, &[("Value", 0.25)]);
            b.name(rate, "Speed");
            let osc = b.node(Sine, &[("Tune", -48.), ("Level", 1.), ("Keys", 1.)]);
            let depth = b.node(Macro, &[("Value", 0.6)]);
            b.name(depth, "Depth");
            let ring = b.node(Ring, &[]);
            let blend = b.node(Blend, &[("Blend", 0.)]);
            let out = b.node(Output, &[]);
            b.wire((rate, "Out"), (osc, "Pitch"), 7.);
            b.wire((input, "Audio"), (ring, "A"), 1.);
            b.wire((osc, "Audio"), (ring, "B"), 1.);
            b.wire((input, "Audio"), (blend, "A"), 1.);
            b.wire((ring, "Audio"), (blend, "B"), 1.);
            b.wire((depth, "Out"), (blend, "Blend"), 1.);
            b.wire((blend, "Audio"), (out, "Audio"), 1.);
        }
        27 => {
            let input = b.node(Input, &[]);
            let watch = b.node(Follower, &[("Attack", 4.), ("Release", 160.), ("Gain", 6.)]);
            let touch = b.node(Macro, &[("Value", 0.6)]);
            b.name(touch, "Touch");
            let depth = b.node(Vca, &[]);
            let filter = b.node(Svf, &[("Cutoff", 280.), ("Resonance", 0.75)]);
            let mix = b.node(Mixer2, &[("Level 1", 0.5), ("Level 2", 1.3)]);
            let out = b.node(Output, &[("Level", 6.)]);
            b.wire((input, "Audio"), (watch, "Audio"), 1.);
            b.wire((watch, "Out"), (depth, "Audio"), 1.);
            b.wire((touch, "Out"), (depth, "Level"), 1.);
            b.wire((depth, "Audio"), (filter, "Cutoff"), 6.);
            b.wire((input, "Audio"), (filter, "Audio"), 1.);
            b.wire((filter, "Low"), (mix, "In 1"), 1.);
            b.wire((filter, "Band"), (mix, "In 2"), 1.);
            b.wire((mix, "Audio"), (out, "Audio"), 1.);
        }
        28 => {
            let input = b.node(Input, &[]);
            let slow = b.node(Lfo, &[("Shape", 1.), ("Rate", 0.22)]);
            let turn = b.node(Lfo, &[("Shape", 1.), ("Rate", 0.22), ("Phase", 0.25)]);
            let split = b.node(Split, &[]);
            let set = [("Centre", 900.), ("Stages", 6.), ("Feedback", 0.45)];
            let a = b.node(AllPass, &set);
            let c = b.node(AllPass, &set);
            let join = b.node(Join, &[]);
            let out = b.node(Output, &[]);
            b.wire((slow, "Out"), (a, "Centre"), 1.8);
            b.wire((turn, "Out"), (c, "Centre"), 1.8);
            b.wire((input, "Audio"), (split, "Audio"), 1.);
            b.wire((split, "Left"), (a, "Audio"), 1.);
            b.wire((split, "Right"), (c, "Audio"), 1.);
            b.wire((a, "Audio"), (join, "Left"), 1.);
            b.wire((c, "Audio"), (join, "Right"), 1.);
            b.wire((join, "Audio"), (out, "Audio"), 1.);
        }
        29 => {
            let input = b.node(Input, &[]);
            let wow = b.node(Drift, &[("Rate", 0.8)]);
            let flutter = b.node(Drift, &[("Rate", 9.)]);
            let tape = b.node(ShortDelay, &[("Time", 8.), ("Depth", 1.2)]);
            let warm = b.node(Shape, &[("Curve", 2.), ("Drive", 8.), ("Output", -5.)]);
            let grain = b.node(Crush, &[("Bits", 9.), ("Rate", 24000.), ("Mix", 0.35)]);
            let dull = b.node(OnePole, &[("Cutoff", 6500.)]);
            let hiss = b.node(Colour, &[("Colour", 1.), ("Level", 0.02)]);
            let watch = b.node(
                Follower,
                &[("Attack", 20.), ("Release", 900.), ("Gain", 12.)],
            );
            let quiet = b.node(Vca, &[]);
            let out = b.node(Output, &[]);
            b.wire((wow, "Out"), (tape, "Time"), 1.);
            b.wire((flutter, "Out"), (tape, "Time"), 0.06);
            b.chain(&[input, tape, warm, grain]);
            b.wire((grain, "Audio"), (dull, "Audio"), 1.);
            b.wire((dull, "Low"), (out, "Audio"), 1.);
            b.wire((input, "Audio"), (watch, "Audio"), 1.);
            b.wire((watch, "Out"), (quiet, "Level"), 1.);
            b.chain(&[hiss, quiet, out]);
        }
        30 => {
            let input = b.node(Input, &[]);
            let tune = b.node(Macro, &[("Value", 0.5), ("Range", 1.)]);
            b.name(tune, "Tune");
            let mix = b.node(
                Mixer,
                &[
                    ("Level 1", 0.7),
                    ("Level 2", 0.16),
                    ("Level 3", 0.16),
                    ("Level 4", 0.16),
                ],
            );
            b.wire((input, "Audio"), (mix, "In 1"), 1.);
            for (k, key) in [-12., -5., 3.].into_iter().enumerate() {
                let set = [
                    ("Tune", key),
                    ("Feedback", 0.96),
                    ("Damping", 0.3),
                    ("Keys", 1.),
                ];
                let c = b.node(Comb, &set);
                b.wire((tune, "Out"), (c, "Pitch"), 1.);
                b.chain(&[input, c]);
                b.wire((c, "Audio"), (mix, ["In 2", "In 3", "In 4"][k]), 1.);
            }
            let level = b.node(DcBlock, &[]);
            let out = b.node(Output, &[]);
            b.chain(&[mix, level, out]);
        }
        _ => return Patch::default(),
    }
    b.0
}

fn first(i: usize) -> Patch {
    use Kind::*;
    type Set = (Kind, &'static [(usize, f32)]);
    type Wire = (u16, u8, u16, u8, f32);
    let (voices, glide_ms, nodes, cables): (u8, f32, &[Set], &[Wire]) = match i {
        0 => (
            8,
            0.,
            &[
                (Oscillator, &[(0, 2.), (2, -7.), (4, 0.4)]),
                (Oscillator, &[(0, 2.), (2, 7.), (4, 0.4)]),
                (Filter, &[(1, 700.), (2, 1.6)]),
                (Envelope, &[(0, 2.), (1, 450.), (2, 0.25), (3, 350.)]),
                (Envelope, &[(0, 3.), (1, 600.), (2, 0.8), (3, 300.)]),
                (Amp, &[]),
                (Note, &[]),
                (Amp, &[(0, 0.4)]),
                (Output, &[]),
            ],
            &[
                (0, 0, 2, 0, 1.),
                (1, 0, 2, 0, 1.),
                (3, 0, 2, 1, 3.),
                (6, 0, 2, 1, 0.5),
                (2, 0, 5, 0, 1.),
                (4, 0, 5, 1, 1.),
                (5, 0, 7, 0, 1.),
                (6, 2, 7, 1, 1.),
                (7, 0, 8, 0, 1.),
            ],
        ),
        1 => (
            12,
            0.,
            &[
                (Note, &[]),
                (Oscillator, &[(1, 12.), (4, 1.)]),
                (Envelope, &[(0, 0.5), (1, 900.), (2, 0.1), (3, 400.)]),
                (Amp, &[]),
                (Oscillator, &[(4, 0.5)]),
                (Envelope, &[(0, 1.), (1, 2500.), (2, 0.), (3, 350.)]),
                (Amp, &[(0, 0.7)]),
                (Math, &[(0, 2.)]),
                (Output, &[]),
            ],
            &[
                (1, 0, 3, 0, 1.),
                (2, 0, 3, 1, 1.),
                (3, 0, 4, 2, 0.35),
                (5, 0, 7, 0, 1.),
                (0, 2, 7, 1, 1.),
                (4, 0, 6, 0, 1.),
                (7, 0, 6, 1, 1.),
                (6, 0, 8, 0, 1.),
            ],
        ),
        2 => (
            1,
            60.,
            &[
                (Oscillator, &[(0, 3.), (3, 0.4), (4, 0.6)]),
                (Oscillator, &[(1, -12.), (4, 0.6)]),
                (Mixer, &[]),
                (Filter, &[(1, 180.), (2, 3.)]),
                (Envelope, &[(0, 1.), (1, 220.), (2, 0.2), (3, 120.)]),
                (Drive, &[(1, 8.), (2, -3.)]),
                (Envelope, &[(0, 1.), (1, 400.), (2, 0.8), (3, 80.)]),
                (Amp, &[(0, 0.7)]),
                (Output, &[]),
            ],
            &[
                (0, 0, 2, 0, 1.),
                (1, 0, 2, 1, 1.),
                (2, 0, 3, 0, 1.),
                (4, 0, 3, 1, 3.),
                (3, 0, 5, 0, 1.),
                (5, 0, 7, 0, 1.),
                (6, 0, 7, 1, 1.),
                (7, 0, 8, 0, 1.),
            ],
        ),
        3 => (
            8,
            0.,
            &[
                (Note, &[]),
                (Oscillator, &[(0, 3.), (4, 0.35)]),
                (Oscillator, &[(0, 1.), (2, 6.), (4, 0.5)]),
                (Lfo, &[(0, 1.), (2, 0.35)]),
                (Filter, &[(1, 1400.), (2, 0.8)]),
                (Envelope, &[(0, 700.), (1, 1500.), (2, 0.8), (3, 1400.)]),
                (Amp, &[(0, 0.35)]),
                (Pan, &[]),
                (Reverb, &[(0, 0.75), (2, 0.4)]),
                (Output, &[]),
            ],
            &[
                (3, 0, 1, 4, 0.3),
                (3, 0, 4, 1, 0.4),
                (1, 0, 4, 0, 1.),
                (2, 0, 4, 0, 1.),
                (4, 0, 6, 0, 1.),
                (5, 0, 6, 1, 1.),
                (6, 0, 7, 0, 1.),
                (0, 3, 7, 1, 0.5),
                (7, 0, 8, 0, 1.),
                (8, 0, 9, 0, 1.),
            ],
        ),
        4 => (
            1,
            0.,
            &[
                (Input, &[]),
                (Lfo, &[(1, 1.), (3, 8.)]),
                (Filter, &[(1, 1800.), (2, 1.8)]),
                // The echo path leaves the delay, darkens and returns.
                (Delay, &[(0, 1.), (3, 0.), (5, 1.)]),
                (Filter, &[(1, 2200.)]),
                (Mixer, &[(1, 0.5)]),
                (Output, &[]),
            ],
            &[
                (0, 0, 2, 0, 1.),
                (1, 0, 2, 1, 1.2),
                (2, 0, 3, 0, 1.),
                (3, 0, 4, 0, 1.),
                (4, 0, 3, 0, 0.55),
                (2, 0, 5, 0, 1.),
                (4, 0, 5, 1, 1.),
                (5, 0, 6, 0, 1.),
            ],
        ),
        5 => (
            1,
            0.,
            &[
                (Input, &[]),
                (Reverb, &[(0, 0.8), (2, 1.)]),
                (Follower, &[(0, 3.), (1, 280.)]),
                (Math, &[(0, 1.), (1, 0.)]),
                (Value, &[(0, 1.)]),
                (Math, &[(0, 4.), (1, 0.)]),
                (Amp, &[(0, 0.6)]),
                (Output, &[]),
            ],
            &[
                (0, 0, 1, 0, 1.),
                (0, 0, 2, 0, 1.),
                (4, 0, 3, 0, 1.),
                (2, 0, 3, 1, 1.),
                (3, 0, 5, 0, 1.),
                (1, 0, 6, 0, 1.),
                (5, 0, 6, 1, 1.),
                (0, 0, 7, 0, 1.),
                (6, 0, 7, 0, 1.),
            ],
        ),
        6 => (
            1,
            0.,
            &[
                (Input, &[]),
                (Lfo, &[(1, 1.), (3, 2.)]),
                (Pan, &[]),
                (Output, &[]),
            ],
            &[(0, 0, 2, 0, 1.), (1, 0, 2, 1, 0.8), (2, 0, 3, 0, 1.)],
        ),
        7 => (
            1,
            0.,
            &[
                (Input, &[]),
                (Follower, &[(0, 2.), (1, 120.)]),
                (Drive, &[(0, 2.), (1, 6.), (2, -6.), (3, 0.6)]),
                (Filter, &[(1, 7000.)]),
                (Output, &[]),
            ],
            &[
                (0, 0, 1, 0, 1.),
                (0, 0, 2, 0, 1.),
                (1, 0, 2, 1, 0.4),
                (2, 0, 3, 0, 1.),
                (3, 0, 4, 0, 1.),
            ],
        ),
        _ => return Patch::default(),
    };
    Patch {
        enabled: true,
        voices,
        glide_ms,
        nodes: nodes
            .iter()
            .enumerate()
            .map(|(id, (kind, set))| {
                let mut n = Node::new(*kind);
                n.id = id as u16;
                for &(p, v) in *set {
                    n.params[p] = v;
                }
                n
            })
            .collect(),
        cables: cables
            .iter()
            .map(|&(from, output, to, input, amount)| Cable {
                from,
                output,
                to,
                input,
                amount,
            })
            .collect(),
        ..Patch::default()
    }
}
