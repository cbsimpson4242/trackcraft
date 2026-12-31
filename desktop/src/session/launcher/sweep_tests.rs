// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in slots as a project keeps them: saving, scenes, tracks
//! that move or go elsewhere, and the exchange format.
use super::*;
use crate::audio::{
    automation::{Layer, Shape},
    routing,
};
use folders::Place;

const TRACK: Rail = Rail::Track(0);

fn tone(name: &str) -> Track {
    let mut t = create(name.into(), |w| {
        for k in 0..48_000 {
            w.write_sample((k % 100) as f32 / 500.)?;
        }
        Ok(())
    })
    .unwrap();
    t.lane.name = name.into();
    t
}
fn plain() -> Result<Session> {
    let mut s = Session {
        tracks: vec![tone("One"), tone("Two")],
        master: 1.,
        ..Session::default()
    };
    s.routing.add("Echo")?;
    s.use_phrases_everywhere()?;
    s.set_slot(0, 0, Some(0))?;
    Ok(s)
}
fn curve(param: Param, values: [f32; 2]) -> Curve {
    let point = |at, value| Point::new(at, value, Shape::Linear);
    Curve {
        param,
        label: String::new(),
        points: vec![point(0, values[0]), point(3 * QUARTER, values[1])],
    }
}
fn moving(param: Param) -> Sweep {
    let mut x = Sweep::new(4);
    x.curves = vec![curve(param, [0.2, 0.8])];
    x
}
fn bus(s: &Session) -> Rail {
    Rail::Bus(s.routing.buses[0].id)
}
/// One in the second scene of the first track, and one in the third of a bus.
fn swept() -> Result<Session> {
    let mut s = plain()?;
    let mut x = moving(Param::Volume);
    x.end = Ending::Back;
    x.comment = "Rises".into();
    x.set_cue(|c| {
        (c.name, c.color) = ("Swell".into(), 3);
        (c.loop_start, c.loop_len, c.entry) = (QUARTER, 2 * QUARTER, QUARTER / 2);
    });
    x.curves
        .push(curve(Param::Pan.kind(Some(Layer::Add)), [0.4, 0.6]));
    s.put_sweep(TRACK, 1, Some(x))?;
    let to = bus(&s);
    s.put_sweep(to, 2, Some(moving(Param::Volume)))?;
    Ok(s)
}
fn bytes(s: &Session) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.tcs");
    s.save(&path, false).unwrap();
    std::fs::read(path).unwrap()
}
fn opened(all: &[u8]) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    std::fs::write(&path, all)?;
    Session::open(&path)
}
/// Where they are: the scenes of the track, and of the bus.
fn where_(s: &Session) -> (Vec<usize>, Vec<usize>) {
    let of = |rail| {
        let all = s.sweeps(rail).iter().enumerate();
        all.filter(|x| x.1.is_some()).map(|x| x.0).collect()
    };
    (of(TRACK), of(bus(s)))
}

#[test]
fn a_project_keeps_them_and_one_without_them_is_what_it_was() -> Result<()> {
    let before = plain()?;
    let old = bytes(&before);
    assert_ne!(&old[..8], b"TCSTUD05");
    let mut s = swept()?;
    let new = bytes(&s);
    assert_eq!(&new[..8], b"TCSTUD05");
    let back = opened(&new)?;
    assert_eq!(back.tracks[0].lane.sweeps, s.tracks[0].lane.sweeps);
    assert_eq!(back.routing, s.routing);
    assert!(bytes(&back) == new);
    // Once they are gone, nothing of them is left in the file.
    s.put_sweep(TRACK, 1, None)?;
    let to = bus(&s);
    s.put_sweep(to, 2, None)?;
    assert!(bytes(&s) == old);
    // A word that this program does not know is refused.
    let mut list = serde_json::to_value(moving(Param::Volume))?;
    assert!(serde_json::from_value::<Sweep>(list.clone()).is_ok());
    list["unheard"] = 1.into();
    assert!(serde_json::from_value::<Sweep>(list).is_err());
    Ok(())
}

