// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools, the selection, the inspector and the layers on what notes and
//! events carry: operators, curves for their track and ways to be stretched.
use super::super::{
    carried::{Key as Curves, Part as Curve},
    clips::Switch,
    commands::Context as Place,
    events::{Act, Dial, Key as Do, Part as Own, Side},
    inspector::Field,
    shell_tests::*,
    stretch::Setting,
    *,
};
use super::tests::*;
use super::Part as Mark;
use crate::{
    audio::automation::{Owner, Param, Point, Shape},
    session::{
        carried::{Carry, Change, Trace, STUCK},
        elastic::Edit,
        events::Op,
        folders::Place as Home,
        notefx::Operators,
        stretch::{Knob, Mode},
        takes::Place as Spot,
        Clip as Piece,
    },
};
use std::time::Duration;

fn trace(to: Param, top: f32) -> Trace {
    Trace {
        points: vec![Point::new(0, 0.5, Shape::Linear), Point::new(480, top, Shape::Linear)],
        ..Trace::new(to, "Volume".into())
    }
}
fn edit(s: &mut Session, k: usize, op: Op) -> Result<()> {
    s.edit_events(HITS, Spot::Clip(0), &[k], &op, &Default::default())?;
    Ok(())
}
/// The song with an event of every sort on its beats: one that repeats, one
/// left to chance, two with different curves, and one stretched as hits.
fn dressed() -> Result<Session> {
    let mut s = song()?;
    let o = Operators::default();
    edit(&mut s, 1, Op::Act(Operators { repeats: 3, ..o }))?;
    edit(&mut s, 2, Op::Act(Operators { chance: 40, ..o }))?;
    for (k, top) in [(3, 1.), (4, 0.)] {
        let c = Carry::new(vec![trace(Param::Volume, top)], false)?;
        edit(&mut s, k, Op::Carry(Change::All(c)))?;
    }
    edit(&mut s, 5, Op::Warp(vec![Edit::Mode(Mode::Hits), Edit::Knob(Knob::Keep(40))]))?;
    edit(&mut s, 6, Op::Warp(vec![Edit::Mode(Mode::Cycle)]))?;
    Ok(s)
}
/// The editor of these events, or the arrangement with them on show.
fn stage(editor: bool) -> Result<Studio> {
    let mut a = Studio::from_session(dressed()?, "Met".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    a.pick_clips(vec![(HITS, 0)]);
    (a.now.track, a.now.clip) = (HITS, 0);
    if editor {
        a.action(Tab(Tab::Notes))?;
        a.arrange.focus = false;
        settle(&mut a);
        assert!(a.events_shown());
    }
    Ok(a)
}
fn list(a: &Studio) -> Vec<Piece> {
    let c = &a.now.session.tracks[HITS].lane.clips[0];
    c.events().unwrap_or(&[]).to_vec()
}
fn choose(a: &mut Studio, picks: &[usize]) {
    a.events.picks = picks.to_vec();
    a.events.point = None;
    see(a);
}
/// Where a beat of the clip is in the editor.
fn on(a: &Studio, beat: f64) -> (f32, f32) {
    let area = a.wave_area();
    let x = (beat * BEAT as f64 - a.wave.start) / a.wave.span;
    (area.x + x as f32 * area.w, area.y + area.h / 2.)
}
fn over(a: &mut Studio, held: &str, from: f64, to: f64) -> Result<()> {
    see(a);
    let (p, q) = (on(a, from), on(a, to));
    hold(a, held);
    drag(a, p, q)
}
/// The events of a clip that its edges leave some of.
fn seen(c: &Piece) -> Vec<Piece> {
    let some = |e: &&Piece| e.start < c.offset + c.len && e.end() > c.offset;
    c.pieces().iter().filter(some).cloned().collect()
}
fn mode(e: &Piece) -> Option<Mode> {
    e.elastic.as_ref().map(|w| w.style().mode)
}

#[test]
fn the_knife_and_the_eraser_keep_what_events_carry() -> Result<()> {
    let mut a = stage(true)?;
    key(&mut a, "7")?;
    // One stroke over all sorts of events, on every line of the grid.
    let before = list(&a);
    once(&mut a, "knife", |a| over(a, "Alt", 1., 7.))?;
    let after = list(&a);
    assert!(after.len() > before.len() + 5);
    let zero = a.now.session.tracks[HITS].lane.clips[0].offset;
    for e in &after {
        let beat = (e.start - zero) / BEAT;
        let from = &before[beat as usize];
        assert_eq!(e.acts(), from.acts(), "beat {beat}");
        assert_eq!(mode(e), mode(from), "beat {beat}");
        assert_eq!(e.carry().traces(), from.carry().traces(), "beat {beat}");
        // It goes on in the curve from where it was cut.
        let into = (e.start - zero) % BEAT;
        if !e.carry().is_empty() {
            assert!((e.carry().place().frames - into as f64).abs() < 1., "beat {beat}");
        }
    }
    assert!(after.iter().filter(|e| !e.carry().is_empty()).count() > 2);
    a.action(Undo)?;
    settle(&mut a);
    // A part that is taken out leaves two events that know their places.
    key(&mut a, "8")?;
    once(&mut a, "eraser", |a| over(a, "Alt", 3.25, 3.5))?;
    let after = list(&a);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(after[4].carry().place().frames, BEAT as f64 / 2.);
    assert_eq!(after[3].carry(), before[3].carry());
    once(&mut a, "part of a repeat", |a| over(a, "Alt", 1.25, 1.5))?;
    assert!(list(&a)[1..3].iter().all(|e| e.acts().repeats == 3));
    Ok(())
}

#[test]
fn what_cannot_be_joined_says_why_and_stays() -> Result<()> {
    let mut a = stage(true)?;
    let refused = |a: &mut Studio, picks: &[usize], k: &str| -> Result<String> {
        choose(a, picks);
        let mut why = String::new();
        nothing(a, k, |a| {
            if let Err(e) = key(a, k) {
                why = e.to_string();
            }
            a.key_up(None)
        })?;
        Ok(if why.is_empty() { a.status.clone() } else { why })
    };
    // Operators first have to be written out.
    for k in ["G", "Shift+G"] {
        let why = refused(&mut a, &[1, 2], k)?;
        assert!(why.to_lowercase().contains("write"), "{k}: {why}");
    }
    // Curves that are not the same have to go.
    for k in ["G", "Shift+G"] {
        let why = refused(&mut a, &[3, 4], k)?;
        assert!(why.contains(STUCK), "{k}: {why}");
    }
    // Written out in one step, they join.
    once(&mut a, "write out", |a| key(a, "Ctrl+Alt+O").and(a.key_up(None)))?;
    assert!(list(&a).iter().all(|e| e.acts().is_default()));
    assert_eq!(list(&a).iter().filter(|e| mode(e) == Some(Mode::Hits)).count(), 1);
    choose(&mut a, &[1, 2, 3]);
    once(&mut a, "print", |a| key(a, "Shift+G").and(a.key_up(None)))?;
    Ok(())
}

#[test]
fn marked_time_turns_and_repeats_what_events_carry() -> Result<()> {
    let mut a = stage(false)?;
    let mark = |a: &mut Studio, beats: (u64, u64)| {
        a.arrange.focus = true;
        a.arrange.on = arrange::On::Time;
        a.arrange.range = Some((beats.0 * BEAT, beats.1 * BEAT));
        (a.now.track, a.cursor) = (HITS, beats.0 * BEAT);
        see(a);
    };
    let all = |a: &Studio| -> Vec<Piece> {
        let clips = &a.now.session.tracks[HITS].lane.clips;
        clips.iter().filter(|c| !c.is_blank()).flat_map(seen).collect()
    };
    let before = all(&a);
    // Four beats, with the curve on the last of them.
    mark(&mut a, (0, 4));
    once(&mut a, "reverse", |a| a.perform(commands::index("range.reverse")))?;
    let turned = all(&a);
    let one = turned.iter().find(|e| !e.carry().is_empty()).context("no curve")?;
    let old = before[3].carry();
    assert!(one.carry() != old);
    // What it did at its end it now does at its start.
    let read = |c: &Carry, beats: f64| {
        let p = crate::session::carried::Place { beats, frames: beats * BEAT as f64 };
        c.traces()[0].at(p)
    };
    for x in [0.05, 0.25, 0.5, 0.95] {
        let (now, was) = (read(&one.carry(), x), read(&old, 1. - x));
        assert!((now - was).abs() < 0.01, "{x}: {now} for {was}");
    }
    // The operators are those of the same events.
    let acts = |all: &[Piece]| {
        let mut n: Vec<_> = all.iter().map(|e| (e.acts().repeats, e.acts().chance)).collect();
        n.sort_unstable();
        n
    };
    assert_eq!(acts(&turned), acts(&before));
    a.action(Undo)?;
    settle(&mut a);
    mark(&mut a, (1, 6));
    once(&mut a, "repeat", |a| a.marked_repeat("2"))?;
    let count = |all: &[Piece], f: fn(&Piece) -> bool| all.iter().filter(|e| f(e)).count();
    let more = all(&a);
    assert_eq!(count(&more, |e| e.acts().repeats == 3), 3);
    assert_eq!(count(&more, |e| !e.carry().is_empty()), 6);
    assert_eq!(count(&more, |e| mode(e) == Some(Mode::Hits)), 3);
    Ok(())
}

#[test]
fn a_block_of_a_folder_takes_all_of_it_along() -> Result<()> {
    let mut s = dressed()?;
    let folder = s.add_folder("Band", Home { folder: 0, index: 0 })?;
    s.move_tracks(&[HITS], Home { folder, index: 0 })?;
    s.folders[0].folded = true;
    let own = s.tracks.iter().position(|t| t.lane.name == "Hits").unwrap();
    let mut a = Studio::from_session(s, "Blocks".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    let pieces = |a: &Studio| -> Vec<Vec<Piece>> {
        let clips = &a.now.session.tracks[own].lane.clips;
        clips.iter().filter(|c| !c.is_blank()).map(seen).collect()
    };
    let before = pieces(&a);
    let id = a.now.session.folders[0].id;
    let block = Action::Arrange(arrange::Part::Block(0, 0));
    click(&mut a, block)?;
    assert!(a.block_picked(id, (0, 2 * BAR)));
    a.cursor = 2 * BAR;
    once(&mut a, "duplicate", |a| key(a, "Ctrl+D"))?;
    let after = pieces(&a);
    assert_eq!(after.len(), 2);
    let same = |a: &[Piece], b: &[Piece]| {
        let one = |e: &Piece| (e.acts(), e.carry(), e.elastic.clone());
        a.iter().map(one).eq(b.iter().map(one))
    };
    assert!(same(&after[0], &before[0]) && same(&after[1], &before[0]));
    // Cut in the middle of an event, both parts know where they are.
    click(&mut a, block)?;
    a.cursor = 3 * BEAT + BEAT / 2;
    once(&mut a, "cut", |a| key(a, "S"))?;
    let cut = pieces(&a);
    assert_eq!(cut.len(), 3);
    assert_eq!(cut[0].last().unwrap().carry(), before[0][3].carry());
    assert_eq!(cut[1][0].carry().traces(), before[0][3].carry().traces());
    // The event is whole in both. What the clip shows of it starts in its middle.
    let clips = &a.now.session.tracks[own].lane.clips;
    let second = clips.iter().find(|c| c.start == a.cursor).context("no second part")?;
    let into = second.offset - cut[1][0].start;
    assert_eq!((into, cut[1][0].len), (BEAT / 2, before[0][3].len));
    assert_eq!(cut[1][0].carry(), before[0][3].carry());
    Ok(())
}

#[test]
fn choosing_alike_works_on_every_page_beside_the_events() -> Result<()> {
    let mut a = stage(true)?;
    a.now.session.edit_events(
        HITS,
        Spot::Clip(0),
        &[1, 4, 6],
        &Op::Name("Kick".into()),
        &Default::default(),
    )?;
    for page in ["event", "operators", "curves", "stretch"] {
        match page {
            "stretch" => a.perform(commands::index("stretch.page"))?,
            "event" => {}
            _ => key(&mut a, "/")?,
        }
        see(&mut a);
        let side = match page {
            "operators" => Side::Operators,
            "curves" => Side::Curves,
            _ => Side::Event,
        };
        assert_eq!((a.events.panel, a.stretch_shown()), (side, page == "stretch"));
        nothing(&mut a, page, |a| {
            choose(a, &[4]);
            key(a, "Shift+4")?;
            assert_eq!(a.events.picks, [1, 4, 6], "{page}");
            key(a, "Shift+5")?;
            assert_eq!(a.events.picks, [0, 2, 3, 5, 7], "{page}");
            choose(a, &[1]);
            key(a, "Shift+6")?;
            key(a, "Ctrl+Shift+6")?;
            assert!(a.events.picks.contains(&7), "{page}");
            assert_eq!(a.events.panel, side);
            Ok(())
        })?;
    }
    Ok(())
}

/// Type into a row of the inspector and end with a key.
fn typed(a: &mut Studio, f: Field, text: &str, end: &str) -> Result<()> {
    a.arrange.focus = false;
    a.inspector.focus = true;
    see(a);
    let at = a.inspector.rows.iter().position(|r| r.field == f);
    a.inspector.at = at.with_context(|| format!("no row for {f:?}"))?;
    key(a, "T")?;
    a.type_text(text)?;
    let done = key(a, end);
    if done.is_err() {
        key(a, "Esc")?;
    }
    see(a);
    done
}

#[test]
fn a_typed_amount_goes_on_top_of_what_each_event_has() -> Result<()> {
    let mut a = stage(true)?;
    let act = |x| Field::Event(Some(x));
    choose(&mut a, &[1, 2, 3]);
    once(&mut a, "chance", |a| typed(a, act(Act::Chance), "-20", "Ctrl+Enter"))?;
    let of = |a: &Studio, f: fn(&Operators) -> i32| {
        list(a)[1..4].iter().map(|e| f(&e.acts())).collect::<Vec<_>>()
    };
    assert_eq!(of(&a, |o| o.chance.into()), [80, 20, 80]);
    once(&mut a, "repeats", |a| typed(a, act(Act::Repeats), "2", "Ctrl+Enter"))?;
    assert_eq!(of(&a, |o| o.repeats.into()), [5, 3, 3]);
    once(&mut a, "louder", |a| typed(a, act(Act::Loudness), "15", "Ctrl+Enter"))?;
    once(&mut a, "again", |a| typed(a, act(Act::Loudness), "15", "Ctrl+Enter"))?;
    assert_eq!(of(&a, |o| o.ramp.into()), [30; 3]);
    once(&mut a, "all", |a| typed(a, act(Act::Repeats), "2", "Enter"))?;
    assert_eq!(of(&a, |o| o.repeats.into()), [2; 3]);
    // Passes are a list, to which nothing can be added.
    nothing(&mut a, "passes", |a| {
        assert!(typed(a, Field::EventTurn, "2", "Ctrl+Enter").is_ok());
        a.action(Undo)
    })
    .ok();

    // Settings of the mode, where the chosen events have them.
    let mut a = stage(true)?;
    edit(&mut a.now.session, 7, Op::Warp(vec![Edit::Mode(Mode::Hits), Edit::Knob(Knob::Keep(70))]))?;
    settle(&mut a);
    choose(&mut a, &[5, 6, 7]);
    let keep = Field::Shape(Setting::Keep);
    let row = |a: &Studio, f: Field| {
        let r = a.inspector.rows.iter().find(|r| r.field == f);
        r.map(|r| (r.value.clone(), r.mixed))
    };
    assert_eq!(row(&a, Field::Stretch), Some(("Hits".into(), true)));
    assert_eq!(row(&a, keep), Some(("40%".into(), true)));
    assert_eq!(a.inspector.rows.iter().filter(|r| r.field == Field::Stretch).count(), 1);
    once(&mut a, "keep", |a| typed(a, keep, "10", "Ctrl+Enter"))?;
    let style = |a: &Studio, k: usize| list(a)[k].elastic.as_ref().unwrap().style();
    assert_eq!((style(&a, 5).cutting.keep, style(&a, 7).cutting.keep), (50, 80));
    assert_eq!(style(&a, 6).mode, Mode::Cycle);
    assert_eq!(a.events.picks.len(), 3);
    choose(&mut a, &[5, 7]);
    once(&mut a, "one value", |a| typed(a, keep, "60 %", "Enter"))?;
    assert_eq!((style(&a, 5).cutting.keep, style(&a, 7).cutting.keep), (60, 60));
    // A list of choices takes no amount.
    nothing(&mut a, "tail", |a| {
        assert!(typed(a, Field::Shape(Setting::After), "2", "Ctrl+Enter").is_err());
        Ok(())
    })?;
    // A cycle has a length or a note.
    choose(&mut a, &[6]);
    let (length, note) = (Setting::Length, Setting::Note);
    once(&mut a, "length", |a| typed(a, Field::Shape(length), "12.5", "Enter"))?;
    assert_eq!(style(&a, 6).cycle.length, 125);
    once(&mut a, "note", |a| typed(a, Field::Shape(note), "C2", "Enter"))?;
    once(&mut a, "higher", |a| typed(a, Field::Shape(note), "2", "Ctrl+Enter"))?;
    assert_eq!(style(&a, 6).cycle.note, Some(38));
    nothing(&mut a, "no length", |a| {
        assert!(typed(a, Field::Shape(length), "1", "Ctrl+Enter").is_err());
        Ok(())
    })?;
    once(&mut a, "off", |a| typed(a, Field::Shape(note), "off", "Enter"))?;
    assert_eq!(style(&a, 6).cycle.note, None);
    Ok(())
}

#[test]
fn one_page_at_a_time_stands_beside_the_events() -> Result<()> {
    let mut a = stage(true)?;
    let tab = |n| Action::Event(Own::Do(Do::Panel(n)));
    let page = Action::Command(commands::index("stretch.page") as u16);
    choose(&mut a, &[3]);
    key(&mut a, "Alt+K")?;
    see(&mut a);
    assert!(a.carried_shown() && a.carried_focused());
    click(&mut a, page)?;
    see(&mut a);
    // The curves are gone with their page, and the keys with them.
    assert!(a.stretch_shown() && !a.carried_shown() && !a.carried_focused());
    assert_eq!(a.layers()[0], Place::Stretch);
    click(&mut a, tab(1))?;
    go_on(&mut a)?;
    see(&mut a);
    assert!(!a.stretch_shown() && a.events.panel == Side::Operators);
    let chance = Action::Event(Own::Knob(Dial::Act(Act::Chance)));
    assert!(a.hits.iter().any(|h| h.action == chance));
    // Commands of a page open it.
    for (id, side) in [("events.pass", Side::Operators), ("events.curves", Side::Curves)] {
        a.perform(commands::index("stretch.page"))?;
        assert!(a.stretch_shown());
        a.perform(commands::index(id))?;
        see(&mut a);
        assert!(!a.stretch_shown() && a.events.panel == side, "{id}");
    }
    Ok(())
}

#[test]
fn what_stretches_is_not_among_the_curves_for_the_track() -> Result<()> {
    let mut a = stage(true)?;
    choose(&mut a, &[0]);
    key(&mut a, "Alt+K")?;
    // By moving it.
    key(&mut a, "M")?;
    assert!(a.carried_desk().learning());
    nothing(&mut a, "learn", |a| {
        for id in ["stretch.mode-mix", "stretch.keep", "events.mode-next", "events.formant-up", "events.pitch-up"] {
            let e = a.perform(commands::index(id)).map_err(|e| e.to_string());
            let why = e.err().unwrap_or_else(|| a.status.clone());
            assert!(why.contains("curves of their own"), "{id}: {why}");
        }
        Ok(())
    })?;
    if a.carried_desk().learning() {
        key(&mut a, "Esc")?;
    }
    // Or by its name.
    a.action(Action::Carried(Curve::Do(Curves::Open)))?;
    if !a.carried_focused() {
        a.action(Action::Carried(Curve::Do(Curves::Open)))?;
    }
    key(&mut a, "A")?;
    a.type_text("formants")?;
    assert!(a.carried_found().is_empty());
    assert!(stretch::looked_for("formants") && !stretch::looked_for("volume"));
    see(&mut a);
    Ok(())
}

/// What notes of a track carry, in the order that they are heard.
fn carries(a: &Studio, i: usize) -> Vec<Vec<(Param, f32)>> {
    let mut all = a.now.session.tracks[i].notes_between((0, session::MAX_FRAMES));
    all.sort_by_key(|x| (x.1.start, x.1.note.key));
    let one = |c: Carry| c.traces().iter().map(|t| (t.to.clone(), t.points.last().unwrap().value)).collect();
    all.iter().map(|x| one(x.1.note.expression.carry)).collect()
}

#[test]
fn curves_of_notes_go_to_every_layer_that_is_open() -> Result<()> {
    let mut a = studio()?;
    let all = [(KEYS, 0), (KEYS, 1), (BASS, 0)];
    (a.now.track, a.now.clip) = all[0];
    a.pick_clips(all.to_vec());
    key(&mut a, "Ctrl+4")?;
    a.arrange.focus = false;
    see(&mut a);
    assert!(a.layered());
    key(&mut a, "Ctrl+A")?;
    a.action(Action::Carried(Curve::Do(Curves::Open)))?;
    see(&mut a);
    // The notes of the active layer are on show, not those of the others.
    assert_eq!(a.carried().all.len(), 4);
    once(&mut a, "a curve for all", |a| {
        a.carried_new(Owner::Track(KEYS), Param::Volume)?;
        // What was there does nothing yet. A figure makes it one that does.
        Ok(())
    })?;
    let vol = |v: f32| vec![(Param::Volume, v)];
    assert_eq!(carries(&a, KEYS), vec![vol(0.5); 6]);
    assert_eq!(carries(&a, BASS), vec![vol(0.5); 3]);
    // Undo may have chosen other notes.
    key(&mut a, "Ctrl+A").ok();
    let again = |a: &mut Studio| -> Result<()> {
        a.midi.roll.pick_set(vec![true; 9]);
        see(a);
        Ok(())
    };
    again(&mut a)?;
    // The second one is locked.
    a.layer_press(1, Switch::Lock)?;
    see(&mut a);
    assert_eq!(a.midi.roll.notes().len(), 7);
    a.midi.roll.pick_set(vec![true; 7]);
    see(&mut a);
    if !a.carried_focused() {
        a.action(Action::Carried(Curve::Do(Curves::Open)))?;
    }
    once(&mut a, "rise", |a| key(a, "F").and(a.key_up(None)))?;
    let up = |a: &Studio, i| carries(a, i).iter().map(|c| c[0].1).collect::<Vec<_>>();
    assert_eq!(up(&a, KEYS), [1., 1., 1., 1., 0.5, 0.5]);
    assert_eq!(up(&a, BASS), [1.; 3]);
    // A setting that only this track has stays on it.
    a.layer_press(1, Switch::Lock)?;
    see(&mut a);
    a.midi.roll.pick_set(vec![true; 9]);
    see(&mut a);
    once(&mut a, "remove", |a| key(a, "Shift+Delete").and(a.key_up(None)))?;
    assert_eq!(carries(&a, BASS), vec![vec![]; 3]);
    // Those that had another curve lose it as well: it is the same setting.
    assert_eq!(carries(&a, KEYS), vec![vec![]; 6]);
    let _ = Mark::Layer(0, Switch::Eye);
    Ok(())
}

/// Operators go on in the old sound until the new one is there, and in the new
/// one from then on. What writes a file waits for it.
#[test]
fn an_event_that_repeats_plays_on_while_it_is_stretched() -> Result<()> {
    let mut a = stage(true)?;
    a.wave.patience = Duration::ZERO;
    edit(&mut a.now.session, 1, Op::Warp(vec![Edit::Pitch(300)]))?;
    settle(&mut a);
    let mut waited = 0;
    let mix = render(&a.now.session)?;
    choose(&mut a, &[1]);
    let clip = |a: &Studio| a.now.session.tracks[HITS].lane.clips[0].clone();
    for m in [Mode::Mix, Mode::Voice, Mode::Light, Mode::Cycle, Mode::Hits] {
        let old = clip(&a);
        let was = render(&a.now.session)?;
        a.stretch_mode(m)?;
        if a.wave.working() {
            waited += 1;
            assert!(a.wave.waits(HITS, &old));
            assert!(clip(&a) == old && render(&a.now.session)? == was, "{m:?}");
        }
        settle(&mut a);
        see(&mut a);
        let e = list(&a)[1].clone();
        assert_eq!((mode(&e), e.acts().repeats), (Some(m), 3));
        a.events.picks = vec![1];
    }
    assert!(waited > 0);
    // The rest of the clip is what it was.
    let now = render(&a.now.session)?;
    let beat = BEAT as usize;
    assert!(now[..beat] == mix[..beat] && now[2 * beat + 200..] == mix[2 * beat + 200..]);
    assert!(now[beat..2 * beat] != mix[beat..2 * beat]);
    Ok(())
}

/// Keys that mean something else everywhere than on the events or in their
/// curves. Whoever adds one has to see that the command it hides makes no sense
/// there, and that the list of keys tells it.
#[test]
fn keys_beside_the_events_hide_no_command_that_is_needed_there() {
    // All but one of these are as old as the events, or belong to every page
    // with a cursor: they step, delete, split, add and fit what is on the page.
    const KNOWN: &[(&str, &str)] = &[
        ("events.next", "focus.next"),
        ("events.previous", "focus.previous"),
        ("events.left", "view.left"),
        ("events.right", "view.right"),
        ("events.shuffle", "transport.record"),
        ("events.split", "edit.split"),
        ("events.join", "edit.snap"),
        ("events.delete", "edit.delete"),
        ("events.stretch-start-later", "project.templates"),
        ("events.stretch-start-earlier", "project.save-template"),
        ("events.even", "transport.loop"),
        ("events.cross", "go.automate"),
        ("events.cross-shorter", "project.move-left"),
        ("events.cross-longer", "project.move-right"),
        ("events.fade-in-longer", "view.rows-taller"),
        ("events.fade-out-longer", "track.taller"),
        ("events.fade-in-shorter", "view.rows-shorter"),
        ("events.fade-out-shorter", "track.shorter"),
        ("events.add", "focus.raise"),
        ("events.bend", "focus.lower"),
        ("events.point-up", "view.up"),
        ("events.point-down", "view.down"),
        ("events.name", "marker.rename"),
        ("events.zoom-in", "view.zoom-in"),
        ("events.zoom-out", "view.zoom-out"),
        ("events.whole", "view.fit"),
        ("curves.choose", "go.automate"),
        ("curves.choose", "focus.raise"),
        ("curves.next-point", "view.right"),
        ("curves.previous-point", "view.left"),
        ("curves.delete", "edit.delete"),
        ("curves.up", "view.up"),
        ("curves.down", "view.down"),
        ("curves.shape", "edit.split"),
        ("curves.figure", "view.fit"),
    ];
    let all = &commands::registry().list;
    let mut hidden = vec![];
    for here in [Place::Events, Place::Carried] {
        for c in all.iter().filter(|c| c.context == here) {
            for g in all.iter().filter(|g| g.context == Place::Global) {
                let both = c.defaults.iter().any(|k| g.defaults.contains(k));
                let known = KNOWN.contains(&(c.id.as_ref(), g.id.as_ref()));
                if both && !known {
                    hidden.push(format!("{} hides {}", c.id, g.id));
                }
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
    // Where the main line has commands of its own, nothing new is put.
    let taken = ["Alt+W", "Alt+B", "Alt+U", "Alt+M", "Alt+X", "Alt+Y", "Ctrl+B", "Ctrl+Alt+Q"];
    let shift = ["Q", "B", "U", "J", "P", "I", "D"].map(|k| format!("Alt+Shift+{k}"));
    let deep = ["F3", "F5", "F7", "F10", "H", "J", "K", "Q", "W", "1", "2"];
    let deep = deep.map(|k| format!("Ctrl+Shift+{k}"));
    let taken: Vec<String> = taken.map(String::from).into_iter().chain(shift).chain(deep).collect();
    let own = |id: &str| id.starts_with("curves.") || id.starts_with("stretch.");
    for c in all.iter().filter(|c| c.context == Place::Events || own(&c.id)) {
        for k in &c.defaults {
            assert!(!taken.contains(&k.to_string()), "{}: {k}", c.id);
        }
    }
}

/// The digits of the tools, with any keys held beside them, and the key of the
/// ring mean the same in every place. No editor or page has them for itself.
#[test]
fn no_place_takes_a_key_of_the_tools_or_of_the_ring() {
    use commands::{registry, Context};
    let list = &registry().list;
    let all = |c: &commands::Command| c.context == Context::Global;
    let ours = ["Tools", "Select", "Layers", "Views", "Snapping", "Touch and pen"];
    let mut keys = 0;
    for c in list.iter().filter(|c| all(c) && ours.contains(&c.category)) {
        for k in &c.defaults {
            let other = list.iter().find(|o| o.id != c.id && o.defaults.contains(k));
            assert_eq!(other.map(|o| &*o.id), None, "{k} of {}", c.id);
            keys += 1;
        }
    }
    assert!(keys >= 20, "{keys}");
}
/// The places that came with tools, events, automation clips and the curve
/// window have keys of their own, which hide some that work everywhere else.
/// These are the ones that are hidden on purpose, for something of the same
/// kind or because the letter is worth more there.
#[test]
fn editors_hide_only_the_keys_that_they_are_known_to_hide() {
    use commands::{registry, Context as C};
    let list = &registry().list;
    let places = [C::Events, C::Carried, C::Strands, C::Blocks, C::Stretch, C::Board, C::Takes];
    let known = [
        "edit.delete", "edit.duplicate", "edit.snap", "edit.split", "focus.lower", "focus.next",
        "focus.previous", "focus.raise", "go.automate", "marker.rename", "project.move-left",
        "project.move-right", "project.save-template", "project.templates", "track.shorter",
        "track.taller", "transport.loop", "transport.record", "transport.stop", "view.down",
        "view.fit", "view.left", "view.right", "view.rows-shorter", "view.rows-taller", "view.up",
        "view.zoom-in", "view.zoom-out",
    ];
    let mut bad = vec![];
    for c in list.iter().filter(|c| places.contains(&c.context)) {
        for k in &c.defaults {
            let mut wide = list.iter().filter(|g| g.context == C::Global);
            let hidden = wide.find(|g| g.defaults.contains(k));
            if let Some(g) = hidden.filter(|g| !known.contains(&&*g.id)) {
                bad.push(format!("{k} is {} and hides {}", c.id, g.id));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
