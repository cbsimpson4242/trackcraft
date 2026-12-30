// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools in lanes with automation, on a curve over clips and in the lane of
//! the tempo, and time that is marked over lanes and tracks.
use super::super::{arrange::On, shell_tests::*, *};
use super::{tests::*, Editor, Part as Pick, Tool};
use crate::audio::automation::{self as auto, Curve as Line, Owner, Param, Point, Shape};
use crate::session::{
    clips::Looping,
    events::Op,
    ranges::Step,
    takes::Place as Spot,
    tempo::{parts, Meter, Point as Speed},
};
use crate::studio::strands::{self as lanes, Key, Part, Place};

const FIRST: Owner = Owner::Track(KEYS);
const SECOND: Owner = Owner::Track(BASS);
const VOLUME: Param = Param::Volume;
const PAN: Param = Param::Pan;
const RISE: [(u64, f32); 3] = [(0, 0.2), (4 * BEAT, 0.6), (8 * BEAT, 0.4)];

fn set(a: &mut Studio, owner: Owner, p: &Param, all: &[(u64, f32)]) -> Result<()> {
    let points = all.iter().map(|x| Point::new(x.0, x.1, Shape::Linear));
    auto::store(&mut a.now.session, owner, p, points.collect())?;
    a.rebuild()
}
/// The song of the tools with lanes for volume and panning on the first track
/// and volume on the second, all with a curve. The first lane has the keys.
fn open() -> Result<Studio> {
    let mut a = studio()?;
    for (o, p) in [(SECOND, VOLUME), (FIRST, VOLUME), (FIRST, PAN)] {
        set(&mut a, o, &p, &RISE)?;
        a.strand_show(o, p)?;
    }
    a.strand_give(Place::new(FIRST, VOLUME));
    a.undo.clear();
    (a.start, a.span) = (0, 4 * BAR);
    see(&mut a);
    Ok(a)
}
fn curve(a: &Studio, owner: Owner, p: &Param) -> Vec<Point> {
    a.strand_points(owner, p).into_owned()
}
fn times(a: &Studio, owner: Owner, p: &Param) -> Vec<f64> {
    let all = curve(a, owner, p);
    all.iter().map(|p| p.at as f64 / BEAT as f64).collect()
}
fn value(a: &Studio, owner: Owner, p: &Param, at: u64) -> f32 {
    auto::value(&curve(a, owner, p), at).unwrap_or(f32::NAN)
}
/// Where a frame and a value are in a lane, or in the curve over the clips.
fn spot(a: &Studio, owner: Owner, p: &Param, at: u64, v: f32) -> (f32, f32) {
    let mut seen = a.arrange.strands.seen.iter();
    let n = seen.position(|s| s.place.is(owner, p)).expect("a lane");
    let (x, y, w, h) = a.strand_rect(n).unwrap();
    let room = Studio::strand_room(p);
    let t = (at as f64 - a.start as f64) / a.span as f64;
    let (low, high) = a.strand_reach(p);
    let up = (v - low) / (high - low);
    (x + w * t as f32, y + room + (h - 2. * room) * (1. - up))
}
/// A stroke in lanes, and the button up.
fn stroke(a: &mut Studio, held: &str, from: (f32, f32), to: (f32, f32)) -> Result<()> {
    hold(a, held);
    a.wave_clicks(1);
    drag(a, from, to)?;
    hold(a, "");
    see(a);
    Ok(())
}
fn poke(a: &mut Studio, held: &str, at: (f32, f32)) -> Result<()> {
    stroke(a, held, at, at)
}

#[test]
fn clips_and_lanes_have_one_tool_in_hand() -> Result<()> {
    let mut a = open()?;
    let pairs = [
        ("4", Tool::Pointer, lanes::Tool::Point),
        ("5", Tool::Time, lanes::Tool::Range),
        ("6", Tool::Pencil, lanes::Tool::Pencil),
        ("7", Tool::Knife, lanes::Tool::Knife),
        ("8", Tool::Eraser, lanes::Tool::Erase),
    ];
    for (k, tool, own) in pairs {
        key(&mut a, k)?;
        assert_eq!(a.tool_editor(), Editor::Lane);
        assert_eq!(a.tool_of(Editor::Arrange), Some(tool), "{k}");
        assert_eq!(a.tool_of(Editor::Lane), Some(tool), "{k}");
        assert_eq!(a.strand_hand_tool(), own, "{k}");
    }
    // The lane's own keys go through all of them, and clips follow.
    key(&mut a, "4")?;
    let mut seen = vec![];
    for _ in lanes::Tool::ALL {
        seen.push(a.strand_hand_tool());
        assert_eq!(a.tool_of(Editor::Arrange), Some(a.strand_hand_tool().hand()));
        key(&mut a, "T")?;
    }
    assert_eq!(seen, lanes::Tool::ALL);
    key(&mut a, "Shift+T")?;
    assert_eq!(a.strand_hand_tool(), lanes::Tool::Erase);
    // The pencil remembers how it draws while another tool is in hand.
    see(&mut a);
    click(&mut a, Action::Arrange(arrange::Part::Strand(Part::Tool(lanes::Tool::Line))))?;
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Pencil));
    key(&mut a, "7")?;
    key(&mut a, "6")?;
    assert_eq!(a.strand_hand_tool(), lanes::Tool::Line);
    // A tool of the bar is the tool of the lane, and other editors keep theirs.
    see(&mut a);
    click(&mut a, Action::Hand(Pick::Pick(Editor::Arrange, Tool::Eraser)))?;
    assert_eq!(a.strand_hand_tool(), lanes::Tool::Erase);
    assert_eq!(a.tool_of(Editor::Audio), Some(Tool::Pointer));
    // No file has any of it, and in the next project it is still in hand.
    let before = bytes(&a.now.session)?;
    key(&mut a, "5")?;
    assert_eq!(bytes(&a.now.session)?, before);
    key(&mut a, "6")?;
    a.action(New)?;
    see(&mut a);
    assert_eq!(a.strand_hand_tool(), lanes::Tool::Line);
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Pencil));
    Ok(())
}

