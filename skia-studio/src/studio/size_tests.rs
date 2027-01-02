// SPDX-License-Identifier: GPL-3.0-or-later
//! How quickly projects of 1,000 tracks are drawn, scrolled and edited.
use super::super::{shell_tests::*, *};
use super::super::choices::routes::add_sends;
use super::{Lane};
use crate::{
    audio::{
        pace::Watch,
        routing::{Output, Send},
    },
    paint,
};
use layout::Kind;

const TRACKS: usize = 1_000;
const BUSES: usize = 200;
const SENDS: usize = 32;

fn huge(tracks: usize, buses: usize, sends: usize) -> Result<Studio> {
    let mut a = wide(tracks)?;
    let s = &mut a.now.session;
    for n in 0..buses {
        s.routing.add(&format!("Return {}", n + 1))?;
    }
    let ids: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.routing.output = Output::Bus(ids[i % buses]);
        let send = |k: usize| Send {
            bus: ids[(i + k + 1) % buses],
            level: 0.4,
            pre: k % 4 == 3,
        };
        t.lane.routing.sends = (0..sends).map(send).collect();
    }
    Ok(a)
}
/// The commands of a frame that the window then draws, in milliseconds.
pub(in crate::studio) fn frame(a: &mut Studio, fonts: &paint::Fonts) -> Result<f64> {
    let size = (1920., 1080.);
    let mut recorder = skia_safe::PictureRecorder::new();
    let canvas = recorder.begin_recording(skia_safe::Rect::from_wh(size.0, size.1), false);
    let t = Watch::start();
    a.tick()?;
    a.refresh_tools(size.1);
    let mut hits = vec![];
    let mut d = paint::Draw {
        canvas,
        fonts,
        hits: &mut hits,
        sx: 1.,
        sy: 1.,
    };
    crate::workspace::draw(&mut d, &a.view(), size.0, size.1);
    a.hits = hits;
    Ok(t.elapsed().as_secs_f64() * 1000.)
}
/// The usual frame of many, while each one is moved along by `step`.
fn frames(
    a: &mut Studio,
    fonts: &paint::Fonts,
    mut step: impl FnMut(&mut Studio, usize) -> Result<()>,
) -> Result<f64> {
    frame(a, fonts)?;
    let mut all = vec![];
    for i in 0..24 {
        step(a, i)?;
        all.push(frame(a, fonts)?);
    }
    all.sort_by(f64::total_cmp);
    Ok(all[all.len() / 2])
}
/// A frame has 16 ms at 60 pictures a second.
fn quick(what: &str, took: f64) {
    println!("{what}: {took:.1} ms");
    let limit = if cfg!(debug_assertions) { 250. } else { 16. };
    assert!(took < limit, "{what} took {took:.1} ms");
}

#[test]
fn a_thousand_tracks_are_drawn_and_scrolled_quickly() -> Result<()> {
    let fonts = fonts();
    let mut a = huge(TRACKS, BUSES, SENDS)?;
    a.layout_show(Kind::Arrange)?;
    let still = |_: &mut Studio, _: usize| Ok(());
    quick("The arranger", frames(&mut a, &fonts, still)?);
    let took = frames(&mut a, &fonts, |a, i| {
        a.first = i * 40;
        Ok(())
    })?;
    quick("The arranger, scrolling", took);
    let took = frames(&mut a, &fonts, |a, i| a.show_track(i * 41))?;
    quick("The arranger, going to other tracks", took);
    a.show_track(0)?;
    a.layout_show(Kind::Mix)?;
    quick("The mixer", frames(&mut a, &fonts, still)?);
    assert_eq!(a.mixer.strips.len(), TRACKS + BUSES);
    let took = frames(&mut a, &fonts, |a, _| {
        a.mixer_wheel(0., -50.);
        Ok(())
    })?;
    quick("The mixer, scrolling", took);
    a.mixer_select(TRACKS + BUSES - 1)?;
    frame(&mut a, &fonts)?;
    assert!(a.mixer.left > TRACKS, "The far end is in sight");
    quick("The mixer at its far end", frames(&mut a, &fonts, still)?);
    a.show_track(3)?;
    a.open_routing()?;
    quick("The routing page", frames(&mut a, &fonts, still)?);
    Ok(())
}

/// Who listens is told what is in sight, which takes no longer for the tracks
/// that are not.
#[test]
fn a_thousand_tracks_are_told_to_a_screen_reader_quickly() -> Result<()> {
    let fonts = fonts();
    let mut a = huge(TRACKS, BUSES, SENDS)?;
    a.access_listen();
    let made = |a: &mut Studio, what: &str| -> Result<()> {
        let (mut all, mut nodes) = (vec![], 0);
        for i in 0..12 {
            a.show_track(i * 83)?;
            frame(a, &fonts)?;
            let t = Watch::start();
            nodes = a.access_made();
            all.push(t.elapsed().as_secs_f64() * 1000.);
        }
        all.sort_by(f64::total_cmp);
        assert!((100..20_000).contains(&nodes), "{what}: {nodes} nodes");
        quick(&format!("The tree of {what}, {nodes} nodes"), all[all.len() / 2]);
        Ok(())
    };
    a.layout_show(Kind::Arrange)?;
    made(&mut a, "the arranger")?;
    a.layout_show(Kind::Mix)?;
    made(&mut a, "the mixer")?;
    a.open_routing()?;
    made(&mut a, "the routing page")
}

