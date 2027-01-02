// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer with what it can show beside its faders, as it is used: a frame
//! is drawn, and pointer and keys go to what was drawn.
use super::super::{shell_tests::*, *};
use super::{
    row::{self, Of},
    Piece, Sign, View,
};
use crate::{
    audio::automation::{self as auto, Owner, Param, Point, Shape},
    studio::{
        arrange::Part as Spot,
        mixer::Part,
        strands::{Part as Lane, Place, Tool},
    },
};
use layout::Kind as Layout;

const BAR_LEN: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);
const SECOND: Owner = Owner::Track(1);
const VOLUME: Param = Param::Volume;
const PAN: Param = Param::Balance;
const RISE: [(u64, f32); 3] = [(0, 0.2), (BAR_LEN, 0.6), (2 * BAR_LEN, 0.4)];

/// Three tracks, one bar of clips each, with the mixer in the whole window.
pub fn mixing() -> Result<Studio> {
    let mut a = wide(3)?;
    a.rebuild()?;
    (a.start, a.span) = (0, 4 * BAR_LEN);
    a.layout_show(Layout::Mix)?;
    a.undo.clear();
    see(&mut a);
    see(&mut a);
    Ok(a)
}
/// The same with lanes below the strips, those of the faders.
pub fn rowed() -> Result<Studio> {
    let mut a = mixing()?;
    key(&mut a, "V")?;
    see(&mut a);
    see(&mut a);
    Ok(a)
}
fn set(a: &mut Studio, owner: Owner, p: &Param, all: &[(u64, f32)]) {
    let points = all.iter().map(|x| Point::new(x.0, x.1, Shape::Linear));
    auto::store(&mut a.now.session, owner, p, points.collect()).unwrap();
    a.rebuild().unwrap();
    see(a);
}
fn curve(a: &Studio, owner: Owner, p: &Param) -> Vec<Point> {
    auto::points(&a.now.session, owner, p).unwrap_or_default()
}
fn cell_of(a: &Studio, owner: Owner, p: &Param) -> Option<usize> {
    let mut seen = a.arrange.strands.seen.iter();
    seen.position(|s| s.place.cell && s.place.owner == owner && s.place.param == *p)
}
fn here(a: &Studio) -> Option<Place> {
    a.arrange.strands.at.clone().filter(|_| a.strands_ready())
}
fn graph(n: usize) -> Action {
    Action::Arrange(Spot::Strand(Lane::Graph(n as u16)))
}
fn view(p: View) -> Action {
    Strip(Part::View(p))
}
fn auto(n: u16, p: Piece) -> Action {
    Strip(Part::Auto(n, p))
}
/// A project as it is saved.
pub(super) fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strips.tcs");
    a.now.session.save(&path, false).unwrap();
    std::fs::read(path).unwrap()
}