#[test]
fn every_tool_works_in_a_lane() -> Result<()> {
    let mut a = open()?;
    let at = |a: &Studio, beat: u64, v| spot(a, FIRST, &VOLUME, beat * BEAT, v);
    let line = value(&a, FIRST, &VOLUME, 2 * BEAT);
    // The knife adds a point and leaves the line as it is.
    key(&mut a, "7")?;
    once(&mut a, "knife", |a| {
        let p = at(a, 2, 0.9);
        poke(a, "", p)
    })?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 2., 4., 8.]);
    assert!((value(&a, FIRST, &VOLUME, 2 * BEAT) - line).abs() < 1e-6);
    let quarter = value(&a, FIRST, &VOLUME, BEAT);
    assert!((quarter - 0.3).abs() < 1e-5, "{quarter}");
    // With Alt at every line of the grid that it is drawn over.
    once(&mut a, "every line", |a| {
        let (p, q) = (at(a, 5, 0.5), at(a, 7, 0.5));
        stroke(a, "Alt", p, q)
    })?;
    let all = times(&a, FIRST, &VOLUME);
    assert!([5., 6., 7.].iter().all(|b| all.contains(b)), "{all:?}");
    assert!((value(&a, FIRST, &VOLUME, 6 * BEAT) - 0.5).abs() < 1e-5);
    // Down over other lanes it cuts them all.
    once(&mut a, "three lanes", |a| {
        let (p, q) = (at(a, 3, 0.5), spot(a, SECOND, &VOLUME, 3 * BEAT, 0.5));
        stroke(a, "", p, q)
    })?;
    for (o, p) in [(FIRST, VOLUME), (FIRST, PAN), (SECOND, VOLUME)] {
        assert!(times(&a, o, &p).contains(&3.), "{o:?} {p:?}");
    }
    // The eraser takes points away, and the line goes on between the others.
    key(&mut a, "8")?;
    once(&mut a, "eraser", |a| {
        let (p, q) = (at(a, 5, 0.5), at(a, 7, 0.5));
        stroke(a, "", (p.0 - 4., p.1), (q.0 + 4., q.1))
    })?;
    let all = times(&a, FIRST, &VOLUME);
    assert!([0., 4., 8.].iter().all(|b| all.contains(b)), "{all:?}");
    assert!(!all.contains(&6.), "{all:?}");
    // The pencil draws what the hand does.
    key(&mut a, "6")?;
    once(&mut a, "pencil", |a| {
        let (p, q) = (at(a, 9, 0.2), at(a, 12, 0.9));
        stroke(a, "", p, q)
    })?;
    assert!((value(&a, FIRST, &VOLUME, 12 * BEAT) - 0.9).abs() < 0.03);
    // The pointer drags a point, and adds one where there is none.
    key(&mut a, "4")?;
    set(&mut a, FIRST, &VOLUME, &RISE)?;
    see(&mut a);
    once(&mut a, "drag", |a| {
        let (p, q) = (at(a, 4, 0.6), at(a, 6, 0.8));
        stroke(a, "", p, q)
    })?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 6., 8.]);
    once(&mut a, "add", |a| {
        let p = at(a, 2, 0.9);
        poke(a, "", p)
    })?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 2., 6., 8.]);
    // Time marks a lane, and changes nothing.
    key(&mut a, "5")?;
    nothing(&mut a, "mark", |a| {
        let (p, q) = (at(a, 1, 0.5), at(a, 3, 0.5));
        stroke(a, "", p, q)
    })?;
    assert_eq!(a.arrange.strands.mark, Some((BEAT, 3 * BEAT)));
    assert_eq!(a.arrange.strands.marked, [(FIRST, VOLUME)]);
    Ok(())
}

