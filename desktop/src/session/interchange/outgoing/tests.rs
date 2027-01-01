// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::session::{
    elastic,
    events::Op,
    key::{Key, Mark},
    notefx::Operators,
    takes::{Pass as Round, Take},
};
use midly::{MetaMessage, MidiMessage, Smf, TrackEventKind};

const PRINT: Shape = Shape {
    printed: true,
    effects: false,
};
const BARE: Shape = Shape {
    printed: false,
    effects: false,
};
const LEN: u64 = 96_000;

/// No two frames are alike, so each says which one it is.
fn ramp(i: u64) -> [f32; 2] {
    [(i + 1) as f32 / 1e6, -((i + 1) as f32) / 2e6]
}
fn audio() -> Session {
    let track = create("Voice".into(), |w| {
        (0..LEN).try_for_each(|i| ramp(i).iter().try_for_each(|x| Ok(w.write_sample(*x)?)))
    });
    Session {
        tracks: vec![track.unwrap()],
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    }
}
fn clip(s: &mut Session) -> &mut Clip {
    &mut s.tracks[0].lane.clips[0]
}
const HERE: Piece = Piece::Clip(0, Place::Clip(0));

/// What leaves a project at another rate is at that rate, printed or not.
#[test]
fn audio_leaves_at_the_rate_of_the_project() {
    let mut s = audio();
    clip(&mut s).offset = 12_000;
    clip(&mut s).len = 24_000;
    for own in Rate::ALL {
        s.run_at(own);
        for shape in [PRINT, BARE] {
            let goods = s.goods(&HERE, shape).unwrap();
            let mut bytes = vec![];
            goods.pour(&mut bytes, &Progress::default()).unwrap();
            assert_eq!(goods.size(), Some(bytes.len() as u64));
            let wav = WavReader::new(io::Cursor::new(bytes)).unwrap();
            assert_eq!(wav.spec().sample_rate, own.hz());
            assert_eq!(u64::from(wav.duration()), own.long(24_000));
            let all: Vec<f32> = wav.into_samples().map(|x| x.unwrap()).collect();
            // The ramp goes on in between, away from the edges of the file.
            for i in [2_000, 9_000, 20_000] {
                let at = own.long(i);
                let want = (12_001. + at as f64 / own.times()) / 1e6;
                let got = f64::from(all[at as usize * 2]);
                assert!((got - want).abs() < 2e-6, "{own:?} {shape:?} {i}: {got} for {want}");
            }
        }
    }
}

/// Pours twice, and reads the audio with a reader that knows nothing of ours.
fn sound(s: &Session, piece: &Piece, shape: Shape) -> Vec<[f32; 2]> {
    let goods = s.goods(piece, shape).unwrap();
    assert_eq!((goods.sort, goods.ending()), (Sort::Sound, "wav"));
    let (mut a, mut b) = (vec![], vec![]);
    let quiet = Progress::default();
    goods.pour(&mut a, &quiet).unwrap();
    goods.pour(&mut b, &quiet).unwrap();
    assert!(a == b, "the same bytes every time");
    let wav = WavReader::new(io::Cursor::new(a)).unwrap();
    let form = wav.spec();
    assert_eq!((form.channels, form.sample_rate), (2, RATE));
    assert_eq!(
        (form.bits_per_sample, form.sample_format),
        (32, SampleFormat::Float)
    );
    assert_eq!(u64::from(wav.duration()), goods.frames());
    let all: Vec<f32> = wav.into_samples().map(|x| x.unwrap()).collect();
    all.as_chunks::<2>().0.to_vec()
}
/// What a clip plays by itself, with silence where it does.
fn heard(s: &Session, clips: &[&Clip], (from, to): (u64, u64)) -> Vec<[f32; 2]> {
    let mut out = vec![0f32; (to - from) as usize * 2];
    let mut media = s.tracks[0].media.reader().unwrap();
    for c in clips {
        let (a, b) = (c.start.max(from), c.end().min(to));
        let part = &mut out[(a - from) as usize * 2..(b - from) as usize * 2];
        let mut scratch = vec![0.; part.len()];
        let at = c.offset + a - c.start;
        c.mix(&mut media, at, part, &mut scratch).unwrap();
    }
    out.as_chunks::<2>().0.to_vec()
}