/// The same edits in a lane of the arrangement and in one of the mixer.
#[test]
fn a_lane_in_the_mixer_is_edited_as_in_the_arrangement() -> Result<()> {
    type Edit = fn(&mut Studio, &dyn Fn(u64, f32) -> (f32, f32)) -> Result<()>;
    let edits: [(&str, Edit); 15] = [
        ("a new point", |a, at| {
            let (x, y) = at(3 * BAR_LEN, 0.75);
            a.wave_clicks(1);
            a.press(x, y)?;
            a.release()
        }),
        ("a point that is moved", |a, at| {
            // To a round value, which is held on to from as many pixels away.
            drag(a, at(BAR_LEN, 0.6), at(3 * BAR_LEN / 2, 0.25))
        }),
        ("a point by keys", |a, _| keys(a, "N")),
        ("a chosen point by keys", |a, _| {
            keys(a, "Right")?;
            a.undo.clear();
            keys(a, "Up")
        }),
        ("one that is deleted", |a, _| {
            keys(a, "Right")?;
            a.undo.clear();
            keys(a, "Delete")
        }),
        ("a line", |a, at| {
            a.strand_tool(Tool::Line);
            drag(a, at(0, 0.9), at(2 * BAR_LEN, 0.1))
        }),
        ("shapes", |a, at| {
            a.strand_tool(Tool::Shape);
            drag(a, at(0, 0.5), at(2 * BAR_LEN, 0.8))
        }),
        ("the eraser", |a, at| {
            a.strand_tool(Tool::Erase);
            drag(a, at(BAR_LEN / 2, 0.5), at(3 * BAR_LEN / 2, 0.5))
        }),
        ("the knife", |a, at| {
            a.strand_tool(Tool::Knife);
            let (x, y) = at(BAR_LEN / 2, 0.3);
            a.press(x, y)?;
            a.release()
        }),
        ("marked time that is lowered", |a, at| {
            a.strand_tool(Tool::Range);
            drag(a, at(0, 0.5), at(BAR_LEN, 0.5))?;
            a.undo.clear();
            let from = at(BAR_LEN / 2, 0.5);
            drag(a, from, at(BAR_LEN / 2, 0.4))
        }),
        ("marked time by keys", |a, at| {
            a.strand_tool(Tool::Range);
            drag(a, at(0, 0.5), at(BAR_LEN, 0.5))?;
            a.undo.clear();
            keys(a, "X")
        }),
        ("the curve switched off", |a, _| keys(a, "C")),
        ("a random range by keys", |a, _| {
            keys(a, "Right")?;
            a.undo.clear();
            keys(a, "Y")
        }),
        ("a rule for moved clips by keys", |a, _| keys(a, "L")),
        ("an automation clip", |a, at| {
            a.strand_tool(Tool::Range);
            drag(a, at(0, 0.5), at(BAR_LEN, 0.5))?;
            a.undo.clear();
            a.perform(commands::index("blocks.make"))
        }),
    ];
    for (name, edit) in edits {
        for (owner, param) in [(FIRST, VOLUME), (SECOND, PAN)] {
            let mut done = vec![];
            // Both are as high, since a value is held on to by pixels.
            let mut high = 0.;
            for mixer in [false, true] {
                let mut a = mixing()?;
                set(&mut a, owner, &param, &RISE);
                if mixer {
                    a.layout.strips.lanes = (high + row::bar() + row::HEAD).round() as u16;
                    see(&mut a);
                } else {
                    a.layout_show(Layout::Arrange)?;
                }
                a.strand_show(owner, param.clone())?;
                a.cursor = BAR_LEN / 2;
                see(&mut a);
                see(&mut a);
                let place = here(&a).context("no lane has the keys")?;
                assert_eq!((place.cell, place.owner), (mixer, owner), "{name}");
                assert_eq!(a.layout.mixing(), mixer);
                let n = a.arrange.strands.here().unwrap();
                a.undo.clear();
                let (x, y, w, h) = a.strand_rect(n).unwrap();
                match mixer {
                    true => assert!((h - high).abs() < 1.5, "{h} {high}"),
                    false => high = h,
                }
                let room = Studio::strand_room(&param).min(h * 0.2);
                let at = move |t: u64, v: f32| {
                    let t = t as f32 / (4 * BAR_LEN) as f32;
                    (x + w * t, y + room + (h - 2. * room) * (1. - v))
                };
                let before = bytes(&a);
                edit(&mut a, &at).with_context(|| format!("{name}, mixer {mixer}"))?;
                assert_eq!(steps(&a), 1, "{name}, mixer {mixer}: {}", a.status);
                let shelf = a.now.session.shelf(owner);
                let off = shelf.off.contains(&param);
                let blocks = a.now.session.blocks(owner, &param).len();
                done.push((curve(&a, owner, &param), (off, shelf.rule(&param)), blocks));
                a.action(Undo)?;
                assert!(bytes(&a) == before, "{name}: undo left something");
            }
            let (a, b) = (&done[0], &done[1]);
            assert_eq!(
                (a.1, a.2, a.0.len()),
                (b.1, b.2, b.0.len()),
                "{name}: {done:?}"
            );
            for (p, q) in a.0.iter().zip(&b.0) {
                let near = p.at == q.at && (p.value - q.value).abs() < 2e-3;
                assert!(near && p.shape == q.shape, "{name}: {p:?} {q:?}");
                assert_eq!(p.spread(), q.spread(), "{name}");
            }
        }
    }
    Ok(())
}

