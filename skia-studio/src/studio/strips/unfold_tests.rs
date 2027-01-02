// SPDX-License-Identifier: GPL-3.0-or-later
//! Strips of layers and pads: what they set is what the pages of layers and
//! pads set, in one step each.
use super::super::super::{shell_tests::*, *};
use super::super::tests::bytes;
use super::*;
use crate::{
    audio::instruments::factory,
    session::{notefx, rig::Kind as Rig, Lane as Channel},
    studio::{
        mixer::Part,
        nest::{self, page::Knob},
    },
};
use layout::Kind as Layout;

/// The first track plays this, without devices or note effects.
fn bare() -> Result<Session> {
    let mut s = demo()?;
    let t = &mut s.tracks[0];
    t.lane.chain.clear();
    t.lane.sound = Default::default();
    t.lane.name = "Stack".into();
    let mut q = t.sequence()?;
    q.fx = notefx::Chain::default();
    s.reinstrument(0, q, vec![])?;
    Ok(s)
}
fn mix(s: Session) -> Result<Studio> {
    let mut a = Studio::from_session(s, "Layers".into());
    a.now.track = 0;
    a.rebuild()?;
    a.layout_show(Layout::Mix)?;
    a.undo.clear();
    a.arrange.focus = false;
    show(&mut a)?;
    Ok(a)
}
fn show(a: &mut Studio) -> Result<()> {
    see(a);
    a.tick()?;
    see(a);
    Ok(())
}
/// Three layers, of which the second holds two of its own.
pub fn layered() -> Result<Studio> {
    let mut s = bare()?;
    let t = &mut s.tracks[0];
    let top = Way::default();
    t.add_rig(top, Rig::Layers, 0)?;
    for name in ["Low", "High"] {
        t.add_cell(top, None, Channel::cell(name.into()))?;
    }
    let ids: Vec<u16> = cells(t).iter().map(|c| c.id).collect();
    let inner = top.then(ids[1]);
    t.add_rig(inner, Rig::Layers, 0)?;
    t.add_cell(inner, None, Channel::cell("Deep".into()))?;
    mix(s)
}
fn cells(t: &session::Track) -> &[session::rig::Cell] {
    &t.lane.rig.as_ref().unwrap().cells
}
/// A drum machine with its usual sounds, and a chain on the second pad.
pub fn drums(chain: bool) -> Result<Studio> {
    let mut s = bare()?;
    let mut q = s.tracks[0].sequence()?;
    q.play_with(factory(Sort::Drums).swap_remove(0));
    // Three pads that have a sound.
    for (i, n) in q.notes.iter_mut().enumerate() {
        n.key = [36, 38, 42][i % 3];
    }
    s.reinstrument(0, q, vec![])?;
    if chain {
        let own = patch(&s).lone_pad(1).unwrap();
        s.tracks[0].pad_with(Way::default(), 1, own)?;
    }
    mix(s)
}
/// A drum machine with a sound on every pad.
pub fn every_pad() -> Result<Studio> {
    let mut a = drums(false)?;
    let p = a.now.session.tracks[0].lane.sequence.as_mut().unwrap();
    let p = p.patch.as_mut().unwrap();
    for pad in 0..PADS {
        p.dress(pad, 1 + pad % 20);
        p.pad_mut(pad).name = format!("Sound {}", pad + 1);
    }
    a.rebuild()?;
    show(&mut a)?;
    a.undo.clear();
    Ok(a)
}
fn patch(s: &Session) -> instruments::Patch {
    let q = s.tracks[0].lane.sequence.as_ref().unwrap();
    q.patch.as_deref().unwrap().clone()
}
fn names(a: &Studio) -> Vec<(String, u8, Option<bool>)> {
    let all = a.mixer.strips.iter();
    let mine = all.filter(|s| s.lane.track() == Some(0));
    mine.map(|s| (s.name.clone(), s.depth, s.folded)).collect()
}
fn at(a: &Studio, name: &str) -> u16 {
    let mut all = a.mixer.strips.iter();
    all.position(|s| s.name.ends_with(name)).unwrap() as u16
}
fn press(a: &mut Studio, part: Part) -> Result<()> {
    click(a, Strip(part))?;
    show(a)
}
/// What the container page does with one of its strips.
fn on_page(a: &mut Studio, layer: usize, knob: Knob) -> Result<()> {
    a.walk_to(Way::default());
    a.open_container()?;
    show(a)?;
    click(a, Action::Nest(nest::Part::Strip(layer, knob)))
}

