// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{shell_tests::*, *};
use super::*;
use crate::audio::automation as auto;
use layout::Kind as Layout;
use mixer::{Part, Spot};

/// Two drums in a folder, a bass, keys without a type, and a reverb.
fn band() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (name, key) in [("Kick", 40), ("Hat", 80), ("Line", 45), ("Keys", 64)] {
        let mut t = session::pattern(120, vec![(0, key, 100), (8, key, 90)])?;
        t.lane.name = name.into();
        s.tracks.push(t);
    }
    let (kit, _) = s.fold_tracks(&[0, 1], "Kit")?;
    let room = s.routing.add("Room")?;
    s.tracks[3].lane.routing.sends = vec![audio::routing::Send {
        bus: room,
        level: 0.5,
        pre: false,
    }];
    let k = s.folders.iter().position(|f| f.id == kit).unwrap();
    s.set_type(session::folders::Row::Folder(k), Some(Type::Drums));
    s.set_type(session::folders::Row::Track(2), Some(Type::Bass));
    s.set_bus_type(room, Some(Type::Effects))?;
    s.check_whole()?;
    a.now.session = s;
    a.live.armed = vec![false; 4];
    a.tidy();
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    Ok(a)
}
/// Names from left to right.
fn row(a: &Studio) -> String {
    let m = &a.mixer;
    let all = (0..m.count()).map(|k| m.strips[m.strip_at(k)].name.clone());
    all.collect::<Vec<_>>().join(", ")
}
fn at(a: &Studio, name: &str) -> u16 {
    let m = &a.mixer;
    let n = (0..m.count()).map(|k| m.strip_at(k));
    let found = n.into_iter().find(|n| m.strips[*n].name == name);
    found.unwrap_or_else(|| panic!("no strip {name}")) as u16
}
fn gain(a: &Studio, of: Type) -> f32 {
    a.now.session.routing.master.trims.gain(&of)
}
fn volumes(a: &Studio) -> Vec<f64> {
    a.now.session.tracks.iter().map(|t| t.lane.volume).collect()
}

