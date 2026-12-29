// SPDX-License-Identifier: GPL-3.0-or-later
//! Selected points of several lanes that are scaled, leaned and stretched
//! together by the handles around them, and curves that are copied from one
//! setting to another.
use super::*;

const LOW: [(u64, f32, Shape); 3] = [
    (BAR_LEN, 0.3, Shape::Linear),
    (2 * BAR_LEN, 0.5, Shape::Linear),
    (3 * BAR_LEN, 0.4, Shape::Linear),
];
const WIDE: [(u64, f32, Shape); 3] = [
    (BAR_LEN, 0.2, Shape::Linear),
    (2 * BAR_LEN, 0.6, Shape::Linear),
    (3 * BAR_LEN, 0.4, Shape::Linear),
];
/// Two lanes with room, and all of their points selected.
fn stage() -> Result<Studio> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &LOW);
    set(&mut a, FIRST, &PAN, &WIDE);
    a.now.session.with_shelf(FIRST, |f| {
        f.rows.iter_mut().for_each(|r| r.height = 120);
    });
    a.undo.clear();
    a.snap = true;
    choose(&mut a);
    see(&mut a);
    Ok(a)
}
fn choose(a: &mut Studio) {
    a.strand_give(Place::new(FIRST, VOLUME));
    let l = &mut a.arrange.strands;
    l.drop_marks();
    for p in [VOLUME, PAN] {
        l.put(FIRST, &p, LOW.map(|p| p.0).to_vec());
    }
}
fn values(a: &Studio, p: &Param) -> Vec<f32> {
    curve(a, FIRST, p).iter().map(|p| p.value).collect()
}
#[track_caller]
fn near(have: &[f32], want: [f32; 3]) {
    let close = |(a, b): (&f32, &f32)| (a - b).abs() < 0.012;
    assert!(have.iter().zip(&want).all(close), "{have:?} for {want:?}");
}
/// Drag a handle of the volume lane by so much of its height, and by time.
fn pull(a: &mut Studio, which: usize, up: f32, by: i64, mods: &str) -> Result<()> {
    let n = lane_of(a, FIRST, &VOLUME);
    let (_, x, y) = a.strand_frame(n).unwrap().pulls()[which];
    let (zero, one) = (spot(a, n, 0, 0.).1, spot(a, n, 0, 1.).1);
    let wide = a.strand_rect(n).unwrap().2;
    let dx = by as f32 / a.span as f32 * wide;
    hold(a, mods);
    a.wave_clicks(1);
    let done = drag(a, (x, y), (x + dx, y + (one - zero) * up));
    hold(a, "");
    done
}
// Their order in the frame.
const TOP: usize = 0;
const BOTTOM: usize = 1;
const START: usize = 2;
const END: usize = 5;
const END_CORNER: usize = 6;