/// The same with each thing that strips can show besides.
#[test]
fn a_thousand_strips_with_all_that_they_show_are_drawn_quickly() -> Result<()> {
    use crate::audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        sound::{Kind as Sound, Module},
    };
    let fonts = fonts();
    let mut a = huge(TRACKS, BUSES, 4)?;
    let s = &mut a.now.session;
    let line = [(0, 0.2), (48_000, 0.7)].map(|p| Point::new(p.0, p.1, Shape::Linear));
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.sound.enabled = true;
        for kind in [Sound::Lowpass, Sound::CompPlus, Sound::Limiter] {
            t.lane.sound.insert(None, Module::new(kind))?;
        }
        // Every other one is an instrument with layers.
        if i % 2 == 0 {
            t.lane.sequence = Some(session::sequence::Sequence::new(120, 1));
            let top = Default::default();
            t.add_rig(top, session::rig::Kind::Layers, 0)?;
            for name in ["Low", "High"] {
                t.add_cell(top, None, session::Lane::cell(name.into()))?;
            }
        }
    }
    for i in 0..TRACKS {
        auto::store(s, Owner::Track(i), &Param::Volume, line.into())?;
    }
    a.layout_show(Kind::Mix)?;
    a.arrange.focus = false;
    let still = |_: &mut Studio, _: usize| Ok(());
    let on = |a: &mut Studio, id: &str| -> Result<()> {
        let at = commands::registry().list.iter().position(|c| c.id == id);
        a.perform(at.context("no such command")?)
    };
    for (id, what) in [
        ("mixer.lanes", "Lanes below the strips"),
        ("mixer.pictures", "Pictures of devices"),
        ("mixer.knobs", "Remote controls"),
        ("mixer.tall", "Tall meters"),
        ("mixer.fold", "Strips of layers"),
    ] {
        if id == "mixer.fold" {
            let open = (0..TRACKS).step_by(2).map(|i| strips::unfold::Open {
                track: i,
                way: Default::default(),
                name: a.now.session.tracks[i].lane.name.clone(),
            });
            a.mixer.own.open = open.collect();
        } else {
            on(&mut a, id)?;
        }
        a.mixer_wheel(0., 1e6);
        quick(what, frames(&mut a, &fonts, still)?);
        let took = frames(&mut a, &fonts, |a, _| {
            a.mixer_wheel(0., -50.);
            Ok(())
        })?;
        quick(&format!("{what}, scrolling"), took);
    }
    assert!(a.mixer.strips.len() >= 2 * TRACKS + BUSES);
    Ok(())
}

