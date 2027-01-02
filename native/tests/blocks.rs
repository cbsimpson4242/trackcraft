// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulated device callbacks. No browser, codec process or audio server.
use trackcraft_native::mixer::{BlockMixer, Controls};
use trackcraft_native::project::{Device, Project, Track};
use trackcraft_native::transport::Transport;

fn two_tracks() -> Project {
    let track = |pan| Track {
        name: String::new(),
        volume: 1.0,
        pan,
        mute: false,
        solo: false,
        devices: vec![],
        clips: vec![],
        phase: false,
        mono: false,
        automation: vec![],
        send: 0.0,
    };
    Project {
        name: String::new(),
        bpm: 120.0,
        master: 1.0,
        sources: vec![],
        tracks: vec![track(-1.0), track(1.0)],
        warnings: vec![],
        sample_rate: Some(48000),
        channels: Some(2),
        normalize_lufs: None,
        ceiling_db: None,
        range: None,
    }
}

#[test]
fn seek_and_change_loop_inside_device_blocks() {
    let mut clock = Transport::new(0..20).unwrap();
    let mut mixer = BlockMixer::prepare(&two_tracks(), 48000, 8, &[1, 1], 2, 1.0).unwrap();
    let mut check = |clock: &mut Transport, expected: &[i64]| {
        let out = mixer
            .process_timeline(clock, |track, span, dst| {
                for (sample, frame) in dst.iter_mut().zip(span) {
                    *sample = if track == 0 { frame as f32 } else { -1.0 };
                }
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(out.len(), 2 * expected.len());
        for (frame, &position) in out.chunks_exact(2).zip(expected) {
            assert!((frame[0] - position as f32).abs() < 1e-6);
            assert_eq!(frame[1], -1.0);
        }
    };
    clock.set_loop(Some(3..6)).unwrap();
    check(&mut clock, &[0, 1, 2, 3, 4, 5, 3, 4]);
    assert_eq!(clock.position(), 5);
    assert!(clock.set_loop(Some(5..5)).is_err());
    assert!(clock.seek(21).is_err());
    check(&mut clock, &[5, 3, 4, 5, 3, 4, 5, 3]);
    clock.set_loop(Some(1..3)).unwrap();
    check(&mut clock, &[1, 2, 1, 2, 1, 2, 1, 2]);
    clock.seek(17).unwrap();
    check(&mut clock, &[17, 18, 19]);
    check(&mut clock, &[]);
    clock.seek(4).unwrap();
    check(&mut clock, &[4, 5, 6, 7, 8, 9, 10, 11]);
}

#[test]
fn control_edits_change_samples_and_stems_in_a_moment_without_a_step() {
    let mut mixer = BlockMixer::prepare(&two_tracks(), 48000, 64, &[1, 1], 2, 0.5).unwrap();
    let mut last: Option<[f32; 2]> = None;
    let mut check = |m: &mut BlockMixer, left: f32, right: f32| {
        // The glide takes 240 frames, and no step of it is a click.
        for _ in 0..4 {
            m.input_mut(0).unwrap().fill(0.5);
            m.input_mut(1).unwrap().fill(0.25);
            for frame in m.process().chunks_exact(2) {
                for (c, was) in last.unwrap_or([left, right]).into_iter().enumerate() {
                    assert!((frame[c] - was).abs() < 0.0015);
                }
                last = Some([frame[0], frame[1]]);
            }
        }
        m.input_mut(0).unwrap().fill(0.5);
        m.input_mut(1).unwrap().fill(0.25);
        for frame in m.process().chunks_exact(2) {
            assert!((frame[0] - left).abs() < 1e-6 && (frame[1] - right).abs() < 1e-6);
        }
        for (c, expected) in [left, right].iter().enumerate() {
            let sum = m.stem(0).unwrap()[c] + m.stem(1).unwrap()[c];
            assert!((sum - expected).abs() < 1e-6);
        }
    };
    check(&mut mixer, 0.25, 0.125);
    let mut a = mixer.controls(0).unwrap();
    a.volume = 0.5;
    a.pan = 1.0;
    assert!(mixer.set_controls(0, a));
    check(&mut mixer, 0.0, 0.25);
    a.solo = true;
    assert!(mixer.set_controls(0, a));
    check(&mut mixer, 0.0, 0.125);
    a.mute = true;
    assert!(mixer.set_controls(0, a));
    check(&mut mixer, 0.0, 0.0);
    assert!(!mixer.set_controls(0, Controls { pan: f64::NAN, ..a }));
    assert!(!mixer.set_controls(2, a));
    assert_eq!(mixer.controls(0), Some(a));
    a.solo = false;
    assert!(mixer.set_controls(0, a));
    check(&mut mixer, 0.0, 0.125);
    assert!(mixer.process().iter().all(|&s| s == 0.0));
}

#[test]
fn read_miss_on_second_track_after_wrap_rolls_back_entire_quantum() {
    let mut p = two_tracks();
    p.tracks[0].devices.push(Device {
        kind: "filter".into(),
        enabled: true,
        params: Default::default(),
    });
    let prepare = || BlockMixer::prepare(&p, 48000, 64, &[1, 1], 2, 1.0).unwrap();
    let mut clock = Transport::new(0..100).unwrap();
    clock.set_loop(Some(0..40)).unwrap();
    clock.seek(37).unwrap();
    let mut mixer = prepare();
    let result = mixer.process_timeline(&mut clock, |track, span, dst| {
        dst.fill(1.0);
        if track == 1 && span.start == 0 {
            Err("not ready")
        } else {
            Ok(())
        }
    });
    assert_eq!(result, Err("not ready"));
    assert_eq!(clock.position(), 37);
    for i in 0..2 {
        assert!(mixer.input_mut(i).unwrap().iter().all(|&s| s == 0.0));
    }
    let read = |_: usize, _: std::ops::Range<i64>, dst: &mut [f32]| {
        dst.fill(0.25);
        Ok::<_, ()>(())
    };
    let mut reference = prepare();
    let mut copy = clock.clone();
    assert_eq!(
        mixer.process_timeline(&mut clock, read),
        reference.process_timeline(&mut copy, read)
    );
    assert_eq!(clock.position(), copy.position());
}

#[test]
fn unavailable_muted_media_cannot_stall_an_audible_track() {
    let mut p = two_tracks();
    p.tracks[1].solo = true;
    let mut mixer = BlockMixer::prepare(&p, 48000, 64, &[1, 1], 2, 1.0).unwrap();
    let mut clock = Transport::new(8..100).unwrap();
    assert!(clock.seek(7).is_err());
    assert!(clock.set_loop(Some(0..10)).is_err());
    let output = mixer
        .process_timeline(&mut clock, |index, _, dst| {
            if index == 0 {
                return Err("missing media");
            }
            dst.fill(0.25);
            Ok(())
        })
        .unwrap();
    assert_eq!(clock.position(), 72);
    assert!(output.chunks_exact(2).all(|frame| frame[1] == 0.25));
    assert!(mixer.stem(0).unwrap().iter().all(|&v| v == 0.0));
}

#[test]
fn reject_invalid_layout_and_unknown_active_devices_at_preparation() {
    let mut p = two_tracks();
    assert!(BlockMixer::prepare(&p, 48000, 0, &[1, 1], 2, 1.0).is_err());
    assert!(BlockMixer::prepare(&p, 48000, 64, &[2], 2, 1.0).is_err());
    assert!(BlockMixer::prepare(&p, 48000, 64, &[0, 1], 2, 1.0).is_err());
    p.tracks[1].devices.push(Device {
        kind: "unknown".into(),
        enabled: true,
        params: Default::default(),
    });
    assert!(BlockMixer::prepare(&p, 48000, 64, &[1, 1], 2, 1.0).is_err());
    p.tracks[1].devices[0].enabled = false;
    assert!(BlockMixer::prepare(&p, 48000, 64, &[1, 1], 2, 1.0).is_ok());
}

// Observe just the calling test thread, not the parallel harness. Count both
// allocations and frees: releasing a final buffer on the audio path is work too.
mod heap {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! { static CALLS: Cell<Option<usize>> = const { Cell::new(None) }; }
    #[global_allocator]
    static ALLOCATOR: Counting = Counting;
    struct Counting;

    fn tick() {
        let _ = CALLS.try_with(|c| {
            if let Some(n) = c.get() {
                c.set(Some(n.saturating_add(1)));
            }
        });
    }

    // SAFETY: all requests are forwarded to System with the original pointer
    // and layout. The counter is const-initialized TLS without a destructor.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            tick();
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            tick();
            unsafe { System.dealloc(ptr, layout) }
        }
    }
    pub fn count(f: impl FnOnce()) -> usize {
        CALLS.set(Some(0));
        f();
        CALLS.replace(None).unwrap()
    }
}

