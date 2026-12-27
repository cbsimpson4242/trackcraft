// SPDX-License-Identifier: GPL-3.0-or-later
//! Note tools and the key of the project as a person uses them: by keys, the
//! pointer and a MIDI keyboard, over what is drawn.
use super::*;
use crate::{
    session::key::Mark,
    studio::{
        arrange::Part as Lane,
        commands::{index, Context},
        roll::tools::Tool,
        shell_tests::*,
    },
};

const SEQ: usize = 0;
fn note(tick: u32, key: u8, len: u32) -> session::Note {
    session::Note {
        tick,
        key,
        len,
        velocity: 90,
        expression: Default::default(),
        ops: Default::default(),
    }
}
/// Two bars of notes at 120 BPM, and more tracks of notes and drums below.
fn stage() -> Result<Studio> {
    let track = |name: &str, notes: Vec<session::Note>, drums: bool| {
        let mut q = Sequence::new(120, 2);
        q.notes = notes;
        if drums {
            q.instrument = Instrument::Drums;
        }
        sequence_track(name.into(), q, Voice::Saw, 0, &[])
    };
    let lead = vec![note(0, 60, 240), note(240, 64, 240), note(480, 67, 240)];
    let pad = vec![note(0, 48, BAR), note(BAR, 53, BAR)];
    let kit = vec![note(0, 36, 60), note(480, 38, 60), note(960, 36, 60)];
    let s = Session {
        tracks: vec![
            track("Lead", lead, false)?,
            track("Pad", pad, false)?,
            track("Kit", kit, true)?,
        ],
        ..Session::default()
    };
    let mut a = Studio::from_session(s, "Notes".into());
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    Ok(a)
}
fn notes(a: &Studio) -> Vec<(u32, u8, u32)> {
    let s = a.now.session.tracks[a.now.track].sequence().unwrap();
    s.notes.iter().map(|n| (n.tick, n.key, n.len)).collect()
}
fn key_name(a: &Studio) -> String {
    name_of(a.key_here())
}
/// Choose a row of the list on show by typing.
fn choose(a: &mut Studio, text: &str) -> Result<()> {
    a.type_text(text)?;
    key(a, "Enter")
}
fn on(key: u8, velocity: u8) -> LiveMidi {
    LiveMidi::On {
        channel: 0,
        key,
        velocity,
    }
}
fn off(key: u8) -> LiveMidi {
    LiveMidi::Off { channel: 0, key }
}