#[test]
fn a_strip_unfolds_as_deep_as_its_layers_go() -> Result<()> {
    let mut a = layered()?;
    let plain = bytes(&a);
    assert_eq!(names(&a), [("Stack".into(), 0, Some(true))]);
    let all = a.mixer.strips.len();
    press(&mut a, Part::Fold(0))?;
    let first = a.mixer.strips[1].name.clone();
    let within = {
        let t = &a.now.session.tracks[0];
        let l = t.lane.within(&[cells(t)[1].id]).unwrap();
        tree::cell_name(l, l.rig.as_ref().unwrap(), 0)
    };
    let want = |deep: bool| {
        let mut all = vec![
            ("Stack".to_string(), 0, Some(false)),
            (first.clone(), 1, None),
            ("Low".into(), 1, Some(!deep)),
        ];
        if deep {
            all.push((within.clone(), 2, None));
            all.push(("Deep".into(), 2, None));
        }
        all.push(("High".into(), 1, None));
        all
    };
    assert_eq!(names(&a), want(false));
    // By key, and the strip around it folds from one of its layers.
    a.mixer_select(at(&a, "Low").into())?;
    key(&mut a, "F")?;
    show(&mut a)?;
    assert_eq!(names(&a), want(true));
    a.mixer_select(at(&a, "Deep").into())?;
    show(&mut a)?;
    assert_eq!(a.mixer.at, at(&a, "Deep") as usize, "the focus stays");
    assert_eq!(a.way().path().len(), 2, "its pages go along");
    key(&mut a, "F")?;
    show(&mut a)?;
    assert_eq!(names(&a), want(false));
    assert_eq!(a.mixer.at, at(&a, "Low") as usize);
    // Folded from the outside, what was open inside comes back with it.
    key(&mut a, "F")?;
    press(&mut a, Part::Fold(0))?;
    assert_eq!(a.mixer.strips.len(), all);
    press(&mut a, Part::Fold(0))?;
    assert_eq!(names(&a), want(true));
    assert!(bytes(&a) == plain && steps(&a) == 0, "to look is no edit");
    // It stays when the track goes elsewhere, and goes with its layers.
    let t = a.now.session.tracks.remove(0);
    a.now.session.tracks.insert(2, t);
    a.rebuild()?;
    show(&mut a)?;
    assert!(a.unfolded(2, Way::default()));
    a.now.session.tracks[2].lane.rig = None;
    a.rebuild()?;
    show(&mut a)?;
    assert!(a.mixer.own.open.is_empty() && a.mixer.strips.len() == all);
    Ok(())
}

