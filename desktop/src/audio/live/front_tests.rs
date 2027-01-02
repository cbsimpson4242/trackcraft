// SPDX-License-Identifier: GPL-3.0-or-later
//! The live part in the callback of a device that is not there.
use super::{split_tests::{far, waits_otherwise, Two}, *};
use crate::{
    audio::{automation::Param, io::desk::Desk, graph_tests::song, notes::curve_tests::{session, track}, takes::Roll, Frame, Playback, BLOCK},
    session::{LiveMidi, Rate},
};
use std::time::{Duration, Instant};

/// A song without what is rounded another way in steps of another length, see
/// `split_tests`.
fn plain(seed: u64) -> Result<Session> {
    let mut s = song(seed)?;
    for t in &mut s.tracks {
        t.lane.send = 0.;
        t.lane.curves.retain(|c| c.param != Param::Room);
    }
    Ok(s)
}
fn live(tracks: &[usize]) -> Roll {
    Roll {
        live: tracks.to_vec(),
        ..Roll::default()
    }
}
/// Frames of callbacks with lengths of their own.
fn lengths(mut seed: u64) -> impl FnMut() -> usize {
    move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(7);
        1 + (seed >> 40) as usize % [64, 256, 512, 1100][(seed >> 33) as usize % 4]
    }
}
/// Where two of them differ first.
fn bits_apart(a: &[Frame], b: &[Frame]) -> Option<(usize, Frame, Frame)> {
    let bits = |f: &Frame| f.map(f32::to_bits);
    let i = (0..a.len().min(b.len())).find(|i| bits(&a[*i]) != bits(&b[*i]))?;
    Some((i, a[i], b[i]))
}
#[test]
fn a_song_sounds_the_same_while_a_track_is_live() -> Result<()> {
    let count = sounds_the_same(Rate::FILE, if cfg!(debug_assertions) { 2 } else { 10 })?;
    assert!(cfg!(debug_assertions) || count > 10, "{count}");
    Ok(())
}
#[test]
fn it_sounds_the_same_at_other_rates_as_well() -> Result<()> {
    let seeds = if cfg!(debug_assertions) { 1 } else { 6 };
    for rate in OTHERS {
        let count = sounds_the_same(rate, seeds)?;
        assert!(cfg!(debug_assertions) || count > 4, "{rate:?}: {count}");
    }
    Ok(())
}
/// Frames on both sides of one that a converter looks at, and some more.
const NEAR: usize = 128;
/// Whether the song is over after so many frames of the device.
fn over(s: &Session, chosen: Rate, start: u64, rate: u32, frames: usize) -> bool {
    let long = (chosen.long(s.end()) - chosen.long(start)) as f64;
    (frames + NEAR) as f64 >= long * rate as f64 / chosen.f64()
}
/// Plays so many songs at this rate, on a device that has it and on another
/// one. Returns how often both were the same to the bit.
fn sounds_the_same(chosen: Rate, seeds: u64) -> Result<usize> {
    let mut count = 0;
    for seed in 1..=seeds {
        let mut s = plain(seed)?;
        s.chosen = chosen;
        let other = if chosen.hz() == 44_100 { 48_000 } else { 44_100 };
        let some = seed as usize % s.tracks.len();
        let mut same = false;
        for rate in [chosen.hz(), other] {
            let start = if seed.is_multiple_of(2) { 0 } else { s.end().saturating_sub(20_000) };
            let hear = |roll: Roll| -> Result<Vec<Frame>> {
                let (p, mut out) = Playback::simulated_roll(&s, start, false, rate, None, roll)?;
                let (mut all, mut next) = (vec![], lengths(seed));
                while all.len() < 40_000 && !p.done() {
                    let n = next();
                    out.waits(n);
                    all.extend(out.frames(n));
                }
                assert_eq!(p.meter().1, 0, "seed {seed}: the queue ran dry");
                assert_eq!(out.front().map_or(0, |f| f.missed()), 0, "seed {seed}");
                Ok(all)
            };
            let (mut a, mut b) = (hear(Roll::default())?, hear(live(&[some]))?);
            // Where the song ends the live part goes on, and what sounds in it
            // rings out. By itself a song is silent from there on.
            let sounds = |f: &Frame| *f != [0.; 2];
            let end = a.iter().rposition(sounds).map_or(0, |i| i + 1);
            if bits_apart(&a, &b).is_some() && over(&s, chosen, start, rate, end) {
                // A converter hears a little of what comes after.
                let end = end.saturating_sub(if rate == chosen.hz() { 0 } else { NEAR });
                let most = |all: &[Frame]| all.windows(2).fold(0f32, |m, w| m.max((w[1][0] - w[0][0]).abs()));
                let (song, rest) = (most(&b[..end]), most(&b[end - 1..]));
                assert!(rest <= song.max(carry::FAINT), "seed {seed}: a click of {rest} behind the end, {song} before");
                a.truncate(end);
                b.truncate(end);
            }
            let apart = bits_apart(&a, &b);
            if rate == chosen.hz() {
                same = apart.is_none();
            } else if !same {
                continue;
            }
            count += usize::from(same);
            if apart.is_some() {
                // Voices are not to the bit what was stored of them. Then it is
                // what the same parts give in whole blocks.
                let mut two = Two::new(&s.at_own(), chosen.long(start), false, s.launcher.seed, &[some])?;
                let strands = Desk::plain(&s).strands(rate);
                let (mut own, mut buf) = (vec![], [[0.; 2]; BLOCK]);
                while own.len() < a.len() {
                    match two.block(&mut buf)? {
                        0 => break,
                        n => {
                            strands.fold(&two.live, &mut buf[..n]);
                            own.extend_from_slice(&buf[..n]);
                        }
                    }
                }
                assert_eq!(bits_apart(&own, &b), None, "seed {seed}, track {some}, rate {rate}");
            }
            let n = a.len().min(b.len());
            // Silence may follow.
            assert!(a[n..].iter().chain(&b[n..]).all(|f| *f == [0.; 2]), "seed {seed}");
        }
    }
    Ok(count)
}