#[test]
fn a_key_is_chosen_changed_moved_and_taken_away() -> Result<()> {
    let mut a = stage()?;
    a.perform(index("key.choose"))?;
    choose(&mut a, "d dorian")?;
    assert_eq!((key_name(&a), steps(&a)), ("D Dorian".into(), 1));
    assert_eq!(a.now.session.tonal.key.unwrap().root, 2);
    // From beat three on another one.
    a.cursor = 48_000;
    a.perform(index("key.change"))?;
    choose(&mut a, "Bb major")?;
    assert_eq!(key_name(&a), "Bb major");
    assert_eq!(a.now.session.tonal.marks.len(), 1);
    a.perform(index("key.earlier"))?;
    assert_eq!(
        (a.now.session.tonal.marks[0].frame, a.cursor),
        (42_000, 42_000)
    );
    a.perform(index("key.later"))?;
    assert_eq!(a.cursor, 48_000);
    a.perform(index("key.previous"))?;
    assert_eq!((a.cursor, key_name(&a)), (0, "D Dorian".into()));
    a.perform(index("key.next"))?;
    assert_eq!(a.cursor, 48_000);
    assert!(a.key_step(1).is_err());
    a.perform(index("key.remove"))?;
    assert_eq!(key_name(&a), "D Dorian");
    assert!(a.key_nudge(1).is_err());
    a.perform(index("key.remove"))?;
    assert_eq!(key_name(&a), "No key");
    assert!(a.key_remove().is_err());
    let count = steps(&a);
    for _ in 0..count {
        a.action(Undo)?;
    }
    assert!(a.now.session.tonal.is_default());
    for _ in 0..2 {
        a.action(Redo)?;
    }
    a.cursor = 60_000;
    assert_eq!(key_name(&a), "Bb major");
    Ok(())
}
#[test]
fn the_time_page_and_the_tools_page_turn_the_key() -> Result<()> {
    let mut a = stage()?;
    a.open_sheet(controls::Sheet::Time)?;
    a.refresh_tools(900.);
    a.adjust(16, 1)?;
    assert_eq!(key_name(&a), "C major");
    a.adjust(16, -1)?;
    a.adjust(17, 1)?;
    assert_eq!(key_name(&a), "B natural minor");
    a.adjust(19, 1)?;
    assert_eq!(key_name(&a), "No key");
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    a.perform(index("tools.scale"))?;
    a.perform(index("tools.scale.lower"))?;
    a.perform(index("tools.root.lower"))?;
    a.perform(index("tools.root.lower"))?;
    let label = SCALES[SCALES.len() - 1].name;
    assert_eq!(key_name(&a), format!("Bb {label}"));
    a.perform(index("tools.spelling"))?;
    assert_eq!(key_name(&a), format!("A# {label}"));
    Ok(())
}
#[test]
fn key_changes_are_dragged_and_removed_on_the_ruler() -> Result<()> {
    let mut a = stage()?;
    a.now.session.tonal.set(0, Some(ProjectKey::new(0, 0)));
    a.now
        .session
        .tonal
        .change(96_000, Some(ProjectKey::new(9, 1)))?;
    see(&mut a);
    let part = |i| Action::Arrange(Lane::KeyMark(i));
    let from = middle(find(&a, part(1)));
    let from = (find(&a, part(1)).x + 1., from.1);
    let width = find(&a, Seek).w;
    drag(&mut a, (from.0, from.1), (from.0 + width / 8., from.1))?;
    let at = a.now.session.tonal.marks[0].frame;
    assert!((119_000..=121_000).contains(&at), "{at}");
    assert_eq!(steps(&a), 1);
    see(&mut a);
    click(&mut a, part(1))?;
    assert_eq!((a.cursor, key_name(&a)), (at, "A natural minor".into()));
    // A click on the first goes to the start, and the button names it.
    click(&mut a, part(0))?;
    assert_eq!(a.cursor, 0);
    see(&mut a);
    let button = Action::Command(index("key.choose") as u16);
    let (x, y) = middle(find(&a, button));
    a.press(x, y)?;
    assert!(a.overlay());
    key(&mut a, "Esc")?;
    see(&mut a);
    let (x, y) = middle(find(&a, part(1)));
    a.secondary(x, y)?;
    assert!(a.now.session.tonal.marks.is_empty());
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(
        a.now.session.tonal.marks,
        [Mark {
            frame: 96_000,
            key: Some(ProjectKey::new(9, 1))
        }]
    );
    Ok(())
}