/// The same click on a strip and on the page leaves the same project.
#[test]
fn the_strip_of_a_layer_sets_what_its_page_sets() -> Result<()> {
    for knob in [Knob::Mute, Knob::Solo] {
        let (mut a, mut b) = (layered()?, layered()?);
        press(&mut a, Part::Fold(0))?;
        let n = at(&a, "Low");
        let part = if knob == Knob::Mute {
            Part::Mute(n)
        } else {
            Part::Solo(n)
        };
        press(&mut a, part)?;
        on_page(&mut b, 1, knob)?;
        assert!(
            a.now.session.tracks[0].lane == b.now.session.tracks[0].lane,
            "{knob:?}"
        );
        assert_eq!((steps(&a), steps(&b)), (1, 1), "{knob:?}");
        assert!(bytes(&a) == bytes(&b));
        press(&mut a, part)?;
        // The first edit of an old project moves its notes into clips.
        let plain = layered()?.now.session.phrased()?;
        assert!(
            a.now.session.tracks[0].lane == plain.tracks[0].lane,
            "and back"
        );
    }
    // Levels and pans, by pointer and keys.
    let mut a = layered()?;
    press(&mut a, Part::Fold(0))?;
    let n = at(&a, "Low");
    let lane = |a: &Studio| cells(&a.now.session.tracks[0])[1].lane.clone();
    let h = find(&a, Strip(Part::Volume(n)));
    let from = middle(h);
    drag(&mut a, from, (from.0, from.1 + h.h / 4.))?;
    let low = lane(&a).volume;
    assert!((0.2..0.8).contains(&low) && steps(&a) == 1, "{low}");
    show(&mut a)?;
    let from = middle(find(&a, Strip(Part::Pan(n))));
    drag(&mut a, from, (from.0 + 12., from.1))?;
    assert!(lane(&a).pan > 0.05 && steps(&a) == 2);
    show(&mut a)?;
    a.mixer.spot = Spot::Volume;
    keys(&mut a, "Up")?;
    let up = lane(&a).volume;
    assert!((20. * (up / low).log10() - 1.).abs() < 1e-3 && steps(&a) == 3);
    keys(&mut a, "0")?;
    assert_eq!((lane(&a).volume, steps(&a)), (1., 4));
    assert_eq!(
        a.now.session.tracks[0].lane.volume,
        bare()?.tracks[0].lane.volume
    );
    for _ in 0..4 {
        a.action(Undo)?;
    }
    assert!(bytes(&a) == bytes(&layered()?));
    Ok(())
}
#[test]
fn a_layer_alone_silences_the_others_beside_it() -> Result<()> {
    let mut a = layered()?;
    press(&mut a, Part::Fold(0))?;
    let solos = |a: &Studio| -> Vec<bool> {
        let all = cells(&a.now.session.tracks[0]).iter();
        all.map(|c| c.lane.solo).collect()
    };
    let n = at(&a, "High");
    press(&mut a, Part::Solo(n))?;
    a.mixer_select(at(&a, "Low").into())?;
    a.mixer_do(Key::SoloOnly)?;
    assert_eq!((solos(&a), steps(&a)), (vec![false, true, false], 2));
    a.mixer_do(Key::SoloOnly)?;
    assert_eq!(solos(&a), [false; 3]);
    // What only whole tracks have is refused with a reason.
    for k in [Key::Cue, Key::Side(1), Key::SoloSafe, Key::Arm] {
        assert!(
            a.mixer_refusal(k).is_some() && a.mixer_do(k).is_err(),
            "{k:?}"
        );
    }
    assert_eq!(steps(&a), 3);
    Ok(())
}