/// The rule for clips that are moved: its button above the lanes, and what a
/// curve gets that begins here, without a lane in the arrangement.
#[test]
fn a_curve_that_begins_below_a_strip_gets_the_rule_of_new_lanes() -> Result<()> {
    use crate::{session::lanes::rules::Rule, studio::settings::NewLanes};
    for (wish, want) in [
        (NewLanes::Project, None),
        (NewLanes::Follows, Some(Rule::Follows)),
        (NewLanes::Locked, Some(Rule::Locked)),
    ] {
        let mut a = rowed()?;
        a.prefs.set.new_lanes = wish;
        set(&mut a, SECOND, &VOLUME, &RISE);
        for owner in [FIRST, SECOND] {
            a.strand_show(owner, VOLUME)?;
            see(&mut a);
            let (before, n) = (bytes(&a), steps(&a));
            a.cursor = BAR_LEN / 2;
            keys(&mut a, "N")?;
            assert!(here(&a).is_some_and(|p| p.cell) && steps(&a) == n + 1);
            // One that was there keeps to what it had.
            let want = want.filter(|_| owner == FIRST);
            assert_eq!(a.now.session.shelf(owner).rule(&VOLUME), want);
            a.action(Undo)?;
            assert!(bytes(&a) == before);
        }
    }
    let mut a = rowed()?;
    a.strand_show(FIRST, VOLUME)?;
    see(&mut a);
    let rule = Action::Arrange(Spot::Strand(Lane::Do(crate::studio::strands::Do::Rule)));
    click(&mut a, rule)?;
    go_on(&mut a)?;
    let own = a.now.session.shelf(FIRST).rule(&VOLUME);
    assert_eq!(own, Some(Rule::Follows));
    assert!(here(&a).is_some_and(|p| p.cell), "the keys stay below the strip");
    Ok(())
}