/// What a click costs that changes one thing among a thousand.
/// Kits with a sound on every pad: their strips, and the page of the pads.
#[test]
fn kits_of_128_pads_on_many_tracks_are_drawn_quickly() -> Result<()> {
    let fonts = fonts();
    let one = strips::unfold::tests::every_pad()?;
    let kit = one.now.session.tracks[0].clone();
    let mut a = huge(64, 8, 2)?;
    for t in &mut a.now.session.tracks {
        let name = t.lane.name.clone();
        *t = kit.clone();
        t.lane.name = name;
    }
    a.layout_show(Kind::Mix)?;
    a.arrange.focus = false;
    let open = a.now.session.tracks.iter().enumerate();
    let open = open.map(|(track, t)| strips::unfold::Open {
        track,
        way: Default::default(),
        name: t.lane.name.clone(),
    });
    a.mixer.own.open = open.collect();
    let still = |_: &mut Studio, _: usize| Ok(());
    quick("Strips of 128 pads", frames(&mut a, &fonts, still)?);
    assert!(a.mixer.strips.len() >= 64 * 129);
    let took = frames(&mut a, &fonts, |a, _| {
        a.mixer_wheel(0., -50.);
        Ok(())
    })?;
    quick("Strips of 128 pads, scrolling", took);
    a.layout_show(Kind::Arrange)?;
    a.action(Action::Tab(Tab::Tools(3)))?;
    let took = frames(&mut a, &fonts, |a, _| a.pad_bank_step(1))?;
    quick("Banks of pads", took);
    Ok(())
}
/// As many folders as there can be, with a track in each: drawn, scrolled,
/// searched, folded and edited.
#[test]
fn a_folder_for_each_of_4096_tracks_is_drawn_quickly() -> Result<()> {
    use crate::session::folders::{Folder, MAX_FOLDERS};
    let fonts = fonts();
    let mut a = wide(MAX_FOLDERS)?;
    let s = &mut a.now.session;
    for i in 0..MAX_FOLDERS {
        let id = i as u16 + 1;
        let name = format!("Folder {id}");
        let bus = if i < BUSES { s.routing.add(&name)? } else { 0 };
        s.folders.push(Folder {
            id,
            name,
            bus,
            at: i,
            ..Folder::default()
        });
        let l = &mut s.tracks[i].lane;
        l.folder = id;
        if bus != 0 {
            l.routing.output = Output::Bus(bus);
        }
    }
    a.layout_show(Kind::Arrange)?;
    let still = |_: &mut Studio, _: usize| Ok(());
    quick("The arranger with 4,096 folders", frames(&mut a, &fonts, still)?);
    assert_eq!(a.arrange.rows.len(), 2 * MAX_FOLDERS);
    let took = frames(&mut a, &fonts, |a, i| {
        a.first = i * 300;
        Ok(())
    })?;
    quick("The same, scrolling", took);
    a.arrange.filter = "folder 77".into();
    quick("The same, searched", frames(&mut a, &fonts, still)?);
    // 77 itself, and 770 to 779.
    assert_eq!(a.arrange.rows.len(), 2 * 11);
    a.arrange.filter.clear();
    a.show_track(4_000)?;
    a.layout_show(Kind::Mix)?;
    quick("The mixer with 4,096 folders", frames(&mut a, &fonts, still)?);
    a.perform(commands::index("go.launcher"))?;
    quick("The launcher with 4,096 folders", frames(&mut a, &fonts, still)?);
    a.layout_show(Kind::Arrange)?;
    let limit = if cfg!(debug_assertions) { 5_000. } else { 400. };
    let mut edit = |what: &str, change: &mut dyn FnMut(&mut Studio) -> Result<()>| {
        let t = Watch::start();
        change(&mut a)?;
        let took = t.elapsed().as_secs_f64() * 1000.;
        println!("{what}: {took:.1} ms");
        assert!(took < limit, "{what} took {took:.1} ms");
        frame(&mut a, &fonts)?;
        anyhow::Ok(())
    };
    edit("Folding all", &mut |a| a.perform(commands::index("track.fold-all")))?;
    edit("Going to the last track", &mut |a| a.show_track(MAX_FOLDERS - 1))?;
    edit("Moving a folder up", &mut |a| {
        a.pick_folder(4_096);
        a.move_chosen(-1)
    })?;
    edit("Its way back", &mut |a| keys(a, "Ctrl+Z"))?;
    Ok(())
}

#[test]
fn edits_among_a_thousand_tracks_are_quick() -> Result<()> {
    let fonts = fonts();
    let mut a = huge(TRACKS, BUSES, SENDS)?;
    a.layout_show(Kind::Mix)?;
    frame(&mut a, &fonts)?;
    let limit = if cfg!(debug_assertions) { 2_500. } else { 150. };
    let edit = |a: &mut Studio, what: &str, change: &mut dyn FnMut(&mut Studio) -> Result<()>| {
        let mut best = f64::MAX;
        for _ in 0..3 {
            let steps = a.undo.len();
            let t = Watch::start();
            change(a)?;
            best = best.min(t.elapsed().as_secs_f64() * 1000.);
            assert_eq!(a.undo.len(), steps + 1, "{what} is one step");
            let t = Watch::start();
            keys(a, "Ctrl+Z")?;
            best = best.max(t.elapsed().as_secs_f64() * 1000.);
            frame(a, &fonts)?;
        }
        println!("{what}: {best:.1} ms with its undo");
        assert!(best < limit, "{what} took {best:.1} ms");
        anyhow::Ok(())
    };
    edit(&mut a, "Mute", &mut |a| a.action(Action::Mute(500)))?;
    edit(&mut a, "Another send", &mut |a| {
        a.arrange_change("Add send", |s| add_sends(s, &[Lane::Track(500)]).map(drop))
    })?;
    edit(&mut a, "Another track", &mut |a| a.duplicate_tracks())?;
    edit(&mut a, "A folder of a hundred tracks", &mut |a| {
        a.arrange.tracks = (100..200).collect();
        a.group_tracks()
    })?;
    edit(&mut a, "A hundred copies", &mut |a| {
        a.arrange.tracks = (100..200).collect();
        a.duplicate_tracks()
    })?;
    edit(&mut a, "Moving half of them", &mut |a| {
        (a.now.track, a.arrange.tracks) = (500, (500..1000).collect());
        a.move_chosen(-1)
    })?;
    edit(&mut a, "Half of them gone", &mut |a| {
        (a.now.track, a.arrange.tracks) = (500, (500..1000).collect());
        a.delete_tracks()
    })?;
    Ok(())
}