#[test]
fn a_clip_is_the_part_of_its_file_that_it_shows() -> Result<()> {
    let mut s = audio();
    let c = clip(&mut s);
    (c.start, c.offset, c.len) = (7_000, 12_345, 40_001);
    (c.level.gain, c.level.pan) = (0.5, 0.25);
    c.fade_in = Some((12_345, 20_000));
    c.fade_out = Some((50_000, 52_346));
    let bare = sound(&s, &HERE, BARE);
    assert_eq!(bare.len(), 40_001);
    assert!(bare.iter().zip(12_345..).all(|(x, i)| *x == ramp(i)));
    // Printed it has its fades and its level, to the sample.
    let printed = sound(&s, &HERE, PRINT);
    let c = &s.tracks[0].lane.clips[0];
    assert!(printed == heard(&s, &[c], (7_000, 47_001)));
    assert!(printed[0] != bare[0] && printed != bare);
    // What the track does to it does not count.
    let l = &mut s.tracks[0].lane;
    (l.volume, l.pan, l.mute) = (0.1, 1., true);
    l.chain = vec![Device::new(Fx::Drive)];
    l.clips[0].silent = true;
    assert!(sound(&s, &HERE, PRINT) == printed);
    Ok(())
}
#[test]
fn stretch_is_printed_or_left_out() -> Result<()> {
    let quiet = Progress::default();
    let mut s = audio();
    clip(&mut s).len = 60_000;
    s.elastic(0, 0, elastic::Edit::Length(90_000))?;
    let c = s.tracks[0].lane.clips[0].clone();
    assert_eq!(c.len, 90_000);
    let printed = sound(&s, &HERE, PRINT);
    assert!(printed == heard(&s, &[&c], (0, 90_000)));
    let bare = sound(&s, &HERE, BARE);
    assert_eq!(bare.len(), 60_000);
    assert!(bare.iter().zip(0..).all(|(x, i)| *x == ramp(i)));
    // A part of it shows that part of the recording.
    let c = clip(&mut s);
    (c.offset, c.len) = (c.offset + 30_000, 30_000);
    let bare = sound(&s, &HERE, BARE);
    assert_eq!(bare.len(), 20_000);
    assert!(bare.iter().zip(20_000..).all(|(x, i)| *x == ramp(i)));
    // One that is turned around as well.
    let mut s = audio();
    (clip(&mut s).offset, clip(&mut s).len) = (10_000, 5_000);
    s.edit_events(0, Place::Clip(0), &[], &Op::Open, &quiet)?;
    s.edit_events(
        0,
        Place::Clip(0),
        &[0],
        &Op::Warp(vec![elastic::Edit::Reverse]),
        &quiet,
    )?;
    let bare = sound(&s, &HERE, BARE);
    assert_eq!(bare.len(), 5_000);
    assert!(bare.iter().zip(10_000..).all(|(x, i)| *x == ramp(i)));
    let printed = sound(&s, &HERE, PRINT);
    let c = &s.tracks[0].lane.clips[0];
    assert!(printed == heard(&s, &[c], (c.start, c.end())));
    assert!(printed[2_500][0] > printed[2_600][0]);
    Ok(())
}
#[test]
fn events_leave_as_one_and_as_they_sound() -> Result<()> {
    let quiet = Progress::default();
    let mut s = audio();
    let here = Place::Clip(0);
    clip(&mut s).start = 1_000;
    s.edit_events(0, here, &[], &Op::Open, &quiet)?;
    // Its one event is still a part of the recording.
    assert_eq!(sound(&s, &HERE, BARE).len() as u64, LEN);
    let at = s.tracks[0].lane.clips[0].events().unwrap()[0].start;
    s.edit_events(
        0,
        here,
        &[0],
        &Op::Split(vec![at + 30_000, at + 60_000], None),
        &quiet,
    )?;
    s.edit_events(0, here, &[1], &Op::Gain(0.5), &quiet)?;
    let c = s.tracks[0].lane.clips[0].clone();
    let want = heard(&s, &[&c], (c.start, c.end()));
    // Several can only be printed, whatever was asked for.
    assert!(sound(&s, &HERE, BARE) == want);
    assert!(sound(&s, &HERE, PRINT) == want);
    assert!(
        want[40_000] == [ramp(40_000)[0] * 0.5, ramp(40_000)[1] * 0.5]
            && want[10_000] == ramp(10_000)
    );
    // A clip that only shows the last of them is a part of the recording again.
    let mut last = s.clone();
    let c = clip(&mut last);
    (c.offset, c.len) = (c.offset + 65_000, 20_000);
    let bare = sound(&last, &HERE, BARE);
    assert_eq!(bare.len(), 20_000);
    assert!(bare.iter().zip(65_000..).all(|(x, i)| *x == ramp(i)));
    // What chance does to them is written as it is heard there.
    let ops = Operators {
        repeats: 4,
        ..Operators::default()
    };
    s.edit_events(0, here, &[1], &Op::Act(ops), &quiet)?;
    let spelled = s.spelled(&s.tracks[0]).lane.clips[0].clone();
    let got = sound(&s, &HERE, PRINT);
    assert!(got == heard(&s, &[&spelled], (spelled.start, spelled.end())));
    assert!(got != want);
    Ok(())
}
#[test]
fn a_take_and_a_slot_and_a_slice() -> Result<()> {
    let mut s = audio();
    s.tracks[0].lane.clips = vec![Clip::blank()];
    for x in [0.25f32, 0.5] {
        let from = s.tracks[0].append_audio(9_000, |_, out| {
            out.fill(x);
            Ok(())
        })?;
        let take = Take {
            from: Some(from),
            ..Take::default()
        };
        s.lay_passes(
            0,
            &[Round {
                start: 4_000,
                len: 9_000,
                take,
                over: false,
            }],
        )?;
    }
    for (k, x) in [0.25f32, 0.5].into_iter().enumerate() {
        for shape in [BARE, PRINT] {
            let piece = Piece::Take(0, Place::Clip(0), k);
            assert!(sound(&s, &piece, shape) == vec![[x; 2]; 9_000]);
            let goods = s.goods(&piece, shape)?;
            assert_eq!(goods.name, format!("Take {}", k + 1));
        }
    }
    assert!(s.goods(&Piece::Take(0, Place::Clip(0), 2), PRINT).is_err());
    // A clip of the launcher.
    let mut s = audio();
    let c = Clip {
        offset: 500,
        len: 700,
        ..Clip::default()
    };
    s.tracks[0].lane.slots = Some(vec![None, Some(c)]);
    let got = sound(&s, &Piece::Clip(0, Place::Slot(1)), PRINT);
    assert!(got.len() == 700 && got[0] == ramp(500));
    assert!(s.goods(&Piece::Clip(0, Place::Slot(0)), PRINT).is_err());
    // A slice of a sample.
    let media = s.tracks[0].media.clone();
    s.tracks[0].bank = vec![media];
    let slice = |part| Piece::Slice {
        track: 0,
        sample: 0,
        part,
        name: "Beat 03".into(),
    };
    let got = sound(&s, &slice((123, 4_567)), PRINT);
    assert_eq!(got.len(), 4_567 - 123);
    assert!(got.iter().zip(123..).all(|(x, i)| *x == ramp(i)));
    assert!(s.goods(&slice((LEN, LEN + 5)), PRINT).is_err());
    Ok(())
}
#[test]
fn a_track_and_a_range_are_one_file_with_the_silence_between() -> Result<()> {
    let mut s = audio();
    let one = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..Clip::default()
    };
    let mut off = one(200_000, 0, 5_000);
    off.silent = true;
    s.tracks[0].lane.clips = vec![one(5_000, 100, 1_000), one(9_000, 3_000, 2_000), off];
    let clips = s.tracks[0].lane.clips.clone();
    let all: Vec<&Clip> = clips[..2].iter().collect();
    let got = sound(&s, &Piece::Track(0, Kind::Audio), BARE);
    assert!(got == heard(&s, &all, (5_000, 11_000)));
    assert!(got[1_000..4_000].iter().all(|x| *x == [0.; 2]));
    assert!(got[0] == ramp(100) && got[4_000] == ramp(3_000));
    // Between two frames it is exactly as long as they are apart.
    let got = sound(&s, &Piece::Span(0, (5_500, 20_000), Kind::Audio), BARE);
    assert_eq!(got.len(), 14_500);
    assert!(got == heard(&s, &all, (5_500, 20_000)));
    for span in [(20_000, 30_000), (199_000, 210_000), (5, 5)] {
        assert!(s.goods(&Piece::Span(0, span, Kind::Audio), BARE).is_err(), "{span:?}");
    }
    let stop = Progress::default();
    stop.cancel();
    let goods = s.goods(&Piece::Track(0, Kind::Audio), BARE)?;
    assert!(goods.pour(&mut vec![], &stop).is_err());
    Ok(())
}