#[test]
fn lanes_below_the_strips_follow_the_strips() -> Result<()> {
    let mut a = mixing()?;
    a.now.session.routing.add("Echo")?;
    a.pick_tracks(vec![1, 2]);
    a.group_tracks()?;
    see(&mut a);
    let plain = bytes(&a);
    let n = steps(&a);
    a.arrange.focus = false;
    // The key, the list on the master strip and the palette do the same.
    key(&mut a, "V")?;
    assert!(a.row_shown());
    click(&mut a, view(View::Menu))?;
    click(&mut a, view(View::Lanes))?;
    assert!(!a.row_shown());
    click(&mut a, view(View::Lanes))?;
    click(&mut a, view(View::Menu))?;
    see(&mut a);
    see(&mut a);
    let lanes: Vec<Owner> = a
        .arrange
        .strands
        .seen
        .iter()
        .map(|s| s.place.owner)
        .collect();
    assert_eq!(
        lanes,
        [FIRST, Owner::Bus(2), SECOND, Owner::Track(2), Owner::Bus(1)]
    );
    // Each lane is as wide as its strip and below it.
    for n in 0..5 {
        let (x, _, w, _) = a.strand_rect(n).unwrap();
        let s = find(&a, Strip(Part::Select(n as u16)));
        assert!((s.x - x).abs() < 1. && (s.w - w).abs() < 1.);
    }
    // A click gives the keys to a lane, and its strip gets the focus.
    a.strand_tool(Tool::Range);
    click(&mut a, graph(2))?;
    assert_eq!(here(&a).map(|p| p.owner), Some(SECOND));
    assert_eq!((a.mixer.at, a.now.track, a.strips_keys()), (2, 1, false));
    assert!(a.layers_below().contains(&commands::Context::Mixer));
    // The arrows for lanes go to the strips beside it.
    keys(&mut a, "Page_Down")?;
    assert_eq!(here(&a).map(|p| p.owner), Some(Owner::Track(2)));
    keys(&mut a, "Page_Up Page_Up")?;
    assert_eq!(
        (here(&a).map(|p| p.owner), a.mixer.at),
        (Some(Owner::Bus(2)), 1)
    );
    // Escape gives the keys back, and so does a click on a strip.
    keys(&mut a, "Esc")?;
    while a.strands_ready() {
        keys(&mut a, "Esc")?;
    }
    assert!(a.strips_keys() && a.mixer_ready());
    keys(&mut a, "K")?;
    assert!(a.strands_ready());
    click(&mut a, Strip(Part::Select(0)))?;
    assert!(a.strips_keys());
    // Other settings, by the bar and by keys.
    click(&mut a, view(View::Row(Of::Pan)))?;
    see(&mut a);
    assert!(cell_of(&a, FIRST, &PAN).is_some());
    keys(&mut a, ".")?;
    assert_eq!(a.mixer.own.row.0, Param::Mute);
    keys(&mut a, ", ,")?;
    assert_eq!(a.mixer.own.row.0, VOLUME);
    assert!(a.row_about(Of::Send, 1).is_err(), "nothing sends yet");
    // A send has a lane where there is one, and nowhere else.
    let bus = a.now.session.routing.buses[0].id;
    a.now.session.tracks[1].lane.routing.sends = vec![audio::routing::Send {
        bus,
        level: 1.,
        pre: false,
    }];
    see(&mut a);
    click(&mut a, view(View::Row(Of::Send)))?;
    go_on(&mut a)?;
    see(&mut a);
    let lanes: Vec<Owner> = a
        .arrange
        .strands
        .seen
        .iter()
        .map(|s| s.place.owner)
        .collect();
    assert_eq!(lanes, [SECOND]);
    a.now.session.tracks[1].lane.routing.sends.clear();
    a.mixer.own.row = Default::default();
    // To look at something is no edit.
    assert_eq!(steps(&a), n);
    assert!(bytes(&a) == plain);
    Ok(())
}

#[test]
fn a_strip_says_how_it_stands_to_its_curves() -> Result<()> {
    let mut a = mixing()?;
    a.now.session.routing.add("Echo")?;
    see(&mut a);
    keys(&mut a, "Ctrl+Home")?;
    let bus = Owner::Bus(a.now.session.routing.buses[0].id);
    for (owner, n) in [(FIRST, 0u16), (bus, 3)] {
        set(&mut a, owner, &VOLUME, &RISE);
        a.cursor = BAR_LEN;
        a.mixer_select(n.into())?;
        see(&mut a);
        let fader = |a: &Studio| match a.mixer.strips[n as usize].lane {
            mixer::Lane::Track(i) => Volume(i),
            _ => Strip(Part::Volume(n)),
        };
        let sign = |a: &Studio| a.strip_sign(fader(a)).map(|s| s.0);
        assert_eq!(sign(&a), Some(Sign::Reads));
        assert!((a.strip_sign(fader(&a)).unwrap().1 - 0.6).abs() < 1e-3);
        // Nothing is known of what has no curve.
        assert_eq!(a.strand_sign(owner, &PAN), None);
        // The strip leaves its curves, and comes back.
        click(&mut a, auto(n, Piece::Read))?;
        assert_eq!(sign(&a), Some(Sign::Off));
        assert!(a.strip_told(fader(&a)).unwrap().contains("off"));
        keys(&mut a, "Shift+Q")?;
        assert_eq!(sign(&a), Some(Sign::Reads));
        // The fader is moved by hand, and handed back by the pointer or a key.
        for back in [true, false] {
            assert!(a.strip_back_refusal().is_some());
            let (x, y) = middle(find(&a, fader(&a)));
            drag(&mut a, (x, y), (x, y + 30.))?;
            see(&mut a);
            assert_eq!(sign(&a), Some(Sign::Held));
            // The curve itself is as it was.
            assert!((a.strip_sign(fader(&a)).unwrap().1 - 0.6).abs() < 1e-3);
            match back {
                true => click(&mut a, auto(n, Piece::Back))?,
                false => keys(&mut a, "Q")?,
            }
            see(&mut a);
            assert_eq!(sign(&a), Some(Sign::Reads));
        }
        // The write mode is that of this strip alone.
        click(&mut a, auto(n, Piece::Mode))?;
        go_on(&mut a)?;
        assert_eq!(a.strand_own_mode(owner), 1);
        keys(&mut a, "W W")?;
        assert_eq!(a.strand_own_mode(owner), 3);
        let (x, y) = middle(find(&a, auto(n, Piece::Mode)));
        a.secondary(x, y)?;
        assert_eq!(a.strand_own_mode(owner), 2);
        keys(&mut a, "Shift+W Shift+W")?;
        assert_eq!(a.strand_own_mode(owner), 0);
        assert_eq!(a.strand_own_mode(SECOND), 0);
    }
    Ok(())
}

