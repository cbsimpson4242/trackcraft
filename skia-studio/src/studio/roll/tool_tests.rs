// SPDX-License-Identifier: GPL-3.0-or-later
//! Every note tool by the notes it leaves.
use super::*;
use fold::Rows;

const GRID: Area = Area {
    x: 64.,
    y: 100.,
    w: 960.,
    h: 260.,
};
const LANE: Area = Area {
    x: 64.,
    y: 370.,
    w: 960.,
    h: 131.,
};
/// Tick, key, length and velocity.
type Plain = (u32, u8, u32, u8);

fn note((tick, key, len, velocity): Plain) -> Note {
    Note {
        tick,
        key,
        len,
        velocity,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn roll(notes: &[Plain], bars: u32) -> Roll {
    let mut r = Roll::default();
    let mut all: Vec<_> = notes.iter().copied().map(note).collect();
    all.sort_unstable();
    r.load((1, 0), all, BAR * bars);
    r
}
fn plain(r: &Roll) -> Vec<Plain> {
    let all = r.notes.iter();
    all.map(|n| (n.tick, n.key, n.len, n.velocity)).collect()
}
fn commit(r: &mut Roll, edit: Option<Edit>) -> bool {
    let Some(e) = edit else { return false };
    let changed = e.notes != r.notes;
    let id = r.source.unwrap().0 + 1;
    r.accept((id, 0), e);
    let order = |w: &[Note]| (w[0].tick, w[0].key) < (w[1].tick, w[1].key);
    assert!(r.notes.windows(2).all(order), "notes out of order");
    for n in &r.notes {
        assert!(n.len > 0 && n.tick + n.len <= r.ticks && n.key < 128);
    }
    changed
}
/// Use a tool as a press of its key does.
fn tap(r: &mut Roll, act: Act, d: i8) -> bool {
    let edit = r.key(Key::Desk(act, d), GRID).unwrap();
    let edit = edit.or_else(|| r.release());
    commit(r, edit)
}
fn refused(r: &mut Roll, act: Act) -> String {
    let why = r.desk_refusal(act, 1).expect("a reason");
    let e = r.key(Key::Desk(act, 1), GRID).unwrap_err().to_string();
    assert_eq!(e, why);
    e
}
fn pick(r: &mut Roll, on: &[usize]) {
    r.picked = (0..r.notes.len()).map(|i| on.contains(&i)).collect();
}
fn key(root: u8, name: &str) -> Option<ProjectKey> {
    let scale = key::SCALES.iter().position(|s| s.name == name).unwrap();
    Some(ProjectKey::new(root, scale as u8))
}
fn spot(r: &Roll, tick: f64, key: i32) -> (f32, f32) {
    let f = r.frame(GRID);
    (f.x(tick), f.y(key) + f.row / 2.)
}
fn drag(r: &mut Roll, part: Part, area: Area, way: &[(f32, f32)]) -> bool {
    r.press(part, area, GRID, way[0].0, way[0].1);
    for w in way.windows(2) {
        for k in 1..=4 {
            let t = k as f32 / 4.;
            let at = |a: f32, b: f32| a + (b - a) * t;
            r.motion(area, GRID, at(w[0].0, w[1].0), at(w[0].1, w[1].1));
        }
    }
    let edit = r.release();
    commit(r, edit)
}

#[test]
fn quantize_goes_part_of_the_way_to_straight_or_late_lines() {
    let q = |grid, strength, swing, window| Quant {
        grid,
        strength,
        swing,
        window,
        starts: true,
        ends: false,
        lengths: false,
    };
    let start = |q: Quant, tick| {
        q.note(&Default::default(), &note((tick, 60, 50, 100)), BAR)
            .tick
    };
    let full = q(120, 100, 0, 0);
    assert_eq!(
        [0, 59, 60, 61, 181, 1910].map(|t| start(full, t)),
        [0, 0, 120, 120, 240, 1800]
    );
    assert_eq!(
        [10, 100, 130].map(|t| start(q(120, 50, 0, 0), t)),
        [5, 110, 125]
    );
    assert_eq!(start(q(120, 0, 0, 0), 100), 100);
    // Every second line is a third of a step late, which makes triplets.
    let swung = q(120, 100, 33, 0);
    assert_eq!(
        [120, 100, 230, 350].map(|t| start(swung, t)),
        [159, 159, 240, 399]
    );
    // Close enough stays: a tenth of the grid is 12 ticks.
    let loose = q(120, 100, 0, 10);
    assert_eq!(
        [12, 13, 108, 107].map(|t| start(loose, t)),
        [12, 0, 108, 120]
    );
    // Triplets and dotted values are grids like any other.
    assert_eq!(
        [90, 200, 310].map(|t| start(q(160, 100, 0, 0), t)),
        [160, 160, 320]
    );
    assert_eq!(
        [170, 280, 1000].map(|t| start(q(360, 100, 0, 0), t)),
        [0, 360, 1080]
    );
}
/// The bars of 5/8 and 7/16 do not end on lines that are counted through.
#[test]
fn quantize_goes_to_the_lines_of_every_bar() {
    let meters = Meters::new(&[(0, 5, 8), (2_400, 7, 16)]);
    let q = |swing| Quant {
        grid: 480,
        strength: 100,
        swing,
        window: 0,
        starts: true,
        ends: false,
        lengths: false,
    };
    let start = |swing, tick| {
        q(swing)
            .note(&meters, &note((tick, 60, 50, 100)), 6_000)
            .tick
    };
    let near = [430, 1_110, 1_190, 1_600, 2_390, 2_860, 3_230, 3_700];
    assert_eq!(
        near.map(|t| start(0, t)),
        [480, 1_200, 1_200, 1_680, 2_400, 2_880, 3_240, 3_720]
    );
    // The second line of each bar is late, however many there are.
    assert_eq!(
        [500, 1_190, 1_700].map(|t| start(25, t)),
        [600, 1_200, 1_800]
    );
    // The page draws the same lines, and the tools on F4 use them, too.
    let mut lines = vec![];
    meters.lines(480, 0., 3_300., |t| lines.push(t));
    assert_eq!(
        lines,
        [0, 480, 960, 1_200, 1_680, 2_160, 2_400, 2_880, 3_240]
    );
    let mut s = crate::session::Sequence::new(120, 2);
    s.notes = [430, 1_190, 2_860].map(|t| note((t, 60, 50, 100))).into();
    s.quantize_to(480, |tick| meters.near(tick.into(), 480) as u32);
    let ticks: Vec<u32> = s.notes.iter().map(|n| n.tick).collect();
    assert_eq!(ticks, [480, 1_200, 2_880]);
}

#[test]
fn quantize_takes_starts_ends_and_lengths_apart() {
    let q = |starts, ends, lengths| Quant {
        grid: 120,
        strength: 100,
        swing: 0,
        window: 0,
        starts,
        ends,
        lengths,
    };
    let to = |q: Quant, n: Plain| {
        let n = q.note(&Default::default(), &note(n), BAR);
        (n.tick, n.len)
    };
    let n = (130, 60, 200, 100);
    assert_eq!(to(q(true, false, false), n), (120, 200));
    assert_eq!(to(q(false, true, false), n), (130, 230));
    assert_eq!(to(q(true, true, false), n), (120, 240));
    assert_eq!(to(q(false, false, true), n), (130, 240));
    // Nothing is lost: a short note keeps a step.
    assert_eq!(to(q(true, true, false), (110, 60, 5, 100)), (120, 120));
    assert_eq!(to(q(false, false, true), (110, 60, 5, 100)), (110, 120));
    // At the end of the sequence notes stay inside.
    assert_eq!(to(q(true, false, true), (1900, 60, 20, 100)), (1800, 120));
}
#[test]
fn the_page_shows_what_quantize_will_do_before_it_does() {
    let mut r = roll(
        &[(0, 60, 100, 90), (130, 62, 100, 90), (250, 64, 100, 90)],
        1,
    );
    assert!(r.preview().is_empty());
    (r.tools.open, r.tools.page) = (true, desk::QUANTIZE);
    let want = [(120, 62, 100, 90), (240, 64, 100, 90)].map(note);
    assert_eq!(r.preview(), want);
    // Only what is selected.
    pick(&mut r, &[2]);
    assert_eq!(r.preview(), want[1..]);
    for d in [-1, -1, 1, 1] {
        tap(&mut r, Act::Strength, d);
        let want = [240, 241][usize::from(r.tools.strength == 90)];
        assert_eq!(r.preview()[0].tick, want);
    }
    let before = plain(&r);
    assert!(tap(&mut r, Act::Quantize, 1));
    assert_eq!(plain(&r), [before[0], before[1], (240, 64, 100, 90)]);
    assert!(r.preview().is_empty());
    // The grid of the roll, then one of its own.
    pick(&mut r, &[]);
    assert_eq!(r.desk_value(Act::Grid), "Roll, 1/16");
    r.tools.grid = 11;
    assert_eq!(r.desk_value(Act::Grid), "1/4");
    assert!(tap(&mut r, Act::Quantize, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 100, 90), (0, 62, 100, 90), (480, 64, 100, 90)]
    );
    r.tools.starts = false;
    assert!(refused(&mut r, Act::Quantize).contains("Choose starts"));
}
#[test]
fn humanize_stays_in_bounds_and_a_seed_repeats() {
    let all: Vec<Plain> = (0..64)
        .map(|i| (i * 60 + 30, 40 + i as u8, 60, 64))
        .collect();
    let mut r = roll(&all, 3);
    (r.tools.late, r.tools.loud, r.tools.seed) = (12, 9, 7);
    let run = |r: &mut Roll| {
        let mut r = roll(&plain(r), 3);
        (r.tools.late, r.tools.loud, r.tools.seed) = (12, 9, 7);
        assert!(tap(&mut r, Act::Humanize, 1));
        plain(&r)
    };
    let (a, b) = (run(&mut r), run(&mut r));
    assert_eq!(a, b);
    let by_key = |v: &[Plain], k: u8| *v.iter().find(|n| n.1 == k).unwrap();
    let moved: Vec<_> = all
        .iter()
        .map(|n| {
            let m = by_key(&a, n.1);
            (m.0 as i32 - n.0 as i32, m.3 as i32 - n.3 as i32)
        })
        .collect();
    assert!(moved.iter().all(|m| m.0.abs() <= 12 && m.1.abs() <= 9));
    // Both ways, and out to near the bounds.
    assert!(moved.iter().any(|m| m.0 <= -10) && moved.iter().any(|m| m.0 >= 10));
    assert!(moved.iter().any(|m| m.1 <= -7) && moved.iter().any(|m| m.1 >= 7));
    r.tools.seed = 8;
    assert!(tap(&mut r, Act::Humanize, 1) && plain(&r) != a);
    // Nothing leaves the sequence.
    let mut r = roll(&[(0, 60, 100, 1), (1820, 60, 100, 127)], 1);
    r.tools.late = 100;
    tap(&mut r, Act::Humanize, 1);
}
#[test]
fn lengths_follow_the_next_note_a_value_or_the_same_key() {
    // A chord played a little apart is one chord.
    let mut r = roll(
        &[
            (0, 60, 50, 90),
            (10, 64, 900, 90),
            (480, 62, 30, 90),
            (960, 65, 70, 90),
        ],
        1,
    );
    assert!(tap(&mut r, Act::Legato, 1));
    let want = [
        (0, 60, 480, 90),
        (10, 64, 470, 90),
        (480, 62, 480, 90),
        (960, 65, 70, 90),
    ];
    assert_eq!(plain(&r), want);
    pick(&mut r, &[0, 3]);
    r.tools.length = 8;
    assert!(tap(&mut r, Act::SetLength, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 240, 90), want[1], want[2], (960, 65, 240, 90)]
    );
    let mut r = roll(
        &[
            (0, 60, 500, 90),
            (100, 62, 500, 90),
            (240, 60, 100, 90),
            (250, 60, 90, 99),
        ],
        1,
    );
    assert!(tap(&mut r, Act::Overlaps, 1));
    assert_eq!(
        plain(&r),
        [
            (0, 60, 240, 90),
            (100, 62, 500, 90),
            (240, 60, 10, 90),
            (250, 60, 90, 99)
        ]
    );
    assert!(tap(&mut r, Act::Doubles, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 240, 90), (100, 62, 500, 90), (240, 60, 100, 99)]
    );
    assert!(!tap(&mut r, Act::Doubles, 1));
}
#[test]
fn cutting_and_joining_give_the_same_note_back() {
    let mut r = roll(&[(0, 60, 480, 90), (0, 64, 480, 70), (960, 60, 240, 50)], 1);
    r.notes[0]
        .expression
        .draw(Lane::Pitch, vec![(0, 0), (LIFE, 200)]);
    r.notes[0].expression.lift = Some(33);
    let before = r.notes.clone();
    r.cursor = (120, 60);
    assert!(tap(&mut r, Act::Split, 1));
    let cut: Vec<Plain> = vec![
        (0, 60, 120, 90),
        (0, 64, 480, 70),
        (120, 60, 360, 90),
        (960, 60, 240, 50),
    ];
    assert_eq!(plain(&r), cut);
    assert_eq!((r.count(), r.picked(1)), (2, false));
    // The bend goes on where it was, and the key comes up at the end.
    let ends = |n: &Note| n.expression.points(Lane::Pitch);
    assert_eq!(ends(&r.notes[0]), [(0, 0), (LIFE, 50)]);
    assert_eq!(ends(&r.notes[2]), [(0, 50), (LIFE, 200)]);
    assert_eq!(r.notes[0].expression.lift, None);
    assert_eq!(r.notes[2].expression.lift, Some(33));
    assert!(tap(&mut r, Act::Join, 1));
    assert_eq!(
        plain(&r),
        before
            .iter()
            .map(|n| (n.tick, n.key, n.len, n.velocity))
            .collect::<Vec<_>>()
    );
    let whole = &r.notes[0].expression;
    assert!([0., 0.2, 0.25, 0.7, 1.]
        .iter()
        .all(|t| (whole.at(Lane::Pitch, *t) - *t as f32 * 200.).abs() < 1.));
    assert_eq!(whole.lift, Some(33));
    // What does not touch joins only when asked to.
    pick(&mut r, &[0, 2]);
    assert!(refused(&mut r, Act::Join).contains("touch"));
    assert!(tap(&mut r, Act::Join, -1));
    assert_eq!(plain(&r), [(0, 60, 1200, 90), (0, 64, 480, 70)]);
    // A cut needs to be inside.
    r.cursor = (0, 60);
    pick(&mut r, &[]);
    assert!(refused(&mut r, Act::Split).contains("inside"));
}
#[test]
fn stretching_scales_times_around_the_first_selected_note() {
    let mut r = roll(
        &[(0, 60, 100, 90), (240, 62, 120, 90), (480, 64, 121, 90)],
        1,
    );
    pick(&mut r, &[1, 2]);
    assert!(tap(&mut r, Act::Double, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 100, 90), (240, 62, 240, 90), (720, 64, 242, 90)]
    );
    assert!(tap(&mut r, Act::Double, -1));
    assert_eq!(plain(&r)[1..], [(240, 62, 120, 90), (480, 64, 121, 90)]);
    assert_eq!(r.desk_value(Act::Ratio), "3:2");
    assert!(tap(&mut r, Act::Stretch, 1));
    assert_eq!(plain(&r)[1..], [(240, 62, 180, 90), (600, 64, 182, 90)]);
    assert!(tap(&mut r, Act::Stretch, -1));
    assert_eq!(plain(&r)[1..], [(240, 62, 120, 90), (480, 64, 121, 90)]);
    // All of it grows the sequence, from its own beginning.
    pick(&mut r, &[]);
    r.tools.ratio = 12;
    assert!(tap(&mut r, Act::Stretch, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 400, 90), (960, 62, 480, 90), (1920, 64, 484, 90)]
    );
    assert_eq!(r.ticks, BAR * 2);
    // It cannot pass the longest sequence.
    let mut r = roll(&[(BAR * 600, 60, 100, 90)], 700);
    assert!(r.key(Key::Desk(Act::Double, 1), GRID).is_err());
}
#[test]
fn velocities_close_up_and_spread_around_a_center() {
    let mut r = roll(
        &[(0, 60, 100, 40), (240, 62, 100, 80), (480, 64, 100, 120)],
        1,
    );
    (r.tools.amount, r.tools.center) = (50, 0);
    let levels = |r: &Roll| r.notes.iter().map(|n| n.velocity).collect::<Vec<_>>();
    assert!(tap(&mut r, Act::Spread, -1));
    assert_eq!(levels(&r), [60, 80, 100]);
    assert!(tap(&mut r, Act::Spread, 1));
    assert_eq!(levels(&r), [50, 80, 110]);
    r.tools.center = 100;
    assert!(tap(&mut r, Act::Spread, 1));
    assert_eq!(levels(&r), [25, 70, 115]);
    r.tools.amount = 100;
    assert!(tap(&mut r, Act::Spread, -1));
    assert_eq!(levels(&r), [100; 3]);
}
#[test]
fn strums_delay_chords_up_or_down_along_a_curve() {
    let chord = [
        (480, 60, 400, 90),
        (480, 64, 400, 90),
        (480, 67, 400, 90),
        (960, 50, 100, 90),
    ];
    let mut r = roll(&chord, 1);
    r.tools.strum = 60;
    assert!(tap(&mut r, Act::Strum, 1));
    // Every note ends where it did, and a single note stays.
    let up = [
        (480, 60, 400, 90),
        (510, 64, 370, 90),
        (540, 67, 340, 90),
        (960, 50, 100, 90),
    ];
    assert_eq!(plain(&r), up);
    let mut r = roll(&chord, 1);
    (r.tools.strum, r.tools.curve) = (60, 50);
    assert!(tap(&mut r, Act::Strum, -1));
    assert_eq!(
        plain(&r),
        [
            (480, 67, 400, 90),
            (495, 64, 385, 90),
            (540, 60, 340, 90),
            chord[3]
        ]
    );
}
#[test]
fn chords_are_stamped_in_the_key_and_by_hand() {
    let mut r = roll(&[(0, 90, 100, 90)], 1);
    r.tools.keys = vec![(0, key(0, "major")), (960, key(9, "harmonic minor"))];
    r.cursor = (240, 62);
    r.len = 240;
    assert!(tap(&mut r, Act::Stamp, 1));
    assert_eq!(
        plain(&r)[1..],
        [(240, 62, 240, 96), (240, 65, 240, 96), (240, 69, 240, 96)]
    );
    assert_eq!((r.count(), r.cursor), (3, (240, 62)));
    assert_eq!(r.chord_name(false).as_deref(), Some("Dm"));
    // E has a major third in A harmonic minor.
    r.cursor = (960, 64);
    tap(&mut r, Act::ChordKind, 1);
    assert_eq!(r.desk_value(Act::ChordKind), "Seventh");
    assert!(tap(&mut r, Act::Stamp, 1));
    assert_eq!(r.chord_name(false).as_deref(), Some("E7"));
    // The pointer writes the same, and its drag is the length. The fifth of C
    // is raised in this key.
    r.tools.chord = 6;
    tap(&mut r, Act::Pick(Tool::Stamp), 1);
    let way = [spot(&r, 1460., 72), spot(&r, 1700., 72)];
    let before = r.notes.len();
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(r.notes.len(), before + 2);
    assert_eq!(
        plain(&r)[before..],
        [(1440, 72, 360, 96), (1440, 80, 360, 96)]
    );
}
#[test]
fn the_knife_cuts_at_a_click_and_along_a_line() {
    let mut r = roll(
        &[
            (0, 60, 480, 90),
            (0, 62, 480, 90),
            (0, 64, 480, 90),
            (960, 60, 480, 90),
        ],
        1,
    );
    tap(&mut r, Act::Pick(Tool::Knife), 1);
    let at = spot(&r, 245., 62);
    r.press(Part::Grid, GRID, GRID, at.0, at.1);
    let edit = r.release();
    assert!(commit(&mut r, edit));
    let cut = [
        (0, 60, 480, 90),
        (0, 62, 240, 90),
        (0, 64, 480, 90),
        (240, 62, 240, 90),
    ];
    assert_eq!(plain(&r)[..4], cut);
    // A slanted line, without the grid.
    r.snap = false;
    let way = [spot(&r, 100., 64), spot(&r, 300., 60)];
    r.press(Part::Grid, GRID, GRID, way[0].0, way[0].1);
    r.motion(GRID, GRID, way[1].0, way[1].1);
    let (_, cuts) = r.blade().unwrap();
    let ticks: Vec<u32> = cuts.iter().map(|c| c.1).collect();
    let near = |a: u32, b: u32| a.abs_diff(b) <= 1;
    assert!(ticks.len() == 3 && near(ticks[0], 300) && near(ticks[1], 200) && near(ticks[2], 100));
    let edit = r.release();
    assert!(commit(&mut r, edit));
    assert_eq!(r.notes.len(), 8);
    // Beside every note nothing happens, and Esc lets go.
    let way = [spot(&r, 700., 64), spot(&r, 700., 60)];
    assert!(!drag(&mut r, Part::Grid, GRID, &way));
    r.press(Part::Grid, GRID, GRID, at.0, at.1);
    assert!(r.cancel() && r.notes.len() == 8);
}
#[test]
fn the_eraser_and_the_glue_take_what_they_go_over() {
    let all = [
        (0, 60, 120, 90),
        (120, 60, 120, 80),
        (480, 60, 120, 70),
        (480, 64, 120, 90),
    ];
    let mut r = roll(&all, 1);
    tap(&mut r, Act::Pick(Tool::Glue), 1);
    // A click joins with the next note of the key, wherever that is.
    let at = spot(&r, 180., 60);
    assert!(drag(&mut r, Part::Grid, GRID, &[at, at]));
    assert_eq!(
        plain(&r),
        [(0, 60, 120, 90), (120, 60, 480, 80), (480, 64, 120, 90)]
    );
    let way = [spot(&r, 10., 60), spot(&r, 200., 60)];
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(plain(&r), [(0, 60, 600, 90), (480, 64, 120, 90)]);
    let mut r = roll(&all, 1);
    tap(&mut r, Act::Pick(Tool::Eraser), 1);
    assert_eq!(r.tools.tool, Tool::Eraser);
    // One fast move over everything on the row, and up at its end.
    let way = [spot(&r, 10., 60), spot(&r, 540., 60)];
    r.press(Part::Grid, GRID, GRID, way[0].0, way[0].1);
    r.motion(GRID, GRID, way[1].0, way[1].1);
    assert_eq!((r.touched(1), r.touched(3)), (Some(Tool::Eraser), None));
    let edit = r.release().unwrap();
    assert_eq!(edit.label, "Erased 3 notes");
    commit(&mut r, Some(edit));
    assert_eq!(plain(&r), [(480, 64, 120, 90)]);
    // The same key puts the tool away.
    tap(&mut r, Act::Pick(Tool::Eraser), 1);
    assert_eq!(r.tools.tool, Tool::Plain);
}
#[test]
fn dragging_with_the_stretch_tool_keeps_the_end_on_the_grid() {
    let mut r = roll(
        &[(240, 60, 120, 90), (480, 62, 240, 90), (960, 64, 100, 90)],
        1,
    );
    pick(&mut r, &[0, 1]);
    tap(&mut r, Act::Pick(Tool::Stretch), 1);
    // From the end at 720 to near 1200: twice as long.
    let way = [spot(&r, 720., 70), spot(&r, 1190., 70)];
    r.press(Part::Grid, GRID, GRID, way[0].0, way[0].1);
    r.motion(GRID, GRID, way[1].0, way[1].1);
    assert_eq!((r.shown(1).tick, r.shown(1).len), (720, 480));
    let edit = r.release();
    assert!(commit(&mut r, edit));
    assert_eq!(
        plain(&r),
        [(240, 60, 240, 90), (720, 62, 480, 90), (960, 64, 100, 90)]
    );
    // It never leaves the sequence, nor turns over.
    let way = [spot(&r, 1200., 70), (5000., 200.)];
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(plain(&r)[2], (1080, 62, 840, 90));
    let way = [spot(&r, 1920., 70), (0., 200.)];
    drag(&mut r, Part::Grid, GRID, &way);
}
#[test]
fn the_brush_paints_levels_by_hand() {
    let mut r = roll(
        &[
            (0, 60, 100, 40),
            (480, 62, 100, 40),
            (960, 64, 100, 40),
            (1440, 65, 100, 40),
        ],
        1,
    );
    tap(&mut r, Act::Brush, 1);
    let at =
        |r: &Roll, tick: f64, v: u8| (r.frame(GRID).x(tick), LANE.y + LANE.h - level(&LANE, v));
    // Down to the third and up again: no straight line could do that.
    let way = [at(&r, 0., 100), at(&r, 480., 20), at(&r, 960., 90)];
    assert!(drag(&mut r, Part::Velocity, LANE, &way));
    assert_eq!(
        r.notes.iter().map(|n| n.velocity).collect::<Vec<_>>(),
        [100, 20, 90, 40]
    );
    assert!(r.notes.iter().all(|n| n.expression.lift.is_none()));
    let way = [at(&r, 480., 100), at(&r, 1440., 10)];
    assert!(drag(&mut r, Part::Release, LANE, &way));
    let lifts: Vec<_> = r.notes.iter().map(|n| n.expression.lift).collect();
    assert_eq!(lifts, [None, Some(100), Some(55), Some(10)]);
    assert_eq!(r.notes[3].velocity, 40);
}
#[test]
fn release_velocities_are_edited_like_velocities() {
    let mut r = roll(
        &[(0, 60, 100, 40), (480, 62, 100, 41), (960, 64, 100, 42)],
        1,
    );
    let lifts = |r: &Roll| {
        r.notes
            .iter()
            .map(|n| n.expression.lift)
            .collect::<Vec<_>>()
    };
    pick(&mut r, &[0, 1]);
    // Held keys are one step, from where MIDI puts an unknown speed.
    for _ in 0..3 {
        r.key(Key::Desk(Act::Release, 1), GRID).unwrap();
    }
    assert!(r.holding());
    let edit = r.release();
    assert!(commit(&mut r, edit));
    assert_eq!(lifts(&r), [Some(88), Some(88), None]);
    assert!(tap(&mut r, Act::ReleaseFine, -1));
    assert_eq!(lifts(&r)[0], Some(87));
    // The pointer in its lane: a bar, then a line.
    pick(&mut r, &[]);
    let at =
        |r: &Roll, tick: f64, v: u8| (r.frame(GRID).x(tick), LANE.y + LANE.h - level(&LANE, v));
    let way = [at(&r, 960., 64), at(&r, 960., 20)];
    assert!(drag(&mut r, Part::Release, LANE, &way));
    assert_eq!(lifts(&r), [Some(87), Some(87), Some(20)]);
    let way = [at(&r, 0., 10), at(&r, 960., 110)];
    assert!(drag(&mut r, Part::Release, LANE, &way));
    assert_eq!(lifts(&r), [Some(10), Some(60), Some(110)]);
    r.notes[1].expression.lift = None;
    r.notes[2].expression.lift = Some(30);
    assert!(tap(&mut r, Act::ReleaseRamp, 1));
    assert_eq!(lifts(&r), [Some(10), Some(20), Some(30)]);
    assert!(tap(&mut r, Act::ReleaseClear, 1));
    assert_eq!(lifts(&r), [None; 3]);
    assert_eq!(
        r.notes.iter().map(|n| n.velocity).collect::<Vec<_>>(),
        [40, 41, 42]
    );
}
#[test]
fn everything_moves_by_steps_of_the_key_when_told_to() {
    let notes = [
        (0, 60, 100, 90),
        (240, 64, 100, 90),
        (480, 71, 100, 90),
        (960, 60, 100, 90),
    ];
    let mut r = roll(&notes, 1);
    let keys = |r: &Roll| r.notes.iter().map(|n| n.key).collect::<Vec<_>>();
    // Without a key there are only semitones.
    assert!(refused(&mut r, Act::Degree).contains("key"));
    r.tools.in_key = true;
    r.key(Key::All, GRID).unwrap();
    r.key(Key::Transpose(1), GRID).unwrap();
    let edit = r.release();
    commit(&mut r, edit);
    assert_eq!(keys(&r), [61, 65, 72, 61]);
    // C major, then E flat major from beat three on.
    let mut r = roll(&notes, 1);
    r.tools.keys = vec![(0, key(0, "major")), (960, key(3, "major"))];
    r.key(Key::All, GRID).unwrap();
    assert!(tap(&mut r, Act::Degree, 1));
    assert_eq!(keys(&r), [62, 65, 72, 62]);
    assert!(tap(&mut r, Act::Degree, -1));
    assert_eq!(keys(&r), [60, 64, 71, 60]);
    // The usual keys do the same while the roll stays in key, an octave is
    // still an octave, and it all is one gesture.
    r.tools.in_key = true;
    for k in [Key::Transpose(1), Key::Transpose(1), Key::Transpose(-12)] {
        r.key(k, GRID).unwrap();
    }
    let edit = r.release();
    assert!(commit(&mut r, edit));
    assert_eq!(keys(&r), [52, 55, 62, 51]);
    // The range stops the group before it is bent out of shape.
    r.picked.fill(true);
    for _ in 0..80 {
        r.key(Key::Transpose(1), GRID).unwrap();
    }
    let edit = r.release();
    commit(&mut r, edit);
    assert_eq!(keys(&r)[2] - keys(&r)[0], 10);
    assert!(keys(&r).iter().max().unwrap() >= &125);
}
#[test]
fn the_pointer_draws_and_moves_in_key() {
    let mut r = roll(&[(0, 60, 100, 90), (240, 64, 100, 90)], 1);
    r.tools.keys = vec![(0, key(0, "major"))];
    r.tools.in_key = true;
    r.key(Key::All, GRID).unwrap();
    // From E up three rows to G: two steps for both.
    let way = [spot(&r, 260., 64), spot(&r, 260., 67)];
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(plain(&r), [(0, 64, 100, 90), (240, 67, 100, 90)]);
    // On F# there is nothing. F is as near as G, and the lower one wins.
    let way = [spot(&r, 500., 66), spot(&r, 500., 66)];
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(plain(&r)[2], (480, 65, 120, 96));
    r.cursor = (960, 63);
    let edit = r.key(Key::Insert, GRID).unwrap();
    commit(&mut r, edit);
    assert_eq!(plain(&r)[3], (960, 62, 120, 96));
    // The note cursor walks along the scale, by octaves as before.
    r.cursor = (960, 64);
    for (d, want) in [(1, 65), (1, 67), (-1, 65), (12, 77), (-12, 65)] {
        r.key(Key::Cursor(0, d), GRID).unwrap();
        assert_eq!(r.cursor.1, want);
    }
}
#[test]
fn notes_snap_to_the_key_that_is_in_force() {
    let notes = [
        (0, 61, 100, 90),
        (240, 66, 100, 90),
        (480, 60, 100, 90),
        (960, 61, 100, 90),
    ];
    for (pull, want) in [
        (Pull::Nearest, [60, 65, 60, 61]),
        (Pull::Up, [62, 67, 60, 61]),
        (Pull::Down, [60, 65, 60, 61]),
    ] {
        let mut r = roll(&notes, 1);
        r.tools.keys = vec![(0, key(0, "major")), (900, key(1, "major"))];
        assert!(tap(&mut r, Act::Snap(pull), 1));
        assert_eq!(r.notes.iter().map(|n| n.key).collect::<Vec<_>>(), want);
        assert!(!tap(&mut r, Act::Snap(pull), 1));
    }
    // Notes that meet become one, and the step says so.
    let mut r = roll(&[(0, 60, 100, 90), (0, 61, 200, 80)], 1);
    r.tools.keys = vec![(0, key(0, "major"))];
    let edit = r
        .key(Key::Desk(Act::Snap(Pull::Down), 1), GRID)
        .unwrap()
        .unwrap();
    assert!(edit.label.contains("1 note met another"), "{}", edit.label);
    assert_eq!(edit.notes.len(), 1);
}
#[test]
fn notes_turn_around_in_time_and_pitch() {
    let notes = [(0, 60, 120, 90), (240, 64, 240, 80), (480, 67, 480, 70)];
    let mut r = roll(&notes, 1);
    assert!(tap(&mut r, Act::Invert, 1));
    assert_eq!(
        plain(&r),
        [(0, 67, 120, 90), (240, 63, 240, 80), (480, 60, 480, 70)]
    );
    assert!(tap(&mut r, Act::Invert, 1));
    assert_eq!(plain(&r), notes);
    assert!(tap(&mut r, Act::Reverse, 1));
    assert_eq!(
        plain(&r),
        [(0, 67, 480, 70), (480, 64, 240, 80), (840, 60, 120, 90)]
    );
    assert!(tap(&mut r, Act::Reverse, 1));
    assert!(tap(&mut r, Act::Mirror, 1));
    assert_eq!(
        plain(&r),
        [(0, 60, 480, 70), (480, 63, 240, 80), (840, 67, 120, 90)]
    );
    // In key, the third above becomes a third below, major or minor.
    let mut r = roll(&notes, 1);
    r.tools.keys = vec![(0, key(0, "major"))];
    r.tools.in_key = true;
    assert!(tap(&mut r, Act::Invert, 1));
    assert_eq!(
        plain(&r),
        [(0, 67, 120, 90), (240, 64, 240, 80), (480, 60, 480, 70)]
    );
    // Only the selection turns, inside its own extent.
    let mut r = roll(&notes, 1);
    pick(&mut r, &[1, 2]);
    assert!(tap(&mut r, Act::Reverse, 1));
    assert_eq!(
        plain(&r),
        [notes[0], (240, 67, 480, 70), (720, 64, 240, 80)]
    );
}
#[test]
fn folded_rows_draw_and_hit_what_they_show() {
    let all = Rows::default();
    assert!((-5..140).all(|k| all.row(k) == k && all.key(k) == k));
    let some = Rows::of(|k| [40, 43, 60].contains(&k));
    assert_eq!(
        [40, 41, 43, 60, 61, 127].map(|k| some.row(k)),
        [0, 1, 1, 2, 3, 3]
    );
    assert_eq!([-1, 0, 2, 3].map(|r| some.key(r)), [-1, 40, 60, 128]);
    assert_eq!(
        [(40, 1), (40, -1), (41, 1), (41, -1), (60, 4)].map(|(k, d)| some.walk(k, d)),
        [43, 40, 43, 40, 60]
    );
    assert_eq!(
        [0, 41, 42, 50, 90].map(|k| some.near(k)),
        [40, 40, 43, 43, 60]
    );
    assert_eq!(Rows::of(|_| false), all);

    let notes = [(0, 60, 240, 90), (480, 61, 240, 90), (960, 67, 240, 90)];
    let mut r = roll(&notes, 1);
    tap(&mut r, Act::Fold, 1);
    assert_eq!(r.tools.fold, Fold::Key);
    // Without a key there is nothing that does not belong.
    assert_eq!(r.rows, all);
    r.tools.keys = vec![(0, key(0, "major"))];
    r.refold();
    // Seven rows for an octave, and one more for the C# that is there.
    assert_eq!(r.rows.count(), 75 + 1);
    assert!(r.rows.has(61) && !r.rows.has(63));
    let f = r.frame(GRID);
    for i in 0..3 {
        let n = r.notes[i];
        let (x, y) = (f.bar(&n).0 + 30., f.y(n.key.into()) + f.row / 2.);
        assert_eq!(f.key(y), i32::from(n.key));
        assert_eq!(r.touch(&f, x, y), Some((i, Zone::Body)));
    }
    assert_eq!(f.y(60) - f.y(62), 2. * f.row);
    // One row up is one step of the key, without another switch.
    pick(&mut r, &[0]);
    let way = [spot(&r, 100., 60), spot(&r, 100., 64)];
    assert!(drag(&mut r, Part::Grid, GRID, &way));
    assert_eq!(plain(&r)[0], (0, 64, 240, 90));
    tap(&mut r, Act::Fold, 1);
    assert_eq!(
        (r.tools.fold, r.rows.all()),
        (Fold::Used, &[61, 64, 67][..])
    );
    // The note cursor goes from row to row, and a new row appears for a note.
    r.cursor = (0, 61);
    r.key(Key::Cursor(0, 1), GRID).unwrap();
    assert_eq!(r.cursor.1, 64);
    r.cursor = (1200, 70);
    let edit = r.key(Key::Insert, GRID).unwrap();
    commit(&mut r, edit);
    assert_eq!(r.rows.all(), [61, 64, 67, 70]);
    tap(&mut r, Act::Fold, 1);
    assert_eq!(r.rows, all);
}
#[test]
fn drums_have_a_row_for_every_pad_and_are_grabbed_as_hits() {
    let mut r = roll(
        &[(0, 36, 480, 90), (480, 38, 10, 90), (480, 50, 120, 90)],
        1,
    );
    r.tools.pads = vec![
        (36, "Kick".into()),
        (38, "Snare".into()),
        (42, "Hat".into()),
    ];
    r.refold();
    assert!(r.drumming() && !r.stepping());
    // Three pads, and the key without one that holds a note.
    assert_eq!(r.rows.all(), [36, 38, 42, 50]);
    let f = r.frame(GRID);
    let (x, w) = f.bar(&r.notes[0]);
    assert_eq!(x + w / 2., f.x(0.));
    let y = f.y(36) + f.row / 2.;
    assert_eq!(r.touch(&f, f.x(0.) + 3., y), Some((0, Zone::Body)));
    // Long after the hit there is nothing to grab, however long it lasts.
    assert_eq!(r.touch(&f, f.x(240.), y), None);
    // A little ahead of the hit is still on it.
    let y = f.y(38) + f.row / 2.;
    assert_eq!(r.touch(&f, f.x(480.) - 3., y).map(|h| h.0), Some(1));
    r.cursor = (0, 38);
    assert!(tap(&mut r, Act::RowMute, 1));
    let mutes = |r: &Roll| r.notes.iter().map(|n| n.ops.mute).collect::<Vec<_>>();
    assert!(r.row_muted(38) && !r.row_muted(36));
    assert_eq!(mutes(&r), [false, true, false]);
    assert!(tap(&mut r, Act::RowMute, 1));
    assert_eq!(mutes(&r), [false; 3]);
    r.cursor = (0, 42);
    assert!(refused(&mut r, Act::RowMute).contains("row"));
    tap(&mut r, Act::Drums, 1);
    assert_eq!(r.rows.count(), 128);
}
#[test]
fn steps_are_written_rested_tied_and_taken_back() {
    let mut r = roll(&[(960, 60, 120, 90)], 1);
    assert!(refused(&mut r, Act::Rest).contains("step input"));
    r.tools.steps.on = true;
    r.tools.steps.length = 8;
    r.cursor = (0, 60);
    let play = |r: &mut Roll, keys: &[(u8, u8)]| {
        for k in keys {
            r.step_down(k.0, k.1);
        }
        for (i, k) in keys.iter().enumerate() {
            let edit = r.step_up(k.0).unwrap();
            assert_eq!(edit.is_some(), i + 1 == keys.len());
            if commit(r, edit) {
                r.step_on();
            }
        }
    };
    play(&mut r, &[(60, 80)]);
    assert_eq!((plain(&r)[0], r.step_at()), ((0, 60, 240, 80), 240));
    // A chord is one step, however its keys come and go.
    play(&mut r, &[(67, 50), (64, 60)]);
    assert_eq!(plain(&r)[1..3], [(240, 64, 240, 60), (240, 67, 240, 50)]);
    tap(&mut r, Act::Rest, 1);
    assert_eq!(r.step_at(), 720);
    assert!(refused(&mut r, Act::Tie).contains("tying"));
    play(&mut r, &[(62, 70)]);
    assert!(tap(&mut r, Act::Tie, 1));
    r.step_on();
    assert_eq!((plain(&r)[3], r.step_at()), ((720, 62, 480, 70), 1200));
    // Back over the tie, the note, the rest and the chord.
    assert!(tap(&mut r, Act::Back, 1));
    assert_eq!((plain(&r)[3], r.step_at()), ((720, 62, 240, 70), 960));
    assert!(tap(&mut r, Act::Back, 1));
    assert_eq!((r.notes.len(), r.step_at()), (4, 720));
    assert!(!tap(&mut r, Act::Back, 1));
    assert_eq!((r.notes.len(), r.step_at()), (4, 480));
    assert!(tap(&mut r, Act::Back, 1));
    assert_eq!(
        (plain(&r), r.step_at()),
        (vec![(0, 60, 240, 80), (960, 60, 120, 90)], 240)
    );
    // Held longer, with a fixed velocity.
    r.tools.steps.velocity = 100;
    r.step_down(72, 1);
    tap(&mut r, Act::Tie, 1);
    let edit = r.step_up(72).unwrap();
    assert!(commit(&mut r, edit));
    r.step_on();
    assert_eq!((plain(&r)[1], r.step_at()), ((240, 72, 480, 100), 720));
    // Past the end the sequence grows with the next note.
    r.tools.steps.length = 11;
    r.cursor = (1440, 60);
    play(&mut r, &[(50, 9)]);
    assert_eq!((r.step_at(), r.ticks), (1920, BAR));
    play(&mut r, &[(52, 9)]);
    assert_eq!((r.step_at(), r.ticks), (2400, BAR * 2));
    assert_eq!(*plain(&r).last().unwrap(), (1920, 52, 480, 100));
    // Moving the note cursor begins somewhere else, and back is just back.
    r.cursor = (480, 60);
    let count = r.notes.len();
    assert!(!tap(&mut r, Act::Back, 1));
    assert_eq!((r.step_at(), r.notes.len()), (0, count));
    assert!(refused(&mut r, Act::Back).contains("first"));
}
#[test]
fn every_tool_has_a_row_and_says_what_it_does() {
    let mut seen = std::collections::HashSet::new();
    let r = Roll::default();
    for i in desk::ITEMS {
        assert!(i.page < desk::PAGES.len() && seen.insert(i.id), "{}", i.id);
        assert!(i.look != desk::Look::Do || i.lower.is_empty());
        let value = r.desk_value(i.act);
        assert_eq!(
            value.is_empty(),
            i.look == desk::Look::Do && !matches!(i.act, Act::GhostTracks | Act::BehindTrack),
            "{}",
            i.id
        );
        assert!(value.chars().count() <= 16, "{}", i.id);
        assert!(
            std::ptr::eq(desk::item_of(i.act, i.way).unwrap(), i),
            "{}",
            i.id
        );
    }
    // The marked row stays in view on a short page.
    let mut r = Roll::default();
    for row in 0..desk::rows(0).count() {
        assert!((r.desk_top(5)..r.desk_top(5) + 5).contains(&row));
        r.tools.top = r.desk_top(5);
        r.desk_walk(Act::Row, 1);
    }
    assert_eq!(r.tools.row, 0);
    r.desk_walk(Act::Page, -1);
    assert_eq!(r.tools.page, desk::PAGES.len() - 1);
}
/// Pads lie below the keys that an empty track opens at. The view stays with
/// them, and with the keys once the pads are gone.
#[test]
fn folded_rows_are_found_again_when_they_unfold() {
    let mut r = roll(&[], 1);
    r.tools.pads = (36..40).map(|k| (k, "Pad".into())).collect();
    r.load((9, 7), vec![], BAR);
    assert_eq!(r.rows.all(), [36, 37, 38, 39]);
    r.tools.pads.clear();
    r.refold();
    assert_eq!(r.rows.count(), 128);
    assert!((36. ..40.).contains(&r.middle), "{}", r.middle);
    // What is shown of the chosen notes lies in the view, folded or not.
    let mut r = roll(&[(0, 40, 240, 90), (240, 90, 240, 90)], 1);
    tap(&mut r, Act::Fold, 1);
    tap(&mut r, Act::Fold, 1);
    assert_eq!(r.rows.all(), [40, 90]);
    pick(&mut r, &[0, 1]);
    r.show_picked(GRID);
    let f = r.frame(GRID);
    for key in [40, 90] {
        let y = f.y(key) + f.row / 2.;
        assert!((GRID.y..GRID.y + GRID.h).contains(&y), "{key} at {y}");
    }
}
