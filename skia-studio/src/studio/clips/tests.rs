// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes as they are used: with keys, with the pointer, in the
//! launcher and in the piano roll.
use super::super::{shell_tests::*, *};
use super::*;
use crate::session::{clips::Repeat, sequence_track, Clip as Piece, Note, Sequence, BAR as TICKS};
use std::time::Duration;

const BEAT: u64 = 24_000;
const BAR: u64 = 96_000;

fn note(tick: u32, key: u8) -> Note {
    Note {
        tick,
        key,
        len: 200,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn beats(keys: &[u8]) -> Vec<Note> {
    (0..)
        .zip(keys)
        .map(|(k, key)| note(k * PPQ, *key))
        .collect()
}
/// Two tracks of notes and one of sound. Clips of one bar at the first and the
/// third bar, one at the first, and two bars of sound.
fn studio() -> Result<Studio> {
    let empty = |name: &str| -> Result<Track> {
        let mut t = sequence_track(name.into(), Sequence::new(120, 1), Voice::Saw, 0, &[])?;
        t.lane.clips = vec![Piece::blank()];
        Ok(t)
    };
    let mut s = Session {
        master: 1.,
        bpm: 120.into(),
        ..Session::default()
    };
    // Slots of their own, so that clips of the arrangement do not stand in.
    s.tracks = vec![empty("Keys")?, empty("Bass")?];
    s.tracks.push(session::create("Sound".into(), |w| {
        for k in 0..BAR * 2 {
            let x = (k as f32 * 0.02).sin() * 0.05;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?);
    s.lay_notes(0, 0, BAR, beats(&[60, 62, 64, 65]))?;
    s.lay_notes(0, 2 * BAR, 3 * BAR, beats(&[72, 74]))?;
    s.lay_notes(1, 0, BAR, beats(&[36, 38, 40]))?;
    for t in &mut s.tracks {
        t.lane.slots = Some(vec![None; 8]);
    }
    let mut a = Studio::from_session(s, "Clips".into());
    a.arrange.focus = true;
    see(&mut a);
    Ok(a)
}
use session::Track;

fn bytes(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("x.tcs");
    s.save(&path, false)?;
    Ok(std::fs::read(path)?)
}
fn all(a: &Studio, i: usize) -> Vec<(u64, u64)> {
    let mut all: Vec<_> = a.now.session.tracks[i]
        .lane
        .clips
        .iter()
        .map(|c| (c.start, c.end()))
        .collect();
    all.sort_unstable();
    all
}
/// Beats and keys as they are heard.
fn heard(a: &Studio, i: usize) -> Vec<(f64, u8)> {
    let all = a.now.session.tracks[i].notes_between((0, session::MAX_FRAMES));
    let mut all: Vec<_> = all
        .iter()
        .map(|(_, x)| (x.start as f64 / BEAT as f64, x.note.key))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    all
}
fn pick(a: &mut Studio, clips: &[(usize, usize)]) {
    a.pick_clips(clips.to_vec());
    a.arrange.focus = true;
    see(a);
}

#[test]
fn every_command_is_one_step_and_undone_to_the_byte() -> Result<()> {
    type Setup = fn(&mut Studio);
    let plain: Setup = |_| {};
    let marked: Setup = |a| a.arrange.range = Some((BEAT, 3 * BEAT));
    let linked: Setup = |a| {
        key(a, "Ctrl+Alt+D").unwrap();
        pick(a, &[(0, 0)]);
    };
    let one: &[(usize, usize)] = &[(0, 0)];
    let two: &[(usize, usize)] = &[(0, 0), (1, 0)];
    type Case<'a> = (&'a str, &'a [(usize, usize)], Setup);
    let cases: &[Case] = &[
        ("E", one, |a| a.arrange.range = Some((4 * BAR, 6 * BAR))),
        ("Ctrl+D", two, plain),
        ("Ctrl+Alt+D", two, plain),
        ("K", one, linked),
        ("J", one, plain),
        ("O", two, plain),
        ("Alt+Shift+Right", two, plain),
        ("I", one, plain),
        (".", two, plain),
        (",", two, plain),
        ("Shift+.", two, plain),
        ("Shift+,", &[(0, 1)], plain),
        ("Ctrl+Alt+Right", two, plain),
        ("Ctrl+Alt+Left", two, plain),
        ("Shift+R", two, plain),
        ("X", two, plain),
        ("Shift+X", two, plain),
        ("Shift+Q", two, |a| {
            a.now.session.transpose_clips(&[(0, 0)], 1).unwrap();
            a.now
                .session
                .edit_notes_of(&[(0, 0)], |s, _| {
                    s.notes.iter_mut().for_each(|n| n.tick += 7);
                    Ok(())
                })
                .unwrap();
        }),
        ("Alt+Up", two, plain),
        ("Alt+Down", two, plain),
        ("Alt+Shift+Up", two, plain),
        ("Alt+Shift+Down", two, plain),
        ("W", &[(0, 1)], plain),
        ("Shift+W", one, marked),
        ("Shift+O", two, plain),
        ("Y", two, plain),
        ("Shift+Y", one, marked),
        ("Delete", two, plain),
    ];
    for (k, clips, setup) in cases {
        let mut a = studio()?;
        pick(&mut a, clips);
        setup(&mut a);
        let (before, n) = (bytes(&a.now.session)?, steps(&a));
        key(&mut a, k)?;
        // Joining works in the background.
        let until = Instant::now() + Duration::from_secs(60);
        while a.bounce.is_some() || a.wave_active() {
            assert!(Instant::now() < until, "{}", a.status);
            std::thread::sleep(Duration::from_millis(2));
            a.tick()?;
        }
        let after = bytes(&a.now.session)?;
        assert_eq!(steps(&a), n + 1, "{k}: {}", a.status);
        assert!(after != before, "{k} did nothing: {}", a.status);
        a.action(Undo)?;
        assert!(bytes(&a.now.session)? == before, "{k} is not undone");
        a.action(Redo)?;
        assert!(bytes(&a.now.session)? == after, "{k} is not done again");
        // What is on file is what is heard.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("again.tcs");
        a.now.session.save(&path, false)?;
        assert!(bytes(&Session::open(&path)?)? == after, "{k} is not kept");
    }
    Ok(())
}

#[test]
fn keys_and_pointer_do_the_same_at_edges() -> Result<()> {
    // A grid step is a sixteenth, or whatever the grid is at this zoom.
    let step = {
        let a = studio()?;
        a.edge_step(BAR, 1) as u64
    };
    let ways: [(&str, &str, bool, i64); 5] = [
        (".", "", false, 1),
        (",", "", false, -1),
        ("Shift+.", "", true, 1),
        ("Alt+Shift+Right", "Ctrl", false, 1),
        ("Shift+,", "", true, -1),
    ];
    for (k, held, left, by) in ways {
        let mut keyed = studio()?;
        pick(&mut keyed, &[(0, 1)]);
        key(&mut keyed, k)?;
        let mut a = studio()?;
        pick(&mut a, &[(0, 1)]);
        let from = middle(find(&a, if left { Left(0, 1) } else { Right(0, 1) }));
        let wide = a.ruler().unwrap().w;
        let to = from.0 + (by * step as i64) as f32 / a.span as f32 * wide;
        hold(&mut a, held);
        drag(&mut a, from, (to, from.1))?;
        hold(&mut a, "");
        assert_eq!(steps(&a), 1, "{k}: {}", a.status);
        assert!(bytes(&a.now.session)? == bytes(&keyed.now.session)?, "{k}");
        assert_eq!(all(&a, 0), all(&keyed, 0));
        a.action(Undo)?;
        assert_eq!(all(&a, 0)[1], (2 * BAR, 3 * BAR));
    }
    Ok(())
}

#[test]
fn with_ctrl_and_shift_a_dragged_copy_is_linked() -> Result<()> {
    for (held, linked) in [("Ctrl", false), ("Ctrl+Shift", true)] {
        let mut a = studio()?;
        pick(&mut a, &[(1, 0)]);
        let n = all(&a, 1).len();
        let (from, to) = (at(&a, BAR / 2, 1), at(&a, 2 * BAR + BAR / 2, 1));
        hold(&mut a, held);
        drag(&mut a, from, to)?;
        hold(&mut a, "");
        assert_eq!((all(&a, 1).len(), steps(&a)), (n + 1, 1), "{}", a.status);
        let clips = &a.now.session.tracks[1].lane.clips;
        assert_eq!(clips[0].linked_to(&clips[1]), linked, "{held}");
    }
    Ok(())
}
#[test]
fn a_drag_at_the_right_edge_with_ctrl_repeats_and_plays() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(1, 0)]);
    let from = middle(find(&a, Right(1, 0)));
    let to = at(&a, 3 * BAR, 1).0 + (from.0 - at(&a, BAR, 1).0);
    hold(&mut a, "Ctrl");
    drag(&mut a, from, (to, from.1))?;
    hold(&mut a, "");
    assert_eq!(all(&a, 1), [(0, 3 * BAR)]);
    let c = &a.now.session.tracks[1].lane.clips[0];
    assert_eq!(
        c.repeat(),
        Some(Repeat {
            from: 0,
            len: TICKS
        })
    );
    let want: Vec<_> = [0., 4., 8.]
        .iter()
        .flat_map(|b| [(*b, 36), (b + 1., 38), (b + 2., 40)])
        .collect();
    assert_eq!(heard(&a, 1), want);
    // Without the loop it plays its bar once.
    key(&mut a, "O")?;
    assert_eq!(heard(&a, 1), want[..3]);
    Ok(())
}

#[test]
fn content_slides_under_a_clip_that_stays() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(0, 0)]);
    // From where it was held, also at the start of the song.
    let (from, to) = (at(&a, 2 * BEAT, 0), at(&a, BEAT, 0));
    hold(&mut a, "Ctrl+Alt");
    drag(&mut a, from, to)?;
    hold(&mut a, "");
    assert_eq!((all(&a, 0)[0], steps(&a)), ((0, BAR), 1), "{}", a.status);
    assert_eq!(heard(&a, 0)[..3], [(0., 62), (1., 64), (2., 65)]);
    // A click with both held splits there instead.
    let mut a = studio()?;
    let (x, y) = at(&a, 2 * BEAT, 0);
    hold(&mut a, "Ctrl+Alt");
    a.press(x, y)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!(all(&a, 0)[..2], [(0, 2 * BEAT), (2 * BEAT, BAR)]);
    assert_eq!(heard(&a, 0).len(), 6);
    Ok(())
}