#[test]
fn what_is_broken_is_not_taken() -> Result<()> {
    let mut s = plain()?;
    let bad = |change: fn(&mut Sweep)| {
        let mut x = moving(Param::Volume);
        change(&mut x);
        !x.valid()
    };
    assert!(bad(|x| x.len = LONGEST + 1) && bad(|x| x.len = 0));
    assert!(bad(|x| x.curves[0].points[0].value = f32::NAN));
    assert!(bad(|x| x.curves[0].points.reverse()));
    assert!(bad(|x| x.curves[0].param = Param::Tempo), "of the project");
    assert!(bad(|x| x.set_cue(|c| c.entry = LONGEST + 1)));
    let mut x = moving(Param::Volume);
    x.len = 0;
    assert!(s.put_sweep(TRACK, 1, Some(x)).is_err());
    assert!(s.put_sweep(TRACK, 99, None).is_err());
    assert!(s.put_sweep(Rail::Bus(99), 1, None).is_err());
    assert!(s.edit_sweep(TRACK, 1, |_| {}).is_err());
    Ok(())
}

#[test]
fn a_slot_of_a_track_holds_one_or_the_other() -> Result<()> {
    let mut s = swept()?;
    assert!(!s.slot_free(0, 0) && !s.slot_free(0, 1) && s.slot_free(0, 2));
    let clip = s.tracks[0].lane.slot(0).cloned();
    s.put_slot(0, 1, clip.clone())?;
    assert!(s.sweep(TRACK, 1).is_none() && s.tracks[0].lane.slot(1).is_some());
    s.put_sweep(TRACK, 0, Some(moving(Param::Volume)))?;
    assert!(s.tracks[0].lane.slot(0).is_none() && s.sweep(TRACK, 0).is_some());
    // Emptying the slot for music leaves automation alone.
    s.put_slot(0, 0, None)?;
    assert!(s.sweep(TRACK, 0).is_some());
    Ok(())
}

#[test]
fn scenes_take_them_along() -> Result<()> {
    let mut s = swept()?;
    let count = s.scene_count();
    s.insert_scene(1)?;
    assert_eq!(where_(&s), (vec![2], vec![3]));
    s.duplicate_scene(2)?;
    assert_eq!(where_(&s), (vec![2, 3], vec![4]));
    s.move_scene(4, 0)?;
    assert_eq!(where_(&s), (vec![3, 4], vec![0]));
    s.move_scene(0, 6)?;
    assert_eq!(where_(&s), (vec![2, 3], vec![6]));
    s.remove_scene(2)?;
    s.remove_scene(5)?;
    assert_eq!(where_(&s), (vec![2], vec![]));
    assert_eq!(s.scene_count(), count);
    Ok(())
}

#[test]
fn a_pass_goes_into_the_lanes() -> Result<()> {
    let mut s = swept()?;
    // Bars of two seconds: the way into the loop, and one round of it.
    let end = s.arrange_scene(1, 96_000)?;
    let blocks = s.blocks(TRACK.owner(), &Param::Volume);
    assert_eq!(blocks.len(), 1);
    assert_eq!((blocks[0].at, blocks[0].name.as_str()), (96_000, "Swell"));
    assert_eq!(end, 96_000 + 5 * 24_000 / 2);
    let points = auto::points(&s, TRACK.owner(), &Param::Volume).unwrap();
    let at = |f: u64| auto::value(&points, f).unwrap();
    assert!((at(96_000) - (0.2 + 0.6 / 6.)).abs() < 1e-3, "{}", at(96_000));
    assert!((at(96_000 + 36_000) - (0.2 + 0.6 * 2. / 3.)).abs() < 1e-3);
    assert_eq!(s.blocks(TRACK.owner(), &Param::Pan.kind(Some(Layer::Add))).len(), 1);
    // The slot is what it was.
    assert_eq!(s.sweep(TRACK, 1), swept()?.sweep(TRACK, 1));
    Ok(())
}

