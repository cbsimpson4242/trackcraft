// SPDX-License-Identifier: GPL-3.0-or-later
//! Several voices for each note, on every instrument: how many there are,
//! how they leave, and that they are the voices one note would have had.
use super::{voices::still, *};

type Audio = Vec<[f32; 2]>;
fn event(at: u64, id: u64, act: Act) -> Event {
    Event {
        at,
        act,
        channel: 0,
        tag: 0,
        id,
    }
}
fn on(at: u64, id: u64, key: u8) -> Event {
    let act = Act::On {
        key,
        velocity: 100,
        time: at,
        curves: still(),
        carry: Default::default(),
    };
    event(at, id, act)
}
fn off(at: u64, id: u64) -> Event {
    event(at, id, Act::Off)
}
/// An instrument that sounds, with the sound that a sampler needs.
fn patch(kind: Kind, more: &[(&str, f32)]) -> Patch {
    let mut p = Patch::new(kind);
    if kind == Kind::Sampler {
        p.zones = zones::map(&[("a A2".into(), 30_000)]);
    }
    if kind == Kind::Drums {
        p = factory(kind).swap_remove(0);
    }
    p.with(more)
}
fn host(p: &Patch) -> Host {
    let tone: Vec<f32> = (0..60_000)
        .map(|i| ((i / 2) as f32 * 0.03).sin() * 0.4)
        .collect();
    let waves = p.zones.iter().map(|_| Wave::Memory(tone.clone().into()));
    Host::new(Program::new(p, waves.collect(), 7, 120).unwrap())
}
fn play(p: &Patch, events: &[Event], frames: usize) -> Audio {
    let mut host = host(p);
    let mut out = vec![[0f32; 2]; frames];
    let mut next = events.iter().peekable();
    let mut at = 0;
    while at < frames {
        while let Some(e) = next.next_if(|e| e.at <= at as u64) {
            host.event(e);
        }
        let to = next.peek().map_or(frames, |e| e.at as usize);
        let end = (at + 256).min(to).min(frames);
        host.render(&mut out[at..end], None);
        at = end;
    }
    out
}
fn peak(x: &[[f32; 2]]) -> f32 {
    x.iter().flatten().fold(0., |p, v| p.max(v.abs()))
}
fn key_of(kind: Kind) -> u8 {
    match kind {
        Kind::Drums => 36,
        _ => 57,
    }
}
/// One line for each voice: nothing is left to chance, so that every voice of
/// a stack is the same.
fn exact(kind: Kind) -> Patch {
    let mut p = patch(kind, &[]);
    p.set("unison.voices", 1.);
    p
}

#[test]
fn every_instrument_has_the_setting_and_one_voice_unless_told() {
    for kind in Kind::ALL {
        let layout = kind.layout();
        // A kit got more pads behind it.
        let last = match kind {
            Kind::Drums => layout.find("pad65.engine").unwrap() - 1,
            _ => layout.len() - 1,
        };
        assert_eq!(layout.find("stack.voices"), Some(last), "{kind:?}");
        let p = patch(kind, &[]);
        assert_eq!(p.get("stack.voices"), Some(1.));
        assert_eq!(room(&p).1, 1);
        let mut one = host(&p);
        one.event(&on(0, 1, key_of(kind)));
        one.render(&mut [[0.; 2]; 64], None);
        let single = one.sounding();
        assert!(single > 0, "{kind:?} is silent");
        for n in [2usize, 5, 16] {
            let mut many = host(&p.clone().with(&[("stack.voices", n as f32)]));
            many.event(&on(0, 1, key_of(kind)));
            let mut out = vec![[0.; 2]; 4_800];
            many.render(&mut out[..64], None);
            assert_eq!(many.sounding(), single * n, "{kind:?} {n}");
            many.render(&mut out[64..], None);
            assert!(peak(&out) > 0.01 && peak(&out).is_finite(), "{kind:?} {n}");
        }
    }
}

/// Without anything that sets them apart, voices of a stack add up to the
/// one voice as many times.
#[test]
fn a_stack_of_equal_voices_is_one_voice_as_many_times() {
    let events = [
        on(0, 1, 57),
        on(3_000, 2, 64),
        off(9_000, 1),
        off(12_000, 2),
    ];
    let mut seen = 0;
    for kind in [Kind::Polysynth, Kind::Fm, Kind::Wavetable, Kind::Sampler] {
        let p = exact(kind);
        let one = play(&p, &events, 24_000);
        for n in [2., 7., 16.] {
            let all = play(&p.clone().with(&[("stack.voices", n)]), &events, 24_000);
            let far = all.iter().flatten().zip(one.iter().flatten());
            let far = far.map(|(a, b)| (a - b * n).abs()).fold(0., f32::max);
            let loud = peak(&one) * n;
            assert!(far < loud * 1e-4, "{kind:?} {n}: {far} of {loud}");
            seen += 1;
        }
    }
    assert_eq!(seen, 12);
}

