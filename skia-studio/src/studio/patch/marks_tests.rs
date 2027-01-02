// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts, frames, swaps, modules in cables, drawn curves and note patches.
use super::*;
use crate::{
    audio::modular::{Region, Remark, FEW, POINTS},
    session::notefx::Kind as Effect,
};

fn popup_text(d: &Desk) -> String {
    d.c.popup.as_ref().unwrap().text.clone()
}
/// Oscillator into amplifier into output, far apart from each other.
fn row() -> Desk {
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for (k, kind) in [Kind::Saw, Kind::Vca, Kind::Output].into_iter().enumerate() {
        p.add(Node {
            at: Some([k as i16 * 60, 10]),
            ..Node::new(kind)
        })
        .unwrap();
    }
    p.connect(wire(0, 0, 1, 0)).unwrap();
    p.connect(Cable {
        amount: 0.5,
        ..wire(1, 0, 2, 0)
    })
    .unwrap();
    Desk::new(p)
}

#[test]
fn texts_are_written_moved_and_removed_with_keys_alone() {
    let mut d = Desk::new(Patch::default());
    d.key(Key::Write);
    d.type_in("First the bass,");
    d.key(Key::Accept(true));
    d.type_in("then the rest");
    d.key(Key::Accept(false));
    assert_eq!(d.p.remarks[0].text, "First the bass,\nthen the rest");
    assert_eq!(d.c.mark, Some(Mark::Text(0)));
    let at = d.p.remarks[0].at;
    d.keys(&[Key::Nudge(1, 0), Key::Nudge(0, -4)]);
    assert_eq!(d.p.remarks[0].at, [at[0] + 1, at[1] - 4]);
    d.key(Key::Adjust(1, false));
    assert!(d.p.remarks[0].large);
    d.key(Key::Enter);
    assert_eq!(popup_text(&d), d.p.remarks[0].text);
    d.type_in("!");
    d.key(Key::Accept(false));
    assert!(d.p.remarks[0].text.ends_with("rest!"));
    // An empty text is refused, and the list stays open.
    d.key(Key::Write);
    assert!(d.fails(Key::Accept(false)).contains("Type a text"));
    d.key(Key::Escape);
    d.key(Key::Delete);
    assert!(d.p.remarks.is_empty() && d.c.mark.is_none());
    assert!(d.fails(Key::Mark(1)).contains("Write a text"));
    // Every step can be undone by itself.
    let labels: Vec<_> = d.past.iter().map(|p| p.0).collect();
    let want = [
        "Text added",
        "Moved",
        "Moved",
        "Text sized",
        "Text changed",
        "Removed",
    ];
    assert_eq!(labels, want);
}
/// A new text begins beside what is there, wherever the pointer was.
#[test]
fn a_new_text_covers_no_node_and_no_other_text() {
    let mut d = row();
    d.c.pointer = None;
    for _ in 0..6 {
        d.key(Key::Write);
        d.type_in("What this part of the patch is for,\nin two lines");
        d.key(Key::Accept(false));
    }
    let nodes = d.p.nodes.iter().map(|n| {
        let (at, s) = (n.at.unwrap_or_default(), shape(n.kind));
        (at[0] as f32 * GRID, at[1] as f32 * GRID, s.w, s.h)
    });
    let texts = d.p.remarks.iter().map(|r| {
        let a = text_area(r);
        (a.x, a.y, a.w, a.h)
    });
    let all: Vec<_> = nodes.chain(texts).collect();
    let first = d.p.nodes.len();
    assert_eq!(all.len(), first + 6);
    for (i, a) in all.iter().enumerate().skip(first) {
        for b in &all[..i] {
            let over = a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3;
            assert!(!over, "{a:?} lies over {b:?}");
        }
    }
}
#[test]
fn frames_hold_modules_together() {
    let mut d = row();
    d.c.focus_on(&d.p, 0, At::Body);
    d.key(Key::Extend(1, 0));
    d.key(Key::Frame);
    let f = d.p.regions[0].clone();
    let at = |d: &Desk, id: u16| d.p.node(id).unwrap().at.unwrap();
    assert!(f.holds(at(&d, 0)) && f.holds(at(&d, 1)) && !f.holds(at(&d, 2)));
    // It moves what lies in it, and nothing else.
    d.key(Key::Nudge(4, 1));
    assert_eq!(
        (at(&d, 0), at(&d, 1), at(&d, 2)),
        ([4, 11], [64, 11], [120, 10])
    );
    assert_eq!(d.p.regions[0].at, [f.at[0] + 4, f.at[1] + 1]);
    d.key(Key::Extend(1, 0));
    assert_eq!(d.p.regions[0].size, [f.size[0] + 2, f.size[1]]);
    d.key(Key::Adjust(1, false));
    assert_eq!(d.p.regions[0].colour, (f.colour + 1) % 6);
    d.key(Key::Rename);
    d.type_in("Source");
    d.key(Key::Accept(false));
    assert_eq!(d.p.regions[0].title, "Source");
    // From the frame to its nodes, and copied with them it comes along.
    d.key(Key::Toggle);
    assert_eq!((d.c.chosen.clone(), d.c.mark), (vec![0, 1], None));
    d.keys(&[Key::Copy, Key::Paste]);
    assert_eq!(
        (d.p.regions.len(), d.p.nodes.len(), d.p.cables.len()),
        (2, 5, 3)
    );
    assert_eq!(d.p.regions[1].title, "Source");
    // Part of what it holds goes without it.
    d.c.chosen = vec![0];
    d.keys(&[Key::Copy, Key::Paste]);
    assert_eq!(d.p.regions.len(), 2);
    d.keys(&[Key::Mark(1), Key::Delete]);
    assert_eq!((d.p.regions.len(), d.p.nodes.len()), (1, 6));
    // With nothing chosen it is empty, for whatever comes.
    (d.c.focus, d.c.mark) = (None, None);
    d.c.chosen.clear();
    d.key(Key::Frame);
    assert_eq!(d.p.regions.len(), 2);
}
#[test]
fn texts_and_frames_answer_to_the_pointer() {
    let mut d = row();
    d.p.remarks.push(Remark {
        at: [10, 60],
        text: "Hello there".into(),
        large: false,
    });
    d.p.regions.push(Region {
        at: [-4, 2],
        size: [40, 50],
        ..Region::default()
    });
    d.c.fit(&d.p);
    let on = |d: &Desk, x: f32, y: f32| d.c.screen(x * GRID, y * GRID);
    assert_eq!(
        d.c.find(&d.p, on(&d, 11., 61.).0, on(&d, 11., 61.).1),
        Spot::Text(0)
    );
    let (a, b) = (on(&d, 11., 61.), on(&d, 21., 66.));
    d.drag(a, b, NONE);
    assert_eq!(d.p.remarks[0].at, [20, 65]);
    // By its title a frame moves with the oscillator in it.
    let (a, b) = (on(&d, 0., 3.), on(&d, 0., 9.));
    d.drag(a, b, NONE);
    assert_eq!(
        (d.p.regions[0].at, d.p.nodes[0].at),
        ([-4, 8], Some([0, 16]))
    );
    // By its corner it grows.
    let (a, b) = (on(&d, 35.5, 57.5), on(&d, 45.5, 47.5));
    d.drag(a, b, NONE);
    assert_eq!(d.p.regions[0].size, [50, 40]);
    // Its inside is canvas: a drag there chooses nodes.
    let (a, b) = (on(&d, -3., 12.), on(&d, 5., 20.));
    d.drag(a, b, NONE);
    assert_eq!(d.c.chosen, [0]);
    let at = on(&d, 21., 66.);
    let out = d.c.secondary(&d.p, at.0, at.1);
    d.take(out);
    assert!(d.p.remarks.is_empty());
}
#[test]
fn modules_go_into_cables_and_into_the_place_of_others() {
    let mut d = row();
    // By keys: the cable at the amplifier's output, then a filter into it.
    d.c.focus_on(&d.p, 1, At::Out(0));
    d.key(Key::Insert);
    d.type_in("ladder");
    d.key(Key::Accept(false));
    let id = d.p.nodes[3].id;
    assert_eq!(d.p.nodes[3].kind, Kind::Ladder);
    let find = |d: &Desk, a: (u16, u8), b: (u16, u8)| {
        let mut all = d.p.cables.iter();
        all.find(|c| (c.from, c.output, c.to, c.input) == (a.0, a.1, b.0, b.1))
            .map(|c| c.amount)
    };
    // The amount stays with what came in.
    assert_eq!(find(&d, (1, 0), (id, 0)), Some(0.5));
    assert_eq!(find(&d, (id, 0), (2, 0)), Some(1.));
    assert_eq!((find(&d, (1, 0), (2, 0)), d.p.cables.len()), (None, 3));
    // Between its neighbours, and on top of neither.
    let at = d.p.nodes[3].at.unwrap()[0];
    assert!(at > 60 && at < 120, "{at}");
    assert!(d.p.check().is_ok() && d.c.focus == Some(id));

    // The oscillator becomes a pulse and keeps what both have.
    d.p.nodes[0].params[2] = 0.33;
    d.p.nodes[0].name = "Lead".into();
    d.c.focus_on(&d.p, 0, At::Body);
    d.key(Key::Swap);
    // The likeliest come first: oscillators with the same ports.
    let p = d.c.popup.as_ref().unwrap();
    assert!((0..6).all(|i| p.row(i).unwrap().side == "Oscillators"));
    d.type_in("pulse");
    d.key(Key::Accept(false));
    let n = d.p.node(0).unwrap();
    assert_eq!(
        (n.kind, &*n.title(), n.params[2]),
        (Kind::Pulse, "Lead", 0.33)
    );
    assert_eq!(find(&d, (0, 0), (1, 0)), Some(1.));
    // An amplifier in the place of the ladder has no cutoff. Audio stays.
    d.c.focus_on(&d.p, id, At::Body);
    d.key(Key::Swap);
    d.type_in("gain");
    d.key(Key::Accept(false));
    assert_eq!(d.p.cables.len(), 3);
    // Without a cable there is nothing to put a module into.
    d.c.focus = None;
    d.c.cable = None;
    assert!(d.fails(Key::Insert).contains("Pick a cable"));
}
#[test]
fn any_module_can_take_the_place_of_any_other() {
    let mut seen = 0;
    for (k, &old) in Kind::ALL.iter().enumerate() {
        let new = Kind::ALL[(k * 37 + 11) % Kind::ALL.len()];
        let mut p = Patch::default();
        p.add(Node::new(old)).unwrap();
        for i in 0..old.info().ins.len() as u8 {
            let from = p.add(Node::new(Kind::Constant)).unwrap() as u16;
            p.connect(wire(from, 0, 0, i)).unwrap();
        }
        let count = p.cables.len();
        super::super::marks::swap(&mut p, 0, new).unwrap();
        assert!(p.check().is_ok() && p.nodes[0].kind == new);
        if new.info().ins.len() >= old.info().ins.len() {
            seen += p.cables.len();
            assert!(p.cables.len() <= count);
        }
    }
    assert!(seen > 100);
}
#[test]
fn drawn_curves_have_points_to_take() {
    let mut p = Patch::default();
    p.add(Node::new(Kind::DrawnShape)).unwrap();
    let mut d = Desk::new(p);
    let from = Kind::DrawnShape.drawn().unwrap();
    let area = shape(Kind::DrawnShape).curve.unwrap();
    let on = |d: &Desk, t: f32, level: f32| {
        d.on(0, area.x + area.w * t, area.y + area.h * (0.5 - level / 2.))
    };
    let count = |d: &Desk| d.p.nodes[0].params[from];
    let point = |d: &Desk, k: usize| {
        let p = &d.p.nodes[0].params[from + 1 + k * POINT..];
        [p[0], p[1], p[2]]
    };
    assert_eq!(count(&d), 5.);
    // Drag the second point.
    let (a, b) = (on(&d, 0.25, -0.7), on(&d, 0.35, 0.2));
    d.drag(a, b, NONE);
    let q = point(&d, 1);
    assert!(
        (q[0] - 0.35).abs() < 0.02 && (q[1] - 0.2).abs() < 0.03,
        "{q:?}"
    );
    // A double click adds one there, the other button takes it away.
    let at = on(&d, 0.6, -0.5);
    for _ in 0..2 {
        let out = d.c.press(&d.p, at.0, at.1, NONE);
        d.take(out);
        let out = d.c.release(&d.p, at.0, at.1).unwrap();
        d.take(out);
    }
    assert_eq!(count(&d), 6.);
    assert!((point(&d, 3)[0] - 0.6).abs() < 0.02);
    let out = d.c.secondary(&d.p, at.0, at.1);
    d.take(out);
    assert_eq!((count(&d), point(&d, 4)), (5., [1., 1., 0.]));
    // Its ends stay.
    let end = on(&d, 0.998, 0.99);
    let out = d.c.secondary(&d.p, end.0, end.1);
    d.take(out);
    assert_eq!(count(&d), 5.);

    // The same with keys: Tab to the points, arrows between them.
    d.c.focus_on(&d.p, 0, At::Knob(from as u8));
    d.key(Key::Tab(1));
    assert_eq!(d.c.at, At::Param(from as u8 + 1));
    d.keys(&[Key::Tab(1), Key::Move(1, 0), Key::Move(1, 0)]);
    assert!(d.said.contains("3 level"), "{}", d.said);
    let before = point(&d, 2)[1];
    d.key(Key::Adjust(1, false));
    assert!(point(&d, 2)[1] > before);
    // One point more changes the shape by nothing.
    let read = |d: &Desk, t: f32| modular::curve::Curve::new(&d.p.nodes[0].params[from..]).read(t);
    d.p.nodes[0].params[from + 1 + 2 * POINT + 2] = 0.;
    d.c.focus_on(&d.p, 0, At::Knob(from as u8));
    let old: Vec<f32> = (0..50).map(|i| read(&d, i as f32 / 50.)).collect();
    d.key(Key::Adjust(1, true));
    assert_eq!(count(&d), 6.);
    // Lines without a bend stay where they were.
    let off = (0..50).filter(|i| (read(&d, *i as f32 / 50.) - old[*i]).abs() > 0.02);
    assert!(off.count() < 14);
    for _ in 0..30 {
        let out = d.c.key(&d.p, Key::Adjust(1, true), false).unwrap();
        d.take(out);
    }
    // The setting says as much as it can, and there are more behind it.
    assert_eq!(count(&d), FEW as f32);
    assert_eq!(d.p.nodes[0].points(), 36);
    for _ in 0..30 {
        let out = d.c.key(&d.p, Key::Adjust(1, true), false).unwrap();
        d.take(out);
    }
    assert_eq!(d.p.nodes[0].points(), POINTS);
    d.key(Key::Adjust(-1, true));
    assert_eq!(d.p.nodes[0].points(), POINTS - 1);
}
#[test]
fn an_envelope_holds_at_any_of_its_points() {
    let mut p = Patch::default();
    let mut n = Node::new(Kind::DrawnEnv);
    crate::studio::patch::marks::repoint(&mut n, 40);
    p.add(n).unwrap();
    let mut d = Desk::new(p);
    for (knob, end) in [(4u8, 40.), (5, 40.)] {
        let more = beyond(Kind::DrawnEnv, knob).unwrap();
        let all = |d: &Desk| d.p.nodes[0].params[knob as usize] + d.p.nodes[0].params[more];
        d.c.focus = Some(0);
        d.c.at = At::Knob(knob);
        for _ in 0..60 {
            d.key(Key::Adjust(1, true));
        }
        assert_eq!(all(&d), end);
        assert_eq!(knob_text(&d.p.nodes[0], knob.into()), "40");
        for _ in 0..30 {
            d.key(Key::Adjust(-1, true));
        }
        assert_eq!(all(&d), end - 30.);
        assert_eq!(d.p.nodes[0].params[more], 0.);
    }
}
#[test]
fn pads_follow_the_pointer_in_both_directions() {
    let mut p = Patch::default();
    p.add(Node::new(Kind::Pad)).unwrap();
    let mut d = Desk::new(p);
    let a = shape(Kind::Pad).curve.unwrap();
    let (from, to) = (
        d.on(0, a.x + 20., a.y + 20.),
        d.on(0, a.x + a.w * 0.75, a.y + a.h * 0.9),
    );
    d.drag(from, to, NONE);
    let v = &d.p.nodes[0].params;
    assert!(
        (v[0] - 0.75).abs() < 0.01 && (v[1] - 0.1).abs() < 0.01,
        "{v:?}"
    );
    assert_eq!(d.past.len(), 1);
}
#[test]
fn families_narrow_the_list_of_modules() {
    let mut d = Desk::new(Patch::default());
    d.key(Key::Add);
    let sides = |d: &Desk| {
        let p = d.c.popup.as_ref().unwrap();
        let mut all: Vec<_> = (0..p.rows.len())
            .map(|i| p.row(i).unwrap().side.clone())
            .collect();
        all.dedup();
        all
    };
    assert_eq!(sides(&d).len(), 16);
    d.keys(&[Key::Family(1), Key::Family(1)]);
    assert_eq!(sides(&d), ["Oscillators"]);
    d.key(Key::Family(-1));
    assert_eq!(sides(&d), ["In and out"]);
    d.keys(&[Key::Family(-1), Key::Family(-1)]);
    assert_eq!(sides(&d), ["Displays"]);
    // A name is searched within the family.
    d.type_in("scope");
    assert_eq!(d.c.popup.as_ref().unwrap().rows.len(), 2);
    // By pointer: the seventh line of the column.
    let a = d.c.popup.as_ref().unwrap().area;
    assert!(!d
        .c
        .popup_press(a.x + 30., a.y + Popup::HEAD + Popup::LINE * 0.5));
    assert_eq!(d.c.popup.as_ref().unwrap().family, None);
    d.c.popup.as_mut().unwrap().text.clear();
    assert!(!d
        .c
        .popup_press(a.x + 30., a.y + Popup::HEAD + Popup::LINE * 7.5));
    assert_eq!(sides(&d), ["Filters"]);
}

