// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools as they are used: every gesture in every editor, with the pointer
//! and with the keys, on plain, repeating and linked clips and on clips with
//! events. Whatever they do is one step that goes back and forth to the byte.
use super::super::{arrange::On, shell_tests::*, *};
use super::{grid, switch, Editor, Held, Part, Tool};
use crate::audio::automation::{self, Owner, Param};
use crate::session::{
    clips::Looping,
    edits::Cut,
    events::Op,
    sequence_track,
    takes::Place,
    tempo::{parts, Meter, Point as Speed},
    Clip as Piece, Note, Sequence, Track,
};
use std::time::Duration;

pub const BEAT: u64 = 24_000;
pub const BAR: u64 = 96_000;
/// Tracks of the song below.
pub const KEYS: usize = 0;
pub const BASS: usize = 1;
pub const SOUND: usize = 2;
pub const HITS: usize = 3;

pub fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Two tracks of notes, one of sound and one of sound with an event on every
/// beat. Notes on every beat: a bar at the first and third bar, and one below.
pub fn song() -> Result<Session> {
    let empty = |name: &str| -> Result<Track> {
        let mut t = sequence_track(name.into(), Sequence::new(120, 1), Voice::Saw, 0, &[])?;
        t.lane.clips = vec![Piece::blank()];
        Ok(t)
    };
    let sound = |name: &str| {
        session::create(name.into(), |w| {
            for k in 0..2 * BAR {
                let x = (k as f32 * 0.02).sin() * 0.2 * (1. - (k % BEAT) as f32 / BEAT as f32);
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })
    };
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    s.tracks = vec![
        empty("Keys")?,
        empty("Bass")?,
        sound("Sound")?,
        sound("Hits")?,
    ];
    let beats = |all: &[u8]| -> Vec<Note> {
        let all = (0..).zip(all);
        all.map(|(k, key)| note(k * session::PPQ, *key, 480))
            .collect()
    };
    s.lay_notes(KEYS, 0, BAR, beats(&[60, 62, 64, 65]))?;
    s.lay_notes(KEYS, 2 * BAR, 3 * BAR, beats(&[72, 74]))?;
    s.lay_notes(BASS, 0, BAR, beats(&[36, 38, 40]))?;
    let cut = Op::Slice(Cut::Grid(1.), None);
    s.edit_events(HITS, Place::Clip(0), &[0], &cut, &Default::default())?;
    Ok(s)
}
/// That song with eight bars in view, and the arrangement has the keys.
pub fn studio() -> Result<Studio> {
    let mut a = Studio::from_session(song()?, "Tools".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    Ok(a)
}
pub fn bytes(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    Ok(std::fs::read(path)?)
}
/// Where clips lie on a track.
pub fn spans(a: &Studio, i: usize) -> Vec<(u64, u64)> {
    let clips = a.now.session.tracks[i].lane.clips.iter();
    let real = clips.filter(|c| !c.is_blank());
    let mut all: Vec<_> = real.map(|c| (c.start, c.end())).collect();
    all.sort_unstable();
    all
}
/// Beats and keys as they are heard.
pub fn heard(a: &Studio, i: usize) -> Vec<(f64, u8)> {
    let all = a.now.session.tracks[i].notes_between((0, session::MAX_FRAMES));
    let beat = |x: u64| (x as f64 / BEAT as f64 * 1000.).round() / 1000.;
    let mut all: Vec<_> = all
        .iter()
        .map(|(_, x)| (beat(x.start), x.note.key))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all
}
/// Let work in the background finish, and draw.
pub fn settle(a: &mut Studio) {
    for _ in 0..30_000 {
        a.tick().unwrap();
        if !a.wave_active() && !a.events_active() && a.bounce.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    see(a);
}
/// Something that is one step, which goes back and forth to the byte.
pub fn once(a: &mut Studio, what: &str, f: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    see(a);
    let (before, count) = (bytes(&a.now.session)?, steps(a));
    f(a).with_context(|| what.to_string())?;
    hold(a, "");
    settle(a);
    ensure!(
        steps(a) == count + 1,
        "{what} is {} steps: {}",
        steps(a) - count,
        a.status
    );
    let after = bytes(&a.now.session)?;
    ensure!(after != before, "{what} changed nothing: {}", a.status);
    a.action(Undo)?;
    settle(a);
    ensure!(bytes(&a.now.session)? == before, "{what} is not undone");
    a.action(Redo)?;
    settle(a);
    ensure!(bytes(&a.now.session)? == after, "{what} is not redone");
    Ok(())
}
/// Something that changes no project at all.
pub fn nothing(
    a: &mut Studio,
    what: &str,
    f: impl FnOnce(&mut Studio) -> Result<()>,
) -> Result<()> {
    see(a);
    let (before, count) = (bytes(&a.now.session)?, steps(a));
    f(a).with_context(|| what.to_string())?;
    hold(a, "");
    settle(a);
    ensure!(steps(a) == count, "{what} is a step: {}", a.status);
    ensure!(bytes(&a.now.session)? == before, "{what} changed something");
    Ok(())
}
pub fn drawn(a: &mut Studio, held: &str, from: (u64, usize), to: (u64, usize)) -> Result<()> {
    let (p, q) = (at(a, from.0, from.1), at(a, to.0, to.1));
    hold(a, held);
    drag(a, p, q)
}
pub fn tap(a: &mut Studio, held: &str, frame: u64, row: usize) -> Result<()> {
    let p = at(a, frame, row);
    hold(a, held);
    a.press(p.0, p.1)?;
    a.release()
}

// ----------------------------------------------------------- the choice

#[test]
fn modifiers_choose_another_tool_for_one_gesture() {
    use Tool::*;
    let held = |s: &str| Held {
        shift: s.contains("Shift"),
        ctrl: s.contains("Ctrl"),
        alt: s.contains("Alt"),
    };
    // Rows: the tool in hand. Columns: nothing, Shift, Ctrl, Alt, Ctrl+Alt.
    let columns = ["", "Shift", "Ctrl", "Alt", "Ctrl+Alt"];
    let first = |t| (t, false);
    let second = |t| (t, true);
    let common = [
        (
            Time,
            [
                first(Time),
                first(Time),
                first(Pointer),
                second(Time),
                first(Knife),
            ],
        ),
        (
            Knife,
            [
                first(Knife),
                first(Knife),
                first(Pointer),
                second(Knife),
                first(Eraser),
            ],
        ),
        (
            Eraser,
            [
                first(Eraser),
                first(Eraser),
                first(Pointer),
                second(Eraser),
                first(Knife),
            ],
        ),
    ];
    let listen = [
        first(Audition),
        first(Audition),
        first(Pointer),
        second(Audition),
        first(Knife),
    ];
    let spray = [
        first(Spray),
        first(Spray),
        first(Pointer),
        first(Eraser),
        first(Knife),
    ];
    let pencil = [
        first(Pencil),
        first(Pencil),
        first(Pointer),
        first(Eraser),
        first(Knife),
    ];
    let usual = [first(Pointer); 5];
    for editor in [Editor::Arrange, Editor::Notes, Editor::Audio, Editor::Curve] {
        let mut all = common.to_vec();
        match editor {
            Editor::Arrange => {
                let mut own = usual;
                own[3] = first(Time);
                all.extend([(Pointer, own), (Pencil, pencil)]);
            }
            Editor::Notes => {
                let (mut own, mut draw) = (usual, [first(Pencil); 5]);
                (own[4], draw[4]) = (first(Knife), first(Knife));
                all.extend([(Pointer, own), (Pencil, draw)]);
            }
            _ => all.extend([(Pointer, usual), (Pencil, pencil)]),
        }
        all.extend([(Audition, listen), (Spray, spray)]);
        all.retain(|(tool, _)| Tool::of(editor).contains(tool));
        for (tool, want) in all {
            for (keys, want) in columns.iter().zip(want) {
                assert_eq!(
                    switch(editor, tool, held(keys)),
                    want,
                    "{editor:?} {tool:?} {keys}"
                );
            }
        }
    }
}

#[test]
fn every_editor_keeps_its_own_tool() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "7")?;
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Knife));
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    see(&mut a);
    assert_eq!(a.tool_editor(), Editor::Notes);
    let before = a.tool_of(Editor::Notes);
    assert_ne!(before, Some(Tool::Knife));
    for (k, tool) in ["4", "5", "6", "7", "8"].iter().zip(Tool::ALL) {
        key(&mut a, k)?;
        assert_eq!(a.tool_of(Editor::Notes), Some(tool), "{k}");
        assert!(a.status.starts_with(tool.name()), "{}", a.status);
    }
    a.action(Select(SOUND))?;
    a.arrange.focus = false;
    see(&mut a);
    assert_eq!(a.tool_editor(), Editor::Audio);
    key(&mut a, "6")?;
    a.action(Tab(Tab::Tools(10)))?;
    a.arrange.focus = false;
    see(&mut a);
    assert_eq!(a.tool_editor(), Editor::Curve);
    key(&mut a, "5")?;
    let all = [Editor::Arrange, Editor::Notes, Editor::Audio, Editor::Curve];
    let own = all.map(|e| a.tool_of(e).unwrap());
    assert_eq!(own, [Tool::Knife, Tool::Eraser, Tool::Pencil, Tool::Time]);
    // They stay when another project comes on show, and none is saved.
    a.action(New)?;
    see(&mut a);
    assert_eq!(
        all.map(|e| a.tool_of(e)),
        [
            Some(Tool::Knife),
            a.tool_of(Editor::Notes),
            Some(Tool::Pencil),
            Some(Tool::Time)
        ]
    );
    // The bar over the arrangement does the same.
    click(
        &mut a,
        Action::Hand(Part::Pick(Editor::Arrange, Tool::Pointer)),
    )?;
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Pointer));
    Ok(())
}