#[test]
fn the_page_takes_the_keys_and_gives_them_back() -> Result<()> {
    let mut a = stage()?;
    assert_eq!(a.layers()[0], Context::Notes);
    let named = |a: &Studio, k: &str| {
        let i = a.resolve(keymap::Chord::parse(k).unwrap());
        i.map(|i| commands::registry().list[i].id.to_string())
    };
    // Closed, its letters do what they always did.
    assert_eq!(named(&a, "K").as_deref(), Some("notes.lane-next"));
    assert_eq!(named(&a, "S").as_deref(), Some("edit.split"));
    key(&mut a, "D")?;
    assert_eq!(a.layers()[0], Context::NoteTools);
    assert_eq!(named(&a, "K").as_deref(), Some("tools.knife"));
    // What the page leaves alone still belongs to the notes and to playback.
    assert_eq!(named(&a, "Ctrl+Up").as_deref(), Some("notes.transpose-up"));
    assert_eq!(named(&a, "Space").as_deref(), Some("transport.play"));
    see(&mut a);
    find(&a, Roll(Part::Panel));
    // Along the rows to the grid of the third page, and round again.
    keys(&mut a, "Tab Tab Down")?;
    assert_eq!(a.midi.roll.desk_row().unwrap().id, "tools.strength");
    keys(&mut a, "Left Left Right")?;
    assert_eq!(a.midi.roll.tools.strength, 95);
    assert!(a.status.contains("95%"), "{}", a.status);
    keys(&mut a, "Shift+Enter Enter Down Down Down Enter")?;
    assert!(!a.midi.roll.tools.starts && a.undo.is_empty());
    key(&mut a, "D")?;
    assert_eq!(a.layers()[0], Context::Notes);
    assert!(a.midi.roll.tools.open);
    keys(&mut a, "D Esc")?;
    assert!(!a.midi.roll.tools.open && a.layers()[0] == Context::Notes);
    // By name every tool works without the page.
    a.cursor = 0;
    a.roll_key(Key::All, false)?;
    a.perform(index("tools.double"))?;
    assert_eq!(notes(&a), [(0, 60, 480), (480, 64, 480), (960, 67, 480)]);
    assert_eq!(steps(&a), 1);
    a.action(Undo)?;
    assert_eq!(notes(&a), [(0, 60, 240), (240, 64, 240), (480, 67, 240)]);
    Ok(())
}
#[test]
fn the_page_works_with_the_pointer_at_every_size() -> Result<()> {
    for size in SIZES {
        let mut a = stage()?;
        look(&mut a, size);
        let open = Roll(Part::Do(Key::Desk(Act::Open, 1)));
        let (x, y) = middle(find(&a, open));
        a.press(x, y)?;
        a.release()?;
        let mut seen = std::collections::HashSet::new();
        for (page, name) in desk::PAGES.iter().enumerate() {
            look(&mut a, size);
            let (x, y) = middle(find(&a, Roll(Part::Tools(page as u8))));
            a.press(x, y)?;
            a.release()?;
            for row in 0..desk::rows(page).count() {
                a.midi.roll.tools.row = row;
                look(&mut a, size);
                let panel = find(&a, Roll(Part::Panel));
                for h in &a.hits {
                    let Roll(Part::Do(Key::Desk(act, way))) = h.action else {
                        continue;
                    };
                    assert!(h.x >= panel.x && h.x + h.w <= panel.x + panel.w + 0.1);
                    assert!(
                        h.y >= panel.y && h.y + h.h <= panel.y + panel.h + 0.1,
                        "{act:?}"
                    );
                    if let Some(i) = desk::item_of(act, way).filter(|i| i.act == act) {
                        seen.insert(i.id);
                    }
                }
                let item = a.midi.roll.desk_row().unwrap();
                find(&a, Roll(Part::Do(Key::Desk(item.act, item.way))));
            }
            assert!(!name.is_empty());
        }
        assert_eq!(seen.len(), desk::ITEMS.len());
        // Left raises, right lowers, and the wheel goes along the rows.
        a.midi.roll.tools.page = desk::QUANTIZE;
        a.midi.roll.tools.row = 0;
        look(&mut a, size);
        let (x, y) = middle(find(&a, Roll(Part::Do(Key::Desk(Act::Swing, 1)))));
        a.press(x, y)?;
        a.release()?;
        a.press(x, y)?;
        a.release()?;
        a.secondary(x, y)?;
        assert_eq!(a.midi.roll.tools.swing, 5);
        let span = a.span;
        a.wheel(x, y, 0., -1.)?;
        assert_eq!((a.midi.roll.tools.row, a.span), (1, span));
        // Closed by its cross.
        let (x, y) = middle(find(&a, Roll(Part::Do(Key::Desk(Act::Close, 1)))));
        a.press(x, y)?;
        a.release()?;
        assert!(!a.midi.roll.tools.open);
    }
    Ok(())
}
#[test]
fn rows_of_the_key_and_what_is_planned_can_be_seen() -> Result<()> {
    for size in SIZES {
        let mut a = stage()?;
        a.now.session.tonal.set(0, Some(ProjectKey::new(0, 0)));
        a.now
            .session
            .tonal
            .change(96_000, Some(ProjectKey::new(3, 0)))?;
        let shaded = look(&mut a, size);
        a.midi.roll.tools.shade = false;
        let plain = look(&mut a, size);
        let grid = find(&a, Roll(Part::Grid));
        let f = a.midi.roll.frame(area(grid));
        let at = |b: &skia_safe::Bitmap, tick: f64, key: i32| {
            let c = b.get_color((f.x(tick) as i32, (f.y(key) + f.row / 2.) as i32));
            c.r() as i32 + c.g() as i32 + c.b() as i32
        };
        // In C major E lies in the light and D# does not. From bar two on, in E
        // flat major, it is the other way round.
        let (first, second) = (1500., 1920. + 1500.);
        assert!(at(&shaded, first, 64) > at(&shaded, first, 63) + 20);
        assert!(at(&shaded, second, 63) > at(&shaded, second, 64) + 20);
        assert_eq!(at(&plain, first, 64), at(&plain, second, 64));
        // The outline of a quantized note, unless it is not wanted.
        a.midi.roll.tools.grid = 11;
        (a.midi.roll.tools.open, a.midi.roll.tools.page) = (true, desk::QUANTIZE);
        a.midi.roll.tools.preview = false;
        look(&mut a, size);
        let before = look(&mut a, size);
        a.midi.roll.tools.preview = true;
        let shown = look(&mut a, size);
        let f = a.midi.roll.frame(area(find(&a, Roll(Part::Grid))));
        let red = |b: &skia_safe::Bitmap| {
            let y = f.y(64).round() as i32;
            let line = (f.x(480.) as i32 + 2..f.x(720.) as i32 - 2).step_by(3);
            line.filter(|x| {
                let c = b.get_color((*x, y));
                c.r() > 180 && c.r() as i32 - c.b() as i32 > 60
            })
            .count()
        };
        assert!(red(&shown) > 8 && red(&before) == 0, "{}", red(&shown));
        assert_eq!(notes(&a)[1], (240, 64, 240));
    }
    Ok(())
}
#[test]
fn the_release_lane_takes_the_pointer() -> Result<()> {
    let mut a = stage()?;
    a.perform(index("tools.release-lane"))?;
    see(&mut a);
    let (lane, grid) = (find(&a, Roll(Part::Release)), find(&a, Roll(Part::Grid)));
    let below = find(&a, Roll(Part::Velocity));
    assert!(lane.y >= below.y + below.h && lane.h >= 30.);
    let x = a.midi.roll.frame(area(grid)).x(240.);
    drag(&mut a, (x, lane.y + lane.h / 2.), (x, lane.y + 3.))?;
    let s = a.now.session.tracks[SEQ].sequence()?;
    let lifts: Vec<_> = s
        .notes
        .iter()
        .map(|n| n.expression.lift.is_some())
        .collect();
    assert_eq!((lifts, steps(&a)), (vec![false, true, false], 1));
    assert!(s.notes[1].expression.lift.unwrap() > 110 && s.notes[1].velocity == 90);
    // By keys, over a project file.
    keys(&mut a, "Ctrl+A D Shift+A")?;
    a.key_up(None)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lift.tcs");
    a.now.session.save(&path, false)?;
    let s = Session::open(&path)?.tracks[SEQ].sequence()?;
    assert_eq!(s.notes[0].expression.lift, Some(56));
    Ok(())
}
#[test]
fn tools_are_used_with_the_pointer_over_what_is_drawn() -> Result<()> {
    let mut a = stage()?;
    let place = |a: &Studio, tick: f64, key: i32| {
        let f = a.midi.roll.frame(area(find(a, Roll(Part::Grid))));
        (f.x(tick), f.y(key) + f.row / 2.)
    };
    keys(&mut a, "D K")?;
    assert_eq!(a.midi.roll.tools.tool, Tool::Knife);
    see(&mut a);
    let p = place(&a, 120., 60);
    a.press(p.0, p.1)?;
    a.release()?;
    assert_eq!(notes(&a)[..2], [(0, 60, 120), (120, 60, 120)]);
    key(&mut a, "E")?;
    let p = place(&a, 180., 60);
    a.press(p.0, p.1)?;
    a.release()?;
    assert_eq!(notes(&a)[..2], [(0, 60, 120), (240, 64, 240)]);
    // Ctrl selects with any tool in hand, and adds to what is selected: the
    // piece that the knife left.
    hold(&mut a, "Ctrl");
    let (p, q) = (place(&a, 200., 70), place(&a, 800., 62));
    drag(&mut a, p, q)?;
    hold(&mut a, "");
    assert_eq!(a.midi.roll.count(), 3);
    assert_eq!(steps(&a), 2);
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(notes(&a), [(0, 60, 240), (240, 64, 240), (480, 67, 240)]);
    Ok(())
}
#[test]
fn drums_show_pads_with_names_and_mutes() -> Result<()> {
    let mut a = stage()?;
    a.action(Select(2))?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    let r = &a.midi.roll;
    assert!(r.drumming() && r.tools.pads.iter().any(|p| p == &(36, "Kick".to_string())));
    assert_eq!(notes(&a).len(), 3);
    click(&mut a, Roll(Part::RowMute(36)))?;
    let s = a.now.session.tracks[2].sequence()?;
    let mutes: Vec<_> = s.notes.iter().map(|n| n.ops.mute).collect();
    assert_eq!((mutes, steps(&a)), (vec![true, false, true], 1));
    a.action(Undo)?;
    see(&mut a);
    a.perform(index("tools.drums"))?;
    see(&mut a);
    assert!(!a.midi.roll.drumming());
    assert!(!a
        .hits
        .iter()
        .any(|h| matches!(h.action, Roll(Part::RowMute(_)))));
    Ok(())
}
#[test]
fn ghosts_lie_where_the_other_tracks_play() -> Result<()> {
    let mut a = stage()?;
    // The pad begins half a bar later.
    a.now.session.tracks[1].lane.clips[0].start = 48_000;
    a.now.id += 1;
    assert!(a.midi.roll.tools.ghosts.is_empty());
    a.perform(index("tools.ghosts"))?;
    see(&mut a);
    let of = |a: &Studio, t: usize| -> Vec<(u8, f64, f64)> {
        let all = a.midi.roll.tools.ghosts.iter().filter(|g| g.track == t);
        all.map(|g| (g.key, g.tick, g.len)).collect()
    };
    assert_eq!(of(&a, 1), [(48, 960., 1920.), (53, 2880., 960.)]);
    assert_eq!(of(&a, 2).len(), 3);
    // One track fewer, from the list, which stays open for more.
    a.perform(index("tools.ghost-tracks"))?;
    choose(&mut a, "Kit")?;
    assert!(a.overlay());
    key(&mut a, "Esc")?;
    see(&mut a);
    assert!(of(&a, 2).is_empty() && of(&a, 1).len() == 2);
    // They go along when tracks change places.
    a.now.track = 1;
    a.move_chosen(1)?;
    assert_eq!(a.midi.roll.tools.others, [2]);
    a.perform(index("tools.ghosts"))?;
    see(&mut a);
    assert!(a.midi.roll.tools.ghosts.is_empty());
    Ok(())
}
#[test]
fn steps_come_from_a_midi_keyboard() -> Result<()> {
    let mut a = stage()?;
    a.midi.roll.cursor = (960, 60);
    a.perform(index("tools.steps"))?;
    assert_eq!(a.layers()[0], Context::NoteSteps);
    // Two keys together, then one.
    let bytes: &[u8] = &[
        0x90, 72, 100, 0x90, 76, 90, 0x80, 72, 64, 0x80, 76, 64, 0x90, 74, 80, 0x80, 74, 64,
    ];
    a.set_midi_input(MidiInput::start("Test".into(), bytes)?);
    let deadline = Instant::now() + Duration::from_secs(10);
    while notes(&a).len() < 6 {
        assert!(Instant::now() < deadline, "{:?}", notes(&a));
        let _ = a.tick();
    }
    assert_eq!(
        notes(&a)[3..],
        [(960, 72, 120), (960, 76, 120), (1080, 74, 120)]
    );
    let s = a.now.session.tracks[SEQ].sequence()?;
    assert_eq!([3, 4, 5].map(|i| s.notes[i].velocity), [100, 90, 80]);
    assert_eq!((steps(&a), a.midi.roll.step_at()), (2, 1200));
    // Its own keys: rest, longer steps, tie and back.
    keys(&mut a, ". ] ]")?;
    assert_eq!(a.midi.roll.step_at(), 1320);
    a.live_note(on(60, 64))?;
    a.live_note(off(60))?;
    assert_eq!(*notes(&a).last().unwrap(), (1320, 60, 180));
    key(&mut a, "/")?;
    assert_eq!(*notes(&a).last().unwrap(), (1320, 60, 360));
    keys(&mut a, ", ,")?;
    assert_eq!((notes(&a).len(), a.midi.roll.step_at()), (6, 1320));
    key(&mut a, "Esc")?;
    a.live_note(on(60, 64))?;
    a.live_note(off(60))?;
    assert_eq!((notes(&a).len(), a.layers()[0]), (6, Context::Notes));
    Ok(())
}
#[test]
fn played_notes_can_be_brought_into_the_key() -> Result<()> {
    let mut a = stage()?;
    a.now.session.tonal.set(0, Some(ProjectKey::new(0, 0)));
    a.now
        .session
        .tonal
        .change(96_000, Some(ProjectKey::new(1, 0)))?;
    // Off until it is asked for.
    assert_eq!(a.live_correct(0, on(61, 9)), on(61, 9));
    a.perform(index("tools.correct"))?;
    assert_eq!(a.live_correct(0, on(61, 9)), on(60, 9));
    // What follows goes with the note, whatever changes in between.
    let lift = |key| LiveMidi::Lift {
        channel: 0,
        key,
        velocity: 3,
    };
    a.perform(index("tools.correct"))?;
    a.perform(index("tools.correct"))?;
    a.perform(index("tools.correct"))?;
    assert_eq!(a.midi.roll.tools.correct, None);
    assert_eq!(a.live_correct(0, lift(61)), lift(60));
    assert_eq!(a.live_correct(0, off(61)), off(60));
    assert_eq!(a.live_correct(0, off(61)), off(61));
    // The key where the note is played counts.
    a.perform(index("tools.correct"))?;
    assert_eq!(a.live_correct(96_000, on(61, 9)), on(61, 9));
    assert_eq!(a.live_correct(96_000, on(62, 9)), on(61, 9));
    // A take keeps what was heard.
    let began = Instant::now() - Duration::from_secs(1);
    let count = a.now.session.tracks.len();
    a.midi.take = Some(Take {
        recorder: Recorder::default(),
        began,
        anchor: 0,
        map: a.now.session.sections(),
        synced: false,
        aligned: false,
        looping: false,
    });
    let message = a.live_correct(0, on(63, 80));
    let take = a.midi.take.as_mut().unwrap();
    take.recorder.event(0, message)?;
    a.midi_finish()?;
    assert_eq!(a.now.session.tracks.len(), count + 1);
    assert_eq!(notes(&a)[0].1, 62);
    // Drums are no part of a key.
    a.action(Select(2))?;
    assert_eq!(a.live_correct(0, on(61, 9)), on(61, 9));
    Ok(())
}
#[test]
fn chords_are_named_as_they_are_chosen_played_and_passed() -> Result<()> {
    let mut a = stage()?;
    let name = |a: &Studio, playing| a.midi.roll.chord_name(playing).unwrap_or_default();
    a.roll_key(Key::All, false)?;
    assert_eq!(name(&a, false), "C");
    a.live_note(on(57, 9))?;
    a.live_note(on(60, 9))?;
    a.live_note(on(64, 9))?;
    assert_eq!(name(&a, false), "Am");
    for k in [57, 60, 64] {
        a.live_note(off(k))?;
    }
    a.cursor = 0;
    a.perform(index("tools.scrub-right"))?;
    // A sixteenth later the first note still sounds.
    assert_eq!((a.cursor, a.midi.roll.cursor.0), (6_000, 120));
    assert!(a.status.starts_with("C4 at 1.1.2"), "{}", a.status);
    a.perform(index("tools.scrub-right"))?;
    assert!(a.status.starts_with("E4 at 1.1.3"), "{}", a.status);
    a.perform(index("tools.scrub-left"))?;
    a.perform(index("tools.scrub-left"))?;
    a.perform(index("tools.scrub-left"))?;
    assert_eq!(a.cursor, 0);
    assert!(a.midi.idle_cue.is_none(), "tests are silent");
    Ok(())
}
#[test]
fn a_midi_file_brings_its_key_along_with_its_tempo() -> Result<()> {
    let mut a = stage()?;
    a.now.session.tonal.set(0, Some(ProjectKey::new(2, 4)));
    a.now
        .session
        .tonal
        .change(48_000, Some(ProjectKey::new(9, 1)))?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("song.mid");
    let mut report = Default::default();
    session::interchange::write_midi(&a.now.session, "Song", &path, false, &mut report)?;
    let mut b = Studio::from_session(Session::default(), "Empty".into());
    b.midi_drop(&path)?;
    assert_eq!(b.now.session.tonal, a.now.session.tonal);
    // Notes that follow a project's own tempo leave its key alone.
    a.now.session.tonal.set(0, Some(ProjectKey::new(4, 0)));
    let own = a.now.session.tonal.clone();
    a.midi_drop(&path)?;
    assert_eq!(a.now.session.tonal, own);
    Ok(())
}