#[test]
fn prepared_processing_does_not_touch_rust_heap() {
    let mut p = two_tracks();
    for kind in ["filter", "drive", "delay"] {
        p.tracks[0].devices.push(Device {
            kind: kind.into(),
            enabled: true,
            params: Default::default(),
        });
    }
    p.tracks[1].send = 0.25;
    let mut mixer = BlockMixer::prepare(&p, 48000, 128, &[1, 2], 2, 1.0).unwrap();
    let mut clock = Transport::new(0..500).unwrap();
    let mut a = mixer.controls(0).unwrap();
    let calls = heap::count(|| {
        clock.set_loop(Some(3..190)).unwrap();
        for i in 0..16 {
            a.mute = i % 3 == 0;
            assert!(mixer.set_controls(0, a));
            let out = mixer
                .process_timeline(&mut clock, |_, _, dst| {
                    dst.fill(0.25);
                    Ok::<_, ()>(())
                })
                .unwrap();
            assert!(out.iter().all(|x| x.is_finite()));
        }
    });
    assert_eq!(calls, 0);
}

/// Strips that a host plays by itself, in any order, add up to the same block,
/// over loop points, mutes, solos and the short block at the end.
#[test]
fn strips_played_one_by_one_match_the_whole_mix() {
    let mut p = two_tracks();
    p.tracks.push(p.tracks[0].clone());
    p.tracks[0].send = 0.4;
    p.tracks[2].pan = 0.3;
    p.tracks[2].devices.push(Device {
        kind: "delay".into(),
        enabled: true,
        params: Default::default(),
    });
    let prepare = |gain| BlockMixer::prepare(&p, 48000, 64, &[1, 2, 2], 2, gain).unwrap();
    assert!(prepare(0.5).strips().is_none());
    let (mut whole, mut parts) = (prepare(1.0), prepare(1.0));
    let mut clock = Transport::new(0..1000).unwrap();
    clock.set_loop(Some(100..300)).unwrap();
    let sound = |track: usize, span: std::ops::Range<i64>, dst: &mut [f32]| {
        let step = dst.len() / (span.end - span.start) as usize;
        for (i, x) in dst.iter_mut().enumerate() {
            let at = span.start as usize + i / step;
            *x = ((at * (track + 7) * 31 + i) % 97) as f32 / 97.0 - 0.5;
        }
    };
    let read = |track: usize, span: std::ops::Range<i64>, dst: &mut [f32]| {
        sound(track, span, dst);
        Ok::<_, ()>(())
    };
    for block in 0..40 {
        if block == 12 {
            // On to the end, which comes in the middle of a block.
            clock.set_loop(None).unwrap();
        }
        for (track, mute, solo) in [(0, block % 7 == 3, false), (1, false, block % 5 == 4)] {
            for m in [&mut whole, &mut parts] {
                let c = m.controls(track).unwrap();
                assert!(m.set_controls(track, Controls { mute, solo, ..c }));
            }
        }
        let mut spans = vec![];
        let mut next = clock.clone();
        let mut frames = 0;
        while let Some(span) = next.next_span(64 - frames) {
            frames += (span.end - span.start) as usize;
            spans.push(span);
        }
        let mix = whole.process_timeline(&mut clock, read).unwrap().to_vec();
        assert_eq!(clock.position(), next.position());
        if frames == 0 {
            assert!(mix.is_empty());
            return;
        }
        let solo = parts.soloed();
        for (track, strip) in parts.strips().unwrap().iter_mut().enumerate().rev() {
            let pieces = spans.iter().cloned();
            strip.play(solo, pieces, |_, span, dst| read(track, span, dst)).unwrap();
        }
        parts.played(frames);
        assert_eq!(parts.sum(), mix);
        for track in 0..3 {
            assert_eq!(parts.stem(track), whole.stem(track));
        }
    }
    panic!("the song never ended");
}
