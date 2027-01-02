// SPDX-License-Identifier: GPL-3.0-or-later
//! What is played live goes through its track and everything behind it.
use super::{
    carry_tests::{Act, Player},
    hand_tests::both,
    *,
};
use crate::{
    audio::{
        automation::Param,
        modulation::{fine, Home, Kind as Mover, Modulator, Route},
        notes::curve_tests::{session, track},
        phones::Setup,
        plugins::{guest_tests::guest, studio_tests as hosted, tests::setup},
        routing::{Dynamics, Key, Mode, Output as Way, Send},
        sound::{Kind, Module, Patch},
        takes::Roll,
        Playback,
    },
    session::{
        notefx::{self, Chain, Device},
        LiveMidi, Note, Rate, Session, STEP,
    },
};
use std::time::Instant;

pub(super) fn devices(all: Vec<Module>) -> Patch {
    Patch {
        enabled: true,
        modules: all
            .into_iter()
            .enumerate()
            .map(|(i, mut m)| {
                m.id = i as u16;
                m
            })
            .collect(),
        ..Default::default()
    }
}
fn notes(s: &mut Session, i: usize, steps: &[(u32, u8)]) -> Result<()> {
    let mut seq = s.tracks[i].sequence()?;
    let one = |&(at, key): &(u32, u8)| Note {
        tick: at * STEP,
        key,
        len: STEP,
        velocity: 110,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = steps.iter().map(one).collect();
    let bank = s.tracks[i].bank.clone();
    s.reinstrument(i, seq, bank)
}
/// Names for the tracks that others can go by.
fn number(s: &mut Session) {
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.routing.id = i as u16 + 1;
    }
}
fn duck(key: Key) -> Dynamics {
    Dynamics {
        key,
        threshold_db: -40.,
        ratio: 8.,
        ..Default::default()
    }
}
/// A wave that is worked out for every frame and only turns the level down.
fn tremolo() -> Modulator {
    let mut m = Modulator::new(Mover::Lfo, Home::Track);
    m.params[fine::EVERY] = 1.;
    m.routes.push(Route {
        id: 1,
        to: Param::Volume,
        amount: 0.6,
        on: true,
        output: 0,
        label: String::new(),
        around: false,
        down: true,
        eased: false,
    });
    m
}
/// The first track is played. It has devices, one of which listens to another
/// track, a key, sends of both kinds, a folder's bus and a bus for the mix. The
/// third track listens to the first one.
pub(super) fn studio(late: bool) -> Result<Session> {
    let mut s = session(track("Polysynth", Default::default())?);
    for name in ["Organ", "FM synth"] {
        s.tracks.push(track(name, Default::default())?);
    }
    number(&mut s);
    notes(&mut s, 1, &[(0, 48), (3, 50), (6, 48), (9, 55)])?;
    notes(&mut s, 2, &[(1, 72), (5, 76), (8, 72)])?;
    let ids: Vec<u16> = s.tracks.iter().map(|t| t.lane.routing.id).collect();
    let all = ["Folder", "Room", "Repeats", "Mix"].map(|n| s.routing.add(n));
    let [folder, room, repeats, mix] = all.map(|b| b.expect("there is room"));
    let mut press = Module::new(Kind::CompPlus);
    press.tap = Some(crate::audio::plugins::Tap {
        key: Key::Track(ids[1]),
        pre: false,
        first: false,
    });
    let chain = vec![Module::new(Kind::DelayPlus), press, Module::new(Kind::Chorus)];
    let lane = &mut s.tracks[0].lane;
    lane.sound = devices(chain);
    (lane.volume, lane.pan) = (0.7, -0.3);
    lane.routing.output = Way::Bus(folder);
    lane.routing.dynamics = duck(Key::Track(ids[1]));
    let send = |bus, level, pre| Send { bus, level, pre };
    lane.routing.sends = vec![send(room, 0.6, false), send(repeats, 0.5, true)];
    s.tracks[2].lane.routing.dynamics = Dynamics {
        mode: Mode::Gate,
        ..duck(Key::Track(ids[0]))
    };
    let mut ends = vec![Module::new(Kind::EqPlus), Module::new(Kind::Compressor)];
    if late {
        ends.push(Module::new(Kind::TruePeak));
    }
    let effects = [
        vec![Module::new(Kind::Saturator)],
        vec![Module::new(Kind::ReverbPlus)],
        vec![Module::new(Kind::Echo)],
        ends,
    ];
    for (b, e) in s.routing.buses.iter_mut().zip(effects) {
        b.effects = devices(e);
    }
    s.routing.buses[1].sends = vec![send(repeats, 0.2, false)];
    s.routing.buses[0].dynamics = duck(Key::Bus(room));
    // The room steps back while the first track plays.
    s.routing.buses[1].dynamics = Dynamics {
        mode: Mode::Duck,
        ..duck(Key::Track(ids[0]))
    };
    s.tracks[0].lane.modulation.list.push(tremolo());
    s.routing.main = mix;
    Ok(s)
}