#[test]
fn an_empty_lane_takes_a_drawn_clip() -> Result<()> {
    // A double click takes the bar.
    let mut a = studio()?;
    let (x, y) = at(&a, BAR + BEAT, 0);
    for n in 1..=2 {
        a.wave_clicks(n);
        a.press(x, y)?;
        a.release()?;
    }
    assert_eq!(all(&a, 0), [(0, BAR), (BAR, 2 * BAR), (2 * BAR, 3 * BAR)]);
    assert_eq!((steps(&a), a.picked()), (1, vec![(0, 2)]));
    // A drag with Ctrl takes what it goes over.
    let mut a = studio()?;
    let (from, to) = (at(&a, BAR, 1), at(&a, 3 * BAR, 1));
    hold(&mut a, "Ctrl");
    a.press(from.0 + 3., from.1)?;
    a.motion(to.0, to.1);
    see(&mut a);
    a.release()?;
    hold(&mut a, "");
    assert_eq!(all(&a, 1), [(0, BAR), (BAR, 3 * BAR)]);
    // The new clip is open. A note in it is heard there.
    a.now.session.edit_content(1, Place::Clip(1), |s| {
        s.notes = beats(&[50]);
        Ok(())
    })?;
    assert_eq!(heard(&a, 1).last(), Some(&(4., 50)));
    // Beside sound it is a clip of notes as well, and nothing plays it yet.
    pick(&mut a, &[(2, 0)]);
    let sounds = a.now.session.tracks[2].lane.clips.len();
    assert!(!a.now.session.tracks[2].takes_notes());
    a.clip_do(Key::Draw)?;
    let t = &a.now.session.tracks[2];
    assert_eq!(t.lane.clips.iter().filter(|c| !t.keys(c)).count(), sounds);
    assert_eq!(t.lane.clips.iter().filter(|c| t.keys(c)).count(), 1);
    assert!(t.lane.mute_keys());
    Ok(())
}