#[test]
fn modifiers_lend_a_tool_to_one_stroke_in_a_lane() -> Result<()> {
    let mut a = open()?;
    let at = |a: &Studio, beat: u64, v| spot(a, FIRST, &VOLUME, beat * BEAT, v);
    // Alt with the pencil erases, Ctrl+Alt cuts, Ctrl selects.
    key(&mut a, "6")?;
    once(&mut a, "erase", |a| {
        let p = at(a, 4, 0.6);
        stroke(a, "Alt", (p.0 - 5., p.1), (p.0 + 5., p.1))
    })?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 8.]);
    assert_eq!(a.tool_of(Editor::Lane), Some(Tool::Pencil));
    once(&mut a, "cut", |a| {
        let p = at(a, 4, 0.9);
        poke(a, "Ctrl+Alt", p)
    })?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 4., 8.]);
    nothing(&mut a, "select", |a| {
        let p = at(a, 8, 0.4);
        poke(a, "Ctrl", p)
    })?;
    assert_eq!(a.arrange.strands.times(FIRST, &VOLUME), [8 * BEAT]);
    // Alt with the eraser takes only the part that it goes over: what is around
    // it stays as it was.
    key(&mut a, "8")?;
    let (left, right) = (
        value(&a, FIRST, &VOLUME, BEAT),
        value(&a, FIRST, &VOLUME, 7 * BEAT),
    );
    once(&mut a, "a part", |a| {
        let (p, q) = (at(a, 2, 0.5), at(a, 6, 0.5));
        stroke(a, "Alt", p, q)
    })?;
    assert!((value(&a, FIRST, &VOLUME, BEAT) - left).abs() < 1e-4);
    assert!((value(&a, FIRST, &VOLUME, 7 * BEAT) - right).abs() < 1e-4);
    assert!(!times(&a, FIRST, &VOLUME).contains(&4.));
    // Alt with the time tool marks every lane in view.
    key(&mut a, "5")?;
    nothing(&mut a, "all lanes", |a| {
        let (p, q) = (at(a, 1, 0.5), at(a, 3, 0.5));
        stroke(a, "Alt", p, q)
    })?;
    assert_eq!(a.arrange.strands.marked.len(), 3);
    // After the button is up the tool in hand is the one from before.
    assert_eq!(a.strand_hand_tool(), lanes::Tool::Range);
    Ok(())
}

#[test]
fn keys_use_every_tool_in_a_lane() -> Result<()> {
    let mut a = open()?;
    a.cursor = 2 * BEAT;
    key(&mut a, "7")?;
    once(&mut a, "knife", |a| key(a, "9"))?;
    assert_eq!(times(&a, FIRST, &VOLUME), [0., 2., 4., 8.]);
    // The eraser without a selection takes the point next to the playhead.
    key(&mut a, "8")?;
    a.arrange.strands.chosen.clear();
    once(&mut a, "eraser", |a| key(a, "9"))?;
    assert_eq!(times(&a, FIRST, &VOLUME), RISE.map(|p| p.0 as f64 / BEAT as f64));
    // The pointer selects the nearest one, and with Shift another.
    key(&mut a, "4")?;
    nothing(&mut a, "pointer", |a| key(a, "9"))?;
    assert_eq!(a.arrange.strands.times(FIRST, &VOLUME).len(), 1);
    a.cursor = 8 * BEAT;
    nothing(&mut a, "one more", |a| key(a, "Shift+9"))?;
    assert_eq!(a.arrange.strands.times(FIRST, &VOLUME).len(), 2);
    // Time begins and ends where the playhead is.
    key(&mut a, "5")?;
    a.cursor = BEAT;
    nothing(&mut a, "begin", |a| key(a, "9"))?;
    a.cursor = 3 * BEAT;
    nothing(&mut a, "end", |a| key(a, "9"))?;
    assert_eq!(a.arrange.strands.mark, Some((BEAT, 3 * BEAT)));
    assert_eq!(a.arrange.strands.marked, [(FIRST, VOLUME)]);
    // The knife with marked time cuts at both ends or every line of the grid.
    key(&mut a, "7")?;
    once(&mut a, "all lines", |a| key(a, "Shift+9"))?;
    let all = times(&a, FIRST, &VOLUME);
    assert!([1., 2., 3.].iter().all(|b| all.contains(b)), "{all:?}");
    // The eraser empties marked time and keeps the lines around it.
    key(&mut a, "8")?;
    once(&mut a, "a part", |a| key(a, "Shift+9"))?;
    assert!(!times(&a, FIRST, &VOLUME).contains(&2.));
    assert!((value(&a, FIRST, &VOLUME, BEAT / 2) - 0.25).abs() < 1e-4);
    // The pencil is set down with Enter's own key as well.
    key(&mut a, "Esc")?;
    a.strand_give(Place::new(FIRST, VOLUME));
    key(&mut a, "6")?;
    nothing(&mut a, "pen", |a| key(a, "9"))?;
    assert!(a.arrange.strands.pen.is_some());
    once(&mut a, "draw", |a| {
        key(a, "Up")?;
        key(a, "Right")
    })?;
    Ok(())
}

