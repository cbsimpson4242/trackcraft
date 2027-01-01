// SPDX-License-Identifier: GPL-3.0-or-later
//! Modular patches on their way into a running mix. A new version of a patch
//! is built here and handed to the render thread, which crosses over to it and
//! gives the old one back. Nothing else in the mix is touched.
use super::{modular::*, *};
use rtrb::RingBuffer;
use session::expression::Lane;
use std::cell::RefCell;

/// Versions one track may retire between two looks into its bin.
const BIN: usize = 64;

/// The editor's end: levels and traces, and the versions to be freed.
#[derive(Default)]
pub(super) struct Bench {
    tap: Arc<Tap>,
    bins: RefCell<Vec<Consumer<Box<Engine>>>>,
}
impl Bench {
    /// Tie the patches of a mix that is about to start to this end.
    pub fn connect(&self, sources: &mut [Source]) {
        for (track, s) in sources.iter_mut().enumerate() {
            s.each(Way::default(), &mut |way, s| {
                s.synth.attach(self.tap.clone(), way.seat(track));
            });
        }
        for s in sources {
            s.all(&mut |s| {
                let (tx, rx) = RingBuffer::new(BIN);
                s.synth.discard_to(tx);
                self.bins.borrow_mut().push(rx);
            });
        }
    }
    fn sweep(&self) {
        for bin in self.bins.borrow_mut().iter_mut() {
            while bin.pop().is_ok() {}
        }
    }
}

/// Let sidechains hear what others played in this block, behind the fader,
/// which a router may have taken over from the mixer, or wherever else.
pub(super) fn feed(sources: &mut [Source], mixer: &BlockMixer, router: Option<&routing::Router>) {
    for s in sources {
        s.all(&mut |s| {
            s.synth.feed(|h| h.of(router, mixer));
            s.asides_mut().for_each(|a| a.feed(|h| h.of(router, mixer)));
        });
    }
}

/// Whether notes of a track move from side to side while they sound.
pub(super) fn pans(t: &session::Track) -> bool {
    let line = |n: &session::Note| n.expression.curves.line(Lane::Pan).is_some();
    let notes = t.lane.sequence.as_ref().map(|s| &s.notes);
    notes.is_some_and(|all| all.iter().any(line))
}