#[test]
fn linked_clips_change_together_until_one_is_made_unique() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(0, 0)]);
    key(&mut a, "Ctrl+Alt+D")?;
    let new = a.picked()[0];
    assert_eq!(all(&a, 0)[1], (BAR, 2 * BAR));
    let lane = |a: &Studio| a.now.session.tracks[0].lane.clone();
    assert!(lane(&a).clips[0].linked_to(&lane(&a).clips[new.1]));
    // Each has its own name, place, mute and loop.
    key(&mut a, "Alt+Up")?;
    let keys = |a: &Studio| heard(a, 0).iter().map(|x| x.1).collect::<Vec<_>>();
    assert_eq!(keys(&a), [61, 63, 65, 66, 61, 63, 65, 66, 72, 74]);
    see(&mut a);
    key(&mut a, "K")?;
    key(&mut a, "Alt+Up")?;
    assert_eq!(keys(&a), [61, 63, 65, 66, 62, 64, 66, 67, 72, 74]);
    assert!(!lane(&a).clips[0].linked());
    // A plain duplicate never changes the other.
    pick(&mut a, &[(1, 0)]);
    key(&mut a, "Ctrl+D")?;
    key(&mut a, "Alt+Shift+Up")?;
    let low: Vec<_> = heard(&a, 1).iter().map(|x| x.1).collect();
    assert_eq!(low, [36, 38, 40, 48, 50, 52]);
    Ok(())
}