/// The song with nothing to be heard of its reverbs, which are all still there and
/// as late. None if there are none.
fn without_rooms(s: &Session) -> Option<Session> {
    use crate::audio::sound::{rounds, Module};
    fn hush(list: &mut [Module]) -> bool {
        let mut any = false;
        for m in list {
            if rounds::roams(m.kind) {
                let at = m.kind.specs().iter().position(|s| s.name == "Mix");
                at.into_iter().for_each(|at| m.params[at] = 0.);
                any |= at.is_some();
            }
            any |= m.chains.iter_mut().map(|c| hush(c)).fold(false, |a, b| a | b);
        }
        any
    }
    let mut s = s.clone();
    let tracks = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let buses = s.routing.buses.iter_mut().map(|b| &mut b.effects);
    let any = tracks.chain(buses).map(|p| hush(&mut p.modules)).fold(false, |a, b| a | b);
    any.then_some(s)
}

#[test]
fn a_song_goes_on_when_more_of_it_gets_live() -> Result<()> {
    let (mut whole, mut softly, mut voiced) = (0, 0, 0);
    for seed in 1..=if cfg!(debug_assertions) { 2 } else { 60 } {
        let s = plain(seed)?;
        let some = seed as usize % s.tracks.len();
        let other = (some + 1) % s.tracks.len();
        // What is live from the beginning, and then after so many frames.
        type Plan = (Vec<usize>, Vec<(usize, Vec<usize>)>);
        let play = |s: &Session, (begin, then): &Plan| -> Result<Vec<Frame>> {
            let hz = s.rate.hz();
            let (p, mut out) = Playback::simulated_roll(s, 0, false, hz, None, live(begin))?;
            let (mut all, mut next) = (vec![], lengths(seed));
            let mut then = then.iter().peekable();
            while all.len() < 50_000 && !p.done() {
                if let Some((_, played)) = then.next_if(|t| t.0 <= all.len()) {
                    // With a full queue it is the same frame each time at
                    // which the song goes over.
                    out.settle();
                    assert!(p.replace_live(s, false, played)?);
                }
                let n = next();
                out.waits(n);
                all.extend(out.frames(n));
            }
            assert_eq!(p.meter().1, 0, "seed {seed}: the queue ran dry");
            assert_eq!(out.front().map_or(0, |f| f.missed()), 0, "seed {seed}");
            Ok(all)
        };
        let hear = |plan: &Plan| play(&s, plan);
        let before = hear(&(vec![], vec![]))?;
        let plans: [Plan; 3] = [
            (vec![], vec![(9_000, vec![some])]),
            (vec![some], vec![(9_000, vec![some])]),
            (vec![], vec![(5_000, vec![some]), (20_000, vec![other])]),
        ];
        for plan in &plans {
            // Some of what these songs hold begins anew in a graph that takes
            // over at such a moment. That says nothing about parts.
            let same = plan.1.iter().map(|t| (t.0, vec![])).collect();
            let plain = hear(&(vec![], same))?;
            if far(&before, &plain) > 1e-3 {
                continue;
            }
            whole += 1;
            let b = hear(plan)?;
            let most = far(&plain, &b);
            // A track that goes over from its stored sound to voices, or from
            // one set of them to the next, fades within a block. The others
            // are as if nothing had been.
            // Where it waits otherwise, that ends softly and is over soon.
            if most >= 5e-3 {
                // All that get live, one after the other.
                let played: Vec<usize> = plan.1.iter().flat_map(|t| t.1.clone()).collect();
                // Voices are not to the bit what was stored of them, and where
                // a wave is steep its edges lie a frame apart. Then the song
                // is another one from its beginning on.
                if far(&before, &hear(&(played.clone(), vec![]))?) >= 5e-3 {
                    voiced += 1;
                    continue;
                }
                assert!(waits_otherwise(&s, &played)?, "seed {seed}, {plan:?}: {most}");
                let end = plain.len().min(b.len());
                let last = end - 8_000..end;
                let mut apart = [most, far(&plain[last.clone()], &b[last.clone()])];
                if let Some(dry) = without_rooms(&s).filter(|_| apart[1] >= 1e-3) {
                    // A room rings on, and holds its older place for as long as
                    // it does. It is as loud as it was, and the rest of the song
                    // is held to the same as ever.
                    let level = |x: &[Frame]| x.iter().flatten().map(|x| x * x).sum::<f32>();
                    let share = level(&b[last.clone()]) / level(&plain[last.clone()]);
                    assert!((0.9..1.1).contains(&share), "seed {seed}, {plan:?}: {share}");
                    let same = plan.1.iter().map(|t| (t.0, vec![])).collect();
                    let (x, y) = (play(&dry, &(vec![], same))?, play(&dry, plan)?);
                    apart = [far(&x, &y), far(&x[last.clone()], &y[last])];
                }
                let [most, rest] = apart;
                assert!(most < 1e-2 && rest < 1e-3, "seed {seed}, {plan:?}: {most}, then {rest}");
                softly += 1;
            }
        }
    }
    println!("{whole} changes leave no trace, but for {softly} that wait otherwise and {voiced} with other voices");
    assert!(cfg!(debug_assertions) || whole > 10 && (softly + voiced) * 10 < whole);
    Ok(())
}