/// Low strips have one key beside the name for the same.
#[test]
fn the_lower_panel_has_the_same_in_less_room() -> Result<()> {
    let mut a = mixing()?;
    a.layout_show(Layout::Arrange)?;
    a.action(Action::Tab(crate::bridge::Tab::Mixer))?;
    a.arrange.focus = false;
    // As low as it has room for no more than that.
    a.dock_step(-1)?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    a.mixer_select(0)?;
    see(&mut a);
    click(&mut a, auto(0, Piece::Mode))?;
    go_on(&mut a)?;
    assert_eq!(a.strand_own_mode(FIRST), 1);
    assert!(!a.hits.iter().any(|h| h.action == auto(0, Piece::Read)));
    // The lanes are there as well, and leave the strips their faders.
    key(&mut a, "V")?;
    see(&mut a);
    see(&mut a);
    assert!(find(&a, Volume(0)).h > 40.);
    let lane = graph(cell_of(&a, SECOND, &VOLUME).unwrap());
    click(&mut a, lane)?;
    assert_eq!(a.now.track, 1);
    // The arrangement above has lanes of its own, which stay apart.
    a.strand_show(SECOND, PAN)?;
    see(&mut a);
    let cells = |a: &Studio| {
        a.arrange
            .strands
            .seen
            .iter()
            .filter(|s| s.place.cell)
            .count()
    };
    assert_eq!(cells(&a), 3);
    Ok(())
}

#[test]
fn each_window_keeps_what_its_mixer_shows() -> Result<()> {
    let mut a = rowed()?;
    a.row_height(|_| 160)?;
    let kept = serde_json::to_string(&a.layout)?;
    assert_eq!(serde_json::from_str::<layout::Layout>(&kept)?, a.layout);
    // Whoever never asked for it finds nothing of it in the settings.
    a.row_toggle()?;
    let kept = serde_json::to_string(&a.layout)?;
    assert!(
        !kept.contains("strips") && !kept.contains("lanes"),
        "{kept}"
    );
    let wrong = kept.replacen('{', "{\"strips\":{\"lanes\":9000},", 1);
    assert!(!serde_json::from_str::<layout::Layout>(&wrong)?.valid());
    let wrong = kept.replacen('{', "{\"strips\":{\"lenes\":90},", 1);
    assert!(serde_json::from_str::<layout::Layout>(&wrong).is_err());
    // The upper edge of the bar sets the height, and so do keys.
    a.row_toggle()?;
    see(&mut a);
    see(&mut a);
    let before = a.layout.strips.lanes;
    let edge = find(&a, view(View::Edge));
    let from = (edge.x + 400., edge.y + 1.);
    drag(&mut a, from, (from.0, from.1 - 50.))?;
    assert_eq!(a.layout.strips.lanes, before + 50);
    keys(&mut a, "Shift+. Shift+, Shift+,")?;
    assert_eq!(a.layout.strips.lanes, before + 26);
    for _ in 0..40 {
        keys(&mut a, "Shift+,")?;
    }
    assert_eq!(a.layout.strips.lanes, row::LOW);
    Ok(())
}