#[test]
fn tools_work_on_the_curve_over_clips_and_in_the_tempo_lane() -> Result<()> {
    let mut a = studio()?;
    set(&mut a, FIRST, &PAN, &RISE)?;
    a.pick_clips(vec![(KEYS, 0)]);
    a.arrange.focus = true;
    a.strand_cover()?;
    let cover = a.now.session.shelf(FIRST).cover.clone();
    assert_eq!(cover, Some(PAN));
    a.undo.clear();
    (a.start, a.span) = (0, 4 * BAR);
    see(&mut a);
    let at = |a: &Studio, beat: u64, v| spot(a, FIRST, &PAN, beat * BEAT, v);
    let notes = heard(&a, KEYS);
    key(&mut a, "7")?;
    once(&mut a, "knife", |a| {
        let p = at(a, 2, 0.4);
        poke(a, "", p)
    })?;
    assert_eq!(times(&a, FIRST, &PAN), [0., 2., 4., 8.]);
    key(&mut a, "8")?;
    once(&mut a, "eraser", |a| {
        let p = at(a, 2, 0.4);
        stroke(a, "", (p.0 - 5., p.1), (p.0 + 5., p.1))
    })?;
    key(&mut a, "6")?;
    once(&mut a, "pencil", |a| {
        let (p, q) = (at(a, 9, 0.3), at(a, 11, 0.7));
        stroke(a, "", p, q)
    })?;
    key(&mut a, "4")?;
    once(&mut a, "pointer", |a| {
        let (p, q) = (at(a, 4, 0.6), at(a, 5, 0.5));
        stroke(a, "", p, q)
    })?;
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| {
        let (p, q) = (at(a, 1, 0.5), at(a, 3, 0.5));
        stroke(a, "", p, q)
    })?;
    assert_eq!(a.arrange.strands.marked, [(FIRST, PAN)]);
    assert_eq!(heard(&a, KEYS), notes, "the clip below is as it was");

    // The tempo lane takes them as well.
    let song = Owner::PROJECT;
    let mut a = studio()?;
    a.now.session.strands.tempo = Some(true);
    a.tempo_refresh();
    (a.start, a.span) = (0, 4 * BAR);
    see(&mut a);
    a.strand_give(Place::new(song, Param::Tempo));
    let at = |a: &Studio, beat: u64, bpm: f32| {
        let v = auto::song::norm(bpm.into());
        spot(a, song, &Param::Tempo, beat * BEAT, v)
    };
    key(&mut a, "7")?;
    for beat in [4, 8] {
        once(&mut a, "knife", |a| {
            let p = at(a, beat, 120.);
            poke(a, "", p)
        })?;
    }
    assert_eq!(times(&a, song, &Param::Tempo), [0., 4., 8.]);
    key(&mut a, "4")?;
    once(&mut a, "pointer", |a| {
        let (p, q) = (at(a, 8, 120.), at(a, 8, 200.));
        stroke(a, "", p, q)
    })?;
    let fast = curve(&a, song, &Param::Tempo)[2].value;
    assert!(fast > auto::song::norm(150.), "{fast}");
    key(&mut a, "8")?;
    once(&mut a, "eraser", |a| {
        let n = a.arrange.strands.seen.len();
        ensure!(n > 0, "no lane");
        let last = curve(a, song, &Param::Tempo)[1].at;
        let p = spot(a, song, &Param::Tempo, last, auto::song::norm(120.));
        stroke(a, "", (p.0 - 5., p.1), (p.0 + 5., p.1))
    })?;
    assert_eq!(times(&a, song, &Param::Tempo).len(), 2);
    key(&mut a, "5")?;
    nothing(&mut a, "time", |a| {
        let (p, q) = (at(a, 1, 120.), at(a, 3, 120.));
        stroke(a, "", p, q)
    })?;
    assert!(a.arrange.strands.mark.is_some());
    Ok(())
}

#[test]
fn what_is_on_top_gets_the_press() -> Result<()> {
    // The order that `tools.rs` states, looked up where the parts meet.
    let mut a = open()?;
    a.pick_clips(vec![(KEYS, 0)]);
    see(&mut a);
    let clip = find(&a, Clip(KEYS, 0));
    let under = |a: &Studio, x: f32, y: f32| {
        let mut hits = a.hits.iter().rev();
        let at = |h: &&Hit| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
        hits.find(at).map(|h| h.action)
    };
    let lane = |a: Option<Action>| {
        let graph = Action::Arrange(arrange::Part::Strand(Part::Graph(0)));
        matches!(a, Some(Action::Arrange(arrange::Part::Strand(Part::Graph(_)))))
            && std::mem::discriminant(&a.unwrap()) == std::mem::discriminant(&graph)
    };
    let title = (clip.x + clip.w / 2., clip.y + 4.);
    let body = (clip.x + clip.w / 2., clip.y + clip.h - 5.);
    assert_eq!(under(&a, title.0, title.1), Some(Clip(KEYS, 0)));
    assert_eq!(under(&a, body.0, body.1), Some(Clip(KEYS, 0)));
    // Its edges go before its body.
    assert_eq!(under(&a, clip.x + 1., body.1), Some(Left(KEYS, 0)));
    // The lane below its track has room of its own.
    let own = spot(&a, FIRST, &VOLUME, 2 * BEAT, 0.5);
    assert!(lane(under(&a, own.0, own.1)));
    // A curve over the clips takes everything below the titles, and the title
    // and the edges stay with the clip.
    a.arrange.strands.focus = false;
    a.strand_cover()?;
    see(&mut a);
    assert!(lane(under(&a, body.0, body.1)));
    assert_eq!(under(&a, title.0, title.1), Some(Clip(KEYS, 0)));
    // Marked time over all of it takes nothing away from anyone.
    let before: Vec<_> = [title, body, own].map(|p| under(&a, p.0, p.1)).into();
    a.arrange.range = Some((0, 4 * BEAT));
    a.arrange.on = On::Time;
    see(&mut a);
    let now: Vec<_> = [title, body, own].map(|p| under(&a, p.0, p.1)).into();
    assert_eq!(before, now);
    // Events of a clip that have the keys go before the curve.
    let mut a = studio()?;
    a.pick_clips(vec![(HITS, 0)]);
    a.strand_cover()?;
    a.strand_key(Key::Escape)?;
    a.arrange.strands.focus = false;
    a.pick_clips(vec![(HITS, 0)]);
    see(&mut a);
    let clip = find(&a, Clip(HITS, 0));
    let body = (clip.x + clip.w / 2., clip.y + clip.h * 0.7);
    assert!(lane(under(&a, body.0, body.1)));
    a.events_enter()?;
    see(&mut a);
    let now = under(&a, body.0, body.1);
    assert!(matches!(now, Some(Action::Event(_))), "{now:?}");
    Ok(())
}