/// A chord that a patch holds is not struck again when its track gets live, nor
/// with an edit after that.
#[test]
fn a_held_chord_goes_on_when_its_track_gets_live() -> Result<()> {
    use crate::audio::modular;
    let notes = vec![(0, 48, 100), (0, 55, 100), (0, 64, 100)];
    let mut t = crate::session::synth(120, notes, crate::session::Voice::Sine, 0)?;
    let mut seq = t.sequence()?.clone();
    seq.notes.iter_mut().for_each(|n| n.len = 4 * crate::session::sequence::PPQ);
    t.lane.sequence = Some(seq);
    let (mut wrong, mut sounding) = (vec![], 0);
    for (i, name) in modular::PRESETS.iter().enumerate() {
        if modular::preset_is_effect(i) || modular::preset_is_notes(i) {
            continue;
        }
        let mut s = session(t.clone());
        s.tracks[0].lane.modular = modular::Patch::preset(i);
        let hear = |then: &[(usize, &[usize])]| -> Result<Vec<Frame>> {
            let (p, mut out) = Playback::simulated_roll(&s, 0, false, s.rate.hz(), None, live(&[]))?;
            let (mut all, mut then) = (vec![], then.iter().peekable());
            while all.len() < 40_000 {
                if let Some((_, played)) = then.next_if(|t| t.0 <= all.len()) {
                    out.settle();
                    assert!(p.replace_live(&s, false, played)?);
                }
                out.waits(BLOCK);
                all.extend(out.frames(BLOCK));
            }
            assert_eq!(p.meter().1, 0, "{name}: the queue ran dry");
            Ok(all)
        };
        let plain = hear(&[])?;
        // A drum is over by now.
        sounding += usize::from(far(&plain[9_000..20_000], &[[0.; 2]; 11_000]) > 1e-2);
        let off = far(&plain, &hear(&[(9_000, &[0]), (20_000, &[])])?);
        if off > 0. {
            wrong.push((name, off));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(sounding > 10, "only {sounding} patches hold a chord");
    Ok(())
}

/// One track that an instrument of the program can play, with no notes.
fn silent(name: &str) -> Result<Session> {
    let mut s = session(track(name, Default::default())?);
    let mut seq = s.tracks[0].sequence()?;
    seq.notes.clear();
    let bank = s.tracks[0].bank.clone();
    s.reinstrument(0, seq, bank)?;
    Ok(s)
}
#[test]
fn a_key_is_heard_one_block_of_the_device_later() -> Result<()> {
    let s = silent("Polysynth")?;
    let id = super::board::number(&s, 0);
    for block in [32usize, 64, 256, 1024] {
        let (p, mut out) = Playback::simulated_roll(&s, 0, false, s.rate.hz(), None, live(&[0]))?;
        let (began, rate) = (Instant::now(), s.rate.f64());
        let moment = |frame: usize| began + Duration::from_secs_f64(frame as f64 / rate);
        let mut all: Vec<f32> = vec![];
        let struck = 20 * block + block / 3;
        for k in 0..60 {
            let at = k * block;
            // The callback comes at the beginning of each block, and the key
            // somewhere within the one before.
            if (at..at + block).contains(&(struck + block)) {
                let on = LiveMidi::On {
                    channel: 0,
                    key: 60,
                    velocity: 100,
                };
                assert!(p.strike(id, on, moment(struck)));
            }
            out.waits(block);
            let mut data = vec![0f32; block * 2];
            let asked = memory::asked();
            out.fill_at(&mut data, moment(at));
            assert_eq!(memory::asked(), asked, "the callback asked for memory");
            all.extend(data.chunks_exact(2).map(|f| f[0]));
        }
        let first = all.iter().position(|x| *x != 0.);
        let first = first.expect("nothing was heard");
        let late = first - struck;
        assert!((block..=block + 8).contains(&late), "{late} frames for {block}");
    }
    Ok(())
}