#[test]
fn clips_go_to_the_launcher_and_back_with_what_they_have() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(0, 0), (1, 0)]);
    key(&mut a, "O")?;
    key(&mut a, "Y")?;
    let slot = |a: &Studio, i: usize, j: usize| a.now.session.tracks[i].lane.slot(j).cloned();
    assert!(slot(&a, 0, 0).is_some() && slot(&a, 1, 0).is_some());
    // The settings of a launch stay with the clip on its way.
    a.grid_change("Settings", |s| {
        let c = s.tracks[0].lane.slots.as_mut().unwrap()[0]
            .as_mut()
            .unwrap();
        let cue = c.launch.get_or_insert_with(Default::default);
        cue.name = "Theme".into();
        cue.plays = 3;
        Ok(())
    })?;
    let kept = slot(&a, 0, 0).unwrap();
    a.scene_arrange(0, 4 * BAR)?;
    let t = &a.now.session.tracks[0];
    let j = t
        .lane
        .clips
        .iter()
        .position(|c| c.start == 4 * BAR)
        .unwrap();
    assert_eq!(t.lane.clips[j].name(), "Theme");
    assert!(all(&a, 1).iter().any(|c| c.0 == 4 * BAR));
    a.now.session.slot_clip((0, j), 0, 3)?;
    let back = slot(&a, 0, 3).unwrap();
    assert_eq!(back.launch, kept.launch);
    let notes = |c: &Piece| {
        let t = &a.now.session.tracks[0];
        let seq = t.lane.sequence.as_ref().unwrap();
        let p = seq.phrase(c.notes.as_ref().unwrap().phrase).unwrap();
        let first = p.start();
        seq.notes_in(p)
            .iter()
            .map(|n| (n.tick - first, n.key))
            .collect::<Vec<_>>()
    };
    assert_eq!(notes(&back), notes(&kept));
    Ok(())
}

#[test]
fn a_linked_slot_follows_the_piano_roll() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(0, 0)]);
    key(&mut a, "Y")?;
    a.tab = Tab::Tools(9);
    see(&mut a);
    (a.now.track, a.live.slot, a.live.head) = (0, 0, false);
    a.slot_link()?;
    let lane = &a.now.session.tracks[0].lane;
    assert!(lane.slot(0).unwrap().linked_to(lane.slot(1).unwrap()));
    a.slot_open()?;
    see(&mut a);
    assert_eq!(
        a.sheet_title(),
        Title::Clip(a.slot_name(0, a.live.slot), true)
    );
    a.roll_command(roll::Key::All)?;
    let before = steps(&a);
    a.roll_command(roll::Key::Transpose(1))?;
    assert_eq!(steps(&a), before + 1);
    let t = &a.now.session.tracks[0];
    for j in 0..2 {
        let keys: Vec<_> = t
            .content(Place::Slot(j))?
            .notes
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(keys, [61, 63, 65, 66], "slot {j}");
    }
    // The clip in the arrangement was copied, not linked.
    assert_eq!(heard(&a, 0)[0].1, 60);
    a.slot_unlink()?;
    assert!(a.now.session.tracks[0]
        .lane
        .all_clips()
        .all(|c| !c.linked()));
    Ok(())
}