/// Letters write steps like any keyboard, also on a track that is armed. The
/// keys of step input that are no letters go on working, and what was written
/// is no phrase to be kept a second time.
#[test]
fn letters_write_steps_on_an_armed_track() -> Result<()> {
    use sdl2::keyboard::Scancode as S;
    let mut a = stage()?;
    a.midi.roll.cursor = (960, 60);
    a.arm(SEQ)?;
    a.perform(index("tools.steps"))?;
    a.piano_toggle()?;
    let play = |a: &mut Studio, codes: &[S]| -> Result<()> {
        for down in [true, false] {
            for code in codes {
                assert_eq!(a.piano_key(Some(*code), down, false, false), down);
            }
            a.tick()?;
        }
        Ok(())
    };
    play(&mut a, &[S::A, S::D])?;
    play(&mut a, &[S::G])?;
    let first = [(960, 60, 120), (960, 64, 120), (1080, 67, 120)];
    assert_eq!(notes(&a)[3..], first);
    // A rest, a longer step and a tie are signs, which the page keeps.
    assert!(!a.piano_key(Some(S::Period), true, false, false));
    keys(&mut a, ". ]")?;
    play(&mut a, &[S::K])?;
    key(&mut a, "/")?;
    let last = *notes(&a).last().unwrap();
    assert_eq!((last.0, last.1), (1320, 72));
    let count = notes(&a).len();
    let e = a.capture_phrase().unwrap_err().to_string();
    assert!(e.contains("No notes"), "{e}");
    // The notes that are played are brought into the key first.
    a.now.session.tonal.set(0, Some(ProjectKey::new(0, 0)));
    a.perform(index("tools.correct"))?;
    play(&mut a, &[S::W])?;
    assert_eq!(notes(&a).len(), count + 1);
    assert_ne!(notes(&a).last().unwrap().1, 61);
    // Without step input they are what may be kept afterwards.
    a.perform(index("tools.steps"))?;
    play(&mut a, &[S::H])?;
    assert_eq!(notes(&a).len(), count + 1);
    a.capture_phrase()?;
    Ok(())
}

/// Its key works in the piano roll whether the page of tools is there or not.
#[test]
fn step_input_begins_without_the_page_of_tools() -> Result<()> {
    let mut a = stage()?;
    assert!(!a.stepping());
    key(&mut a, "Shift+D")?;
    assert!(a.stepping(), "{}", a.status);
    key(&mut a, "Shift+D")?;
    assert!(!a.stepping());
    Ok(())
}