// ------------------------------------------------------------------ notes

/// (tick, end, key, velocity) in quarter notes of 960 ticks.
type Plain = (u64, u64, u8, u8);
#[derive(Debug, Default, PartialEq)]
struct Told {
    notes: Vec<Plain>,
    /// Tick and beats a minute, in hundredths.
    tempo: Vec<(u64, u32)>,
    meter: Vec<(u64, u8, u8)>,
    key: Vec<(u64, i8, bool)>,
    end: u64,
}
fn told(s: &Session, piece: &Piece, shape: Shape) -> Told {
    let goods = s.goods(piece, shape).unwrap();
    assert_eq!((goods.sort, goods.ending()), (Sort::Notes, "mid"));
    let mut bytes = vec![];
    goods.pour(&mut bytes, &Progress::default()).unwrap();
    let file = Smf::parse(&bytes).unwrap();
    assert_eq!(file.header.timing, midly::Timing::Metrical(960.into()));
    let mut t = Told::default();
    for track in &file.tracks {
        let (mut at, mut down) = (0, vec![]);
        for e in track {
            at += u64::from(u32::from(e.delta));
            match e.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(x)) => {
                    let bpm = 6e9 / f64::from(u32::from(x));
                    t.tempo.push((at, bpm.round() as u32));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) => {
                    t.meter.push((at, n, 1 << d));
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(k, minor)) => {
                    t.key.push((at, k, minor));
                }
                TrackEventKind::Midi { message, .. } => match message {
                    MidiMessage::NoteOn { key, vel } => {
                        down.push((at, u8::from(key), u8::from(vel)));
                    }
                    MidiMessage::NoteOff { key, .. } => {
                        let i = down.iter().position(|d| d.1 == u8::from(key)).unwrap();
                        let (on, key, vel) = down.remove(i);
                        t.notes.push((on, at, key, vel));
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        assert!(down.is_empty());
        t.end = t.end.max(at);
    }
    t.notes.sort();
    t
}
fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 60 + key % 40,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// A bar has 96 000 frames. A note on every beat, not quite on it, for four bars.
fn keys() -> Result<Session> {
    let mut seq = Sequence::new(120, 4);
    seq.notes = (0..16)
        .map(|k| note(k * PPQ + 7, 48 + k as u8, 201))
        .collect();
    let t = sequence_track("Keys".into(), seq, Voice::Saw, 0, &[])?;
    Ok(Session {
        tracks: vec![t],
        bpm: 120.into(),
        master: 1.,
        ..Session::default()
    })
}
const BAR: u64 = 96_000;
/// The notes of `keys` from one beat to another, in the ticks of a file.
fn want(from: u32, to: u32) -> Vec<Plain> {
    let one = |k: u32| {
        let at = u64::from((k - from) * PPQ + 7) * 2;
        (at, at + 402, 48 + k as u8, 60 + (48 + k as u8) % 40)
    };
    (from..to).map(one).collect()
}

#[test]
fn a_clip_of_notes_is_a_file_with_its_tempo_and_its_key() -> Result<()> {
    for phrases in [false, true] {
        let mut s = keys()?;
        s.tonal.key = Some(Key::signed(2, false));
        s.tonal.marks = vec![
            Mark {
                frame: 5 * BAR,
                key: Some(Key::signed(-3, true)),
            },
            Mark {
                frame: 9 * BAR,
                key: Some(Key::signed(1, false)),
            },
        ];
        if phrases {
            s.use_phrases(0)?;
        }
        let t = told(&s, &HERE, BARE);
        assert_eq!(t.notes, want(0, 16));
        assert_eq!(
            (&t.tempo[..], &t.meter[..]),
            (&[(0, 12_000)][..], &[(0, 4, 4)][..])
        );
        assert_eq!((&t.key[..], t.end), (&[(0, 2, false)][..], 16 * 960));
        // Further on, and only a part of it: it begins with the clip.
        let c = clip(&mut s);
        c.start = 6 * BAR;
        (c.offset, c.len) = (c.offset + BAR, 2 * BAR);
        let t = told(&s, &HERE, BARE);
        assert_eq!(t.notes, want(4, 12), "{phrases}");
        // The key there, and not the one that comes after the clip.
        assert_eq!((&t.key[..], t.end), (&[(0, -3, true)][..], 8 * 960));
        assert_eq!(s.goods(&HERE, BARE)?.track, "Keys");
    }
    Ok(())
}
#[test]
fn notes_stay_on_their_ticks_where_the_tempo_changes() -> Result<()> {
    let mut s = keys()?;
    s.use_phrases(0)?;
    s.retimed(|s| {
        s.timing(Marker {
            frame: 2 * BAR,
            bpm: 90.into(),
            meter: 4,
        })
    })?;
    let t = told(&s, &HERE, BARE);
    assert_eq!(t.notes, want(0, 16));
    assert_eq!(t.tempo, [(0, 12_000), (8 * 960, 9_000)]);
    // Only what is behind the change.
    let mut late = s.clone();
    let c = clip(&mut late);
    let end = c.end();
    (c.start, c.offset, c.len) = (2 * BAR, c.offset + 2 * BAR, end - 2 * BAR);
    let t = told(&late, &HERE, BARE);
    assert_eq!((t.notes, t.tempo), (want(8, 16), vec![(0, 9_000)]));
    // And a curve that rises over two bars, of which the clip has the second.
    let quarter = tempo::QUARTER;
    let point = |beat: u64, bpm: i32, ramp| tempo::Point {
        at: beat * quarter,
        bpm: bpm.into(),
        ramp,
    };
    let four = tempo::Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    let mut s = keys()?;
    s.use_phrases(0)?;
    s.retimed(|s| s.set_tempo_map(&[point(0, 120, true), point(8, 60, false)], &[four]))?;
    let t = told(&s, &HERE, BARE);
    assert_eq!(t.notes, want(0, 16));
    assert!(t.tempo.len() > 10 && t.tempo[0].1 > 11_500);
    assert_eq!(t.tempo.last(), Some(&(8 * 960, 6_000)));
    let from = tempo::frame(&s.sections(), 4.);
    let to = tempo::frame(&s.sections(), 12.);
    let t = told(&s, &Piece::Span(0, (from, to), Kind::Notes), BARE);
    assert_eq!((t.notes, t.end), (want(4, 12), 8 * 960));
    assert!((8_500..9_200).contains(&t.tempo[0].1), "{:?}", t.tempo);
    Ok(())
}
#[test]
fn a_track_and_a_range_of_notes() -> Result<()> {
    let mut s = keys()?;
    s.use_phrases(0)?;
    // The first bar, two bars of rest, and the last bar twice, muted once.
    let c = s.tracks[0].lane.clips[0].clone();
    let part = |start: u64, bar: u64| Clip {
        start: start * BAR,
        offset: c.offset + bar * BAR,
        len: BAR,
        ..c.clone()
    };
    let mut quiet = part(9, 3);
    quiet.silent = true;
    s.tracks[0].lane.clips = vec![part(2, 0), part(5, 3), quiet];
    let later = |all: Vec<Plain>, beats: u64| -> Vec<Plain> {
        let by = beats * 960;
        all.into_iter()
            .map(|(a, b, k, v)| (a + by, b + by, k, v))
            .collect()
    };
    let both = [want(0, 4), later(want(12, 16), 12)].concat();
    let t = told(&s, &Piece::Track(0, Kind::Notes), BARE);
    assert_eq!((t.notes, t.end), (both.clone(), 16 * 960));
    // The range is as long as its ends are apart, with the rests on both sides.
    let t = told(&s, &Piece::Span(0, (BAR, 8 * BAR), Kind::Notes), BARE);
    assert_eq!((t.notes, t.end), (later(both, 4), 28 * 960));
    // It may begin and end inside of clips.
    let half = BAR / 2;
    let t = told(&s, &Piece::Span(0, (2 * BAR + half, 5 * BAR + half), Kind::Notes), BARE);
    assert_eq!(t.notes, [want(2, 4), later(want(12, 14), 10)].concat());
    assert_eq!(t.end, 12 * 960);
    assert!(s.goods(&Piece::Span(0, (0, BAR), Kind::Notes), BARE).is_err());
    // One clip on another hides what is below, also where both are cut.
    s.tracks[0].lane.clips = vec![part(0, 0), {
        let mut c = part(0, 1);
        (c.start, c.offset, c.len) = (half, c.offset + half, half);
        c
    }];
    let t = told(&s, &Piece::Span(0, (0, BAR), Kind::Notes), BARE);
    assert_eq!(t.notes, [want(0, 2), later(want(6, 8), 2)].concat());
    Ok(())
}
#[test]
fn a_take_of_notes_and_what_the_effects_play() -> Result<()> {
    let mut s = keys()?;
    s.tracks[0].lane.clips = vec![Clip::blank()];
    for key in [60, 72] {
        let take = Take {
            notes: vec![note(PPQ, key, 240), note(3 * PPQ + 5, key + 1, 100)],
            ..Take::default()
        };
        s.lay_passes(
            0,
            &[Round {
                start: 2 * BAR,
                len: BAR,
                take,
                over: false,
            }],
        )?;
    }
    for (k, key) in [(0, 60u8), (1, 72)] {
        let t = told(&s, &Piece::Take(0, Place::Clip(0), k), BARE);
        let vel = |k: u8| 60 + k % 40;
        let want = [
            (960, 960 + 480, key, vel(key)),
            (
                6 * PPQ as u64 + 10,
                6 * PPQ as u64 + 210,
                key + 1,
                vel(key + 1),
            ),
        ];
        assert_eq!((&t.notes[..], t.end), (&want[..], 4 * 960), "take {k}");
    }
    // An effect that moves every note up.
    let mut s = keys()?;
    let up = notefx::Device::new(notefx::Kind::Transpose).with(1, 1);
    s.tracks[0].lane.sequence.as_mut().unwrap().fx.0.push(up);
    let shape = Shape {
        effects: true,
        ..BARE
    };
    let (plain, played) = (told(&s, &HERE, BARE), told(&s, &HERE, shape));
    assert_eq!(plain.notes, want(0, 16));
    let raised: Vec<Plain> = want(0, 16)
        .into_iter()
        .map(|n| (n.0, n.1, n.2 + 12, n.3))
        .collect();
    assert_eq!(played.notes, raised);
    Ok(())
}
#[test]
fn a_preset_leaves_as_the_file_that_the_library_reads() -> Result<()> {
    let s = keys()?;
    let clip = preset::content::ClipSound::of(&s, 0, &s.tracks[0].lane.clips[0])?;
    let content = Content::Clip(Box::new(clip));
    let goods = Goods::preset("Riff", &content)?;
    assert_eq!((goods.sort, goods.ending()), (Sort::Preset, "tcpreset"));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcpreset");
    goods.pour(&mut File::create(&path)?, &Progress::default())?;
    let back = Preset::read(&path)?;
    assert_eq!(back.head.about.name, "Riff");
    assert_eq!(back.content()?.0.kind(), content.kind());
    Ok(())
}
#[test]
fn looking_a_piece_up_changes_nothing() -> Result<()> {
    let s = keys()?;
    let (mut a, mut b) = (vec![], vec![]);
    let file = |s: &Session, out: &mut Vec<u8>| -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.tcs");
        s.save(&path, false)?;
        *out = std::fs::read(path)?;
        Ok(())
    };
    file(&s, &mut a)?;
    for piece in [HERE, Piece::Track(0, Kind::Notes), Piece::Span(0, (100, 50_000), Kind::Notes)] {
        s.goods(&piece, PRINT)?;
    }
    file(&s, &mut b)?;
    assert!(a == b);
    Ok(())
}
/// Of a track with both kinds, each clip and each kind leaves as it does from a
/// track of its own.
#[test]
fn both_kinds_of_one_track_leave_as_files_that_fit() -> Result<()> {
    use crate::session::mixed::tests as both;
    let mut s = both::mixed()?;
    s.tracks[0].lane.clips.iter_mut().for_each(|c| c.silent = false);
    let apart = both::song(vec![both::keys()?, both::sounds()?]);
    let poured = |s: &Session, piece: &Piece, shape| -> Result<(Sort, Vec<u8>)> {
        let goods = s.goods(piece, shape)?;
        let mut out = vec![];
        goods.pour(&mut out, &Progress::default())?;
        Ok((goods.sort, out))
    };
    let t = &s.tracks[0];
    let (mut keys, mut sounds) = (0, 0);
    for shape in [PRINT, BARE] {
        for (j, c) in t.lane.clips.iter().enumerate() {
            let other = match t.keys(c) {
                true => 0,
                false => 1,
            };
            let mut twins = apart.tracks[other].lane.clips.iter();
            let k = twins.position(|x| x.start == c.start).unwrap();
            let own = poured(&s, &Piece::Clip(0, Place::Clip(j)), shape)?;
            // A file of notes tells the name of its track.
            let mut twin = apart.clone();
            twin.tracks[other].lane.name.clone_from(&t.lane.name);
            let twin = poured(&twin, &Piece::Clip(other, Place::Clip(k)), shape)?;
            assert_eq!(own.0, twin.0);
            assert!(own.1 == twin.1, "clip {j}");
            match own.0 {
                Sort::Notes => keys += 1,
                _ => sounds += 1,
            }
        }
    }
    assert_eq!((keys, sounds), (4, 4));
    // From the first clip of any kind to the end of the last.
    let from = t.lane.clips.iter().map(|c| c.start).min().unwrap();
    let to = t.lane.clips.iter().map(Clip::end).max().unwrap();
    let audio = s.goods(&Piece::Track(0, Kind::Audio), BARE)?;
    assert_eq!((audio.sort, audio.frames()), (Sort::Sound, to - from));
    let mut twin = apart.clone();
    twin.tracks[0].lane.name.clone_from(&t.lane.name);
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        let span = Piece::Span(i, (from, to), kind);
        let whole = poured(&s, &Piece::Track(0, kind), BARE)?;
        assert!(whole.1 == poured(&twin, &span, BARE)?.1, "{kind:?}");
        // Where nothing of a kind is, there is no file of it.
        let empty = Piece::Span(0, (to, to + 100), kind);
        assert!(s.goods(&empty, BARE).is_err());
    }
    Ok(())
}