#[test]
fn the_roll_shows_one_clip_with_its_loop_and_steps_to_the_next() -> Result<()> {
    let mut a = studio()?;
    // From the second beat on, over and over the last two.
    a.arrange_change("Loop", |s| {
        s.resize_clips(&[(0, 0)], true, BEAT as i64)?;
        s.loop_clips(&[(0, 0)], Looping::Ticks(2 * PPQ, 4 * PPQ))
    })?;
    a.now
        .session
        .resize_clips(&[(0, 0)], false, BEAT as i64 * 2)?;
    assert_eq!(
        heard(&a, 0)[..5],
        [(1., 62), (2., 64), (3., 65), (4., 64), (5., 65)]
    );
    pick(&mut a, &[(0, 0)]);
    a.action(Tab(Tab::Notes))?;
    see(&mut a);
    let keys = |a: &Studio| {
        a.midi
            .roll
            .notes()
            .iter()
            .map(|n| (n.tick, n.key))
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&a), [(0, 60), (PPQ, 62), (2 * PPQ, 64), (3 * PPQ, 65)]);
    // An edit of the loop is heard in each round.
    a.roll_command(roll::Key::Escape)?;
    a.midi.roll.cursor = (2 * PPQ + session::STEP, 80);
    a.roll_command(roll::Key::Insert)?;
    let high: Vec<_> = heard(&a, 0).into_iter().filter(|n| n.1 == 80).collect();
    assert_eq!(high, [(2.25, 80), (4.25, 80)]);
    assert_eq!(a.now.session.tracks[0].lane.clips.len(), 2);
    key(&mut a, "Ctrl+Alt+Page Down")?;
    see(&mut a);
    assert_eq!(keys(&a), [(0, 72), (PPQ, 74)]);
    assert!(a.status.starts_with("Clip 2"), "{}", a.status);
    // The words follow when another clip is picked, and only those.
    pick(&mut a, &[(0, 0)]);
    assert!(a.status.starts_with("Clip 1"), "{}", a.status);
    a.status = "Saved".into();
    pick(&mut a, &[(0, 1)]);
    assert_eq!(a.status, "Saved");
    a.arrange.focus = false;
    key(&mut a, "Ctrl+Alt+Page Up")?;
    see(&mut a);
    assert_eq!(keys(&a).len(), 5);
    // All clips, along the song: an edit goes to the clip under the note.
    key(&mut a, "Ctrl+Alt+/")?;
    see(&mut a);
    assert_eq!(a.sheet_title(), Title::All);
    a.midi.roll.cursor = (2 * TICKS + 2 * PPQ, 76);
    a.roll_command(roll::Key::Insert)?;
    let own = a.now.session.tracks[0].content(Place::Clip(1))?;
    let own: Vec<_> = own.notes.iter().map(|n| (n.tick, n.key)).collect();
    assert_eq!(own, [(0, 72), (PPQ, 74), (2 * PPQ, 76)]);
    // In a bar without a clip it is a clip of that bar.
    a.midi.roll.cursor = (3 * TICKS + PPQ, 77);
    a.roll_command(roll::Key::Insert)?;
    assert_eq!(all(&a, 0)[2], (3 * BAR, 4 * BAR));
    assert_eq!(heard(&a, 0).last(), Some(&(13., 77)));
    Ok(())
}

#[test]
fn a_note_behind_the_clip_draws_it_out_to_that_bar() -> Result<()> {
    let mut a = studio()?;
    pick(&mut a, &[(1, 0)]);
    a.action(Tab(Tab::Notes))?;
    see(&mut a);
    // Another bar of content. The clip showed all there was, and goes on so.
    a.midi_tool(1, 1)?;
    assert_eq!(all(&a, 1), [(0, 2 * BAR)]);
    // Its end drawn in hides the bar, and a note there shows it again.
    a.arrange_change("Trim", |s| s.resize_clips(&[(1, 0)], false, -(BAR as i64)))?;
    see(&mut a);
    a.midi.roll.cursor = (TICKS + PPQ, 41);
    a.roll_command(roll::Key::Insert)?;
    assert_eq!(all(&a, 1), [(0, 2 * BAR)]);
    assert_eq!(heard(&a, 1).last(), Some(&(5., 41)));
    Ok(())
}