/// Nobody far away reaches anything that this computer has to itself.
#[test]
fn commands_of_the_mixer_may_come_from_the_network() {
    use crate::studio::control::net::host::allowed;
    let all = &commands::registry().list;
    let ours = |id: &str| {
        let all = [
            "mixer.auto",
            "mixer.lane",
            "mixer.tall",
            "mixer.show",
            "mixer.pictures",
            "mixer.carry-",
            "mixer.knobs",
            "mixer.solo-",
        ];
        all.iter().any(|s| id.starts_with(s))
    };
    let ours: Vec<&str> = all.iter().map(|c| &*c.id).filter(|id| ours(id)).collect();
    assert!(ours.len() >= 23, "{ours:?}");
    for id in ours {
        // They look at curves and switch them, as those of the arrangement do,
        // and choose what is on show or on which strip a device is.
        assert!(allowed(id), "{id}");
    }
}

/// What the pointer is on is told within the narrow lane of a strip.
#[test]
fn a_lane_below_a_strip_tells_where_the_pointer_is() -> Result<()> {
    use crate::paint::audit;
    let mut a = rowed()?;
    set(&mut a, SECOND, &VOLUME, &RISE);
    let n = cell_of(&a, SECOND, &VOLUME).unwrap();
    let h = find(&a, graph(n));
    for x in [0.1, 0.5, 0.9] {
        for y in [0.1, 0.5, 0.9] {
            a.motion(h.x + h.w * x, h.y + h.h * y);
            see(&mut a);
            let (_, _, value) = a.arrange.strands.over.context("nothing is told")?;
            let told = a.strand_value(SECOND, &VOLUME, value);
            audit::begin();
            see(&mut a);
            let mut said = audit::end().into_iter();
            assert!(
                said.any(|t| t.0.starts_with(&format!("{told}   "))),
                "{x} {y}"
            );
        }
    }
    Ok(())
}

/// Lanes below take height from the strips. What is written there is less then,
/// and never lies on something else.
#[test]
fn a_low_strip_writes_only_what_it_has_room_for() -> Result<()> {
    use crate::paint::audit;
    let mut a = Studio::new(None)?;
    a.now.session.tracks.push(session::synth(120, vec![(0, 60, 90)], Voice::Saw, 0)?);
    a.action(Action::Tab(Tab::Mixer))?;
    let told = |a: &mut Studio, size| {
        look(a, size);
        audit::begin();
        look(a, size);
        let seen: Vec<String> = audit::end().into_iter().map(|s| s.0).collect();
        move |text: &str| seen.iter().filter(|s| *s == text).count()
    };
    let high = told(&mut a, (1440, 900));
    assert_eq!(["Short LUFS", "Integrated", "True peak"].map(&high), [1; 3]);
    assert_eq!(["Short", "Int.", "Peak"].map(&high), [0; 3]);
    let marks = high("-12");
    assert!(marks > 1);
    a.arrange.focus = false;
    key(&mut a, "V")?;
    assert!(a.row_shown());
    let low = told(&mut a, (1160, 740));
    assert_eq!(["Short LUFS", "Integrated", "True peak"].map(&low), [0; 3]);
    assert_eq!(low("Short"), 1);
    // The ends of the scale stay, and what would lie on them goes.
    assert!(low("-12") < marks, "{}", low("-12"));
    assert!(low("+6") > 0 && low("0") > 1);
    Ok(())
}