// ------------------------------------------------------- within a project

fn chain(a: &Studio) -> session::notefx::Chain {
    a.now.session.tracks[a.now.track].sequence().unwrap().fx
}
#[test]
fn a_note_patch_is_one_key_away_and_saved_with_the_project() -> Result<()> {
    let mut a = stage()?;
    let own = patch(&a).clone();
    press(&mut a, "Y")?;
    assert_eq!(chain(&a).0[0].kind, Effect::Patch);
    assert_eq!(a.patch_home(), Home::Notes(0));
    // Note in to Note out, with all of their cables.
    assert_eq!((patch(&a).nodes.len(), patch(&a).cables.len()), (2, 8));
    assert!(patch(&a).speaks());
    // Edits reach the effect and nothing else, one undo step each.
    let steps = a.undo.len();
    type_in(&mut a, Key::Add, "transpose")?;
    assert_eq!((a.undo.len(), patch(&a).nodes.len()), (steps + 1, 3));
    assert_eq!(
        chain(&a).0[0].patch.as_ref().unwrap().patch().nodes.len(),
        3
    );
    assert_eq!(a.now.session.tracks[0].lane.modular, own);
    // Curves are tied to the module in the effect. It cannot listen to other
    // tracks.
    let id = patch(&a).nodes[2].id;
    a.patch.focus = Some(id);
    a.patch.at = At::Knob(0);
    let (owner, param) = a.patch_focus().context("no address")?;
    assert_eq!(owner, Owner::Track(0));
    assert!(matches!(param, Param::NoteNode { node, .. } if node == id));
    // Back to the track's patch and there again, without another effect.
    press(&mut a, "Y")?;
    assert_eq!((a.patch_home(), patch(&a)), (Home::Track, &own));
    press(&mut a, "Y")?;
    assert_eq!((a.patch_home(), chain(&a).0.len()), (Home::Notes(0), 1));
    // It survives the file, and undo takes everything back.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.tcs");
    a.now.session.save(&path, false)?;
    let b = Studio::new(Some(&path))?;
    assert_eq!(b.now.session.tracks[0].sequence()?.fx, chain(&a));
    while !a.undo.is_empty() {
        a.action(Undo)?;
    }
    assert!(chain(&a).is_empty());
    assert_eq!((a.patch_home(), patch(&a)), (Home::Track, &own));
    Ok(())
}
#[test]
fn a_note_patch_changes_what_the_instrument_plays() -> Result<()> {
    // What the first track of a mix sounds like for a second.
    let hear = |a: &mut Studio| -> Result<Vec<f32>> {
        for (k, t) in a.now.session.tracks.iter_mut().enumerate() {
            t.lane.mute = k > 0;
        }
        let (play, mut out) = audio::Playback::simulated(&a.now.session, 0, true, RATE)?;
        let mut all = vec![];
        for _ in 0..94 {
            all.extend(out.play(512, Instant::now()));
        }
        drop(play);
        Ok(all)
    };
    let mut a = stage()?;
    let plain = hear(&mut a)?;
    press(&mut a, "Y")?;
    // Notes pass through as they are, to the frame.
    let through = hear(&mut a)?;
    let near = |x: &[f32], y: &[f32]| {
        let off = x.iter().zip(y).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        (off, x.iter().fold(0f32, |m, v| m.max(v.abs())))
    };
    let (off, loud) = near(&plain, &through);
    assert!(loud > 0.01 && off < loud * 0.02, "{off} of {loud}");
    // An octave up it is another sound, and silent with the notes unplugged.
    let mut p = patch(&a).clone();
    let i = p.add(Node::new(Kind::Octave))?;
    p.nodes[i].params[0] = 1.;
    let id = p.nodes[i].id;
    p.cables.retain(|c| c.output != 1);
    p.connect(wire(0, 1, id, 0))?;
    p.connect(wire(id, 0, 1, 1))?;
    a.patch_place(p.clone())?;
    let (off, _) = near(&plain, &hear(&mut a)?);
    assert!(off > loud * 0.3);
    p.cables.retain(|c| c.output != 0 || c.from != 0);
    let gate = p.add(Node::new(Kind::Constant))?;
    p.nodes[gate].params[0] = 0.;
    p.connect(wire(p.nodes[gate].id, 0, 1, 0))?;
    a.patch_place(p)?;
    let (_, loud) = near(&hear(&mut a)?, &plain);
    assert_eq!(loud, 0.);
    Ok(())
}
#[test]
fn the_effects_page_opens_the_canvas_of_a_note_patch() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.open_note_effects()?;
    a.midi_fx("", |c| {
        *c = session::notefx::Chain(vec![
            session::notefx::Device::new(Effect::Echo),
            session::notefx::Device::new(Effect::Patch),
        ])
    })?;
    a.midi_tool(1, 1)?;
    assert_eq!(a.midi_tools()[8].label, "Open patch");
    a.midi_tool(8, 1)?;
    assert!(a.tab == PAGE && a.patch_home() == Home::Notes(1));
    Ok(())
}
/// One key gives a module the key of the project, or its own again.
#[test]
fn modules_with_a_scale_follow_the_project() {
    let mut p = Patch::default();
    for (k, kind) in [Kind::Scale, Kind::RatioSnap, Kind::Saw]
        .into_iter()
        .enumerate()
    {
        p.add(Node {
            at: Some([k as i16 * 60, 10]),
            ..Node::new(kind)
        })
        .unwrap();
    }
    let mut d = Desk::new(p);
    d.c.focus_on(&d.p, 0, At::Body);
    d.keys(&[Key::Extend(1, 0), Key::Extend(1, 0), Key::Tonal]);
    // Whatever has no scale is left alone.
    let on = |d: &Desk| d.p.nodes.iter().map(|n| n.tonal).collect::<Vec<_>>();
    assert_eq!(on(&d), [true, true, false]);
    assert!(d.p.valid());
    let words = |d: &Desk, n: usize, k: usize| knob_text(&d.p.nodes[n], k);
    assert_eq!(
        (words(&d, 0, 0), words(&d, 0, 1)),
        ("Project".into(), "Project".into())
    );
    // The kind of a pure tuning stays a choice.
    assert_eq!(
        (words(&d, 1, 0), words(&d, 1, 1)),
        ("Project".into(), "Pure major".into())
    );
    d.c.chosen.clear();
    d.c.focus_on(&d.p, 0, At::Knob(1));
    let why = d.c.refusal(&d.p, Key::Adjust(1, false));
    assert!(why.is_some_and(|w| w.contains("K lets")), "{why:?}");
    let before = d.p.clone();
    for k in [Key::Adjust(1, false), Key::Reset, Key::Enter] {
        assert!(d.c.refusal(&d.p, k).is_some());
        assert!(d.fails(k).contains("K lets"));
    }
    // Nor does the pointer turn what cannot be heard.
    d.c.fit(&d.p);
    let at = places(&d.p)[0];
    let k = shape(Kind::Scale).knobs[1];
    let (x, y) = (
        at[0] as f32 * GRID + k.x + k.w / 2.,
        at[1] as f32 * GRID + k.y + 14.,
    );
    let (x, y) = d.c.screen(x, y);
    assert_eq!(d.c.find(&d.p, x, y), Spot::Knob(0, 1));
    d.drag((x, y), (x, y - 40.), NONE);
    d.drag((x, y), (x, y), NONE);
    assert_eq!(d.p, before);
    d.c.focus_on(&d.p, 0, At::Knob(1));
    d.key(Key::Tonal);
    assert_eq!(on(&d), [false, true, false]);
    assert_eq!(words(&d, 0, 1), "Chromatic");
    assert_eq!(d.c.refusal(&d.p, Key::Adjust(1, false)), None);
    d.c.focus_on(&d.p, 2, At::Body);
    assert!(d.fails(Key::Tonal).contains("Scale"));
}