// ------------------------------------------------------- the arrangement

#[test]
fn the_knife_splits_what_it_touches() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "7")?;
    let sound = heard(&a, KEYS);
    // A little beside the line, which the grid puts right.
    once(&mut a, "a click", |a| tap(a, "", BEAT * 2 + 1_500, KEYS))?;
    assert_eq!(
        spans(&a, KEYS),
        [(0, 2 * BEAT), (2 * BEAT, BAR), (2 * BAR, 3 * BAR)]
    );
    assert_eq!(heard(&a, KEYS), sound);
    assert_eq!(spans(&a, BASS), [(0, BAR)]);
    // Down over three tracks. Everything on the way is cut where it ends.
    once(&mut a, "a drag over tracks", |a| {
        drawn(a, "", (BEAT, KEYS), (3 * BEAT, SOUND))
    })?;
    assert_eq!(
        spans(&a, KEYS)[1..3],
        [(2 * BEAT, 3 * BEAT), (3 * BEAT, BAR)]
    );
    assert_eq!(spans(&a, BASS), [(0, 3 * BEAT), (3 * BEAT, BAR)]);
    assert_eq!(spans(&a, SOUND), [(0, 3 * BEAT), (3 * BEAT, 2 * BAR)]);
    assert_eq!(spans(&a, HITS), [(0, 2 * BAR)]);
    assert_eq!(heard(&a, KEYS), sound);
    // Without the grid it goes where the pointer is.
    once(&mut a, "a click beside the grid", |a| {
        tap(a, "Shift", BAR + 9_000, HITS)
    })?;
    let cut = spans(&a, HITS)[0].1;
    assert!(cut.abs_diff(BAR + 9_000) < 800, "{cut}");
    // Clips on a place that none lies over are left alone, and it says so.
    let e = tap(&mut a, "", BAR + BEAT, KEYS).unwrap_err();
    assert!(e.to_string().contains("Nothing to split"), "{e}");
    Ok(())
}

#[test]
fn the_knife_cuts_at_every_grid_line_of_a_range() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "7")?;
    a.hands.snap.value = 4;
    let (before, sound) = (heard(&a, KEYS), render(&a.now.session)?);
    once(&mut a, "cuts at lines", |a| {
        drawn(a, "Alt", (BEAT, KEYS), (3 * BEAT, BASS))
    })?;
    let want = [
        (0, BEAT),
        (BEAT, 2 * BEAT),
        (2 * BEAT, 3 * BEAT),
        (3 * BEAT, BAR),
    ];
    assert_eq!(spans(&a, KEYS)[..4], want);
    assert_eq!(spans(&a, BASS), want);
    assert_eq!(spans(&a, SOUND).len(), 1);
    assert_eq!(heard(&a, KEYS), before);
    near(&render(&a.now.session)?, &sound, 2e-3);
    // The same from the keys, over the marked time, as triplets.
    a.hands.snap.division = 1;
    a.arrange.range = Some((0, BEAT));
    (a.arrange.on, a.arrange.lanes) = (On::Time, Some(vec![SOUND, HITS]));
    once(&mut a, "keys", |a| key(a, "Shift+9"))?;
    for i in [SOUND, HITS] {
        assert_eq!(spans(&a, i), [(0, 16_000), (16_000, 2 * BAR)]);
    }
    Ok(())
}