#[test]
fn tracks_take_them_to_another_project() -> Result<()> {
    let mut a = swept()?;
    let echo = a.routing.buses[0].id;
    a.tracks[0].lane.routing.sends.push(routing::Send {
        bus: echo,
        level: 0.5,
        pre: false,
    });
    a.edit_sweep(TRACK, 1, |x| x.curves.push(curve(Param::Send(echo), [0., 1.])))?;
    let lifted = a.lift_tracks(&[0], &[])?;
    let mut b = Session {
        tracks: vec![tone("Own")],
        ..Session::default()
    };
    b.routing.add("Something")?;
    b.routing.add("Echo")?;
    let place = Place {
        folder: 0,
        index: 1,
    };
    b.drop_tracks(&lifted, place, false)?;
    let new = b.routing.buses[1].id;
    let x = b.sweep(Rail::Track(1), 1).context("lost")?;
    let named: Vec<_> = x.named().cloned().collect();
    let pan = Param::Pan.kind(Some(Layer::Add));
    assert_eq!(named, [Param::Volume, pan, Param::Send(new)]);
    assert!(b.tracks[1].lane.slot(0).is_some());
    // A copy at home has them as well.
    a.duplicate_rows(&[0], None)?;
    assert_eq!(a.sweeps(Rail::Track(1)), a.sweeps(TRACK));
    Ok(())
}

#[test]
fn what_a_row_cannot_do_is_left_out() -> Result<()> {
    let s = swept()?;
    let to = bus(&s);
    let mut x = moving(Param::Volume);
    x.curves.push(curve(Param::Gain, [0., 1.]));
    assert_eq!(s.fit_sweep(TRACK, &x)?, x);
    let fits = s.fit_sweep(to, &x)?;
    assert_eq!(fits.named().collect::<Vec<_>>(), [&Param::Volume]);
    x.curves.remove(0);
    assert!(s.fit_sweep(to, &x).is_err());
    // Every kind once, and then no other.
    let mut s = s;
    let at = (TRACK, 1);
    let next = s.next_sweep_kind(at, &Param::Volume, 1)?;
    assert_eq!(next, Some(Layer::Add));
    let to = s.turn_sweep_kind(at, &Param::Volume, next)?;
    assert_eq!(to, Param::Volume.kind(Some(Layer::Add)));
    assert_eq!(s.sweep(TRACK, 1).unwrap().curves[0].param, to);
    Ok(())
}

#[test]
fn points_that_nobody_moved_stay_where_they_are() {
    let at = (Bpm::near(133.7), Rate::FILE);
    let mut x = moving(Param::Volume);
    x.curves[0].points = (0..9u64)
        .map(|k| Point::new(k * QUARTER / 3 + k, 0.5, Shape::Linear))
        .collect();
    let shown = x.points(&Param::Volume, at).unwrap();
    assert_eq!(x.kept(&Param::Volume, shown.clone(), at), x.curves[0].points);
    // What lies behind a clip that was made shorter comes back with it.
    x.len = QUARTER;
    let mut shown = x.points(&Param::Volume, at).unwrap();
    shown.retain(|p| p.at <= x.frames(at));
    shown[1].value = 0.1;
    let kept = x.kept(&Param::Volume, shown, at);
    assert_eq!(kept.len(), 9);
    assert_eq!(kept[1].value, 0.1);
    assert!(kept.iter().zip(&x.curves[0].points).all(|(a, b)| a.at == b.at));
}

#[test]
fn the_exchange_format_keeps_them_and_what_is_off_is_not_heard() -> Result<()> {
    use crate::session::{interchange, stretch::Progress};
    let mut s = swept()?;
    let to = bus(&s);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("folder");
    interchange::write_folder(&s, "A song", &path, &Progress::default())?;
    let back = interchange::open(&path, &Progress::default())?.session;
    let bare = |s: &Session, rail| {
        let mut all = s.sweeps(rail).to_vec();
        curves_mut(&mut all).for_each(|c| c.label.clear());
        all
    };
    for rail in [TRACK, to] {
        assert_eq!(bare(&back, rail), bare(&s, rail));
    }
    // Deactivated ones are kept and not heard.
    s.edit_sweep(TRACK, 1, |x| x.off = true)?;
    assert!(s.woken().sweep(TRACK, 1).is_none());
    assert!(opened(&bytes(&s))?.sweep(TRACK, 1).unwrap().off);
    Ok(())
}