#[test]
fn handles_change_selected_points_of_all_lanes() -> Result<()> {
    let mut a = stage()?;
    let n = lane_of(&a, FIRST, &VOLUME);
    use frame::Pull::*;
    let all: Vec<_> = a.strand_frame(n).unwrap().pulls();
    assert_eq!(
        [TOP, BOTTOM, START, END, END_CORNER].map(|i| all[i].0),
        [Top, Bottom, Side(false), Side(true), Corner(true)]
    );
    let start = a.now.clone();
    // Twice as high from the bottom, in both by as much.
    exact(&mut a, |a| pull(a, TOP, 0.2, 0, ""))?;
    near(&values(&a, &VOLUME), [0.3, 0.7, 0.5]);
    near(&values(&a, &PAN), [0.2, 1., 0.6]);
    // Half as high towards the top.
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| pull(a, BOTTOM, 0.1, 0, ""))?;
    near(&values(&a, &VOLUME), [0.4, 0.5, 0.45]);
    near(&values(&a, &PAN), [0.4, 0.6, 0.5]);
    // To the middle.
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| pull(a, TOP, -0.05, 0, "Ctrl"))?;
    near(&values(&a, &VOLUME), [0.35, 0.45, 0.4]);
    near(&values(&a, &PAN), [0.3, 0.5, 0.4]);
    // The end up, while the start stays.
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| pull(a, END_CORNER, 0.2, 0, ""))?;
    near(&values(&a, &VOLUME), [0.3, 0.6, 0.6]);
    near(&values(&a, &PAN), [0.2, 0.7, 0.6]);
    // Together in time, with the end on the grid, and apart from the start.
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| pull(a, END, 0., -(BAR_LEN as i64), ""))?;
    for p in [VOLUME, PAN] {
        let at: Vec<u64> = curve(&a, FIRST, &p).iter().map(|p| p.at).collect();
        assert_eq!(at, [BAR_LEN, 3 * BAR_LEN / 2, 2 * BAR_LEN]);
        assert_eq!(a.arrange.strands.times(FIRST, &p), at);
    }
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| pull(a, START, 0., -(BAR_LEN as i64), ""))?;
    let at: Vec<u64> = curve(&a, FIRST, &PAN).iter().map(|p| p.at).collect();
    assert_eq!(at, [0, 3 * BAR_LEN / 2, 3 * BAR_LEN]);
    // Letting go with Esc brings everything back.
    a.now = start.clone();
    choose(&mut a);
    see(&mut a);
    let before = bytes(&a);
    let (_, x, y) = a.strand_frame(n).unwrap().pulls()[TOP];
    a.wave_clicks(1);
    a.press(x, y)?;
    a.motion(x, y - 20.);
    assert!(bytes(&a) != before);
    a.strand_cancel();
    assert!(bytes(&a) == before);
    Ok(())
}
#[test]
fn keys_do_what_the_handles_do() -> Result<()> {
    let mut a = stage()?;
    let start = a.now.clone();
    for (anchor, want) in [
        (Anchor::Middle, [0.29, 0.51, 0.4]),
        (Anchor::Top, [0.28, 0.5, 0.39]),
        (Anchor::Bottom, [0.3, 0.52, 0.41]),
    ] {
        a.now = start.clone();
        choose(&mut a);
        a.arrange.strands.anchor = anchor;
        exact(&mut a, |a| key(a, "Ctrl+Up"))?;
        near(&values(&a, &VOLUME), want);
    }
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| key(a, "Ctrl+Shift+Up"))?;
    near(&values(&a, &PAN), [0.2, 0.61, 0.42]);
    a.now = start.clone();
    choose(&mut a);
    exact(&mut a, |a| key(a, "Alt+Shift+Up"))?;
    near(&values(&a, &PAN), [0.22, 0.61, 0.4]);
    a.now = start;
    choose(&mut a);
    exact(&mut a, |a| key(a, "Alt+Right"))?;
    let at: Vec<u64> = curve(&a, FIRST, &PAN).iter().map(|p| p.at).collect();
    assert_eq!(at, [BAR_LEN, BAR_LEN * 21 / 10, BAR_LEN * 16 / 5]);
    Ok(())
}
#[test]
fn one_point_and_level_points_have_no_handles_that_do_nothing() -> Result<()> {
    let mut a = stage()?;
    let n = lane_of(&a, FIRST, &VOLUME);
    a.arrange.strands.chosen.clear();
    a.arrange.strands.put(FIRST, &VOLUME, vec![BAR_LEN]);
    assert!(a.strand_frame(n).is_none());
    set(
        &mut a,
        FIRST,
        &VOLUME,
        &[
            (BAR_LEN, 0.5, Shape::Linear),
            (2 * BAR_LEN, 0.5, Shape::Linear),
        ],
    );
    a.arrange
        .strands
        .put(FIRST, &VOLUME, vec![BAR_LEN, 2 * BAR_LEN]);
    let f = a.strand_frame(n).unwrap();
    assert!(f.long && !f.high && f.pulls().len() == 6);
    // With another tool there are none in the way.
    a.strand_tool(Tool::Pencil);
    assert!(a.strand_frame(n).is_none());
    Ok(())
}
/// From one range to another, at the same height, and on the steps that the
/// other setting has.
#[test]
fn a_stretch_goes_from_one_setting_to_another() -> Result<()> {
    let mut a = stage()?;
    a.arrange.strands.drop_marks();
    a.arrange.strands.mark = Some((BAR_LEN, 3 * BAR_LEN));
    a.arrange.strands.marked = vec![(FIRST, VOLUME)];
    key(&mut a, "Ctrl+C")?;
    a.strand_give(Place::new(FIRST, PAN));
    a.cursor = BAR_LEN;
    exact(&mut a, |a| key(a, "Ctrl+V"))?;
    let (from, to) = (curve(&a, FIRST, &VOLUME), curve(&a, FIRST, &PAN));
    for f in (BAR_LEN..3 * BAR_LEN).step_by(5_001) {
        let (x, y) = (auto::value(&from, f).unwrap(), auto::value(&to, f).unwrap());
        assert!((x - y).abs() < 1e-4, "{f}: {x} {y}");
    }
    // Half of the fader's range is the middle of the panning.
    let said = a.strand_value(FIRST, &PAN, auto::value(&to, 2 * BAR_LEN).unwrap());
    assert_eq!(said, a.strand_value(FIRST, &PAN, 0.5));
    // A switch takes the nearer side of it.
    a.strand_show(FIRST, Param::Mute)?;
    a.cursor = BAR_LEN;
    exact(&mut a, |a| key(a, "Ctrl+V"))?;
    let mute = curve(&a, FIRST, &Param::Mute);
    assert!(mute.iter().all(|p| p.value == 0. || p.value == 1.));
    assert!(mute.iter().all(|p| p.shape == Shape::Hold));
    Ok(())
}