#[test]
fn the_eraser_takes_what_it_touches_or_only_a_part() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "8")?;
    once(&mut a, "a click", |a| tap(a, "", BEAT, BASS))?;
    assert_eq!(spans(&a, BASS), []);
    // Straight over three rows with one long step of the pointer.
    once(&mut a, "a drag", |a| {
        let (p, q) = (at(a, BEAT, KEYS), at(a, BEAT, HITS));
        a.press(p.0, p.1)?;
        a.motion(q.0, q.1);
        assert_eq!(
            a.lanes_shown().unwrap().hit,
            [(KEYS, 0), (SOUND, 0), (HITS, 0)]
        );
        a.release()
    })?;
    assert_eq!(spans(&a, KEYS), [(2 * BAR, 3 * BAR)]);
    assert_eq!((spans(&a, SOUND), spans(&a, HITS)), (vec![], vec![]));
    a.action(Undo)?;
    // Only the part that is dragged over, on the tracks it goes over.
    once(&mut a, "a part", |a| {
        drawn(a, "Alt", (BEAT, SOUND), (2 * BEAT, HITS))
    })?;
    for i in [SOUND, HITS] {
        assert_eq!(spans(&a, i), [(0, BEAT), (2 * BEAT, 2 * BAR)]);
    }
    assert_eq!(spans(&a, KEYS).len(), 2);
    // A click takes one step of the grid.
    once(&mut a, "a step", |a| tap(a, "Alt", 2 * BAR + 6_000, KEYS))?;
    assert_eq!(
        spans(&a, KEYS),
        [
            (0, BAR),
            (2 * BAR, 2 * BAR + 6_000),
            (2 * BAR + 12_000, 3 * BAR)
        ]
    );
    nothing(&mut a, "empty ground", |a| tap(a, "", 6 * BAR, KEYS))?;
    Ok(())
}

#[test]
fn the_pencil_draws_clips_and_fades() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "6")?;
    once(&mut a, "a clip", |a| {
        drawn(a, "", (4 * BAR, KEYS), (5 * BAR + 2 * BEAT, KEYS))
    })?;
    assert_eq!(spans(&a, KEYS)[2], (4 * BAR, 5 * BAR + 2 * BEAT));
    assert!(a.now.session.tracks[KEYS]
        .lane
        .clips
        .iter()
        .all(|c| c.is_blank() || c.notes.is_some()));
    // On sound it draws a fade, in from the nearer end.
    once(&mut a, "a fade in", |a| {
        drawn(a, "", (BEAT, SOUND), (2 * BEAT, SOUND))
    })?;
    let c = |a: &Studio| a.now.session.tracks[SOUND].lane.clips[0].clone();
    assert_eq!((c(&a).fade_in, c(&a).fade_out), (Some((0, 2 * BEAT)), None));
    once(&mut a, "a fade out", |a| {
        drawn(a, "", (2 * BAR - BEAT, SOUND), (BAR + 2 * BEAT, SOUND))
    })?;
    assert_eq!(c(&a).fade_in, Some((0, 2 * BEAT)));
    assert_eq!(c(&a).fade_out, Some((BAR + 2 * BEAT, 2 * BAR)));
    // Alt erases for once, and the pencil stays in hand.
    once(&mut a, "Alt", |a| tap(a, "Alt", 4 * BAR + BEAT, KEYS))?;
    assert_eq!(spans(&a, KEYS).len(), 2);
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Pencil));
    // A click on a clip only selects it.
    nothing(&mut a, "a click", |a| tap(a, "", BEAT, BASS))?;
    assert_eq!(a.picked(), [(BASS, 0)]);
    Ok(())
}

#[test]
fn time_is_marked_over_the_tracks_it_is_dragged_over() -> Result<()> {
    let mut a = studio()?;
    key(&mut a, "5")?;
    nothing(&mut a, "marking", |a| {
        drawn(a, "", (BEAT, KEYS), (3 * BEAT + 800, BASS))
    })?;
    assert_eq!(
        (a.arrange.range, a.arrange.on),
        (Some((BEAT, 3 * BEAT)), On::Time)
    );
    assert_eq!(a.arrange.lanes, Some(vec![KEYS, BASS]));
    // Shift moves the nearer end.
    nothing(&mut a, "extending", |a| tap(a, "Shift", BAR + BEAT, BASS))?;
    assert_eq!(a.arrange.range, Some((BEAT, BAR + BEAT)));
    nothing(&mut a, "from the left", |a| {
        drawn(a, "Shift", (2 * BEAT, BASS), (6_000, BASS))
    })?;
    assert_eq!(a.arrange.range, Some((6_000, BAR + BEAT)));
    nothing(&mut a, "all tracks", |a| {
        drawn(a, "Alt", (0, SOUND), (BAR, SOUND))
    })?;
    assert_eq!(
        (a.arrange.range, a.arrange.lanes.clone()),
        (Some((0, BAR)), None)
    );
    // A click goes there and marks nothing.
    nothing(&mut a, "a click", |a| tap(a, "", 5 * BEAT, BASS))?;
    assert_eq!(
        (a.arrange.range, a.cursor, a.now.track),
        (None, 5 * BEAT, BASS)
    );
    // With the pointer in hand, Alt is this tool.
    key(&mut a, "4")?;
    nothing(&mut a, "Alt", |a| {
        drawn(a, "Alt", (BEAT, SOUND), (2 * BEAT, HITS))
    })?;
    assert_eq!(a.arrange.range, Some((BEAT, 2 * BEAT)));
    assert_eq!(a.arrange.lanes, Some(vec![SOUND, HITS]));
    // Edges hold a range that is marked, whether or not they hold clips.
    key(&mut a, "5")?;
    once(&mut a, "a loose edge", |a| {
        a.arrange_change("Trim", |s| s.resize_clips(&[(BASS, 0)], false, -1_300))
    })?;
    nothing(&mut a, "to the edge", |a| {
        drawn(a, "", (0, BASS), (BAR - 1_500, BASS))
    })?;
    assert_eq!(a.arrange.range, Some((0, BAR - 1_300)));
    Ok(())
}

