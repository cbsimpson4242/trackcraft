// SPDX-License-Identifier: GPL-3.0-or-later
//! The key of a project in files, edits of time, and note effects.
use super::{
    interchange::{self, Report},
    key::{Key, Spelling, SCALES},
    notefx::{Board, Chain, Device as Effect, Engine, Event, Kind, Plan, Song, Span, FOLLOW},
    stretch::Progress,
    *,
};

fn note(tick: u32, key: u8) -> Note {
    Note {
        tick,
        key,
        len: STEP,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Two bars at 120 BPM with C#, D# and F# on every beat.
fn song(effects: Vec<Effect>) -> Result<Session> {
    let mut q = Sequence::new(120, 2);
    q.notes = (0..8)
        .map(|i| note(i * PPQ, [61, 63, 66][i as usize % 3]))
        .collect();
    q.fx = Chain(effects);
    Ok(Session {
        tracks: vec![sequence_track("Lead".into(), q, Voice::Saw, 0, &[])?],
        ..Session::default()
    })
}
/// The key changes to D Dorian on beat 3, to no key on beat 5, and to a
/// flat-side key on beat 7.
fn keyed(mut s: Session) -> Result<Session> {
    let beat = 24_000;
    s.tonal.set(0, Some(Key::new(0, 0)));
    s.tonal.change(2 * beat, Some(Key::new(2, 4)))?;
    s.tonal.change(4 * beat, None)?;
    let flat = Key {
        spelling: Spelling::Flats,
        ..Key::new(6, 0)
    };
    s.tonal.change(6 * beat, Some(flat))?;
    Ok(s)
}

#[test]
fn projects_without_a_key_keep_their_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (a, b, c) = (
        dir.path().join("a.tcs"),
        dir.path().join("b.tcs"),
        dir.path().join("c.tcs"),
    );
    // As it was before the scale effect had a fourth setting.
    let mut scale = Effect::new(Kind::Scale);
    scale.values.truncate(3);
    let s = song(vec![scale])?;
    s.save(&a, false)?;
    let old = std::fs::read(&a)?;
    let text = String::from_utf8_lossy(&old);
    assert!(!text.contains("tonal") && text.contains("\"values\":[0,0,0]"));
    let read = Session::open(&a)?;
    assert!(read.tonal.is_default());
    read.save(&b, false)?;
    assert!(old == std::fs::read(&b)?);
    // With one, every change of it comes back.
    let s = keyed(s)?;
    s.save(&c, false)?;
    assert_eq!(Session::open(&c)?.tonal, s.tonal);
    Ok(())
}

#[test]
fn the_key_goes_through_other_formats() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let s = keyed(song(vec![])?)?;
    let mut report = Report::default();
    let daw = dir.path().join("a.dawproject");
    interchange::write_dawproject(&s, "Song", &daw, &Progress::default(), &mut report)?;
    assert_eq!(
        interchange::open(&daw, &Progress::default())?.session.tonal,
        s.tonal
    );
    let folder = dir.path().join("folder");
    interchange::write_folder(&s, "Song", &folder, &Progress::default())?;
    assert_eq!(
        interchange::open(&folder, &Progress::default())?
            .session
            .tonal,
        s.tonal
    );

    let mid = dir.path().join("a.mid");
    interchange::write_midi(&s, "Song", &mid, false, &mut report)?;
    let read = |tempo| {
        let split = interchange::Split::default();
        interchange::read_midi(
            &mid,
            &Session::default(),
            tempo,
            split,
            &Progress::default(),
        )
    };
    assert_eq!(read(true)?.tonal, s.tonal);
    // Any other program finds the signatures.
    let data = std::fs::read(&mid)?;
    let found: Vec<(i8, bool)> = midly::Smf::parse(&data)?.tracks[0]
        .iter()
        .filter_map(|e| match e.kind {
            midly::TrackEventKind::Meta(midly::MetaMessage::KeySignature(f, m)) => Some((f, m)),
            _ => None,
        })
        .collect();
    assert_eq!(found, [(0, false), (0, true), (-6, false)]);
    // One sequence by itself says the key it is in.
    let one = dir.path().join("one.mid");
    write_sequence_in(&one, &s.tracks[0].sequence()?, None, s.tonal.at(48_000))?;
    let split = interchange::Split::default();
    let new = Session::default();
    let read = interchange::read_midi(&one, &new, true, split, &Progress::default())?;
    // A signature by itself knows minor, but not which.
    assert_eq!(read.tonal.key, Some(Key::signed(0, true)));
    Ok(())
}
#[test]
fn signatures_of_plain_midi_files_become_keys() -> Result<()> {
    use midly::{
        Format, Header, MetaMessage::*, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind::*,
    };
    let event = |delta: u32, kind| TrackEvent {
        delta: delta.into(),
        kind,
    };
    let on = MidiMessage::NoteOn {
        key: 60.into(),
        vel: 90.into(),
    };
    let off = MidiMessage::NoteOff {
        key: 60.into(),
        vel: 0.into(),
    };
    let midi = |message| Midi {
        channel: 0.into(),
        message,
    };
    let mut file = Smf::new(Header::new(
        Format::SingleTrack,
        Timing::Metrical(96.into()),
    ));
    file.tracks = vec![vec![
        event(0, Meta(KeySignature(-3, true))),
        event(0, midi(on)),
        event(96, midi(off)),
        event(96, Meta(KeySignature(5, false))),
        event(96, midi(on)),
        event(96, midi(off)),
        event(0, Meta(EndOfTrack)),
    ]];
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("plain.mid");
    file.save(&path)?;
    let split = interchange::Split::default();
    let read = interchange::read_midi(
        &path,
        &Session::default(),
        true,
        split,
        &Progress::default(),
    )?;
    assert_eq!(read.tonal.key.unwrap().label(), "C natural minor");
    assert_eq!(read.tonal.marks.len(), 1);
    assert_eq!(read.tonal.marks[0].frame, 48_000);
    assert_eq!(read.tonal.marks[0].key.unwrap().label(), "B major");
    Ok(())
}