#[test]
fn an_older_project_becomes_clips_with_its_first_edit_only() -> Result<()> {
    let mut a = Studio::new(None)?;
    let before = bytes(&a.now.session)?;
    let sound = render(&a.now.session)?;
    see(&mut a);
    a.action(Tab(Tab::Notes))?;
    see(&mut a);
    assert!(bytes(&a.now.session)? == before);
    a.arrange.focus = true;
    a.pick_clips(vec![(0, 0)]);
    a.action(Mute(1))?;
    assert!(a.now.session.tracks[0].lane.phrased());
    a.action(Mute(1))?;
    near(&render(&a.now.session)?, &sound, 0.);
    a.action(Undo)?;
    a.action(Undo)?;
    assert!(bytes(&a.now.session)? == before);
    Ok(())
}

/// Clips that loop, are linked, muted, covered and ring on, on every page that
/// shows them: all of it can be read and pointed at.
fn gallery(a: &mut Studio, visit: &mut dyn FnMut(&mut Studio, &str)) -> Result<()> {
    pick(a, &[(0, 0)]);
    key(a, "O")?;
    key(a, "Alt+Shift+Right")?;
    key(a, "Ctrl+Alt+D")?;
    a.arrange_change("Clips", |s| {
        s.lay_notes(0, BAR / 2, BAR, beats(&[80]))?;
        s.lay_notes(1, 3 * BAR, 4 * BAR, beats(&[50, 52]))?;
        s.each_clip(&[(1, 0)], |c| {
            c.set_cue(|q| (q.name, q.color) = ("Low".into(), 3))
        })?;
        let last = s.tracks[1].lane.clips.len() - 1;
        s.each_clip(&[(1, last)], |c| c.silent = true)?;
        s.slot_clip((0, 0), 0, 0)?;
        s.slot_clip((1, 0), 1, 0)?;
        s.link_slot(0, 0, 1)
    })?;
    pick(a, &[(0, 0), (1, 0)]);
    visit(a, "arrangement");
    a.now.track = 0;
    pick(a, &[(0, 0)]);
    a.action(Tab(Tab::Notes))?;
    visit(a, "roll");
    key(a, "Ctrl+Alt+/")?;
    visit(a, "roll with all clips");
    a.action(Tab(Tab::Tools(9)))?;
    visit(a, "launcher");
    Ok(())
}
#[test]
fn clips_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::{
        paint::audit,
        theme::{self, Theme},
    };
    let fonts = fonts();
    let mut poor = vec![];
    let mut count = 0;
    for theme in Theme::ALL {
        for (contrast, scale) in [(0, 1.), (3, 1.), (0, 1.25), (0, 1.5), (0, 2f32)] {
            for size in SIZES {
                let (w, h) = (size.0 as f32, size.1 as f32);
                let mut a = studio()?;
                a.dress(theme, contrast);
                gallery(&mut a, &mut |a, page| {
                    a.tick().unwrap();
                    a.refresh_tools(h);
                    for round in 0..2 {
                        let size = ((w * scale) as i32, (h * scale) as i32);
                        let mut surface = skia_safe::surfaces::raster_n32_premul(size).unwrap();
                        surface.canvas().scale((scale, scale));
                        let mut hits = vec![];
                        if round == 1 {
                            audit::begin();
                        }
                        let mut d = crate::paint::Draw {
                            canvas: surface.canvas(),
                            fonts: &fonts,
                            hits: &mut hits,
                            sx: scale,
                            sy: scale,
                        };
                        crate::workspace::draw(&mut d, &a.view(), w, h);
                        a.hits = hits;
                    }
                    let what = format!("{theme:?} {contrast} {scale} {page}");
                    for (text, color, r) in audit::end() {
                        count += 1;
                        if color != theme::FAINT && r < 4.5 {
                            poor.push(format!("{r:.2} {what}: {text}"));
                        }
                    }
                    let out = |x: &Hit| {
                        x.x < -0.1 || x.y < -0.1 || x.x + x.w > w + 0.1 || x.y + x.h > h + 0.1
                    };
                    poor.extend(
                        a.hits
                            .iter()
                            .filter(|x| out(x))
                            .map(|x| format!("{what}: {x:?}")),
                    );
                    if page == "arrangement" {
                        for j in 0..a.now.session.tracks[0].lane.clips.len() {
                            let h = find(a, Clip(0, j));
                            assert!(h.w > 0. && h.h > 0.);
                        }
                    }
                })?;
            }
        }
    }
    assert!(count > 5_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}
#[path = "pattern_tests.rs"]
mod chooser;