#[test]
fn clips_that_repeat_or_are_linked_keep_their_rules() -> Result<()> {
    let mut a = studio()?;
    // One bar that goes on for three, and a copy that is linked to it.
    a.arrange_change("Loop", |s| {
        s.delete_clips(&[(KEYS, 1)])?;
        s.loop_clips(&[(KEYS, 0)], Looping::Shown)?;
        s.resize_clips(&[(KEYS, 0)], false, 2 * BAR as i64)
    })?;
    assert_eq!(
        (spans(&a, KEYS), heard(&a, KEYS).len()),
        (vec![(0, 3 * BAR)], 12)
    );
    let sound = heard(&a, KEYS);
    key(&mut a, "7")?;
    once(&mut a, "a cut in the second round", |a| {
        tap(a, "", BAR + 2 * BEAT, KEYS)
    })?;
    assert_eq!(
        spans(&a, KEYS),
        [(0, BAR + 2 * BEAT), (BAR + 2 * BEAT, 3 * BAR)]
    );
    assert_eq!(heard(&a, KEYS), sound);
    key(&mut a, "8")?;
    once(&mut a, "a part of the third", |a| {
        drawn(a, "Alt", (2 * BAR, KEYS), (2 * BAR + 2 * BEAT, KEYS))
    })?;
    let left: Vec<_> = sound
        .iter()
        .filter(|n| !(8. ..10.).contains(&n.0))
        .copied()
        .collect();
    assert_eq!(heard(&a, KEYS), left);
    // A cut in one of two linked clips leaves the other as it was, and both
    // still share what they play.
    let mut a = studio()?;
    a.pick_clips(vec![(BASS, 0)]);
    key(&mut a, "Ctrl+Alt+D")?;
    let phrases = |a: &Studio| -> Vec<u32> {
        let clips = a.now.session.tracks[BASS].lane.clips.iter();
        clips
            .filter_map(|c| c.notes.as_ref().map(|n| n.phrase))
            .collect()
    };
    assert_eq!((spans(&a, BASS).len(), phrases(&a)[0]), (2, phrases(&a)[1]));
    let sound = heard(&a, BASS);
    key(&mut a, "7")?;
    once(&mut a, "a cut in a linked clip", |a| {
        tap(a, "", 2 * BEAT, BASS)
    })?;
    assert_eq!(spans(&a, BASS)[2], (BAR, 2 * BAR));
    assert_eq!(heard(&a, BASS), sound);
    key(&mut a, "8")?;
    once(&mut a, "a part of a linked clip", |a| {
        drawn(a, "Alt", (0, BASS), (BEAT, BASS))
    })?;
    assert_eq!(heard(&a, BASS), sound[1..]);
    Ok(())
}

#[test]
fn escape_puts_everything_back() -> Result<()> {
    for (k, held) in [("7", ""), ("7", "Alt"), ("8", ""), ("8", "Alt"), ("6", "")] {
        let mut a = studio()?;
        key(&mut a, k)?;
        nothing(&mut a, k, |a| {
            let (p, q) = (at(a, BEAT, SOUND), at(a, 3 * BEAT, SOUND));
            hold(a, held);
            a.press(p.0, p.1)?;
            a.motion(q.0, q.1);
            key(a, "Esc")?;
            assert!(a.status.starts_with("Cancelled"), "{k}: {}", a.status);
            a.motion(p.0, p.1);
            a.release()
        })?;
    }
    Ok(())
}

#[test]
fn keys_do_all_that_the_pointer_does_in_the_arrangement() -> Result<()> {
    let mut a = studio()?;
    let go = |a: &mut Studio, track: usize, frame: u64| -> Result<()> {
        a.action(Select(track))?;
        (a.cursor, a.arrange.focus) = (frame, true);
        a.arrange.on = On::Tracks;
        a.arrange.range = None;
        see(a);
        Ok(())
    };
    go(&mut a, KEYS, 2 * BEAT)?;
    key(&mut a, "7")?;
    once(&mut a, "knife", |a| key(a, "9"))?;
    assert_eq!(spans(&a, KEYS).len(), 3);
    key(&mut a, "8")?;
    go(&mut a, KEYS, 3 * BEAT)?;
    once(&mut a, "eraser", |a| key(a, "9"))?;
    assert_eq!(spans(&a, KEYS), [(0, 2 * BEAT), (2 * BAR, 3 * BAR)]);
    go(&mut a, SOUND, BEAT)?;
    once(&mut a, "a step", |a| key(a, "Shift+9"))?;
    assert_eq!(spans(&a, SOUND), [(0, BEAT), (BEAT + 6_000, 2 * BAR)]);
    // The first use marks where time begins, and the second one where it ends.
    key(&mut a, "5")?;
    go(&mut a, BASS, BEAT)?;
    key(&mut a, "9")?;
    a.cursor = 3 * BEAT;
    key(&mut a, "9")?;
    assert_eq!(
        (a.arrange.range, a.arrange.lanes.clone()),
        (Some((BEAT, 3 * BEAT)), Some(vec![BASS]))
    );
    key(&mut a, "4")?;
    go(&mut a, HITS, BEAT)?;
    key(&mut a, "9")?;
    assert_eq!(a.picked(), [(HITS, 0)]);
    key(&mut a, "6")?;
    go(&mut a, HITS, BEAT)?;
    once(&mut a, "a fade", |a| key(a, "9"))?;
    let (from, to) = a.now.session.tracks[HITS].lane.clips[0].fade_in.unwrap();
    assert_eq!(to - from, BEAT);
    go(&mut a, BASS, 5 * BAR)?;
    once(&mut a, "a clip", |a| key(a, "9"))?;
    assert_eq!(spans(&a, BASS)[1].0, 5 * BAR);
    Ok(())
}

// ------------------------------------------------------------ snapping

#[test]
fn things_land_where_the_grid_says() -> Result<()> {
    let mut a = studio()?;
    let x = 37_000.;
    let names = ["Bar", "1/1", "1/2", "1/4", "1/8", "1/16", "1/32", "1/64"];
    let want = [0, 0, 48_000, 48_000, 36_000, 36_000, 36_000, 37_500];
    for (k, (name, want)) in names.iter().zip(want).enumerate() {
        a.hands.snap.value = k + 1;
        assert_eq!((a.snap_name().as_str(), a.grid(x)), (*name, want));
    }
    a.hands.snap.value = 5;
    for (division, name, want) in [
        (1, "1/8 T", 40_000),
        (2, "1/8 D", 36_000),
        (3, "1/8 Q", 38_400),
    ] {
        a.hands.snap.division = division;
        assert_eq!((a.snap_name().as_str(), a.grid(x)), (name, want));
    }
    // One that follows the zoom leaves room between its lines.
    a.hands.snap = grid::Snap {
        value: 0,
        ..Default::default()
    };
    let mut last = f64::INFINITY;
    for bars in [64, 16, 4, 1] {
        a.span = bars * BAR;
        let beats = a.snap_beats(0);
        assert!(beats < last, "{bars} bars: {beats}");
        last = beats;
    }
    assert!(a.snap_name().starts_with("Auto 1/"), "{}", a.snap_name());
    // Off is off, and what the keys do shows in all editors.
    a.snap = false;
    assert_eq!(a.grid(x), 37_000);
    a.snap = true;
    a.hands.snap = Default::default();
    see(&mut a);
    key(&mut a, "Alt+Shift+9")?;
    see(&mut a);
    assert_eq!((a.snap_name().as_str(), a.midi.roll.grid), ("1/16 T", 80));
    assert!((a.wave.grid_beats() - 1. / 6.).abs() < 1e-9 && a.wave.grid_name() == "1/16 T");
    key(&mut a, "Alt+Shift+7")?;
    see(&mut a);
    assert_eq!((a.snap_name().as_str(), a.midi.roll.grid), ("1/8 T", 160));
    key(&mut a, "Alt+Shift+8")?;
    assert_eq!(a.snap_name(), "1/16 T");
    Ok(())
}