#[test]
fn time_that_is_taken_out_or_put_in_moves_the_key_changes() -> Result<()> {
    let s = keyed(song(vec![])?)?;
    let (c, d, g) = (s.tonal.at(0), s.tonal.at(48_000), s.tonal.at(144_000));
    let mut t = s.clone();
    t.delete_range((24_000, 72_000), None)?;
    assert_eq!(
        [0, 24_000, 48_000, 96_000].map(|f| t.tonal.at(f)),
        [c, d, None, g]
    );
    let mut t = s.clone();
    t.insert_range(48_000, 10_000, None)?;
    assert_eq!([57_999, 58_000, 154_000].map(|f| t.tonal.at(f)), [c, d, g]);
    let mut t = s.clone();
    t.duplicate_range((24_000, 72_000), None)?;
    let at = [71_999, 72_000, 96_000, 120_000, 144_000, 192_000].map(|f| t.tonal.at(f));
    assert_eq!(at, [d, c, d, d, None, g]);
    // Edits of chosen tracks leave the key alone.
    let mut t = s.clone();
    t.delete_range((24_000, 72_000), Some(&[0]))?;
    assert_eq!(t.tonal, s.tonal);
    Ok(())
}

/// Keys that are heard, with the frame where each begins.
fn heard(s: &Session, span: Span) -> Vec<(u64, u8)> {
    let plan = Plan::of(s, &s.tracks[0], s.sections().into()).unwrap();
    let mut out = vec![];
    plan.pass(span).advance(u64::MAX / 4, |c| {
        if c.on {
            out.push((c.frame, c.key));
        }
    });
    out
}
#[test]
fn the_scale_effect_follows_the_key_of_the_project() -> Result<()> {
    let span = |at: i64, lap: u64| Span {
        start: 0,
        from: 0,
        to: 192_000,
        cycle: 0,
        straight: false,
        song: Song { at, lap, from: 0 },
        pass: 0,
        spot: Default::default(),
        grid: Default::default(),
    };
    let keys = |v: Vec<(u64, u8)>| v.into_iter().map(|k| k.1).collect::<Vec<_>>();
    // Its own key, up from what does not belong.
    let own = song(vec![Effect::new(Kind::Scale).with(1, 1).with(2, 1)])?;
    assert_eq!(
        keys(heard(&own, span(0, 0))),
        [62, 63, 67, 62, 63, 67, 62, 63]
    );
    let mut s = keyed(own.clone())?;
    assert_eq!(heard(&s, span(0, 0)), heard(&own, span(0, 0)));
    s.tracks[0].lane.sequence.as_mut().unwrap().fx.0[0].values[FOLLOW] = 1;
    // C major, D Dorian, none at all, then G flat major, two beats each.
    let all = heard(&s, span(0, 0));
    assert_eq!(keys(all.clone()), [62, 64, 67, 62, 63, 66, 61, 63]);
    // A clip that begins on beat 5 hears the keys that are there.
    assert_eq!(keys(heard(&s, span(96_000, 0)))[..4], [61, 63, 66, 61]);
    // In a loop of four beats they come round again.
    assert_eq!(
        keys(heard(&s, span(0, 96_000))),
        [62, 64, 67, 62, 64, 67, 62, 64]
    );
    // The printed notes are the ones that are heard.
    let plan = Plan::of(&s, &s.tracks[0], s.sections().into()).unwrap();
    let mut other = s.clone();
    other.tonal.set(0, None);
    assert!(!plan.same(&Plan::of(&other, &other.tracks[0], other.sections().into()).unwrap()));
    // Without a key everything belongs, live as well.
    *s.tonal = Default::default();
    assert_eq!(
        keys(heard(&s, span(0, 0))),
        [61, 63, 66, 61, 63, 66, 61, 63]
    );
    let chain = &s.tracks[0].lane.sequence.as_ref().unwrap().fx;
    let live = |key: Option<Key>| {
        let board = Arc::new(Board::default());
        let mut engine = Engine::new(chain, 0, 120);
        engine.listen(board.clone());
        board.tune(key);
        let input: Vec<_> = (0..12)
            .map(|k| Event::on(0, k, 60 + k as u8, 9, 0))
            .collect();
        let out = engine.run(&input, 1);
        out.iter().map(|e| e.key % 12).collect::<Vec<_>>()
    };
    assert_eq!(live(None), (0..12).collect::<Vec<_>>());
    // D Dorian has no sharps or flats, and all of its notes go to C and up.
    let dorian = live(Some(Key::new(2, 4)));
    assert_eq!(dorian, [0, 2, 2, 4, 4, 5, 7, 7, 9, 9, 11, 11]);
    let new = SCALES.len() as i16 - 1;
    assert!(Chain(vec![Effect::new(Kind::Scale).with(1, new)]).valid());
    Ok(())
}