/// A change to one track's patch.
pub(super) enum Change {
    Whole(Box<Engine>),
    Setting(u16, usize, f32),
    /// Channel, number and value of a controller, for the track's patches.
    Control(u8, u8, u8),
}
impl Change {
    /// The patch of a track as a session has it, with its curves.
    pub(super) fn of(s: &Session, track: usize) -> Result<Self> {
        let t = s.tracks.get(track).context("Choose a track")?.awake();
        let patch = &t.lane.modular;
        let mut engine = Box::new(Engine::wide(patch, s.bpm, s.rate, pans(&t))?);
        engine.bind(automation::lines(s, automation::Owner::Track(track)));
        engine.keyed(s.tonal.line());
        engine.seek_sides(s);
        Ok(Self::Whole(engine))
    }
}
impl Graph {
    pub(super) fn patch(&mut self, track: usize, way: Way, change: Change) {
        let s = self.sources.get_mut(track);
        if let Some(s) = s.and_then(|s| s.within(way.path())) {
            s.change(change);
        }
    }
}
impl Source {
    pub(super) fn change(&mut self, change: Change) {
        match change {
            Change::Whole(engine) => {
                self.synth.replace(engine);
                // Its curves have to follow what plays, and as late as it is.
                self.told = None;
                self.settle();
                self.tie_again();
            }
            Change::Setting(node, param, value) => self.synth.tweak(node, param, value),
            Change::Control(channel, cc, value) => self.all(&mut |s| {
                s.synth.control(0, channel, cc, value);
                if let Some(notes) = &mut s.notes {
                    notes.control(channel, cc, value);
                }
            }),
        }
    }
}
impl Playback {
    fn change(&self, track: usize, way: Way, change: Change) -> Result<()> {
        self.patches.sweep();
        ensure!(!self.done(), "Playback has stopped");
        self.changes
            .send(Update::Patch(track, way, change))
            .map_err(|_| anyhow!("Playback already rendered"))
    }
    /// Cross over to another patch on one track. The caller makes sure that
    /// the track's notes reach it.
    pub fn patch(&self, s: &Session, track: usize) -> Result<()> {
        self.change(track, Way::default(), Change::of(&s.at_own(), track)?)
    }
    /// Move one setting of a patch while a knob is turned.
    pub fn tweak(&self, track: usize, way: Way, node: u16, param: usize, value: f32) -> Result<()> {
        self.change(track, way, Change::Setting(node, param, value))
    }
    /// A controller arrives for the patches of a track.
    pub fn control(&self, track: usize, channel: u8, cc: u8, value: u8) -> Result<()> {
        self.change(track, Way::default(), Change::Control(channel, cc, value))
    }
    /// Levels and traces of the watched track's patch.
    pub fn tap(&self) -> &Tap {
        &self.patches.tap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::before::Heard;
    use std::time::Instant;

    fn song() -> Result<Session> {
        let mut s = Session::demo()?;
        s.tracks.truncate(2);
        let notes = (0..16).map(|i| (i, 60, 100)).collect();
        s.tracks
            .push(session::synth(120, notes, session::Voice::Sine, 0)?);
        s.tracks[2].lane.modular = Patch::preset(3);
        Ok(s)
    }
    /// Play blocks and give the largest jump between samples.
    fn hear(out: &mut simulated::Output, blocks: usize) -> (f32, f32) {
        let mut all = vec![];
        for _ in 0..blocks {
            all.extend(out.play(512, Instant::now()));
        }
        let step = all.windows(2).map(|w| (w[1] - w[0]).abs());
        let peak = all.iter().fold(0f32, |a, x| a.max(x.abs()));
        (step.fold(0., f32::max), peak)
    }

    #[test]
    fn patches_change_without_a_restart_or_a_click() -> Result<()> {
        let mut s = song()?;
        for t in &mut s.tracks[..2] {
            t.lane.mute = true;
        }
        let (play, mut out) = Playback::simulated(&s, 0, true, RATE)?;
        play.tap().watch(Some(2));
        let (calm, _) = hear(&mut out, 60);
        let mut worst = 0f32;
        for i in 0..12 {
            // A knob, then a node more or less.
            play.tweak(2, Way::default(), 4, 1, 300. + 200. * i as f32)?;
            let mut p = Patch::preset(3);
            p.nodes[4].params[1] = 300. + 200. * i as f32;
            if i % 2 == 0 {
                p.remove(7);
                p.connect(Cable {
                    from: 6,
                    output: 0,
                    to: 8,
                    input: 0,
                    amount: 1.,
                })?;
            }
            s.tracks[2].lane.modular = p;
            play.patch(&s, 2)?;
            worst = worst.max(hear(&mut out, 8).0);
        }
        let (_, peak) = hear(&mut out, 20);
        assert!(peak > 0.01, "the patch went silent");
        assert!(worst < calm * 3. + 0.01, "{worst} after {calm}");
        let trace = play.tap().read(1, 1).context("No trace")?;
        assert!(trace.peak > 0.);
        // The versions that faded out are waiting to be freed here.
        assert!(play.patches.bins.borrow()[2].slots() > 0);
        play.tweak(2, Way::default(), 4, 1, 500.)?;
        assert_eq!(play.patches.bins.borrow()[2].slots(), 0);
        assert!(play.patch(&s, 9).is_err());
        Ok(())
    }

    /// A patch that comes while the song plays is made for the rate that it
    /// plays at.
    #[test]
    fn a_new_patch_has_the_pitch_of_the_one_before_at_every_rate() -> Result<()> {
        let mut s = song()?;
        for t in &mut s.tracks[..2] {
            t.lane.mute = true;
        }
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for kind in [Kind::Oscillator, Kind::Envelope, Kind::Amp, Kind::Output] {
            p.add(Node::new(kind))?;
        }
        for (from, to, input) in [(0, 2, 0), (1, 2, 1), (2, 3, 0)] {
            let amount = 1.;
            p.connect(Cable { from, output: 0, to, input, amount })?;
        }
        s.tracks[2].lane.modular = p;
        for rate in session::Rate::ALL {
            s.run_at(rate);
            let (play, mut out) = Playback::simulated(&s, 0, true, rate.hz())?;
            // How much there is of the key that is played, in parts of its one
            // bar of equal notes, each of which begins anew.
            let mut level = |tenths: usize| {
                let all: Vec<f32> = (0..(rate.usize() * tenths).div_ceil(5_120))
                    .flat_map(|_| out.play(512, Instant::now()))
                    .collect();
                let turn = std::f64::consts::TAU * 440. * 2f64.powf(-0.75) / rate.f64();
                let parts = all.chunks_exact(rate.usize() / 10).map(|part| {
                    let (mut a, mut b) = (0., 0.);
                    for (i, x) in part.iter().enumerate() {
                        let (sin, cos) = (i as f64 * turn).sin_cos();
                        (a, b) = (a + sin * f64::from(*x), b + cos * f64::from(*x));
                    }
                    f64::hypot(a, b) * 2. / part.len() as f64
                });
                parts.sum::<f64>() / tenths as f64
            };
            let _ = level(2);
            let old = level(5);
            s.tracks[2].lane.modular.nodes[0].params[4] *= 0.99;
            play.patch(&s, 2)?;
            let _ = level(2);
            let new = level(5);
            assert!(old > 1e-3, "{}: {old}", rate.name());
            assert!((0.7..1.4).contains(&(new / old)), "{}: {new} after {old}", rate.name());
        }
        Ok(())
    }

    #[test]
    fn sidechains_hear_the_track_they_name() -> Result<()> {
        let mut s = song()?;
        s.tracks[1].lane.mute = true;
        // Track 3 plays nothing but what it hears from the first.
        session_key(&mut s, 0)?;
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        p.add(Node::new(Kind::Sidechain))?;
        p.add(Node::new(Kind::Output))?;
        p.nodes[0].params[0] = s.tracks[0].lane.routing.id as f32;
        p.connect(Cable {
            from: 0,
            output: 0,
            to: 1,
            input: 0,
            amount: 1.,
        })?;
        s.tracks[2].lane.modular = p;
        let mut g = Graph::new(&s, 0, false)?;
        assert_eq!(g.sources[2].synth.found(), [Heard::Track(0)]);
        let mut buf = [[0.; 2]; BLOCK];
        let mut heard = vec![];
        let mut said = vec![];
        for _ in 0..40 {
            g.block(&mut buf)?;
            said.extend(g.mixer.stem(0).context("No stem")?.to_vec());
            heard.extend(g.mixer.stem(2).context("No stem")?.to_vec());
        }
        assert!(said.iter().any(|x| x.abs() > 0.01));
        // One block later, through the fader of the listening track.
        let gain = s.tracks[2].lane.volume as f32;
        for (a, b) in said.iter().zip(&heard[BLOCK * 2..]) {
            assert!((a * gain - b).abs() < 1e-3, "{a} {b}");
        }
        // Without its track there is nothing to hear.
        s.tracks.remove(0);
        let g = Graph::new(&s, 0, false)?;
        assert_eq!(g.sources[1].synth.found(), []);
        Ok(())
    }
    /// A latent device behind a patch with a sidechain makes everything else
    /// wait instead of tearing the two apart.
    #[test]
    fn sidechains_stay_in_step_in_front_of_latent_devices() -> Result<()> {
        let mut s = song()?;
        s.tracks[1].lane.mute = true;
        session_key(&mut s, 0)?;
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        p.add(Node::new(Kind::Sidechain))?;
        p.add(Node::new(Kind::Output))?;
        p.nodes[0].params[0] = s.tracks[0].lane.routing.id as f32;
        p.connect(Cable {
            from: 0,
            output: 0,
            to: 1,
            input: 0,
            amount: 1.,
        })?;
        s.tracks[2].lane.modular = p;
        let plain = tests_render(&s)?;
        let mut late = sound::Module::new(sound::Kind::PitchPlus);
        let at = late.kind.specs().iter().position(|s| s.name == "Pitch");
        late.params[at.context("no pitch")?] = 0.;
        s.tracks[2].lane.sound.insert(None, late)?;
        s.tracks[2].lane.sound.enabled = true;
        assert_eq!(s.tracks[2].lane.sound.latency(), 2048);
        let slow = tests_render(&s)?;
        assert_eq!(plain.len(), slow.len());
        for (i, (a, b)) in plain.iter().zip(&slow).enumerate() {
            assert!((a - b).abs() < 1e-4, "{}: {a} {b}", i / 2);
        }
        Ok(())
    }
    fn tests_render(s: &Session) -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        let mut buf = [[0.; 2]; BLOCK];
        let mut all = vec![];
        for _ in 0..80 {
            let n = g.block(&mut buf)?;
            all.extend_from_slice(buf[..n].as_flattened());
        }
        Ok(all)
    }
    fn session_key(s: &mut Session, track: usize) -> Result<()> {
        routing::track_key(s, track).map(drop)
    }