#[test]
fn the_grid_follows_a_ramp_and_a_change_of_meter() -> Result<()> {
    let mut a = studio()?;
    let speed = |beat: f64, bpm: f64, ramp| Speed {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    let points = [
        speed(0., 120., false),
        speed(4., 120., true),
        speed(8., 60., false),
    ];
    let s = &mut a.now.session;
    s.set_tempo_map(&points, &[meter(0., 4, 4), meter(8., 3, 8)])?;
    let map = s.sections();
    let place = |b: f64| tempo::frame(&map, b);
    a.hands.snap.value = 5;
    // Eighths in the ramp, and bars of three eighths after it.
    assert_eq!(a.grid(place(5.6) as f64), place(5.5));
    a.hands.snap.division = 1;
    assert_eq!(a.grid(place(5.6) as f64), place(5. + 2. / 3.));
    a.hands.snap = grid::Snap {
        value: 1,
        ..Default::default()
    };
    assert_eq!(a.grid(place(10.) as f64), place(9.5));
    // A step from beside the grid keeps its beats, not its frames.
    a.hands.snap = grid::Snap {
        value: 4,
        relative: true,
        ..Default::default()
    };
    let from = place(4.) + 900;
    let off = tempo::beat(&map, from as f64) - 4.;
    let to = a.snap_from(from, place(6.2) as f64);
    assert_eq!(to, place(6. + off));
    assert!(to - place(6.) > 900, "slower there, so longer");
    Ok(())
}

#[test]
fn edges_markers_and_the_playhead_hold_what_comes_near() -> Result<()> {
    let mut a = studio()?;
    a.arrange_change("Trim", |s| s.resize_clips(&[(BASS, 0)], false, -1_300))?;
    a.cursor = 5 * BAR + 1_900;
    a.flag_add()?;
    a.cursor = 6 * BAR + 2_100;
    see(&mut a);
    let edge = BAR - 1_300;
    let near = |x: u64| x as f64 - 900.;
    let free = [
        a.grid(near(edge)),
        a.grid(near(5 * BAR + 1_900)),
        a.grid(near(a.cursor)),
    ];
    assert_eq!(free, [BAR, 5 * BAR, 6 * BAR]);
    key(&mut a, "Alt+Shift+5")?;
    assert_eq!(a.grid(near(edge)), edge);
    assert_eq!(a.grid(near(5 * BAR + 1_900)), 5 * BAR);
    key(&mut a, "Alt+Shift+6")?;
    assert_eq!(a.grid(near(5 * BAR + 1_900)), 5 * BAR + 1_900);
    assert_eq!(a.grid(near(a.cursor)), a.cursor);
    // Edges of events count as well, and whatever is out of reach does not.
    a.arrange_change("Edit", |s| {
        let from = s.tracks[HITS].lane.clips[0].offset;
        let op = Op::Split(vec![from + 1_700], None);
        s.edit_events(HITS, Place::Clip(0), &[0], &op, &Default::default())
            .map(|_| ())
    })?;
    assert_eq!(a.grid(1_900.), 1_700);
    assert_eq!(a.grid(edge as f64 - 9_000.), BAR - 2 * 6_000);
    // The clip itself goes there with the pointer, and Shift lets go of it all.
    key(&mut a, "4")?;
    once(&mut a, "to the marker", |a| {
        drawn(a, "", (2 * BAR + 20_000, KEYS), (5 * BAR + 21_000, KEYS))
    })?;
    assert_eq!(spans(&a, KEYS)[1].0, 5 * BAR + 1_900);
    a.action(Undo)?;
    once(&mut a, "without the grid", |a| {
        let (p, q) = (at(a, 2 * BAR + 20_000, KEYS), at(a, 5 * BAR + 24_500, KEYS));
        a.press(p.0, p.1)?;
        a.modifiers(true, false, false);
        a.motion(q.0, q.1);
        a.release()
    })?;
    let to = spans(&a, KEYS)[1].0;
    assert!(
        to.abs_diff(5 * BAR + 4_500) < 800 && !to.is_multiple_of(6_000),
        "{to}"
    );
    Ok(())
}

#[test]
fn a_relative_grid_keeps_what_lies_beside_it() -> Result<()> {
    let mut a = studio()?;
    a.arrange_change("Move", |s| s.move_clips(&[(KEYS, 1)], 1_000, Some, false))?;
    see(&mut a);
    a.pick_clips(vec![(KEYS, 1)]);
    key(&mut a, "Alt+Shift+4")?;
    once(&mut a, "pointer", |a| {
        drawn(a, "", (2 * BAR + 20_000, KEYS), (3 * BAR + 21_500, KEYS))
    })?;
    assert_eq!(spans(&a, KEYS)[1].0, 3 * BAR + 1_000);
    once(&mut a, "keys", |a| key(a, "Ctrl+Right"))?;
    assert_eq!(spans(&a, KEYS)[1].0, 3 * BAR + 7_000);
    key(&mut a, "Alt+Shift+4")?;
    once(&mut a, "keys", |a| key(a, "Ctrl+Right"))?;
    assert_eq!(spans(&a, KEYS)[1].0, 3 * BAR + 12_000);
    Ok(())
}

// ------------------------------------------------------- the piano roll

fn notes(a: &Studio) -> Vec<(u32, u8, u32)> {
    let mut all: Vec<_> = a
        .midi
        .roll
        .notes()
        .iter()
        .map(|n| (n.tick, n.key, n.len))
        .collect();
    all.sort_unstable();
    all
}
pub fn in_roll() -> Result<Studio> {
    let mut a = studio()?;
    a.pick_clips(vec![(KEYS, 0)]);
    (a.now.track, a.now.clip) = (KEYS, 0);
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    see(&mut a);
    let area = a.roll_grid();
    a.midi.roll.fit(area);
    see(&mut a);
    assert_eq!(notes(&a).len(), 4);
    Ok(a)
}
fn on_note(a: &Studio, tick: f64, key: u8) -> (f32, f32) {
    let f = a.midi.roll.frame(a.roll_grid());
    (f.x(tick), f.y(key.into()) + f.row / 2.)
}
fn over_notes(a: &mut Studio, held: &str, from: (f64, u8), to: (f64, u8)) -> Result<()> {
    let (p, q) = (on_note(a, from.0, from.1), on_note(a, to.0, to.1));
    hold(a, held);
    drag(a, p, q)
}

#[test]
fn tools_of_the_arrangement_work_on_notes() -> Result<()> {
    let mut a = in_roll()?;
    key(&mut a, "7")?;
    let click = |a: &mut Studio, held: &str, tick: f64, key: u8| -> Result<()> {
        let (x, y) = on_note(a, tick, key);
        hold(a, held);
        a.press(x, y)?;
        a.release()
    };
    once(&mut a, "a cut", |a| click(a, "", 245., 60))?;
    assert_eq!(notes(&a)[..2], [(0, 60, 240), (240, 60, 240)]);
    once(&mut a, "all lines", |a| click(a, "Alt", 500., 62))?;
    assert_eq!(
        notes(&a)[2..6],
        [
            (480, 62, 120),
            (600, 62, 120),
            (720, 62, 120),
            (840, 62, 120)
        ]
    );
    key(&mut a, "8")?;
    once(&mut a, "a part", |a| {
        over_notes(a, "Alt", (1080., 64), (1320., 65))
    })?;
    assert_eq!(
        notes(&a)[6..],
        [(960, 64, 120), (1320, 64, 120), (1440, 65, 480)]
    );
    once(&mut a, "notes", |a| {
        over_notes(a, "", (500., 62), (900., 62))
    })?;
    assert_eq!(notes(&a).len(), 5);
    // Time picks the notes in it, and is marked in the arrangement too.
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| over_notes(a, "", (0., 65), (950., 60)))?;
    assert_eq!(
        (a.midi.roll.count(), a.arrange.range),
        (2, Some((0, 2 * BEAT)))
    );
    // The pencil draws, and with both modifiers it is a knife for once.
    key(&mut a, "6")?;
    once(&mut a, "a cut with the pencil", |a| {
        click(a, "Ctrl Alt", 1680., 65)
    })?;
    assert_eq!(notes(&a)[5], (1680, 65, 240));
    once(&mut a, "a note", |a| {
        over_notes(a, "", (485., 64), (900., 64))
    })?;
    assert!(
        notes(&a).iter().any(|n| (n.0, n.1) == (480, 64)),
        "{:?}",
        notes(&a)
    );
    assert_eq!(a.tool_of(Editor::Notes), Some(Tool::Pencil));
    // Moves keep their distance from a relative grid.
    key(&mut a, "4")?;
    key(&mut a, "Esc")?;
    let before = notes(&a);
    a.hands.snap.relative = true;
    see(&mut a);
    once(&mut a, "beside the grid", |a| {
        hold(a, "Alt");
        let (p, q) = (on_note(a, 1560., 65), on_note(a, 1530., 65));
        drag(a, p, q)
    })?;
    let loose = *notes(&a).iter().find(|n| !before.contains(n)).unwrap();
    assert!(loose.0 % 120 != 0, "{loose:?}");
    once(&mut a, "whole steps", |a| {
        let at = loose.0 as f64 + 100.;
        let (p, q) = (on_note(a, at, 65), on_note(a, at - 236., 65));
        drag(a, p, q)
    })?;
    assert!(
        notes(&a).contains(&(loose.0 - 240, 65, loose.2)),
        "{:?}",
        notes(&a)
    );
    Ok(())
}