#[test]
fn live_notes_go_through_everything_behind_their_track() -> Result<()> {
    for late in [false, true] {
        for rate in [Rate::FILE, Rate::try_from(96_000).map_err(anyhow::Error::msg)?] {
            let mut s = studio(late)?;
            s.chosen = rate;
            // What is stored of notes is not read at other rates, so all of
            // them are played by voices.
            for t in &mut s.tracks {
                let seq = t.lane.sequence.as_mut().context("it has notes")?;
                seq.fx = Chain(vec![Device::new(notefx::Kind::Transpose)]);
            }
            both(&format!("late {late}, {}", rate.hz()), s, 57)?;
        }
    }
    Ok(())
}
/// Adds one step to its output for each frame that it was ever given.
fn counter() -> Module {
    let mut p = guest("count");
    p.renew();
    p.set(1000, STEP_UP).expect("it has a step");
    Module::host(p)
}
const STEP_UP: f64 = 1. / (1u32 << 17) as f64;

/// A device on a track, on a bus behind it and on the mix hears each moment
/// once, whoever runs it, while the song starts and stops, more tracks get
/// live and the project changes.
#[test]
fn nothing_hears_a_moment_twice() -> Result<()> {
    let _setup = setup();
    fn nothing(s: &mut Session) {
        s.tracks[0].lane.name.push('x');
    }
    fn more(s: &mut Session) {
        s.tracks[1].lane.volume *= 0.5;
    }
    for place in 0..3 {
        let mut s = session(track("Polysynth", Default::default())?);
        s.tracks.push(track("Organ", Default::default())?);
        notes(&mut s, 0, &[])?;
        notes(&mut s, 1, &[])?;
        number(&mut s);
        let bus = s.routing.add("Folder")?;
        let mix = s.routing.add("Mix")?;
        s.routing.main = mix;
        s.tracks[0].lane.routing.output = Way::Bus(bus);
        let it = devices(vec![counter()]);
        match place {
            0 => s.tracks[0].lane.sound = it,
            _ => s.routing.buses[place - 1].effects = it,
        }
        s.settle_plugins();
        // One of them at another rate, as its plug-in is prepared again there.
        s.chosen = if place == 1 { OTHERS[1] } else { Rate::FILE };
        let acts = [
            (20, Act::Start(0)),
            (40, Act::Edit(nothing)),
            (60, Act::Join(&[0, 1])),
            (80, Act::Edit(more)),
            (100, Act::Stop),
            (120, Act::Edit(nothing)),
            (140, Act::Start(0)),
        ];
        let p = Player::new(&s, 128)?.play(180, &acts)?;
        let steps: Vec<f32> = p.heard.windows(2).map(|w| w[1][0] - w[0][0]).collect();
        // What comes before the first frame is heard has been counted as well.
        let one = steps[steps.len() / 20];
        assert!(one > 0., "{place}: nobody counts");
        for (i, x) in steps.iter().enumerate() {
            assert!((x - one).abs() < one / 2., "{place}: {x} at {i} in place of {one}");
        }
    }
    Ok(())
}
#[test]
fn meters_and_the_cue_have_what_is_played_live() -> Result<()> {
    for playing in [false, true] {
        let mut s = studio(false)?;
        for i in 0..3 {
            notes(&mut s, i, &[])?;
        }
        // The cue has it whatever the mix has of it.
        s.tracks[0].lane.routing.cue = true;
        s.routing.master.cue = 1.;
        let roll = Roll {
            live: vec![0],
            stand: !playing,
            phones: Setup { apart: true },
            ..Roll::default()
        };
        let from = if playing { s.clone() } else { s.still(0) };
        let (p, mut out) = Playback::simulated_roll(&from, 0, false, s.rate.hz(), None, roll)?;
        let mut hear = |calls: usize| {
            let mut all = vec![];
            for _ in 0..calls {
                out.waits(256);
                all.extend(out.wide(256, 4));
            }
            all
        };
        let before = hear(10);
        assert!(before.iter().all(|x| x.abs() < 1e-6), "{playing}");
        assert!((0..4).all(|b| p.routing().bus(b)[0] < 1e-6), "{playing}");
        let id = board::number(&s, 0);
        let on = LiveMidi::On {
            channel: 0,
            key: 60,
            velocity: 110,
        };
        assert!(p.strike(id, on, Instant::now()));
        let all = hear(60);
        let most = |side: usize| all.iter().skip(side).step_by(4).fold(0f32, |m, x| m.max(x.abs()));
        assert!((0..4).all(|k| most(k) > 0.01), "{playing}: {:?}", [0, 1, 2, 3].map(most));
        for b in 0..4 {
            let [l, r, _] = p.routing().bus(b);
            assert!(l > 1e-3 && r > 1e-3, "{playing}: bus {b} shows {l} and {r}");
            assert!(p.levels().bus(b) > 1e-4, "{playing}: bus {b}");
        }
        assert!(p.track_peak(0) > 1e-3 && p.levels().track(0) > 1e-4, "{playing}");
        assert!(p.levels().master() > 1e-4 && p.meter().0 > 1e-3, "{playing}");
        assert!(p.levels().loud().peak > -60., "{playing}");
        // So does what it costs.
        assert!(p.load().track(0) > 0. && p.load().bus(1) > 0., "{playing}");
        assert!(p.load().read().now > 0., "{playing}");
    }
    Ok(())
}
/// Where the first sound is, counted from the key.
fn took(s: &Session, block: usize, lean: bool) -> Result<usize> {
    fn full(stand: bool) -> Roll {
        Roll {
            live: vec![0],
            stand,
            ..Roll::default()
        }
    }
    fn lacking(stand: bool) -> Roll {
        Roll {
            lean: true,
            ..full(stand)
        }
    }
    let roll = if lean { lacking } else { full };
    let calls = 8_192 / block;
    let p = Player::with(s, block, roll)?.play(2 * calls, &[(calls, Act::On(60))])?;
    let heard = p.heard.iter().position(|f| f[0].abs() > 1e-6);
    Ok(heard.context("nothing is heard")? - (calls * block - block / 2))
}
/// A late device makes later what goes through it, and what has to meet that
/// again. Left out, it costs nothing. Where no live sound comes by, it costs
/// nothing in any case.
#[test]
fn a_late_bus_is_waited_for_only_where_live_sound_meets_it() -> Result<()> {
    let _setup = setup();
    let base = || -> Result<Session> {
        let mut s = session(track("Organ", Default::default())?);
        s.tracks.push(track("Organ", Default::default())?);
        notes(&mut s, 0, &[])?;
        notes(&mut s, 1, &[])?;
        number(&mut s);
        Ok(s)
    };
    let limiter = || Module::new(Kind::TruePeak);
    // The plug-in takes as many frames at every rate.
    for (late, chosen, rate) in [
        (limiter(), Rate::FILE, Rate::FILE),
        (limiter(), OTHERS[1], OTHERS[1]),
        (Module::host(hosted::studio("late")), Rate::FILE, Rate::FILE),
        (Module::host(hosted::studio("late")), OTHERS[1], Rate::FILE),
    ] {
        let base = || -> Result<Session> {
            let mut s = base()?;
            s.chosen = chosen;
            Ok(s)
        };
        for block in [64, 256] {
            let plain = took(&base()?, block, false)?;
            // The organ sounds at once.
            assert!((block..block + 8).contains(&plain), "{plain} of {block}");
            let mut s = base()?;
            let bus = s.routing.add("Late")?;
            s.routing.buses[0].effects = devices(vec![late.clone()]);
            s.settle_plugins();
            let delay = s.routing.buses[0].effects.latency_at(rate);
            assert!(delay > 0);
            // Another track plays there.
            let mut other = s.clone();
            other.tracks[1].lane.routing.output = Way::Bus(bus);
            assert_eq!(took(&other, block, false)?, plain);
            // The played one sends to it, and goes to the mix by itself, too.
            let mut sends = s.clone();
            sends.tracks[0].lane.routing.sends = vec![Send {
                bus,
                level: 0.5,
                pre: false,
            }];
            assert_eq!(took(&sends, block, false)?, plain + delay);
            assert_eq!(took(&sends, block, true)?, plain);
            // It is on the track itself.
            let mut own = s.clone();
            own.tracks[0].lane.sound = devices(vec![late.clone()]);
            own.settle_plugins();
            assert_eq!(took(&own, block, false)?, plain + delay);
            assert_eq!(took(&own, block, true)?, plain);
        }
    }
    Ok(())
}
/// Only what is late is left out, as deep down as that is enough, and only
/// behind what is played.
#[test]
fn only_late_devices_behind_live_tracks_are_left_out() -> Result<()> {
    let mut s = studio(true)?;
    let hold = Default::default();
    let mut two = Module::new(Kind::Layers);
    let layer = |inside| {
        let mut l = Module::new(Kind::Layer);
        l.chains = vec![vec![inside]];
        l
    };
    two.chains = vec![vec![layer(Module::new(Kind::TruePeak)), layer(Module::new(Kind::Chorus))]];
    s.tracks[0].lane.sound.insert(None, two)?;
    s.tracks[1].lane.sound = devices(vec![Module::new(Kind::TruePeak)]);
    let lean = s.without_late(&[0], &hold)?;
    assert_eq!(lean.awake().tracks[0].lane.sound.latency_at(s.rate), 0);
    let layers = lean.tracks[0].lane.sound.modules.last().unwrap();
    assert!(!layers.off && layers.chains[0][0].chains[0][0].off);
    assert!(!layers.chains[0][1].chains[0][0].off);
    assert!(lean.tracks[1].lane.sound == s.tracks[1].lane.sound);
    let mix = &lean.routing.buses[3].effects.modules;
    assert_eq!(mix.iter().map(|m| m.off).collect::<Vec<_>>(), [false, false, true]);
    // Nothing is late behind the second one but itself and the mix.
    let lean = s.without_late(&[1], &hold)?;
    assert!(lean.tracks[1].lane.sound.modules[0].off);
    // With nothing late there is nothing to do.
    let s = session(track("Organ", Default::default())?);
    assert!(matches!(s.without_late(&[0], &hold)?, std::borrow::Cow::Borrowed(_)));
    Ok(())
}