#[test]
fn types_have_strips_that_open_and_close() -> Result<()> {
    let mut a = band()?;
    assert_eq!(row(&a), "Kit, Kick, Hat, Line, Keys, Room");
    click(&mut a, Strip(Part::Stems))?;
    assert_eq!(row(&a), "Drums, Bass, Effects, Without a type");
    see(&mut a);
    let drums = at(&a, "Drums");
    click(&mut a, Strip(Part::Fold(drums)))?;
    assert_eq!(
        row(&a),
        "Drums, Kit, Kick, Hat, Bass, Effects, Without a type"
    );
    // The keys go through what is on show, up to the master and back.
    keys(&mut a, "Ctrl+Home")?;
    let mut seen = vec![];
    for _ in 0..7 {
        seen.push(a.mixer.strips[a.mixer.at].name.clone());
        see(&mut a);
        keys(&mut a, "Right")?;
    }
    assert_eq!(seen.join(", "), row(&a));
    assert_eq!(a.mixer.at, a.mixer.strips.len());
    // The strips inside are those they always were.
    let kick = at(&a, "Kick");
    click(&mut a, Strip(Part::Select(kick)))?;
    assert_eq!(a.now.track, 0);
    keys(&mut a, "Down")?;
    assert!(a.now.session.tracks[0].lane.volume < 1.);
    // Closing gives the focus back to the type.
    let drums = at(&a, "Drums");
    click(&mut a, Strip(Part::Select(drums)))?;
    keys(&mut a, "F")?;
    see(&mut a);
    assert_eq!(row(&a), "Drums, Bass, Effects, Without a type");
    assert_eq!(a.mixer.at, at(&a, "Drums") as usize);
    a.run_("view.stems")?;
    see(&mut a);
    assert_eq!(row(&a), "Kit, Kick, Hat, Line, Keys, Room");
    Ok(())
}
impl Studio {
    fn run_(&mut self, id: &str) -> Result<()> {
        let i = commands::registry().find(id).context(id.to_owned())?;
        self.perform(i)
    }
}
#[test]
fn a_fader_moves_the_trim_and_leaves_the_members_alone() -> Result<()> {
    let mut a = band()?;
    let (old, was) = (volumes(&a), serde_json::to_string(&a.now.session.routing)?);
    a.stems_show(true)?;
    see(&mut a);
    let fader = Strip(Part::Volume(at(&a, "Drums")));
    let n = steps(&a);
    let (x, y) = middle(find(&a, fader));
    drag(&mut a, (x, y), (x, y + 40.))?;
    let low = gain(&a, Type::Drums);
    assert!(low < 0.95 && steps(&a) == n + 1, "{low}");
    assert_eq!(volumes(&a), old);
    assert_eq!(a.mixer.spot, Spot::Volume);
    // Keys go by decibels, and one key back to rest.
    keys(&mut a, "0")?;
    assert_eq!(gain(&a, Type::Drums), 1.);
    keys(&mut a, "Up Up Shift+Down")?;
    let db = 20. * gain(&a, Type::Drums).log10();
    assert!((db - 1.9).abs() < 1e-3, "{db}");
    assert!(a.status.contains("Trim +1.9 dB"), "{}", a.status);
    while steps(&a) > n {
        keys(&mut a, "Ctrl+Z")?;
    }
    assert_eq!(serde_json::to_string(&a.now.session.routing)?, was);
    // The commands do the same from the arrangement, by the selected track.
    a.layout_show(Layout::Arrange)?;
    a.pick_tracks(vec![2]);
    a.arrange.focus = true;
    for id in ["stem.trim-down", "stem.trim-down", "stem.trim-up"] {
        a.run_(id)?;
    }
    let db = 20. * gain(&a, Type::Bass).log10();
    assert!((db + 1.).abs() < 1e-3, "{db}");
    a.run_("stem.trim-reset")?;
    assert_eq!(gain(&a, Type::Bass), 1.);
    a.pick_tracks(vec![3]);
    assert!(a.run_("stem.trim-up").is_err());
    Ok(())
}
#[test]
fn mute_and_solo_are_those_of_the_members() -> Result<()> {
    let mut a = band()?;
    a.stems_show(true)?;
    see(&mut a);
    let n = steps(&a);
    let drums = at(&a, "Drums");
    let mutes =
        |a: &Studio| -> Vec<bool> { a.now.session.tracks.iter().map(|t| t.lane.mute).collect() };
    let solos =
        |a: &Studio| -> Vec<bool> { a.now.session.tracks.iter().map(|t| t.lane.solo).collect() };
    click(&mut a, Strip(Part::Mute(drums)))?;
    assert_eq!(mutes(&a), [true, true, false, false]);
    see(&mut a);
    assert!(a.mixer.strips[drums as usize].mute && steps(&a) == n + 1);
    keys(&mut a, "M")?;
    assert_eq!(mutes(&a), [false; 4]);
    keys(&mut a, "O")?;
    assert_eq!(solos(&a), [true, true, false, false]);
    a.now.session.tracks[3].lane.solo = true;
    keys(&mut a, "Shift+O")?;
    assert_eq!(solos(&a), [true, true, false, false]);
    keys(&mut a, "Shift+O")?;
    assert_eq!(solos(&a), [false; 4]);
    // The reverb is a member of its type by itself.
    let effects = at(&a, "Effects");
    click(&mut a, Strip(Part::Mute(effects)))?;
    assert!(a
        .now
        .session
        .routing
        .buses
        .iter()
        .any(|b| b.name == "Room" && b.mute));
    // What belongs to one strip says where to find it.
    for k in [Key::AddSend, Key::Arm, Key::Bypass, Key::SoloSafe] {
        assert_eq!(a.mixer_refusal(k), Some(PART));
        assert!(a.mixer_do(k).is_err());
    }
    let rest = at(&a, "Without a type");
    a.mixer_select(rest as usize)?;
    assert!(a.mixer_refusal(Key::Mute).is_some() && a.mixer_do(Key::Turn(1)).is_err());
    assert!(a.mixer_refusal(Key::Fold).is_none());
    Ok(())
}
#[test]
fn a_trim_has_a_lane_and_a_place_for_controllers() -> Result<()> {
    let mut a = band()?;
    a.stems_show(true)?;
    see(&mut a);
    a.mixer_select(at(&a, "Bass") as usize)?;
    let trim = Param::Trim(Type::Bass);
    assert_eq!(a.focused(), Some((Owner::PROJECT, trim.clone())));
    assert_eq!(a.strand_name(Owner::PROJECT, &trim).1, "Bass trim");
    let all = auto::list(&a.now.session, Owner::PROJECT);
    assert!(all.contains(&trim) && all.contains(&Param::Trim(Type::Effects)));
    assert!(!all.contains(&Param::Trim(Type::Voice)));
    Ok(())
}
/// Every window has its own view, which is part of its layout.
#[test]
fn the_view_is_kept_with_the_layout() -> Result<()> {
    let mut a = band()?;
    let plain = serde_json::to_string(&a.layout_kept())?;
    assert!(!plain.contains("stems"));
    a.stems_show(true)?;
    let kept = serde_json::to_string(&a.layout_kept())?;
    let mut b = band()?;
    b.layout_take(serde_json::from_str(&kept)?);
    see(&mut b);
    assert_eq!(row(&b), "Drums, Bass, Effects, Without a type");
    b.layout_take(serde_json::from_str(&plain)?);
    see(&mut b);
    assert_eq!(row(&b), "Kit, Kick, Hat, Line, Keys, Room");
    Ok(())
}
/// The focus of each view stays where it was, also when another window with the
/// other view is drawn in between.
#[test]
fn each_view_keeps_its_own_focus() -> Result<()> {
    let mut a = band()?;
    a.mixer_select(at(&a, "Line") as usize)?;
    a.stems_show(true)?;
    assert_eq!(a.mixer.strips[a.mixer.at].name, "Bass");
    a.mixer_select(at(&a, "Effects") as usize)?;
    for _ in 0..3 {
        a.stems_show(false)?;
        assert_eq!(a.mixer.strips[a.mixer.at].name, "Line");
        a.stems_show(true)?;
        assert_eq!(a.mixer.strips[a.mixer.at].name, "Effects");
    }
    Ok(())
}
#[test]
fn nothing_to_see_says_what_to_do() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.layout_show(Layout::Mix)?;
    a.run_("view.stems")?;
    assert!(a.status.contains("Mark tracks first"), "{}", a.status);
    for size in SIZES {
        look(&mut a, size);
    }
    assert_eq!(row(&a), "Without a type");
    Ok(())
}
#[test]
fn it_fits_at_every_size_and_every_part_says_what_it_does() -> Result<()> {
    let mut a = band()?;
    a.stems_show(true)?;
    for (w, h) in SIZES {
        for open in [false, true] {
            look(&mut a, (w, h));
            let shown: Vec<_> = a
                .hits
                .iter()
                .filter(|x| matches!(x.action, Strip(_)))
                .collect();
            assert!(shown.len() > 15);
            for x in shown {
                assert!(x.x >= 0. && x.x + x.w <= w as f32 + 0.5, "{x:?}");
                assert!(x.y >= 0. && x.y + x.h <= h as f32 + 0.5, "{x:?}");
            }
            if !open {
                a.mixer_select(at(&a, "Drums") as usize)?;
                a.mixer_do(Key::Fold)?;
            } else {
                a.mixer_do(Key::Fold)?;
            }
        }
    }
    Ok(())
}
/// As the help says.
#[test]
fn alt_and_a_click_show_the_curve_of_a_trim() -> Result<()> {
    let mut a = band()?;
    a.stems_show(true)?;
    see(&mut a);
    let fader = Strip(Part::Volume(at(&a, "Bass")));
    hold(&mut a, "Alt");
    click(&mut a, fader)?;
    hold(&mut a, "");
    let trim = Param::Trim(Type::Bass);
    assert_eq!((a.curve_owner(), a.curve_param()), (Owner::PROJECT, Some(trim)));
    Ok(())
}