#[test]
fn keys_use_the_tools_on_notes() -> Result<()> {
    let mut a = in_roll()?;
    let go = |a: &mut Studio, tick: u32, key: u8| a.midi.roll.cursor = (tick, key);
    key(&mut a, "7")?;
    go(&mut a, 240, 60);
    once(&mut a, "knife", |a| key(a, "9"))?;
    assert_eq!(notes(&a)[..2], [(0, 60, 240), (240, 60, 240)]);
    go(&mut a, 480, 62);
    once(&mut a, "all lines", |a| key(a, "Shift+9"))?;
    assert_eq!(notes(&a).len(), 8);
    key(&mut a, "8")?;
    go(&mut a, 600, 62);
    once(&mut a, "eraser", |a| key(a, "9"))?;
    assert_eq!(notes(&a).len(), 7);
    go(&mut a, 1080, 64);
    once(&mut a, "a part", |a| key(a, "Shift+9"))?;
    assert!(notes(&a).contains(&(960, 64, 120)) && notes(&a).contains(&(1200, 64, 240)));
    key(&mut a, "6")?;
    go(&mut a, 0, 70);
    once(&mut a, "pencil", |a| key(a, "9"))?;
    assert!(notes(&a).iter().any(|n| n.1 == 70));
    key(&mut a, "5")?;
    key(&mut a, "Esc")?;
    go(&mut a, 960, 64);
    nothing(&mut a, "time", |a| key(a, "9"))?;
    assert_eq!(
        (a.midi.roll.count(), a.arrange.range),
        (1, Some((2 * BEAT, 2 * BEAT + 6_000)))
    );
    key(&mut a, "4")?;
    go(&mut a, 0, 60);
    nothing(&mut a, "pointer", |a| key(a, "9"))?;
    assert_eq!(a.midi.roll.count(), 1);
    Ok(())
}

// ----------------------------------------------------- sound and events

pub fn in_audio(track: usize) -> Result<Studio> {
    let mut a = studio()?;
    a.pick_clips(vec![(track, 0)]);
    (a.now.track, a.now.clip) = (track, 0);
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    settle(&mut a);
    assert_eq!(a.tool_editor(), Editor::Audio);
    assert_eq!(a.events_shown(), track == HITS);
    Ok(a)
}
/// Where a frame of the clip is in the audio editor, some way down.
fn in_wave(a: &Studio, t: f64, down: f32) -> (f32, f32) {
    let area = a.wave_area();
    let at = |x: f64| area.x + ((x - a.wave.start) / a.wave.span) as f32 * area.w;
    (at(t), area.y + area.h * down)
}
fn over_wave(a: &mut Studio, held: &str, from: (f64, f32), to: (f64, f32)) -> Result<()> {
    let (p, q) = (in_wave(a, from.0, from.1), in_wave(a, to.0, to.1));
    hold(a, held);
    drag(a, p, q)
}