/// Time over the first two tracks and the lanes between them.
fn both(a: &mut Studio, beats: (u64, u64)) -> Result<()> {
    key(a, "5")?;
    see(a);
    let p = at(a, beats.0 * BEAT, KEYS);
    let q = spot(a, SECOND, &VOLUME, beats.1 * BEAT, 0.5);
    stroke(a, "", p, q)?;
    ensure!(a.arrange.range == Some((beats.0 * BEAT, beats.1 * BEAT)), "{:?}", a.arrange.range);
    ensure!(a.arrange.lanes == Some(vec![KEYS, BASS]), "{:?}", a.arrange.lanes);
    ensure!(a.arrange.curves.len() == 3, "{:?}", a.arrange.curves);
    Ok(())
}
const CURVES: [(Owner, Param); 3] = [(FIRST, VOLUME), (FIRST, PAN), (SECOND, VOLUME)];
fn all(a: &Studio) -> [Vec<Point>; 3] {
    CURVES.map(|(o, p)| curve(a, o, &p))
}
/// The height of a curve at every half beat of a stretch.
fn heights(points: &[Point], from: u64, to: u64) -> Vec<f32> {
    let at = (from * 2..to * 2).map(|k| k * BEAT / 2 + BEAT / 4);
    at.map(|at| auto::value(points, at).unwrap_or(f32::NAN)).collect()
}
fn alike(a: &[f32], b: &[f32], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    let far = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    assert!(far.fold(0., f32::max) < 2e-3, "{what}: {a:?} {b:?}");
}

#[test]
fn marked_time_over_tracks_and_lanes_takes_both() -> Result<()> {
    // Whether curves go with clips or not, what was marked is meant.
    for follow in [false, true] {
        let ready = || -> Result<Studio> {
            let mut a = open()?;
            a.now.session.strands.follow = follow;
            both(&mut a, (1, 3))?;
            Ok(a)
        };
        let was = all(&ready()?);

        let mut a = ready()?;
        once(&mut a, "delete", |a| a.action(Delete))?;
        assert_eq!(heard(&a, KEYS)[..2], [(0., 60), (3., 65)]);
        for (now, was) in all(&a).iter().zip(&was) {
            assert!(!now.iter().any(|p| p.at > BEAT && p.at < 3 * BEAT - 1), "{now:?}");
            alike(&heights(now, 3, 8), &heights(was, 3, 8), "after a gap");
        }

        let mut a = ready()?;
        once(&mut a, "close the gap", |a| key(a, "Shift+Delete"))?;
        for (now, was) in all(&a).iter().zip(&was) {
            alike(&heights(now, 1, 6), &heights(was, 3, 8), "what followed");
        }

        let mut a = ready()?;
        once(&mut a, "silence", |a| {
            a.arrange_do(arrange::Key::InsertTime)
        })?;
        for (now, was) in all(&a).iter().zip(&was) {
            alike(&heights(now, 3, 10), &heights(was, 1, 8), "what followed");
        }

        let mut a = ready()?;
        once(&mut a, "repeat", |a| a.marked_repeat("2"))?;
        for (now, was) in all(&a).iter().zip(&was) {
            for k in [1, 3, 5] {
                alike(&heights(now, k, k + 2), &heights(was, 1, 3), "a round");
            }
            alike(&heights(now, 7, 12), &heights(was, 3, 8), "what followed");
        }

        let mut a = ready()?;
        once(&mut a, "reverse", |a| a.marked_turn())?;
        for (now, was) in all(&a).iter().zip(&was) {
            let mut back = heights(was, 1, 3);
            back.reverse();
            alike(&heights(now, 1, 3), &back, "turned around");
            alike(&heights(now, 3, 8), &heights(was, 3, 8), "what followed");
            alike(&heights(now, 0, 1), &heights(was, 0, 1), "what was before");
        }
        once(&mut a, "and back", |a| {
            both(a, (1, 3))?;
            a.marked_turn()
        })?;
        for (now, was) in all(&a).iter().zip(&was) {
            alike(&heights(now, 0, 8), &heights(was, 0, 8), "twice");
        }

        let mut a = ready()?;
        once(&mut a, "split", |a| a.action(Split))?;
        for (now, was) in all(&a).iter().zip(&was) {
            for at in [BEAT, 3 * BEAT] {
                assert!(now.iter().any(|p| p.at.abs_diff(at) <= 1), "{now:?}");
            }
            alike(&heights(now, 0, 8), &heights(was, 0, 8), "a cut");
        }

        let mut a = ready()?;
        nothing(&mut a, "copy", |a| a.arrange_do(arrange::Key::Copy))?;
        a.cursor = 12 * BEAT;
        once(&mut a, "paste", |a| a.arrange_do(arrange::Key::Paste))?;
        for (now, was) in all(&a).iter().zip(&was) {
            alike(&heights(now, 12, 14), &heights(was, 1, 3), "the copy");
        }
    }
    Ok(())
}