    #[test]
    fn expression_of_notes_reaches_the_patch() -> Result<()> {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        p.add(Node::new(Kind::Expression))?;
        p.add(Node::new(Kind::Output))?;
        p.connect(Cable {
            from: 0,
            output: 0,
            to: 1,
            input: 0,
            amount: 1.,
        })?;
        let mut s = Session::demo()?;
        let mut t = session::synth(120, vec![(0, 60, 100)], session::Voice::Sine, 0)?;
        let mut seq = t.sequence()?;
        seq.notes = vec![session::Note {
            tick: 0,
            key: 60,
            len: 480,
            velocity: 100,
            expression: session::sequence::Expression {
                cents: 120,
                slide: 1200,
                ..Default::default()
            },
            ops: Default::default(),
        }];
        t = session::sequence_track("Notes".into(), seq, session::Voice::Sine, 0, &[])?;
        t.lane.modular = p;
        (t.lane.volume, t.lane.pan) = (1., 0.);
        s.tracks = vec![t];
        for plain in [true, false] {
            // Notes with effects take the other way into the patch.
            s.tracks[0].lane.sequence.as_mut().context("Notes")?.notes[0]
                .ops
                .chance = if plain { 100 } else { 99 };
            let mut g = Graph::new(&s, 0, false)?;
            let mut buf = [[0.; 2]; BLOCK];
            let mut all = vec![];
            for _ in 0..40 {
                g.block(&mut buf)?;
                all.extend(
                    g.mixer
                        .stem(0)
                        .context("No stem")?
                        .iter()
                        .step_by(2)
                        .copied(),
                );
            }
            let gain = all[0] / 0.1;
            assert!(gain > 0.1, "{plain}: {:?}", &all[..4]);
            // Halfway through the note it has slid half an octave.
            let ticks = 480f64 / (session::BAR as f64 / 4.);
            let half = (ticks * 24000. / 2.) as usize;
            if half < all.len() {
                assert!(
                    (all[half] / gain - 0.6).abs() < 0.01,
                    "{}",
                    all[half] / gain
                );
            }
            assert!(all[2000] > all[0]);
        }
        Ok(())
    }
}