#[test]
fn tools_work_on_the_sound_of_a_clip() -> Result<()> {
    let mut a = in_audio(SOUND)?;
    let beat = |x: f64| x * BEAT as f64;
    key(&mut a, "6")?;
    once(&mut a, "a fade", |a| {
        over_wave(a, "", (beat(0.5), 0.5), (beat(1.), 0.5))
    })?;
    let c = |a: &Studio| a.now.session.tracks[SOUND].lane.clips[0].clone();
    assert_eq!(c(&a).fade_in, Some((0, BEAT)));
    a.wave.lane = clip::Lane::Gain;
    see(&mut a);
    once(&mut a, "an envelope", |a| {
        over_wave(a, "", (beat(2.), 0.5), (beat(4.), 0.8))
    })?;
    let points = c(&a).level.envelope.clone();
    assert_eq!(points.len(), 9, "one on every line: {points:?}");
    assert_eq!((points[0].0, points[8].0), (2 * BEAT, 4 * BEAT));
    assert!(points[8].1 < points[0].1);
    key(&mut a, "8")?;
    once(&mut a, "points", |a| {
        over_wave(a, "", (beat(1.8), 0.5), (beat(4.1), 0.81))
    })?;
    assert!(c(&a).level.envelope.len() < 4, "{:?}", c(&a).level.envelope);
    a.wave.lane = clip::Lane::Warp;
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| {
        over_wave(a, "", (beat(1.), 0.4), (beat(3.), 0.4))
    })?;
    assert_eq!(
        (a.arrange.range, a.arrange.lanes.clone()),
        (Some((BEAT, 3 * BEAT)), Some(vec![SOUND]))
    );
    key(&mut a, "7")?;
    once(&mut a, "a cut", |a| {
        over_wave(a, "", (beat(5.), 0.4), (beat(5.), 0.4))
    })?;
    assert_eq!(spans(&a, SOUND), [(0, 5 * BEAT), (5 * BEAT, 2 * BAR)]);
    a.action(Undo)?;
    settle(&mut a);
    key(&mut a, "8")?;
    once(&mut a, "a part", |a| {
        over_wave(a, "Alt", (beat(6.), 0.4), (beat(7.), 0.4))
    })?;
    assert_eq!(spans(&a, SOUND), [(0, 6 * BEAT), (7 * BEAT, 2 * BAR)]);
    Ok(())
}

fn events(a: &Studio) -> Vec<(u64, u64)> {
    let c = &a.now.session.tracks[HITS].lane.clips[0];
    let all = c.events().unwrap_or(&[]).iter();
    all.map(|e| (e.start - c.offset, e.end() - c.offset))
        .collect()
}

#[test]
fn tools_work_on_the_events_inside_a_clip() -> Result<()> {
    let mut a = in_audio(HITS)?;
    let beat = |x: f64| x * BEAT as f64;
    assert_eq!(events(&a).len(), 8);
    key(&mut a, "7")?;
    once(&mut a, "a cut", |a| {
        over_wave(a, "", (beat(0.5), 0.5), (beat(0.5), 0.5))
    })?;
    assert_eq!(events(&a)[..2], [(0, BEAT / 2), (BEAT / 2, BEAT)]);
    assert_eq!(spans(&a, HITS), [(0, 2 * BAR)], "the clip stays whole");
    once(&mut a, "all lines", |a| {
        over_wave(a, "Alt", (beat(2.), 0.5), (beat(3.), 0.5))
    })?;
    assert_eq!(events(&a).len(), 9 + 3);
    key(&mut a, "8")?;
    once(&mut a, "events", |a| {
        over_wave(a, "", (beat(4.5), 0.5), (beat(6.5), 0.5))
    })?;
    assert_eq!(events(&a).len(), 12 - 3);
    once(&mut a, "a part", |a| {
        over_wave(a, "Alt", (beat(7.25), 0.5), (beat(7.5), 0.5))
    })?;
    let end = events(&a);
    assert_eq!(
        end[end.len() - 2..],
        [
            (7 * BEAT, 7 * BEAT + 6_000),
            (7 * BEAT + BEAT / 2, 8 * BEAT)
        ]
    );
    key(&mut a, "6")?;
    once(&mut a, "a fade", |a| {
        over_wave(a, "", (beat(3.1), 0.5), (beat(3.25), 0.5))
    })?;
    let c = &a.now.session.tracks[HITS].lane.clips[0];
    let e = c
        .events()
        .unwrap()
        .iter()
        .find(|e| e.start - c.offset == 3 * BEAT);
    let (from, to) = e.unwrap().fade_in.unwrap();
    assert_eq!(to - from, 6_000);
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| {
        over_wave(a, "", (beat(0.), 0.5), (beat(1.), 0.5))
    })?;
    assert_eq!(
        (a.events.picks.as_slice(), a.arrange.range),
        (&[0, 1][..], Some((0, BEAT)))
    );
    // The keys, at the cursor of the editor.
    let mut a = in_audio(HITS)?;
    let all = [
        ("7", "9", 1.5, 9),
        ("8", "9", 1.25, 8),
        ("7", "Shift+9", 2.5, 11),
    ];
    for (tool, use_it, at, count) in all {
        a.wave.cursor = beat(at);
        key(&mut a, tool)?;
        once(&mut a, tool, |a| key(a, use_it))?;
        assert_eq!(events(&a).len(), count, "{tool} {use_it}");
    }
    Ok(())
}

#[test]
fn tools_reach_events_in_the_arrangement() -> Result<()> {
    let mut a = studio()?;
    a.pick_clips(vec![(HITS, 0)]);
    (a.now.track, a.now.clip) = (HITS, 0);
    see(&mut a);
    key(&mut a, "Alt+I")?;
    see(&mut a);
    assert!(a.events.focus);
    key(&mut a, "7")?;
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Knife));
    let has = |a: &Studio| {
        a.hits
            .iter()
            .any(|h| matches!(h.action, Action::Event(events::Part::Clip(..))))
    };
    if !has(&a) {
        // Rows have to be tall enough to hold events.
        a.now.session.tracks[HITS].lane.look.height = 300;
        see(&mut a);
    }
    assert!(has(&a), "events are shown in the row");
    once(&mut a, "a cut inside", |a| tap(a, "", BEAT / 2, HITS))?;
    assert_eq!((events(&a).len(), spans(&a, HITS).len()), (9, 1));
    Ok(())
}

// ------------------------------------------------------------ automation