#[test]
fn the_strip_of_a_pad_sets_what_its_page_sets() -> Result<()> {
    let mut a = drums(false)?;
    press(&mut a, Part::Fold(0))?;
    let used = (0..PADS).filter(|p| patch(&a.now.session).pad_name(*p).is_some());
    assert_eq!(names(&a).len(), used.count() + 1);
    let pad = |a: &Studio, k: usize| patch(&a.now.session).at(pad_place(2, k));
    let lane = Lane::Pad(0, Way::default(), 2);
    let n = a.mixer.strips.iter().position(|s| s.lane == lane).unwrap() as u16;
    let was = pad(&a, GAIN);
    a.mixer_select(n.into())?;
    show(&mut a)?;
    assert_eq!(a.midi.inst.pad, 2);
    a.mixer.spot = Spot::Volume;
    keys(&mut a, "Up")?;
    assert_eq!((pad(&a, GAIN), steps(&a)), (was + 1., 1));
    // As far up as its page goes.
    let h = find(&a, Strip(Part::Volume(n)));
    let from = middle(h);
    drag(&mut a, from, (from.0, from.1 - 2. * h.h))?;
    assert_eq!((pad(&a, GAIN), steps(&a)), (12., 2));
    show(&mut a)?;
    let shown = a.mixer.strips[usize::from(n)].gain;
    assert!((shown - LOUD).abs() < 1e-3);
    // The end of its fader has a number.
    crate::paint::audit::begin();
    see(&mut a);
    let said = crate::paint::audit::end();
    let said = said.iter().filter(|t| t.0 == "+12").count();
    let faders = a.hits.iter();
    let faders = faders.filter(|h| matches!(h.action, Strip(Part::Volume(_))));
    assert_eq!((said, said > 1), (faders.count(), true));
    drag(&mut a, from, (from.0, from.1 + 2. * h.h))?;
    assert_eq!((pad(&a, GAIN), a.mixer.level(lane).peak), (-60., 0.));
    keys(&mut a, "0")?;
    assert_eq!((pad(&a, GAIN), steps(&a)), (0., 4));
    show(&mut a)?;
    press(&mut a, Part::Mute(n))?;
    press(&mut a, Part::Solo(n))?;
    assert_eq!((pad(&a, MUTE), pad(&a, SOLO), steps(&a)), (1., 1., 6));
    let from = middle(find(&a, Strip(Part::Pan(n))));
    drag(&mut a, from, (from.0 - 12., from.1))?;
    assert!(pad(&a, PAN) < -5. && steps(&a) == 7);
    for _ in 0..7 {
        a.action(Undo)?;
    }
    assert!(bytes(&a) == bytes(&drums(false)?));
    Ok(())
}
/// Each of the 128 pads has a strip, and the last one sets its own pad.
#[test]
fn every_pad_has_a_strip_and_a_chain_of_its_own() -> Result<()> {
    let mut a = every_pad()?;
    let was = bytes(&a);
    press(&mut a, Part::Fold(0))?;
    let strips = names(&a);
    assert_eq!(strips.len(), PADS + 1);
    for (pad, s) in strips[1..].iter().enumerate() {
        assert_eq!(s.0, format!("{0} Sound {0}", pad + 1));
    }
    let last = PADS as u8 - 1;
    let lane = Lane::Pad(0, Way::default(), last);
    let n = a.mixer.strips.iter().position(|s| s.lane == lane).unwrap();
    a.mixer_select(n)?;
    show(&mut a)?;
    assert_eq!(a.midi.inst.pad, PADS - 1);
    a.mixer.spot = Spot::Volume;
    keys(&mut a, "Up")?;
    let pad = |a: &Studio, p: usize, k: usize| patch(&a.now.session).at(pad_place(p, k));
    assert_eq!((pad(&a, PADS - 1, GAIN), steps(&a)), (1., 1));
    a.solo_inside(lane, true)?;
    let solos = (0..PADS).filter(|p| pad(&a, *p, SOLO) > 0.).collect::<Vec<_>>();
    assert_eq!((solos, steps(&a)), (vec![PADS - 1], 2));
    // A chain of its own stands where its pad stood.
    a.layout_show(Layout::Arrange)?;
    a.open_instrument()?;
    show(&mut a)?;
    a.pad_effects()?;
    a.layout_show(Layout::Mix)?;
    show(&mut a)?;
    let rig = a.now.session.tracks[0].lane.rig.as_ref().unwrap();
    assert_eq!(rig.cells[0].pad, Some(last));
    assert_eq!((names(&a).len(), steps(&a)), (PADS + 1, 3));
    for _ in 0..3 {
        a.action(Undo)?;
    }
    assert!(bytes(&a) == was);
    Ok(())
}
/// A send on a pad gives it a chain that sounds as the pad did.
#[test]
fn a_layer_and_a_pad_send_to_a_bus() -> Result<()> {
    let mut a = drums(true)?;
    let before = bytes(&a);
    press(&mut a, Part::Fold(0))?;
    let lanes: Vec<Lane> = a.mixer.strips[1..4].iter().map(|s| s.lane).collect();
    let id = cells(&a.now.session.tracks[0])[0].id;
    let top = Way::default();
    let want = [
        Lane::Pad(0, top, 0),
        Lane::Layer(0, top.then(id)),
        Lane::Pad(0, top, 2),
    ];
    assert_eq!(lanes, want, "the chain of a pad is in its place");
    let sends = |a: &Studio, k: usize| {
        cells(&a.now.session.tracks[0])[k]
            .lane
            .routing
            .sends
            .clone()
    };
    press(&mut a, Part::AddSend(2))?;
    keys(&mut a, "Down Enter")?;
    assert_eq!((sends(&a, 0).len(), steps(&a)), (1, 1));
    press(&mut a, Part::AddSend(3))?;
    keys(&mut a, "Down Enter")?;
    assert_eq!((sends(&a, 1).len(), steps(&a)), (1, 2));
    let made = &cells(&a.now.session.tracks[0])[1];
    assert_eq!(made.pad, Some(2));
    assert_eq!(
        a.mixer.strips[a.mixer.at].lane,
        Lane::Layer(0, top.then(made.id))
    );
    assert_eq!(a.mixer.spot, Spot::Send(0));
    // The level by key, the tap and gone again.
    keys(&mut a, "Down")?;
    assert!(sends(&a, 1)[0].level < 0.5);
    a.mixer_do(Key::Tap)?;
    assert!(sends(&a, 1)[0].pre);
    a.mixer_do(Key::RemoveSend)?;
    assert!(sends(&a, 1).is_empty() && steps(&a) == 5);
    for _ in 0..5 {
        a.action(Undo)?;
    }
    assert!(bytes(&a) == before);
    Ok(())
}
/// The lane below the strip of a layer is the lane of that layer.
#[test]
fn lanes_below_the_strips_are_those_of_the_layers() -> Result<()> {
    let mut a = layered()?;
    press(&mut a, Part::Fold(0))?;
    key(&mut a, "V")?;
    show(&mut a)?;
    let n = usize::from(at(&a, "Low"));
    let id = cells(&a.now.session.tracks[0])[1].id;
    let own = Param::Volume.under(Way::default().then(id));
    let of = (Owner::Track(0), own);
    assert_eq!(a.row_param(n), Some(of.clone()));
    assert_eq!(a.row_param(0), Some((Owner::Track(0), Param::Volume)));
    assert!(a.row_cell(n).is_some() && a.row_cell(n) != a.row_cell(0));
    a.mixer_select(n)?;
    assert_eq!(a.mixer_focused(), Some(of));
    Ok(())
}
#[test]
fn every_window_unfolds_for_itself() -> Result<()> {
    let mut a = layered()?;
    press(&mut a, Part::Fold(0))?;
    let n = usize::from(at(&a, "High"));
    a.mixer_select(n)?;
    let own = std::mem::take(&mut a.mixer.own);
    a.mixer_refresh();
    assert_eq!((names(&a).len(), a.mixer.at), (1, 0), "its track stands in");
    a.mixer.own = own;
    a.mixer_refresh();
    assert_eq!(
        (names(&a).len(), a.mixer.at),
        (4, n),
        "and gives the focus back"
    );
    Ok(())
}
#[test]
fn unfolded_strips_fit_and_have_names() -> Result<()> {
    for make in [layered, || drums(true)] {
        let mut a = make()?;
        press(&mut a, Part::Fold(0))?;
        everywhere(&mut a, |hits, _| {
            let mute = |h: &&Hit| matches!(h.action, Strip(Part::Mute(_)));
            assert!(hits.iter().filter(mute).count() > 1);
        })?;
        a.mixer_do(Key::Strip(1))?;
        show(&mut a)?;
        let told = a.mixer.strips[a.mixer.at].name.clone();
        assert!(!told.is_empty());
    }
    Ok(())
}
/// The pads of a track that was rendered ahead have the levels that they have
/// when they are played, where the clips are.
#[test]
fn pads_of_a_rendered_track_have_meters() -> Result<()> {
    let mut a = drums(false)?;
    let q = a.now.session.tracks[0].sequence()?;
    let base = patch(&a.now.session).base() as i32;
    let used: Vec<u8> = (0..PADS as u8)
        .filter(|p| {
            q.notes
                .iter()
                .any(|n| i32::from(n.key) == i32::from(*p) + base)
        })
        .collect();
    assert!(used.len() > 1, "{used:?}");
    let t = &a.now.session.tracks[0];
    let stop = std::sync::atomic::AtomicBool::new(false);
    let all = t.pad_levels(&stop)?.unwrap();
    let end = q.frames();
    for p in &used {
        // By itself the pad is all that is heard.
        let mut one = a.now.session.clone();
        one.tracks.truncate(1);
        one.master = 1.;
        let mut own = q.clone();
        own.notes
            .retain(|n| i32::from(n.key) == i32::from(*p) + base);
        one.reinstrument(0, own, vec![])?;
        let l = &mut one.tracks[0].lane;
        (l.volume, l.pan) = (1., 0.);
        l.routing.sends.clear();
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pad.wav");
        audio::export(&one, &path)?;
        let mut want = 0f32;
        for x in hound::WavReader::open(path)?.samples::<f32>() {
            want = want.max(x?.abs());
        }
        let got = all.told(*p, (0, end)).0;
        assert!((got / want - 1.).abs() < 0.02, "pad {p}: {got} {want}");
    }
    assert_eq!(all.told(63, (0, end)), (0., 0.));
    // The window gets them without waiting, and again after a change.
    press(&mut a, Part::Fold(0))?;
    for _ in 0..2 {
        let begun = Instant::now();
        loop {
            a.tick()?;
            if a.printed_pad(0, used[0], (0, end))
                .is_some_and(|x| x.0 > 0.)
            {
                break;
            }
            assert!(begun.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let n = a
            .mixer
            .strips
            .iter()
            .position(|s| s.lane == Lane::Pad(0, Way::default(), used[0]));
        press(&mut a, Part::Mute(n.unwrap() as u16))?;
        let begun = Instant::now();
        while a.printed_pad(0, used[0], (0, end)) != Some((0., 0.)) {
            a.tick()?;
            assert!(begun.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        press(&mut a, Part::Mute(n.unwrap() as u16))?;
    }
    Ok(())
}