#[test]
fn marked_lanes_alone_leave_every_clip_as_it_is() -> Result<()> {
    let ready = || -> Result<Studio> {
        let mut a = open()?;
        // Not even when curves go along with clips.
        a.now.session.strands.follow = true;
        key(&mut a, "5")?;
        see(&mut a);
        let p = spot(&a, FIRST, &VOLUME, BEAT, 0.5);
        let q = spot(&a, SECOND, &VOLUME, 3 * BEAT, 0.5);
        stroke(&mut a, "", p, q)?;
        assert!(a.lanes_only() && a.arrange.range.is_none());
        assert_eq!(a.arrange.strands.marked.len(), 3);
        Ok(a)
    };
    let was = all(&ready()?);
    let clips = {
        let a = ready()?;
        (0..4).map(|i| spans(&a, i)).collect::<Vec<_>>()
    };
    type Edit = fn(&mut Studio) -> Result<()>;
    let edits: [(&str, Edit); 8] = [
        ("delete", |a| a.action(Delete)),
        ("close the gap", |a| a.arrange_do(arrange::Key::DeleteTime)),
        ("silence", |a| a.arrange_do(arrange::Key::InsertTime)),
        ("duplicate", |a| a.arrange_do(arrange::Key::DuplicateTime)),
        ("repeat", |a| a.marked_repeat("2")),
        ("reverse", |a| key(a, "Shift+8")),
        ("split", |a| a.action(Split)),
        ("duplicate over", |a| a.action(Duplicate)),
    ];
    for (what, edit) in edits {
        let mut a = ready()?;
        once(&mut a, what, edit)?;
        let now: Vec<_> = (0..4).map(|i| spans(&a, i)).collect();
        assert_eq!(now, clips, "{what}");
        assert_eq!(heard(&a, KEYS), heard(&ready()?, KEYS), "{what}");
        for (now, was) in all(&a).iter().zip(&was) {
            match what {
                "close the gap" => alike(&heights(now, 1, 6), &heights(was, 3, 8), what),
                "silence" => alike(&heights(now, 3, 10), &heights(was, 1, 8), what),
                "repeat" => alike(&heights(now, 5, 7), &heights(was, 1, 3), what),
                "split" => alike(&heights(now, 0, 8), &heights(was, 0, 8), what),
                _ => assert_ne!(now, was, "{what}"),
            }
        }
    }
    // What needs clips says why it does nothing.
    let mut a = ready()?;
    for id in ["bounce.join", "bounce.new-track", "arrange.in-range"] {
        assert!(!a.marked_ready(id), "{id}");
    }
    nothing(&mut a, "join", |a| {
        ensure!(a.consolidate().is_err(), "it joins clips");
        Ok(())
    })?;
    // One that is about clips and not about time joins them all the same.
    let mut b = ready()?;
    ensure!(b.lanes_only(), "a lane has the mark");
    let count = |a: &Studio| a.now.session.tracks[KEYS].lane.clips.len();
    let was = count(&b);
    b.pick_clips(vec![(KEYS, 0), (KEYS, 1)]);
    once(&mut b, "join clips", |a| {
        a.perform(commands::index("clips.join"))
    })?;
    assert_eq!(count(&b), was - 1);
    // Marking time on a track lets go of the lanes, and the other way round.
    let (p, q) = (at(&a, BEAT, KEYS), at(&a, 2 * BEAT, KEYS));
    stroke(&mut a, "", p, q)?;
    assert!(a.arrange.strands.mark.is_none() && a.arrange.range.is_some());
    let p = spot(&a, FIRST, &VOLUME, BEAT, 0.5);
    let q = spot(&a, FIRST, &VOLUME, 3 * BEAT, 0.5);
    stroke(&mut a, "", p, q)?;
    assert!(a.arrange.strands.mark.is_some() && a.arrange.range.is_none());
    Ok(())
}

