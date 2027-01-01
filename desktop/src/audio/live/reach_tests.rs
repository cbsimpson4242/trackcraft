// SPDX-License-Identifier: GPL-3.0-or-later
//! How long it takes from a key to its first sound.
use super::{
    carry_tests::{Act, Player},
    hand_tests::{put, written},
    *,
};
use crate::{
    audio::{
        instruments::{self, Pad, Way, Zone},
        modular,
        notes::curve_tests::{all, session, track},
        plugins::{guest_tests, studio_tests as hosted},
        sound::{Kind as Sound, Module},
    },
    session::{
        bank,
        notefx::{self, Chain, Device},
        rig::{Kind, Rig},
        sequence::{instrument_track, Sequence},
        stretch::{Mode, Style},
        Lane, Note, Rate, STEP,
    },
};

/// Softer than this is not heard yet.
const SOFT: f32 = 1e-6;

/// Everything that a track can be played with, and a key that it has.
fn players() -> Result<Vec<(String, Session, u8)>> {
    let mut all_of_them = vec![];
    for (name, key) in all() {
        all_of_them.push((name.clone(), session(track(&name, Default::default())?), key));
    }
    let plain = || Ok::<_, anyhow::Error>(session(track("Polysynth", Default::default())?));
    for preset in [0, 2, 9] {
        let mut s = plain()?;
        s.tracks[0].lane.modular = modular::Patch::preset(preset);
        all_of_them.push((format!("Patch: {}", modular::PRESETS[preset]), s, 57));
    }
    for (name, p) in [
        ("CLAP plug-in", hosted::studio("multi")),
        ("CLAP plug-in with MIDI", hosted::studio("midi")),
        ("VST3 plug-in", guest_tests::guest_vst3(1)),
    ] {
        let mut s = plain()?;
        s.tracks[0].lane.plugin = Some(p);
        s.settle_plugins();
        all_of_them.push((name.into(), s, 60));
    }
    for kind in [Kind::Chain, Kind::Layers, Kind::Selector, Kind::Corners, Kind::Pads] {
        let base = match kind {
            Kind::Pads => session(track("Drum machine", Default::default())?),
            _ => plain()?,
        };
        let mut s = base.clone();
        let mut rig = Rig::new(kind);
        rig.cells.clear();
        let count = match kind {
            Kind::Chain => 1,
            Kind::Corners => 4,
            _ => 2,
        };
        for other in ["Organ", "FM synth", "Organ", "FM synth"].into_iter().take(count) {
            let mut sequence = track(other, Default::default())?.lane.sequence;
            sequence.as_mut().unwrap().notes.clear();
            rig.add(Lane {
                sequence,
                ..Lane::cell(other.into())
            });
            let i = rig.cells.len() - 1;
            rig.cells[i].pad = (kind == Kind::Pads).then_some(i as u8);
        }
        anyhow::ensure!(rig.valid(), "{kind:?}");
        s.tracks[0].lane.rig = Some(Box::new(rig));
        all_of_them.push((format!("Container: {kind:?}"), s, 36));
    }
    for kind in [notefx::Kind::Chord, notefx::Kind::Transpose] {
        let mut s = plain()?;
        s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![Device::new(kind)]);
        all_of_them.push((format!("Note effect: {}", kind.name()), s, 57));
    }
    for mode in Mode::VOICES {
        for kind in [instruments::Kind::Sampler, instruments::Kind::Drums] {
            let name = format!("{kind:?}, stretched in {mode:?}");
            all_of_them.push((name, session(stretched(kind, mode)?), 60));
        }
    }
    for (name, late) in [
        ("Ahead of a limiter that looks ahead", Module::new(Sound::TruePeak)),
        ("Ahead of a plug-in that is late", Module::host(hosted::studio("late"))),
    ] {
        let mut s = plain()?;
        s.tracks[0].lane.sound.modules = vec![late];
        s.tracks[0].lane.sound.enabled = true;
        s.settle_plugins();
        all_of_them.push((name.into(), s, 57));
    }
    Ok(all_of_them)
}
/// A track whose instrument plays a recording that follows the tempo.
fn stretched(kind: instruments::Kind, mode: Mode) -> Result<crate::session::Track> {
    use crate::audio::exact::Exact;
    let sound = (0..48_000).flat_map(|n| [(n as f32 * 0.05).xsin() * 0.5; 2]);
    let sound: Vec<f32> = sound.collect();
    let style = Style {
        mode,
        ..Style::fresh()
    };
    let mut patch = instruments::Patch::new(kind);
    if kind == instruments::Kind::Sampler {
        patch.zones.push(Zone {
            way: Way::Stretched,
            stretch: Some(style),
            beats: 2.,
            ..Zone::new("x".into(), 0, 48_000, 60)
        });
    } else {
        let k = patch.pad_of(60).context("No pad")?;
        *patch.pad_mut(k) = Pad {
            sample: Some(0),
            stretch: Some(style),
            beats: 2.,
            ..Pad::default()
        };
        patch.set(&format!("pad{:02}.engine", k + 1), 1.);
    }
    let mut seq = Sequence::new(97, 2);
    seq.play_with(patch);
    instrument_track(format!("Stretched {kind:?}"), seq, 0, vec![bank::keep(&sound)?])
}
fn first(all: &[Frame]) -> Option<usize> {
    all.iter().position(|x| x[0].abs().max(x[1].abs()) > SOFT)
}

#[test]
fn a_key_is_heard_one_block_later_whatever_plays_it() -> Result<()> {
    reaches(Rate::FILE, &[64, 256, 1_024])
}
#[test]
fn it_is_heard_one_block_later_at_other_rates() -> Result<()> {
    reaches(Rate::ALL[0], &[256])?;
    reaches(Rate::ALL[5], &[256])
}
fn reaches(chosen: Rate, blocks: &[usize]) -> Result<()> {
    let _setup = crate::audio::plugins::tests::setup();
    let mut wrong = vec![];
    for (name, mut s, key) in players()? {
        s.chosen = chosen;
        // How long the instrument itself takes to be heard.
        let at = s.tracks[0].sequence()?.frame_at(STEP, 0, chosen) as usize;
        let note = Note {
            tick: STEP,
            key,
            len: 8 * STEP,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        };
        put(&mut s, vec![note])?;
        let own = first(&written(&s.at_own(), 400 * chosen.fold())?).with_context(|| format!("{name} is silent"))?;
        let own = own - at;
        put(&mut s, vec![])?;
        // What the devices of the track say about themselves is heard.
        // This plug-in takes as many frames at every rate.
        let rate = if name.ends_with("plug-in that is late") { Rate::FILE } else { chosen };
        let delay = s.tracks[0].lane.sound.latency_at(rate);
        if name.starts_with("Ahead") {
            assert!(delay > 0, "{name}");
        }
        for &block in blocks {
            let calls = 20_480 * chosen.fold() / block;
            for playing in [false, true] {
                let mut acts = vec![(calls / 2, Act::On(key))];
                if playing {
                    acts.insert(0, (1, Act::Start(0)));
                }
                let p = Player::new(&s, block)?.play(calls, &acts)?;
                let heard = first(&p.heard);
                // It came in the middle of the block before.
                let struck = calls / 2 * block - block / 2;
                let took = heard.map(|h| h as i64 - struck as i64 - own as i64);
                if took != Some((block + delay) as i64) {
                    wrong.push((name.clone(), block, playing, took, delay));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}