/// There are never more voices than the page says, a stack leaves as a whole,
/// and notes that fit are left alone.
#[test]
fn stacks_keep_to_the_limit_and_leave_as_a_whole() {
    for (count, stack, notes) in [
        (1., 16., 1),
        (2., 3., 2),
        (4., 16., 4),
        (8., 16., 4),
        (64., 16., 4),
        (64., 5., 12),
        (64., 1., 64),
        (32., 2., 32),
        (16., 7., 9),
    ] {
        let p = exact(Kind::Polysynth).with(&[
            ("voice.count", count),
            ("stack.voices", stack),
            ("amp_env.release", 100.),
        ]);
        assert_eq!(room(&p), (notes, stack as usize), "{count} {stack}");
        let program = Program::new(&p, vec![], 7, 120).unwrap();
        assert_eq!(program.rules().most() / stack as usize, notes);
        let mut host = host(&p);
        let mut out = [[0f32; 2]; 480];
        let most = notes * stack as usize;
        for i in 0..90u64 {
            host.event(&on(i * 480, i, 20 + i as u8));
            host.render(&mut out, None);
            // Whoever had to leave is silent after ten milliseconds.
            let want = most.min((i as usize + 1) * stack as usize);
            assert_eq!(host.sounding(), want, "{count} {stack}, note {i}");
        }
        host.event(&event(90 * 480, 0, Act::Release));
        for _ in 0..40 {
            host.render(&mut out, None);
        }
        assert_eq!(host.sounding(), 0);
        // Far more at once than there is room for does no harm.
        for i in 0..500 {
            host.event(&on(60_000, 100 + i, (i % 128) as u8));
        }
        host.render(&mut out, None);
        assert!(peak(&out).is_finite() && host.sounding() <= most);
    }
    // A note that was let go makes room before one that is held.
    let p = exact(Kind::Polysynth).with(&[
        ("voice.count", 2.),
        ("stack.voices", 4.),
        ("amp_env.release", 5_000.),
    ]);
    let events = [
        on(0, 1, 45),
        on(100, 2, 57),
        off(5_000, 2),
        on(6_000, 3, 69),
    ];
    let both = [on(0, 1, 45), on(6_000, 3, 69)];
    let (a, b) = (play(&p, &events, 20_000), play(&p, &both, 20_000));
    let far = a[8_000..].iter().zip(&b[8_000..]);
    let far = far.map(|(a, b)| (a[0] - b[0]).abs()).fold(0., f32::max);
    assert!(far < 1e-4, "{far}");
}

/// One note at a time: its whole stack goes on to the next key.
#[test]
fn a_single_note_moves_with_its_whole_stack() {
    for mode in [1., 2.] {
        let p = exact(Kind::Polysynth).with(&[("voice.mode", mode), ("voice.glide", 40.)]);
        let events = [
            on(0, 1, 57),
            on(6_000, 2, 64),
            off(12_000, 2),
            off(18_000, 1),
        ];
        let one = play(&p, &events, 30_000);
        let p = p.with(&[("stack.voices", 6.)]);
        assert_eq!(room(&p), (1, 6));
        let six = play(&p, &events, 30_000);
        let far = six.iter().zip(&one).map(|(a, b)| (a[0] - b[0] * 6.).abs());
        assert!(far.fold(0., f32::max) < 1e-3, "{mode}");
        let mut host = host(&p);
        for (i, e) in events.iter().enumerate().take(3) {
            host.event(e);
            host.render(&mut [[0.; 2]; 480], None);
            assert_eq!(host.sounding(), 6, "{mode} {i}");
        }
    }
}

/// What is played live is what is worked out ahead for an export.
#[test]
fn stacks_are_the_same_live_and_rendered() {
    for kind in Kind::ALL {
        let mut p = patch(kind, &[("stack.voices", 5.)]);
        // Some have to leave, where there is a setting for it.
        p.set("voice.count", 3.);
        p.set("keys.count", 3.);
        let k = key_of(kind);
        let mut events: Vec<_> = (0..14)
            .flat_map(|i| {
                let key = k + (i * 5 % 12) as u8;
                [on(i * 1_700, i, key), off(i * 1_700 + 4_000, i)]
            })
            .collect();
        events.sort_by_key(Event::order);
        let live = play(&p, &events, 48_000);
        let program = host(&p).program;
        let score = Score::new(&program, &events, 48_000);
        let mut out: Audio = vec![];
        score
            .render(&program, (0, 48_000), |x| {
                out.extend_from_slice(x);
                Ok(())
            })
            .unwrap();
        // Live, the program still puts the voices together.
        let mut mixed = live.clone();
        program.finish(&mut mixed);
        let far = mixed[..47_000].iter().zip(&out);
        let far = far.map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()));
        assert!(far.fold(0., f32::max) < 1e-5, "{kind:?}");
        assert!(peak(&live) > 0.01, "{kind:?}");
    }
}

/// What a stack costs, on one processor core.
#[test]
fn stacks_cost_what_their_voices_cost() {
    for kind in [Kind::Polysynth, Kind::Wavetable, Kind::Parts] {
        let mut rates = vec![];
        for (notes, stack) in [(4u64, 1.), (4, 4.), (4, 16.), (64, 1.)] {
            let p = exact(kind).with(&[("voice.count", 64.), ("stack.voices", stack)]);
            let mut best = 0f64;
            for _ in 0..3 {
                let mut host = host(&p);
                for i in 0..notes {
                    host.event(&on(0, i, 36 + (i % 60) as u8));
                }
                let mut out = [[0f32; 2]; 256];
                let start = tests::busy_seconds();
                for _ in 0..188 {
                    host.render(&mut out, None);
                }
                best = best.max(188. * 256. / RATE as f64 / (tests::busy_seconds() - start));
            }
            println!("{kind:?}: {notes} notes of {stack} voices at {best:.1} times realtime");
            rates.push(best);
        }
        if !cfg!(debug_assertions) {
            assert!(rates[2] > 1.5, "{kind:?} {rates:?}");
            // Sixteen voices in each of four notes are sixty-four voices.
            assert!(rates[2] > rates[3] * 0.6, "{kind:?} {rates:?}");
        }
    }
}