/// The song with a loop, a linked copy and a loop of events, each with a curve
/// of its own, and curves of the tracks that go along.
fn curved() -> Result<Studio> {
    let mut s = song()?;
    s.loop_clips(&[(KEYS, 0)], Looping::Shown)?;
    s.delete_clips(&[(KEYS, 1)])?;
    s.resize_clips(&[(KEYS, 0)], false, 2 * BAR as i64)?;
    s.copy_clips(&[(BASS, 0)], 2 * BAR as i64, Some, true)?;
    s.loop_clips(&[(HITS, 0)], Looping::Shown)?;
    s.resize_clips(&[(HITS, 0)], false, BAR as i64)?;
    for i in [KEYS, BASS, HITS] {
        for c in &mut s.tracks[i].lane.clips {
            let from = if c.events().is_some() { c.offset } else { 0 };
            let line = |at: u64, v| Point::new(from + at, v, Shape::Curve(0.3));
            c.curves = vec![Line {
                param: Param::Gain,
                label: "Gain".into(),
                points: vec![line(0, 0.4), line(30_000, 0.1), line(80_000, 0.5)],
            }];
        }
        let points = RISE.iter().map(|x| Point::new(x.0, x.1, Shape::Linear));
        auto::store(&mut s, Owner::Track(i), &PAN, points.collect())?;
    }
    s.strands.follow = true;
    s.check_whole()?;
    let mut a = Studio::from_session(s, "Curved".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    Ok(a)
}

#[test]
fn tools_on_clips_with_curves_of_their_own_are_one_step() -> Result<()> {
    for i in [KEYS, BASS, HITS] {
        let mut a = curved()?;
        let own = |a: &Studio| {
            let clips = a.now.session.tracks[i].lane.clips.iter();
            clips.filter(|c| !c.is_blank() && c.curves.is_empty()).count()
        };
        let notes = heard(&a, i);
        key(&mut a, "7")?;
        once(&mut a, "knife", |a| tap(a, "", BEAT, i))?;
        once(&mut a, "every line", |a| {
            drawn(a, "Alt", (BEAT + 3_000, i), (4 * BEAT - 3_000, i))
        })?;
        // A note that is cut goes on in the next part.
        let whole = |all: Vec<(f64, u8)>| {
            let on = |x: &(f64, u8)| x.0.fract() == 0.;
            all.into_iter().filter(on).collect::<Vec<_>>()
        };
        assert_eq!(whole(heard(&a, i)), notes);
        assert!(spans(&a, i).len() > 3);
        assert_eq!(own(&a), 0, "every part has the curve");
        a.action(Undo)?;
        a.action(Undo)?;
        key(&mut a, "8")?;
        once(&mut a, "a part", |a| drawn(a, "Alt", (BEAT, i), (2 * BEAT, i)))?;
        assert_eq!(own(&a), 0);
        a.action(Undo)?;
        for (what, k) in [("repeat", ""), ("reverse", "Shift+8")] {
            let mut a = curved()?;
            key(&mut a, "5")?;
            drawn(&mut a, "", (BEAT, i), (3 * BEAT, i))?;
            hold(&mut a, "");
            let was = curve(&a, Owner::Track(i), &PAN);
            once(&mut a, what, |a| match k {
                "" => a.marked_repeat("2"),
                k => key(a, k),
            })?;
            let now = curve(&a, Owner::Track(i), &PAN);
            assert_ne!(now, was, "{what}: the curve of the track goes along");
            assert_eq!(own(&a), 0, "{what}");
            a.now.session.check_whole()?;
        }
        // A linked copy elsewhere is as it was.
        let mut a = curved()?;
        if i == BASS {
            let copy = heard(&a, i)[3..].to_vec();
            key(&mut a, "5")?;
            drawn(&mut a, "", (0, i), (4 * BEAT, i))?;
            hold(&mut a, "");
            once(&mut a, "reverse", |a| key(a, "Shift+8"))?;
            assert_eq!(heard(&a, i)[3..], copy);
        }
    }
    Ok(())
}

#[test]
fn lanes_go_by_the_grid_of_the_song_and_by_edges() -> Result<()> {
    let mut a = open()?;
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
        speed(11., 180., false),
    ];
    let meters = [meter(0., 4, 4), meter(4., 3, 4), meter(7., 7, 8)];
    a.now.session.set_tempo_map(&points, &meters)?;
    a.rebuild()?;
    (a.start, a.span) = (0, 6 * BAR);
    a.hands.snap.value = 1;
    a.snap_tick();
    see(&mut a);
    // Bars of any length under a tempo that changes: the knife goes by them.
    let end = a.now.session.end();
    let lines = a.now.session.step_lines((1, end), Step::Bar);
    assert!(lines.len() > 2 && lines[0] == BAR, "{lines:?}");
    let gaps: Vec<u64> = lines.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.windows(2).any(|g| g[0].abs_diff(g[1]) > 1_000), "{gaps:?}");
    key(&mut a, "7")?;
    once(&mut a, "every bar", |a| {
        let p = spot(a, FIRST, &VOLUME, 100, 0.5);
        let q = spot(a, FIRST, &VOLUME, end - 100, 0.5);
        stroke(a, "Alt", p, q)
    })?;
    let all: Vec<u64> = curve(&a, FIRST, &VOLUME).iter().map(|p| p.at).collect();
    assert!(lines.iter().all(|x| all.contains(x)), "{lines:?} {all:?}");
    // Keys go from line to line of the same grid.
    a.cursor = 0;
    key(&mut a, "4")?;
    key(&mut a, "Esc")?;
    a.strand_give(Place::new(FIRST, VOLUME));
    assert_eq!(a.snap_line(BAR + 10, 1), lines[1]);
    assert_eq!(a.snap_line(lines[2], -1), lines[1]);

    // Edges: points of other lanes and events hold what is near.
    let mut a = open()?;
    set(&mut a, SECOND, &VOLUME, &[(0, 0.5), (2 * BEAT + 1_700, 0.5)])?;
    a.arrange_change("Edit", |s| {
        let from = s.tracks[HITS].lane.clips[0].offset;
        let op = Op::Split(vec![from + 5 * BEAT + 1_300], None);
        s.edit_events(HITS, Spot::Clip(0), &[5], &op, &Default::default())?;
        s.loop_clips(&[(HITS, 0)], Looping::Shown)?;
        s.resize_clips(&[(HITS, 0)], false, 2 * BAR as i64)
    })?;
    a.strand_give(Place::new(FIRST, VOLUME));
    see(&mut a);
    let near = |x: u64| x as f64 + 300.;
    let (point, event) = (2 * BEAT + 1_700, 5 * BEAT + 1_300);
    assert_ne!(a.grid(near(point)), point);
    key(&mut a, "Alt+Shift+5")?;
    assert_eq!(a.grid(near(point)), point);
    assert_eq!(a.grid(near(event)), event);
    // The same event in the second round of its loop.
    assert_eq!(a.grid(near(event + 2 * BAR)), event + 2 * BAR);
    // A drag in the lane ends on the point of the other one.
    key(&mut a, "4")?;
    let p = spot(&a, FIRST, &VOLUME, 4 * BEAT, 0.6);
    let q = spot(&a, FIRST, &VOLUME, point + 300, 0.6);
    stroke(&mut a, "", p, q)?;
    let all: Vec<u64> = curve(&a, FIRST, &VOLUME).iter().map(|p| p.at).collect();
    assert_eq!(all[1], point);
    // Clips do not go by points of lanes that are not in use.
    a.arrange.strands.focus = false;
    assert_ne!(a.grid(near(point)), point);
    Ok(())
}