#[test]
fn tools_draw_and_cut_curves() -> Result<()> {
    let mut a = studio()?;
    a.action(Select(SOUND))?;
    a.action(Tab(Tab::Tools(10)))?;
    a.arrange.focus = false;
    let owner = Owner::Track(SOUND);
    let line = vec![
        automation::Point::new(0, 0.2, automation::Shape::Linear),
        automation::Point::new(2 * BAR, 1., automation::Shape::Linear),
    ];
    automation::store(&mut a.now.session, owner, &Param::Gain, line)?;
    see(&mut a);
    see(&mut a);
    let points =
        |a: &Studio| automation::points(&a.now.session, owner, &Param::Gain).unwrap_or_default();
    let spot = |a: &Studio, t: u64, down: f32| {
        let h = find(a, Curve);
        let x = h.x + (t as f64 - a.start as f64) as f32 / a.span as f32 * h.w;
        (x, h.y + h.h * down)
    };
    let pull = |a: &mut Studio, held: &str, from: (u64, f32), to: (u64, f32)| {
        let (p, q) = (spot(a, from.0, from.1), spot(a, to.0, to.1));
        hold(a, held);
        drag(a, p, q)
    };
    key(&mut a, "7")?;
    let level = |a: &Studio, t| automation::value(&points(a), t).unwrap();
    let before = level(&a, BAR);
    once(&mut a, "a point on the line", |a| {
        pull(a, "", (BAR, 0.5), (BAR, 0.5))
    })?;
    assert_eq!(points(&a).len(), 3);
    assert!((level(&a, BAR) - before).abs() < 1e-3);
    a.hands.snap.value = 4;
    once(&mut a, "points at lines", |a| {
        pull(a, "Alt", (BAR, 0.5), (2 * BAR - BEAT, 0.5))
    })?;
    assert_eq!(points(&a).len(), 6);
    key(&mut a, "8")?;
    once(&mut a, "points in some time", |a| {
        pull(a, "Alt", (BAR + BEAT, 0.5), (2 * BAR - BEAT, 0.5))
    })?;
    assert_eq!(points(&a).len(), 3);
    key(&mut a, "6")?;
    once(&mut a, "a drawn line", |a| {
        pull(a, "", (BEAT, 0.8), (3 * BEAT, 0.2))
    })?;
    let new = points(&a);
    assert!(new.len() == 6 && new[1].value < new[3].value, "{new:?}");
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| {
        pull(a, "", (BEAT, 0.8), (3 * BEAT, 0.2))
    })?;
    assert_eq!(a.envelope.selected.len(), 3);
    assert_eq!(a.arrange.range, Some((BEAT, 3 * BEAT)));
    // The keys add and delete at the playhead.
    key(&mut a, "7")?;
    a.cursor = 2 * BAR - BEAT;
    once(&mut a, "a key", |a| key(a, "9"))?;
    assert_eq!(points(&a).len(), 7);
    Ok(())
}

// --------------------------------------------------------------- drawing

#[cfg(not(debug_assertions))]
pub const SCALES: [(i8, f32); 5] = [(0, 1.), (3, 1.), (0, 1.25), (0, 1.5), (0, 2.)];
#[cfg(debug_assertions)]
pub const SCALES: [(i8, f32); 1] = [(0, 1.25)];

/// Draw a page in every theme, contrast, size and scale. Returns what is hard
/// to read there or lies outside.
pub fn all_looks(a: &mut Studio, what: &str) -> Vec<String> {
    use crate::theme::Theme;
    let mut poor = vec![];
    for theme in Theme::ALL {
        for (contrast, scale) in SCALES {
            for size in SIZES {
                a.dress(theme, contrast);
                poor.extend(look_at(a, size, scale).0);
            }
        }
    }
    poor.sort();
    poor.dedup();
    poor.iter_mut().for_each(|p| *p = format!("{what}: {p}"));
    poor
}
/// One frame at a scale, and what is wrong with it.
pub fn look_at(a: &mut Studio, size: (u32, u32), scale: f32) -> (Vec<String>, skia_safe::Image) {
    use crate::{
        paint::{audit, Draw},
        theme::FAINT,
    };
    let (w, h) = (size.0 as f32, size.1 as f32);
    a.tick().unwrap();
    a.refresh_tools(h);
    let whole = ((w * scale) as i32, (h * scale) as i32);
    let mut surface = skia_safe::surfaces::raster_n32_premul(whole).unwrap();
    surface.canvas().scale((scale, scale));
    let mut hits = vec![];
    audit::begin();
    let mut d = Draw {
        canvas: surface.canvas(),
        fonts: &fonts(),
        hits: &mut hits,
        sx: scale,
        sy: scale,
    };
    crate::workspace::draw(&mut d, &a.view(), w, h);
    a.hits = hits;
    let faint = |x: &(String, u32, f32)| x.1 != FAINT && x.2 < 4.5;
    let texts = audit::end().into_iter().filter(faint);
    let mut poor: Vec<_> = texts.map(|(t, _, r)| format!("{r:.2} {t}")).collect();
    let out = |x: &&Hit| x.x < -0.1 || x.x + x.w > w + 0.1 || x.y + x.h > h + 0.1;
    poor.extend(a.hits.iter().filter(out).map(|x| format!("{x:?}")));
    (poor, surface.image_snapshot())
}

/// Every tool in every editor, in the middle of a gesture.
#[test]
fn tools_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::theme::Theme;
    let mut poor = vec![];
    for theme in Theme::ALL {
        for (contrast, scale) in SCALES {
            for (w, h) in SIZES {
                for page in ["roll", "sound", "events"] {
                    let mut a = match page {
                        "roll" => in_roll()?,
                        "sound" => in_audio(SOUND)?,
                        _ => in_audio(HITS)?,
                    };
                    a.dress(theme, contrast);
                    let mut show = |a: &mut Studio, what: String| {
                        let bad = look_at(a, (w, h), scale).0;
                        poor.extend(bad.iter().map(|b| format!("{what}: {b}")));
                    };
                    for tool in Tool::ALL {
                        let what = format!("{theme:?} {scale} {w} {page} {tool:?}");
                        for editor in [Editor::Arrange, Editor::Notes, Editor::Audio] {
                            if Tool::of(editor).contains(&tool) {
                                a.tool_pick(editor, tool)?;
                            }
                        }
                        show(&mut a, what.clone());
                        let hands: Vec<Hit> = a
                            .hits
                            .iter()
                            .filter(|h| matches!(h.action, Action::Hand(Part::Pick(..))))
                            .copied()
                            .collect();
                        assert_eq!(
                            hands.len(),
                            7 + Tool::of(a.tool_editor()).len(),
                            "{what}: a bar above and one below"
                        );
                        for x in &hands {
                            assert_eq!(
                                a.hit(x.x + 2., x.y + 2.).map(|h| h.action),
                                Some(x.action),
                                "{what}"
                            );
                        }
                        for held in ["", "Alt"] {
                            let (p, q) = match page {
                                "roll" => (on_note(&a, 100., 60), on_note(&a, 1300., 64)),
                                _ => (in_wave(&a, 33_000., 0.5), in_wave(&a, 65_000., 0.5)),
                            };
                            hold(&mut a, held);
                            a.motion(p.0, p.1);
                            show(&mut a, format!("{what} waits {held}"));
                            a.press(p.0, p.1)?;
                            a.motion(q.0, q.1);
                            show(&mut a, format!("{what} at work {held}"));
                            let count = steps(&a);
                            if !a.tool_cancel() {
                                a.midi.roll.cancel();
                                let _ = a.release();
                            }
                            hold(&mut a, "");
                            settle(&mut a);
                            if steps(&a) > count {
                                a.action(Undo)?;
                                settle(&mut a);
                            }
                            show(&mut a, what.clone());
                        }
                    }
                }
            }
        }
    }
    poor.sort();
    poor.dedup();
    assert!(poor.is_empty(), "{poor:#?}");
    Ok(())
}