#[test]
fn the_switch_decides_for_curves_that_are_not_marked() -> Result<()> {
    use crate::session::ranges::curves::{timed, Time};
    type Edit = fn(&mut Studio) -> Result<()>;
    // What moves time moves everything on it. The others go by the switch.
    let edits: [(&str, Edit, Time, bool); 8] = [
        ("delete", |a| a.action(Delete), Time::Clear, false),
        ("cut", |a| a.arrange_do(arrange::Key::Cut), Time::Clear, false),
        ("split", |a| a.action(Split), Time::Cut, false),
        ("reverse", |a| a.marked_turn(), Time::Reverse, false),
        (
            "close the gap",
            |a| a.arrange_do(arrange::Key::DeleteTime),
            Time::Delete,
            true,
        ),
        (
            "silence",
            |a| a.arrange_do(arrange::Key::InsertTime),
            Time::Insert,
            true,
        ),
        (
            "duplicate",
            |a| a.arrange_do(arrange::Key::DuplicateTime),
            Time::Again(1),
            true,
        ),
        ("repeat", |a| a.marked_repeat("3"), Time::Again(3), true),
    ];
    for follow in [true, false] {
        for (what, edit, time, always) in edits {
            let mut a = open()?;
            a.now.session.strands.follow = follow;
            let was = all(&a);
            key(&mut a, "5")?;
            see(&mut a);
            // On the first track, from beginning to end.
            let (p, q) = (at(&a, BEAT, KEYS), at(&a, 3 * BEAT, KEYS));
            stroke(&mut a, "", p, q)?;
            assert!(a.arrange.curves.is_empty(), "{what}");
            assert_eq!(a.arrange.lanes, Some(vec![KEYS]));
            once(&mut a, what, edit)?;
            let now = all(&a);
            for (n, (now, was)) in now.iter().zip(&was).enumerate() {
                let what = format!("{what}, switch {follow}, curve {n}");
                let goes = n < 2 && (follow || always);
                let want = match goes {
                    true => timed(was, (BEAT, 3 * BEAT), time),
                    false => was.clone(),
                };
                let to = if what.starts_with("repeat") { 14 } else { 10 };
                // A point at the very end may be one frame apart.
                alike(&heights(now, 0, to), &heights(&want, 0, to), &what);
                assert!(goes || now == was, "{what}");
            }
        }
    }
    Ok(())
}

/// The lanes of the newest settings are lanes like any other: a point of a
/// drawn curve, what adds to it, how far a route goes that comes round, and a
/// setting inside a container.
#[test]
fn every_tool_works_in_the_lanes_of_newer_settings() -> Result<()> {
    use crate::audio::modulation::{kinds::DRAWN_HEAD, Home, Kind, Modulator};
    // All four lanes have to fit into the window.
    let mut a = studio()?;
    (a.start, a.span) = (0, 4 * BAR);
    let t = &mut a.now.session.tracks[KEYS];
    let id = t.lane.modulation.add(Modulator::new(Kind::Drawn, Home::Track))?;
    let m = t.lane.modulation.list.iter().find(|m| m.id == id).context("no modulator")?;
    let level = m.address(DRAWN_HEAD + 1);
    let route = t.lane.modulation.connect(id, 0, PAN, 0.4, String::new())?;
    t.lane.modulation.list[0].routes[0].around = true;
    let cell = t.enclose(crate::session::rig::Kind::Layers)?;
    let inner = Param::Within { cell, param: Box::new(Param::Volume) };
    a.rebuild()?;
    let more = level.kind(Some(auto::Layer::Add));
    for p in [level, more, Param::Route { modulator: id, route }, inner] {
        a.now.session.check_whole()?;
        assert!(auto::info(&a.now.session, FIRST, p.base()).is_some(), "{p:?}");
        set(&mut a, FIRST, &p, &RISE)?;
        a.strand_show(FIRST, p.clone())?;
        a.strand_give(Place::new(FIRST, p.clone()));
        a.strand_reveal();
        see(&mut a);
        let at = |a: &Studio, beat: u64, v| spot(a, FIRST, &p, beat * BEAT, v);
        let what = format!("{p:?}");
        key(&mut a, "7")?;
        once(&mut a, "knife", |a| {
            let to = at(a, 2, 0.9);
            poke(a, "", to)
        })?;
        assert_eq!(times(&a, FIRST, &p), [0., 2., 4., 8.], "{what}");
        key(&mut a, "8")?;
        once(&mut a, "eraser", |a| {
            let on = value(a, FIRST, &p, 2 * BEAT);
            let (from, to) = (at(a, 1, on), at(a, 3, on));
            stroke(a, "", from, to)
        })?;
        assert_eq!(times(&a, FIRST, &p), [0., 4., 8.], "{what}");
        key(&mut a, "6")?;
        once(&mut a, "pencil", |a| {
            let (from, to) = (at(a, 5, 0.9), at(a, 6, 0.9));
            stroke(a, "", from, to)
        })?;
        assert!(value(&a, FIRST, &p, 11 * BEAT / 2) > 0.75, "{what}");
        a.now.session.check_whole()?;
    }
    Ok(())
}
