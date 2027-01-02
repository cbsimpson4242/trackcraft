// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip launcher grid. Tracks run down, scenes run across, and the settings of
//! the focused slot or scene lie below. `Layout` is shared with the input side.
use super::*;
use crate::session::launcher::{sweeps::Rail, Cue, Release};
use crate::studio::launch::groups::{numbers, rows_of, Row};
use crate::studio::launch::{blocks, ways, Chip, Knob, Layout, Live, Now, Part};

#[path = "launcher/comp.rs"]
mod comp;
#[path = "launcher/groups.rs"]
mod groups;
#[path = "launcher/sweeps.rs"]
mod sweeps;

/// Colours a clip or scene may choose instead of its track's.
const PALETTE: [u32; 12] = [
    ORANGE, YELLOW, GREEN, LEAF, TEAL, SKY, BLUE, INDIGO, VIOLET, PINK, CORAL, GREY,
];
const REC: u32 = TAPE;

/// Key list, shown over the grid. Mirrors `grid_key`.
const KEYS: [roll::Line; 41] = [
    (
        &[
            "launcher.previous",
            "launcher.next",
            "launcher.previous-track",
            "launcher.next-track",
        ],
        "Move, up from track 1 to scenes",
    ),
    (&[], "A folder's scenes are for its tracks only"),
    (&["track.fold"], "Hide or show the folder's tracks"),
    (
        &["launcher.page-up", "launcher.page-down"],
        "By a page of tracks",
    ),
    (
        &["launcher.page-left", "launcher.page-right"],
        "By a page of scenes",
    ),
    (&["launcher.first", "launcher.last"], "First or last scene"),
    (
        &["launcher.previous-block", "launcher.next-block"],
        "Block of clips before or after",
    ),
    (
        &["launcher.next-setting", "launcher.previous-setting"],
        "Settings below",
    ),
    (&["launcher.leave"], "Back to the grid"),
    (&["launcher.launch"], "Launch, record, pin, or raise"),
    (&["launcher.scene"], "Launch the scene, or lower"),
    (
        &["launcher.second", "launcher.scene-second"],
        "Launch slot or scene the second way",
    ),
    (
        &["launcher.stop", "launcher.stop-all"],
        "Stop track, or all",
    ),
    (
        &["launcher.return", "launcher.return-all"],
        "Back to arrangement, all",
    ),
    (&["launcher.arm"], "Arm for recording"),
    (
        &["launcher.record", "launcher.record-take"],
        "Record all armed, or a take",
    ),
    (
        &["launcher.takes", "launcher.mark"],
        "Takes of the slot, mark one",
    ),
    (&["launcher.overdub"], "Overdub notes"),
    (&["transport.play"], "Start or end"),
    (
        &["launcher.copy", "launcher.cut", "launcher.paste"],
        "Copy, cut, paste",
    ),
    (&["launcher.duplicate"], "Duplicate"),
    (
        &["launcher.link", "launcher.unlink"],
        "Duplicate as linked, make unique",
    ),
    (&["launcher.edit"], "Notes or curves of the slot"),
    (&[], "Automation below makes a clip of curves"),
    (&["launcher.clear"], "Clear slot, remove scene"),
    (
        &[
            "launcher.carry-left",
            "launcher.carry-right",
            "launcher.carry-up",
            "launcher.carry-down",
        ],
        "Move slot or scene",
    ),
    (&["launcher.insert"], "Insert a scene here"),
    (&["launcher.append"], "Add a scene at the end"),
    (&["launcher.name"], "Name the clip or scene"),
    (
        &["launcher.color-next", "launcher.color-previous"],
        "Next or previous color",
    ),
    (&["launcher.rest"], "Deactivate the slot"),
    (&["launcher.comment"], "Comment on slot or scene"),
    (&["launcher.arrange"], "Slot to arrangement"),
    (&["launcher.pin"], "Arrangement clip to slot"),
    // The pointer has no keys, so these are always as written.
    (&[], "Drag moves a slot, with Ctrl it copies"),
    (&[], "Drag to the timeline writes it there"),
    (&[], "Right-click for settings, again to clear"),
    (&[], "The play mark launches when pressed"),
    (&[], "Alt+click launches the second way"),
    (&[], "Brackets stand around each block of clips"),
    (&[], "Shift changes lengths by whole bars"),
];

fn put(d: &mut Draw<'_>, part: Part, x: f32, y: f32, w: f32, h: f32) {
    d.hit(Action::Grid(part), x, y, w, h);
}
fn warm(v: &View<'_>, part: Part) -> f32 {
    // A held slot looks pressed until it is dragged away.
    let held = v.live.grab.is_some_and(|g| g.part == part && !g.moved);
    if held {
        1.
    } else {
        heat(v, Action::Grid(part))
    }
}
/// Clip that an empty slot on track `i` would pin.
fn pinnable(v: &View<'_>, i: usize) -> bool {
    let tracks = &v.session.tracks;
    i == v.selected && tracks.get(i).is_some_and(|t| v.clip < t.lane.clips.len())
}
/// One of the colours a clip can choose, from one up.
pub(super) fn swatch(n: u8) -> u32 {
    PALETTE[(n.max(1) as usize - 1) % PALETTE.len()]
}
fn hue_of(v: &View<'_>, choice: u8, track: usize) -> u32 {
    match choice {
        0 => hue(v, track),
        n => swatch(n),
    }
}
/// Slot length in bars under the tempo and meter where the clip was made.
fn bars_long(v: &View<'_>, frames: u64, from: u64) -> String {
    let s = v.session.section(from);
    let n = frames as f64 / s.bpm_at(from).beat() / s.measure();
    let n = (n * 100.).round() / 100.;
    if n < 0.01 {
        "<0.01".into()
    } else {
        n.to_string()
    }
}

/// The mark of a state. Every one has a shape of its own.
fn mark(d: &mut Draw<'_>, now: Now, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    let play = |d: &mut Draw<'_>, x: f32| {
        d.poly(&[(x - 3.5, y - 4.5), (x + 4.5, y), (x - 3.5, y + 4.5)], c)
    };
    match now {
        Now::Idle | Now::Playing => play(d, x),
        Now::Queued => {
            // A bar in front of the triangle: it waits for its line.
            d.rect(x - 6., y - 5., 2., 10., 0., c);
            play(d, x + 1.);
        }
        Now::Stopping => d.rect(x - 4., y - 4., 8., 8., 0., c),
        Now::Armed => d.arc(x, y, 4., 0., 360., 1.6, c),
        Now::Recording => d.circle(x, y, 4.5, c),
    }
}

pub(super) fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    let (s, live) = (v.session, v.live);
    if s.tracks.is_empty() {
        empty(d, w, y, h, "No clips to launch yet", START);
        return;
    }
    if live.help {
        let close = (
            Action::Grid(Part::Help),
            ["launcher.help", "launcher.leave"],
        );
        roll::key_list(
            d,
            v,
            "Keys for clips and scenes",
            &KEYS,
            close,
            (0., w, y, h),
        );
        return;
    }
    let scenes = s.scene_count();
    let under = comp::room(v, h);
    let area = (12., y + 6., w - 24., h - 10. - under);
    let lines = rows_of(s);
    let l = Layout::new(area, lines.len(), scenes);
    put(d, Part::Area, area.0, area.1, area.2, area.3);
    let left = live.left.min(scenes.saturating_sub(l.cols));
    let top = live.top.min(lines.len().saturating_sub(l.rows));
    let cols = left..(left + l.cols).min(scenes);
    let rows = top..(top + l.rows).min(lines.len());

    // The focused scene keeps one quiet column behind its key and slots.
    if cols.contains(&live.slot) {
        let x = l.col(live.slot - left);
        let foot = l.line(rows.len()) - l.y;
        d.rect(x, l.y - 2., l.cell, foot, 4., SCENE_COLUMN);
    }
    corner(d, v, &l, scenes);
    for j in cols.clone() {
        scene(d, v, j, l.col(j - left), l.y, l.cell - 3.);
    }
    for r in rows.clone() {
        let ry = l.line(r - top);
        let i = match lines[r] {
            Row::Track(i) => i,
            Row::Bus(id) => {
                sweeps::label(d, v, id, (l.x, ry, l.row - 3.));
                for j in cols.clone() {
                    let at = (l.col(j - left), ry, l.cell - 3., l.row - 3.);
                    bracket(d, v, (Rail::Bus(id).number(), j), at);
                    sweeps::slot(d, v, (id, j), at);
                }
                continue;
            }
            Row::Folder(k) => {
                let f = &s.folders[k];
                groups::label(d, v, f, k, (l.x, ry, l.row - 3.));
                for j in cols.clone() {
                    let at = (l.col(j - left), ry, l.cell - 3., l.row - 3.);
                    groups::scene(d, v, f, j, at);
                }
                continue;
            }
        };
        label(d, v, i, l.x, ry, l.row - 3.);
        let notes = score(&s.tracks[i], v.studio.note_look().tint);
        for j in cols.clone() {
            let at = (l.col(j - left), ry, l.cell - 3., l.row - 3.);
            bracket(d, v, (i, j), at);
            slot(d, v, (i, j), notes.as_ref(), at);
        }
    }
    bars_of(d, v, &l, (left, scenes), (top, lines.len()));
    chips(d, v, &l);
    if under > 0. {
        comp::draw(d, v, (12., y + h - under, w - 24., under - 4.));
    }
    ghost(d, v, w);
}

/// Scene count, stepping and the keys for every track at once.
fn corner(d: &mut Draw<'_>, v: &View<'_>, l: &Layout, scenes: usize) {
    let y = l.y;
    let mut x = l.x + Layout::LABEL - 6.;
    for (part, w) in [
        (Part::BackAll, 25.),
        (Part::StopAll, 25.),
        (Part::AddScene, 25.),
        (Part::Turn(l.cols as i32), 21.),
        (Part::Turn(-(l.cols as i32)), 21.),
    ] {
        x -= w + 2.;
        key(d, x, y, w, 23., false, RED, warm(v, part));
        let (cx, cy) = (x + w / 2., y + 11.5);
        match part {
            Part::BackAll => icon(d, Action::Previous, cx, cy, TEXT),
            Part::StopAll => d.rect(cx - 4., cy - 4., 8., 8., 0., TEXT),
            Part::AddScene => {
                let ((px, py), (ux, uy)) = ((d.px(cx), d.py(cy)), d.unit());
                d.rect(px - 4., py, 8. + ux, uy, 0., TEXT);
                d.rect(px, py - 4., ux, 8. + uy, 0., TEXT);
            }
            // Chevrons, so stepping does not look like returning.
            Part::Turn(n) => {
                let k = if n > 0 { 1. } else { -1. };
                let tip = cx + 2.5 * k;
                let back = cx - 2. * k;
                d.path(&[(back, cy - 4.), (tip, cy), (back, cy + 4.)], 1.6, TEXT);
            }
            _ => {}
        }
        put(d, part, x, y, w, 23.);
    }
    let text = format!("{} of {scenes}", v.live.slot + 1);
    let room = x - l.x - 6.;
    let text = [format!("Scene {text}"), text]
        .into_iter()
        .find(|t| d.measure_bold(t, 11.) <= room);
    if let Some(text) = text {
        d.bold(l.x + 2., y + 12., 11., &text, TEXT);
    }
}

fn scene(d: &mut Draw<'_>, v: &View<'_>, j: usize, x: f32, y: f32, w: f32) {
    let part = Part::Scene(j);
    let (s, live) = (v.session, v.live);
    let all = numbers(s, None);
    let filled = all.iter().any(|i| match Rail::numbered(*i) {
        Some(rail) => s.sweep(rail, j).is_some(),
        None => !s.slot_free(*i, j),
    });
    let sounds = all.iter().any(|i| live.state(*i, j) == Now::Playing);
    let waits = all.iter().any(|i| live.state(*i, j) == Now::Queued);
    let info = s.scene(j);
    let focus = live.whole() && live.slot == j && live.chip.is_none();
    key(d, x, y, w, 23., false, RED, warm(v, part));
    let ((sx, sy, sw, sh), (ux, uy)) = (d.snap(x, y, w, 23.), d.unit());
    if info.color > 0 {
        d.rect(
            sx + ux,
            sy + sh - 3. * uy,
            sw - 2. * ux,
            3. * uy,
            0.,
            hue_of(v, info.color, 0),
        );
    }
    if focus {
        outline(d, (sx, sy, sw, sh), TEXT);
    }
    let ink = match (sounds, filled) {
        (true, _) => HOT,
        (_, true) => TEXT,
        _ => DIM,
    };
    let cy = y + 11.5;
    // An empty scene keeps its number but offers nothing to launch.
    if waits {
        mark(d, Now::Queued, x + 11., cy, ink);
    } else if sounds {
        // Bars of a level meter: something in this scene is heard.
        for (k, tall) in [5., 9., 6.].into_iter().enumerate() {
            d.rect(x + 7. + k as f32 * 3., cy + 4. - tall, 2., tall, 0., ink);
        }
    } else if filled {
        mark(d, Now::Idle, x + 11., cy, ink);
    }
    let number = (j + 1).to_string();
    let nx = x + 20.;
    d.bold(nx, cy, 11., &number, ink);
    let room = w - 26. - d.measure_bold(&number, 11.) - 6.;
    if !info.name.is_empty() && room > 12. {
        let name = fit(d, &info.name, 10., room);
        d.text(nx + d.measure_bold(&number, 11.) + 5., cy, 10., &name, ink);
    }
    comment::corner(
        d,
        &info.comment,
        sx + sw - ux,
        sy + uy,
        mix(FAINT, ink, 0.6),
    );
    put(d, part, x, y, w, 23.);
}
/// Two physical rules thick, inside the given bounds.
fn outline(d: &mut Draw<'_>, (x, y, w, h): (f32, f32, f32, f32), c: u32) {
    let (ux, uy) = d.unit();
    let (bx, by) = (2. * ux, 2. * uy);
    d.rect(x, y, w, by, 0., c);
    d.rect(x, y + h - by, w, by, 0., c);
    d.rect(x, y, bx, h, 0., c);
    d.rect(x + w - bx, y, bx, h, 0., c);
}

fn label(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, y: f32, h: f32) {
    let t = &v.session.tracks[i];
    let live = v.live;
    let on = i == v.selected && live.folder.is_none() && live.bus.is_none();
    let (part, c) = (Part::Label(i), hue(v, i));
    let step = groups::nest(d, v, t.lane.folder, x, y, h);
    let (x, w) = (x + step, Layout::LABEL - 6. - step);
    let base = if on { mix(RAISED, c, 0.16) } else { PANEL };
    let face = mix(base, LIFT, warm(v, part) * 0.1);
    d.bezel(x, y, w, h, 3., if on { c } else { EDGE }, face);
    d.rect(x + 1., y + 1., if on { 6. } else { 4. }, h - 2., 0., c);
    put(d, part, x, y, w, h);
    let cy = y + h / 2.;
    let mut kx = x + w - 3.;
    let owned = live.holds(i);
    let waits = live.waits(i);
    for (part, enabled) in [
        (Part::Back(i), owned),
        (Part::Stop(i), owned || waits),
        (Part::Arm(i), true),
    ] {
        kx -= 22.;
        let kh = (h - 5.).min(24.);
        let ky = cy - kh / 2.;
        let armed = matches!(part, Part::Arm(_)) && live.armed(i);
        if enabled {
            key(d, kx, ky, 20., kh, false, RED, warm(v, part));
            put(d, part, kx, ky, 20., kh);
        }
        let ink = match (enabled, armed) {
            (_, true) => REC,
            (true, _) => MID,
            _ => OFF_ICON,
        };
        let kx = kx + 10.;
        match part {
            Part::Back(_) => icon(d, Action::Previous, kx, cy, ink),
            Part::Stop(_) => d.rect(kx - 3.5, cy - 3.5, 7., 7., 0., ink),
            // A ring is ready to be armed. A full dot is.
            _ if armed => d.circle(kx, cy, 4.5, ink),
            _ => d.arc(kx, cy, 3.8, 0., 360., 1.4, ink),
        }
    }
    let room = kx - x - 18.;
    let off = t.lane.rest.track;
    let ink = if audible(v, t) && !off { TEXT } else { DIM };
    let name = if on { fit_bold } else { fit }(d, &t.lane.name, 11., room);
    // Names what the track follows, so a colour is never the only signal.
    let row = Rail::Track(i).number();
    let heard = if live.sounding(i).is_some() { i } else { row };
    let state = match live.sounding(heard) {
        Some(j) => match live.count(heard).and_then(|c| Some((c.round, c.of?))) {
            Some((round, of)) => format!("Scene {}, {round} of {of}", j + 1),
            None => format!("Scene {}", j + 1),
        },
        None if owned => "Stopped".into(),
        None => "Arrangement".into(),
    };
    let two = h >= 34.;
    let ny = if two { cy - 7. } else { cy };
    let long = if on {
        d.bold(x + 13., ny, 11., &name, ink);
        d.measure_bold(&name, 11.)
    } else {
        d.text(x + 13., ny, 11., &name, ink);
        d.measure(&name, 11.)
    };
    if off {
        rows::struck(d, x + 13., ny, long);
    }
    if two {
        let ink = if live.sounding(heard).is_some() {
            HOT
        } else {
            DIM
        };
        let state = fit(d, &state, 9., room);
        d.text(x + 13., cy + 8., 9., &state, ink);
    }
}

/// Brackets in the gaps around a block of clips, and a bridge between those in
/// it, so that one sees where the actions after a clip lead.
fn bracket(d: &mut Draw<'_>, v: &View<'_>, (row, j): (usize, usize), at: (f32, f32, f32, f32)) {
    let Some(b) = blocks::block(v.session, row, j) else { return };
    let (x, y, w, h) = d.snap(at.0, at.1, at.2, at.3);
    let (ux, uy) = d.unit();
    let arm = 4. * uy;
    if b.first == j {
        d.rect(x - 2. * ux, y, ux, h, 0., KEY_EDGE);
        for y in [y - uy, y + h] {
            d.rect(x - 2. * ux, y, arm, uy, 0., KEY_EDGE);
        }
    }
    if b.last == j {
        d.rect(x + w + ux, y, ux, h, 0., KEY_EDGE);
        for y in [y - uy, y + h] {
            d.rect(x + w + 2. * ux - arm, y, arm, uy, 0., KEY_EDGE);
        }
    } else {
        let (to, _, _, _) = d.snap(at.0 + at.2 + 3., at.1, at.2, at.3);
        let cy = d.py(at.1 + at.3 / 2.);
        d.rect(x + w, cy - uy, to - x - w, 2. * uy, 0., KEY_EDGE);
    }
}
/// How a clip was launched that plays or waits, in signs: 2 for the second way,
/// and what letting go of it does. Returns the room that it takes. While it is
/// held that comes before its name, which is there again afterwards.
fn signs(d: &mut Draw<'_>, how: Option<ways::How>, l: f32, r: f32, y: f32, c: u32) -> f32 {
    let Some(how) = how else { return 0. };
    let mut x = r;
    if let Some(what) = how.release {
        let word = match (how.gone, what) {
            (true, _) => "let go",
            (_, Release::Stop) => "stops",
            (_, Release::Back) => "back",
            (_, Release::Next) => "next",
            (_, Release::Nothing) => "",
        };
        let room = d.measure(word, 9.) + 4.;
        if !word.is_empty() && x - l >= room - 4. {
            d.right(x, y, 9., word, c);
            x -= room;
        }
    }
    let least = if how.release.is_some() { 11. } else { 30. };
    if how.second && x - l > least {
        // A figure in a frame is no number of a round.
        let (fx, fy, fw, fh) = d.snap(x - 10., y - 5.5, 10., 11.);
        frame_of(d, (fx, fy, fw, fh), c);
        d.bold(x - 7.8, y, 8., "2", c);
        x -= 14.;
    }
    r - x
}
/// Whether there is no room left for the name of a clip that is held.
fn taken_up(how: Option<ways::How>, room: f32) -> bool {
    how.is_some_and(|h| h.release.is_some()) && room < 36.
}
fn frame_of(d: &mut Draw<'_>, (x, y, w, h): (f32, f32, f32, f32), c: u32) {
    let (ux, uy) = d.unit();
    d.rect(x, y, w, uy, 0., c);
    d.rect(x, y + h - uy, w, uy, 0., c);
    d.rect(x, y, ux, h, 0., c);
    d.rect(x + w - ux, y, ux, h, 0., c);
}

fn slot(
    d: &mut Draw<'_>,
    v: &View<'_>,
    (i, j): (usize, usize),
    score: Option<&Score<'_>>,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let (t, live) = (&v.session.tracks[i], v.live);
    let part = Part::Cell(i, j);
    let hot = warm(v, part).max(warm(v, Part::Play(i, j)));
    let bounds = d.snap(x, y, w, h);
    let (sx, sy, sw, sh) = bounds;
    let (ux, uy) = d.unit();
    let focus = i == v.selected && j == live.slot && !live.head;
    let now = live.state(i, j);
    let cy = y + h / 2.;
    put(d, part, x, y, w, h);
    // Where a dragged slot would land.
    let landing = live
        .grab
        .is_some_and(|g| g.moved && matches!(g.part, Part::Cell(..) | Part::Rail(..)))
        && matches!(v.hover, Some(Action::Grid(Part::Cell(k, l) | Part::Play(k, l))) if (k, l) == (i, j));
    let ring = |d: &mut Draw<'_>| {
        if focus && live.chip.is_none() || landing {
            outline(d, bounds, TEXT);
            if matches!(now, Now::Playing | Now::Stopping) {
                // On a bright clip that plays, a dark line beside it shows it.
                let (bx, by) = (2. * ux, 2. * uy);
                outline(d, (sx + bx, sy + by, sw - 2. * bx, sh - 2. * by), INK);
            }
        } else if focus {
            // The settings have the keys. Mark what they belong to.
            corners(d, bounds, FAINT);
        }
    };
    let frame = |d: &mut Draw<'_>, rim: u32, face: u32| {
        d.rect(sx, sy, sw, sh, 3., rim);
        d.rect(sx + ux, sy + uy, sw - 2. * ux, sh - 2. * uy, 2., face);
    };
    if matches!(now, Now::Armed | Now::Recording) {
        let going = now == Now::Recording;
        frame(d, REC, mix(WELL, REC, if going { 0.3 } else { 0.1 }));
        mark(d, now, x + 11., cy, REC);
        let long = bars_long(v, live.recorded(), live.now);
        let texts = if let Some((c, part)) = live.taken(i, j) {
            // Which round it is in, over a rail that shows how far.
            let (l, r) = (sx + 4., sx + sw - 4.);
            let rail = d.py(y + h - 4.);
            d.rect(l, rail, r - l, 2., 0., mix(WELL, REC, 0.5));
            d.rect(l, rail, (d.px(l + (r - l) * part as f32) - l).max(0.), 2., 0., TEXT);
            match c.of {
                Some(of) => [
                    format!("Rec round {} of {of}", c.round),
                    format!("Rec {}/{of}", c.round),
                ],
                None => [format!("Rec round {}", c.round), format!("Rec {}", c.round)],
            }
        } else if going {
            [format!("Rec {long} bars"), format!("Rec {long}")]
        } else {
            match live.told(i, j) {
                Some([long, short]) => [format!("Rec {long}"), format!("Rec {short}")],
                None => ["Rec soon".into(), "Soon".into()],
            }
        };
        say(d, &texts, x + 21., cy, w - 26., TEXT);
        ring(d);
        return;
    }
    let rail = Rail::Track(i);
    if let Some(sweep) = v.session.sweep(rail, j) {
        let parts = (part, Some(Part::Play(i, j)));
        sweeps::cell(d, v, (rail, j), sweep, parts, (x, y, w, h));
        ring(d);
        return;
    }
    let Some(c) = t.lane.launched(j) else {
        let (pin, armed) = (pinnable(v, i), live.armed(i));
        let lift = if pin || armed { hot * 0.3 } else { hot * 0.1 };
        frame(d, RULE, mix(WELL, FAINT, lift));
        let ink = if hot > 0. { TEXT } else { FAINT };
        if armed {
            mark(
                d,
                Now::Armed,
                x + w / 2.,
                cy,
                mix(WELL, REC, 0.45 + hot * 0.5),
            );
        } else if pin {
            let (px, py) = (d.px(x + w / 2.), d.py(cy));
            d.rect(px - 4., py, 8. + ux, uy, 0., ink);
            d.rect(px, py - 4., ux, 8. + uy, 0., ink);
        }
        ring(d);
        return;
    };
    let score = score.filter(|_| t.keys(&c));
    let cue = c.cue();
    let base = hue_of(v, cue.color, i);
    let off = c.off || t.lane.rest.track;
    let hue = if audible(v, t) && !c.silent && !off {
        base
    } else {
        mix(base, ASH, 0.72)
    };
    let hue = if off { mix(hue, WELL, 0.45) } else { hue };
    let lit = matches!(now, Now::Playing | Now::Stopping);
    let face = if lit {
        mix(hue, LIFT, hot * 0.2)
    } else {
        mix(WELL, hue, 0.24 + hot * 0.16)
    };
    frame(d, mix(INK, hue, if lit { 1. } else { 0.6 }), face);
    let ink = match (lit, off) {
        (true, _) => ink_on(face),
        (_, true) => DIM,
        _ => TEXT,
    };
    comment::corner(d, &c.comment, sx + sw - ux, sy + uy, mix(face, ink, 0.8));
    // The play mark is a target of its own: it launches when pressed.
    let zone = 20f32.min(w * 0.4);
    if warm(v, Part::Play(i, j)) > 0. {
        d.rect(
            sx + ux,
            sy + uy,
            zone - ux,
            sh - 2. * uy,
            2.,
            mix(face, LIFT, 0.16),
        );
    }
    put(d, Part::Play(i, j), x, y, zone, h);
    mark(d, now, x + 10., cy, ink);

    let (l, r) = (x + zone + 1., x + w - 5.);
    let tall = h >= 24.;
    let (wy, wh) = if tall {
        (y + 14., h - 19.5)
    } else {
        (y + 4., h - 9.)
    };
    let axis = Axis {
        x: l,
        w: (r - l).max(1.),
        start: c.start as f64,
        span: c.len.max(1) as f64,
    };
    let wave = mix(
        face,
        if lit { ink } else { hue },
        if lit { 0.45 } else { 0.7 },
    );
    match score.filter(|_| c.notes.is_some()) {
        Some(score) => clips::small(d, &axis, &c, score, (l, r, wy, wh), wave),
        None => waveform(d, &axis, t, &c, (l, r), wy, wh, wave, true),
    }

    // The way round the clip: a rail with its loop, and the current place.
    let rail = y + h - 4.;
    let at = |p: u64| axis.at((c.start + p) as f64);
    let (a, b) = c.loop_range();
    d.rect(l, rail, r - l, 2., 0., mix(face, INK, 0.45));
    if cue.looped && (a, b) != (0, c.len) {
        d.rect(at(a), rail, at(b) - at(a), 2., 0., mix(face, ink, 0.55));
    }
    if live.sounding(i) == Some(j) {
        if let Some(pos) = live.progress(i) {
            let from = if cue.looped && pos >= a { a } else { 0 };
            d.rect(at(from), rail, at(pos) - at(from), 2., 0., ink);
            let px = d.px(at(pos)).min(r - ux);
            d.rect(px, y + 3., ux, h - 5., 0., ink);
        }
    }
    if tall {
        // How far it is stands at the end of the line, where it never moves
        // whatever is written before it.
        let r = r - turn(d, live.told(i, j), l, r, y + 8.5, ink);
        let how = live.how(i, j);
        let r = r - signs(d, how, l, r, y + 8.5, ink);
        let n = bars_long(v, c.len, c.start);
        let word = match now {
            Now::Queued => "Queued",
            Now::Stopping => "Stopping",
            _ if c.off => "Inactive",
            _ => "",
        };
        let texts = if !word.is_empty() {
            [word.into(), word[..4].into()]
        } else if !cue.name.is_empty() {
            [cue.name.clone(), cue.name.clone()]
        } else {
            [format!("{n} bar{}", if n == "1" { "" } else { "s" }), n]
        };
        if !taken_up(how, r - l) {
            let own = if c.linked() {
                clips::link(d, l, y + 8.5, 9., ink, face)
            } else {
                0.
            };
            let kinds = c.curve_signs();
            let own = match !kinds.is_empty() && r - l - own > 40. {
                true => {
                    d.text(l + own, y + 8.5, 10., &kinds, ink);
                    own + d.measure(&kinds, 10.) + 4.
                }
                false => own,
            };
            say(d, &texts, l + own, y + 8.5, r - l - own, ink);
        }
    }
    ring(d);
}
/// Which round a clip is in or when it begins, right-aligned. Returns the room
/// that this takes from whatever else is on the line.
fn turn(
    d: &mut Draw<'_>,
    texts: Option<[String; 2]>,
    l: f32,
    r: f32,
    y: f32,
    c: u32,
) -> f32 {
    let Some(texts) = texts else { return 0. };
    // Some of the name has to stay readable beside a longer text.
    let most = [(r - l) * 0.62, r - l];
    let all = texts.iter().zip(most);
    let found = all
        .map(|(t, most)| (t, d.measure_bold(t, 9.), most))
        .find(|(_, w, most)| w <= most);
    let Some((text, w, _)) = found else { return 0. };
    d.bold(r - w, y, 9., text, c);
    w + 5.
}
/// The longest text that fits, or the last one shortened.
fn say(d: &mut Draw<'_>, texts: &[String], x: f32, y: f32, room: f32, c: u32) {
    let whole = texts.iter().find(|t| d.measure(t, 9.) <= room).cloned();
    let text = whole.unwrap_or_else(|| fit(d, &texts[texts.len() - 1], 9., room));
    d.text(x, y, 9., &text, c);
}

/// Scroll bars, only where something is out of view.
fn bars_of(
    d: &mut Draw<'_>,
    v: &View<'_>,
    l: &Layout,
    (left, scenes): (usize, usize),
    (top, tracks): (usize, usize),
) {
    let thumb = |at: usize, shown: usize, all: usize| {
        let all = all.max(1) as f32;
        (at as f32 / all, ((at + shown) as f32 / all).min(1.))
    };
    let (gw, foot) = (l.cols as f32 * l.cell - 3., l.y + l.h - Layout::CHIPS - 9.);
    let shade = |part| mix(FAINT, TEXT, warm(v, part) * 0.7);
    if scenes > l.cols {
        let (p, q) = thumb(left, l.cols, scenes);
        let x = l.col(0);
        d.rect(x, foot, gw, 7., 3., WELL);
        let w = ((q - p) * gw).max(18.);
        let at = (x + p * gw).min(x + gw - w);
        d.rect(at, foot + 1., w, 5., 2., shade(Part::Across));
        put(d, Part::Across, x, foot - 1., gw, 9.);
    }
    if tracks > l.rows {
        let (p, q) = thumb(top, l.rows, tracks);
        let (x, y) = (l.col(l.cols) + 1., l.line(0));
        let h = l.rows as f32 * l.row - 3.;
        d.rect(x, y, 7., h, 3., WELL);
        let tall = ((q - p) * h).max(18.);
        let at = (y + p * h).min(y + h - tall);
        d.rect(x + 1., at, 5., tall, 2., shade(Part::Down));
        put(d, Part::Down, x - 1., y, 9., h);
    }
}

/// How wide the settings of the project are in a row that has `each` for every
/// one of them. One that needs more gets it from those that need less, by what
/// they can say and not by what they say now: a click never moves them.
fn widths(d: &Draw<'_>, chips: &[Chip], each: f32) -> Vec<f32> {
    let need = |c: &Chip| {
        let said = c.sayings().into_iter().map(|t| d.measure(&t, 10.));
        said.fold(d.measure(c.label, 9.), f32::max).ceil() + 17.
    };
    let needs: Vec<f32> = chips.iter().map(need).collect();
    let over: f32 = needs.iter().map(|n| (n - each).max(0.)).sum();
    let spare: f32 = needs.iter().map(|n| (each - n).max(0.)).sum();
    if over == 0. || spare == 0. {
        return vec![each; chips.len()];
    }
    let (give, take) = ((over / spare).min(1.), (spare / over).min(1.));
    let fit = |n: &f32| match *n > each {
        true => each + (n - each) * take,
        false => each - (each - n) * give,
    };
    needs.iter().map(fit).collect()
}

/// Settings of the focused slot or scene, then the project's own.
fn chips(d: &mut Draw<'_>, v: &View<'_>, l: &Layout) {
    let chips = &v.live.chips;
    let y = l.y + l.h - Layout::CHIPS + 2.;
    let h = Layout::CHIPS - 4.;
    let global = chips.iter().filter(|c| c.global).count();
    let own = chips.len() - global;
    // The project's settings keep one place, whatever has the focus.
    let gap = 10.;
    let w = ((l.w - gap) / 16.).min(110.);
    let right = l.x + l.w - global as f32 * w;
    let room = right - gap - l.x;
    let columns = Layout::columns(room, v.live.head);
    let (shown, more) = Layout::leaf(own, columns, v.live.chip, v.live.leaf);
    let each = (room / columns as f32).min(110.);
    if let Some([now, pages]) = more {
        let part = Part::More((now + 1) % pages);
        let w = each - 3.;
        let x = l.x + (columns - 1) as f32 * each;
        d.bezel(x, y, w, h, 3., EDGE, mix(CHIP, LIFT, warm(v, part) * 0.12));
        d.text(x + 8., y + 10., 9., "More", DIM);
        d.text(
            x + 8.,
            y + 23.,
            10.,
            &format!("{} of {pages}", now + 1),
            TEXT,
        );
        put(d, part, x, y, w, h);
    }
    let ours = widths(d, &chips[own..], w);
    let mut ours_x = right;
    for (k, c) in chips.iter().enumerate() {
        if !c.global && !shown.contains(&k) {
            continue;
        }
        let (x, w) = if c.global {
            let w = ours[k - own];
            ours_x += w;
            (ours_x - w, w)
        } else {
            (l.x + (k - shown.start) as f32 * each, each)
        };
        let part = Part::Chip(k);
        let w = w - 3.;
        if v.live.chip == Some(k) {
            d.rect(x - 2., y - 2., w + 4., h + 4., 5., TEXT);
            d.rect(x - 1., y - 1., w + 2., h + 2., 4., INK);
        }
        let hot = warm(v, part);
        let face = if c.on { CHIP_LIT } else { CHIP };
        let face = mix(face, LIFT, hot * 0.12);
        d.bezel(x, y, w, h, 3., if c.on { CHIP_RIM } else { EDGE }, face);
        if c.on {
            // Shape as well as colour marks a setting in use.
            d.rect(x + 3., y + 5., 2., h - 10., 0., HOT);
        }
        let room = w - 13.;
        let label = fit(d, c.label, 9., room);
        d.text(x + 8., y + 10., 9., &label, DIM);
        let (value, size) = snug(d, &c.value, 10., room);
        let ink = if c.on { HOT } else { TEXT };
        d.text(x + 8., y + 23., size, &value, ink);
        if let Knob::Color | Knob::SceneColor = c.knob {
            let i = v.selected;
            let slot = v.live.slot;
            let live = v.live;
            let folder = live.folder.and_then(|id| v.session.folder(id));
            let rail = match (live.head, live.bus.or(folder.map(|f| f.bus))) {
                (false, _) => Some(Rail::Track(i)),
                (true, bus) => bus.map(Rail::Bus),
            };
            let sweep = rail.and_then(|r| Some((r, v.session.sweep(r, slot)?)));
            let lane = &v.session.tracks[i].lane;
            let own = || lane.slot(slot).map_or(0, |c| c.cue().color);
            let scene = v.session.scene(slot).color;
            let c = match sweep {
                Some((rail, x)) => Some(sweeps::hue_in(v, rail, x)),
                None if live.head => (scene > 0).then(|| hue_of(v, scene, i)),
                None => Some(hue_of(v, own(), i)),
            };
            if let Some(c) = c {
                d.rect(x + w - 15., y + 17., 9., 9., 2., c);
            }
        }
        put(d, part, x, y, w, h);
    }
}

/// What is being dragged, next to the pointer.
fn ghost(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    let Some(g) = v.live.grab.filter(|g| g.moved) else {
        return;
    };
    let (text, hue) = match g.part {
        Part::Cell(i, j) => {
            let Some(t) = v.session.tracks.get(i) else {
                return;
            };
            if let Some(x) = v.session.sweep(Rail::Track(i), j) {
                let name = named(&x.cue().name, &t.lane.name, j);
                return carry(d, g.at, &name, sweeps::hue_in(v, Rail::Track(i), x), w);
            }
            let Some(c) = t.lane.slot(j) else { return };
            let name = named(&c.cue().name, &t.lane.name, j);
            (name, hue_of(v, c.cue().color, i))
        }
        Part::Rail(id, j) => {
            let rail = Rail::Bus(id);
            let Some(x) = v.session.sweep(rail, j) else {
                return;
            };
            let bus = v.session.routing.bus(id).map_or("", |b| &b.name);
            (named(&x.cue().name, bus, j), sweeps::hue_in(v, rail, x))
        }
        Part::Scene(j) => (format!("Scene {}", j + 1), FAINT),
        Part::Group(id, j) => {
            let f = v.session.folder(id);
            let name = f.map_or("", |f| f.name.as_str());
            (format!("{name}, scene {}", j + 1), FAINT)
        }
        _ => return,
    };
    carry(d, g.at, &text, hue, w);
}
fn named(own: &str, row: &str, j: usize) -> String {
    match own.is_empty() {
        true => format!("{row} {}", j + 1),
        false => own.into(),
    }
}
fn carry(d: &mut Draw<'_>, at: (f32, f32), text: &str, hue: u32, w: f32) {
    let text = fit(d, text, 11., 160.);
    let tw = d.measure(&text, 11.) + 22.;
    let x = (at.0 + 12.).min(w - tw - 4.);
    let y = at.1 + 10.;
    d.bezel(x, y, tw, 22., 4., TEXT, WELL);
    d.rect(x + 5., y + 5., 4., 12., 1., hue);
    d.text(x + 14., y + 11., 11., &text, TEXT);
}

/// What a right click on a full slot does. The settings of the chosen one are
/// on show already.
fn secondary(v: &View<'_>, rail: Rail, j: usize) -> &'static str {
    let live = v.live;
    let on = match rail {
        Rail::Track(i) => !live.head && v.selected == i,
        Rail::Bus(id) => live.bus == Some(id),
    };
    match on && live.slot == j && live.chip.is_none() {
        true => "right-click to clear",
        false => "right-click for settings",
    }
}
/// What letting go of a slot will do, and its place in its block.
fn hold(v: &View<'_>, cue: &Cue, row: usize, j: usize) -> Option<String> {
    let manner = v.session.manner(cue, false);
    let what = match (manner.held() && !manner.gate, manner.release) {
        (true, Release::Stop) => "letting go stops it, ",
        (true, Release::Back) => "letting go brings back what played, ",
        (true, Release::Next) => "letting go goes on to the next action, ",
        _ => "",
    };
    let block = blocks::block(v.session, row, j).and_then(|b| b.told(j));
    let block = block.map_or(String::new(), |b| format!("{b}, "));
    (!what.is_empty() || !block.is_empty()).then(|| match what {
        "" => format!("{block}drag to move, "),
        what => format!("{what}{block}"),
    })
}
/// Status line text for one part of the grid: what it does right now.
pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let (s, live) = (v.session, v.live);
    let slot = |i: usize, j: usize| {
        let Some(t) = s.tracks.get(i) else {
            return String::new();
        };
        if let Some(x) = s.sweep(Rail::Track(i), j) {
            let does = sweeps::told(v, (Rail::Track(i), j), x);
            return format!("Scene {}, {}: {does}", j + 1, t.lane.name);
        }
        let does = match (live.state(i, j), t.lane.slot(j)) {
            (Now::Armed, _) => match live.told_fully(i, j) {
                Some(turn) => format!("{turn}, click to cancel"),
                None => "waits for its first bar, click to cancel".into(),
            },
            (Now::Recording, _) => "recording, click to end and loop it".into(),
            (now, Some(c)) => {
                let mode = match c.cue().mode {
                    crate::session::launcher::Mode::Trigger => "click to launch",
                    crate::session::launcher::Mode::Gate => "hold to play",
                    crate::session::launcher::Mode::Toggle => "click to start or stop",
                };
                let is = match now {
                    Now::Idle => String::new(),
                    now => format!("{now:?}, ").to_lowercase(),
                };
                let is = match live.told_fully(i, j) {
                    Some(turn) => format!("{is}{turn}, "),
                    None => is,
                };
                let more = secondary(v, Rail::Track(i), j);
                let more = match hold(v, c.cue(), i, j) {
                    Some(hold) => format!("{hold}{more}"),
                    None => format!("drag to move, {more}"),
                };
                format!("{is}{mode}, {more}")
            }
            (_, None) if live.armed(i) => "click to record".into(),
            (_, None) if pinnable(v, i) => "click to pin the selected clip".into(),
            _ => "empty, select a clip on this track to pin it".into(),
        };
        format!("Scene {}, {}: {does}", j + 1, t.lane.name)
    };
    match part {
        Part::Cell(i, j) | Part::Play(i, j) => slot(i, j),
        Part::Scene(j) => format!("Launch scene {} on every track, drag to move it", j + 1),
        Part::Group(..)
        | Part::GroupLabel(_)
        | Part::GroupFold(_)
        | Part::GroupStop(_)
        | Part::GroupBack(_) => groups::describe(v, part),
        Part::Rail(..) | Part::RailLabel(_) | Part::RailStop(_) | Part::RailBack(_) => {
            sweeps::describe(v, part)
        }
        Part::Label(_) => "Select this track".into(),
        Part::Arm(_) => "Arm this track to record into empty slots".into(),
        Part::Stop(_) => "Stop the launched clip on this track".into(),
        Part::Back(_) => "Return this track to the arrangement".into(),
        Part::StopAll => "Stop every launched clip".into(),
        Part::BackAll => "Return every track to the arrangement".into(),
        Part::AddScene => "Add a scene at the end".into(),
        Part::More(_) => "More settings. Tab goes through all of them".into(),
        Part::Turn(_) => "Scroll through the scenes".into(),
        Part::Across | Part::Down => "Drag to scroll".into(),
        Part::Comp(p) => takes::describe(p).into(),
        Part::Lanes => "The takes of the chosen slot".into(),
        Part::Help => "Close this list".into(),
        Part::Area => String::new(),
        Part::Chip(k) => live.chips.get(k).map_or(String::new(), |c| {
            format!("{}: {}. {}", c.label, c.value, about(c.knob, live))
        }),
    }
}
fn about(knob: Knob, live: &Live) -> &'static str {
    match knob {
        Knob::Which => "Which of the takes in this slot plays",
        Knob::Length => "How much of the source this slot holds",
        Knob::Quantum => ways::about(ways::AT),
        Knob::Way(_) => ways::about(knob),
        Knob::Mode => "Trigger starts, Gate plays while held, Toggle starts and stops",
        Knob::Loop => "Repeat the clip, or play it once",
        Knob::LoopFrom => "Start of the loop, Shift for whole bars",
        Knob::LoopFor => "Length of the loop, Shift for whole bars",
        Knob::Entry => "Where a launch starts to play, Shift for whole bars",
        Knob::Legato => "Go on from the position of the clip it replaces",
        Knob::Then => "What follows after its plays, within its block of full slots",
        Knob::Plays => "How often it plays before that, if no time is set",
        Knob::Bars => "Bars before that, in place of plays",
        Knob::Beats => "Beats before that, on top of the bars",
        Knob::Chance => "How often that happens. Otherwise the second action does",
        Knob::Second => "What happens when the first action does not",
        Knob::SceneThen => "What follows this scene. Empty scenes are passed over",
        Knob::SceneBars => "How many bars the scene plays before that, Shift for four",
        Knob::Seed => "Another number draws another order of random actions",
        Knob::Name | Knob::SceneName => "Click to type a name",
        Knob::Color | Knob::SceneColor => "Next or previous color",
        Knob::SceneAdd => "Insert an empty scene here",
        Knob::SceneCopy => "Duplicate this scene",
        Knob::SceneRemove => "Remove this scene and its slots",
        Knob::PinClip => "Copy the selected arrangement clip here",
        Knob::Take => "Record into this slot from the next launch point",
        Knob::Global => "Where launches wait for, unless a clip says otherwise",
        Knob::TakeBars => "Length of a recording. An open end stops on the next launch",
        Knob::Rounds => "How often a recording goes round. Every round is kept as a take",
        Knob::Keeps => "The last round plays on, or the one with the most marks",
        Knob::Mark if live.taping() => "How good this round is. Right after a round, how good that was",
        Knob::Mark => "How good the take is that plays in this slot",
        Knob::Comp => "Show the takes of this slot below the grid, to make a comp of them",
        Knob::Overdub if live.overdubbing() => "Notes you play join the clip",
        Knob::Overdub => "Add notes to a playing note clip",
        Knob::Edits => "When edits of a clip that plays from a slot are heard",
        Knob::Again => "Start the clip that plays here again. A right click does not wait",
        Knob::Ending => "Where the settings stand once the clip is over or stopped",
        Knob::Pattern => "Choose what this slot plays among all patterns of the project",
        Knob::Equal => "Link this clip with all of its track that are equal note for note",
        Knob::Curves => "Show the automation curves of this clip",
        Knob::Automate => "Put a clip of automation curves into this slot",
        Knob::Alone => "Launch only the automation of the folder, without its tracks",
        Knob::TrackThen => "What clips of this track do at their end, unless they say it themselves",
        Knob::Pads => "The keys 36 to 51 of a MIDI input launch the scenes",
        Knob::Clock => "Follow the clock of a MIDI input. A right click sends the clock instead",
        Knob::Print => "Write the performance into the arrangement when it stops",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{commands, keymap::Keymap};
    #[test]
    fn the_key_list_names_real_actions_and_leaves_none_out() {
        let map = Keymap::default();
        for (ids, label) in KEYS.iter().filter(|k| !k.0.is_empty()) {
            assert!(ids.iter().all(|id| !map.label(id).is_empty()), "{label}");
        }
        for (i, c) in commands::registry().list.iter().enumerate() {
            let here = c.context == commands::Context::Launcher;
            let shown = KEYS.iter().any(|k| k.0.contains(&c.id.as_ref()));
            // Settings have no keys of their own, and the list needs no line.
            let minor = map.keys(i).is_empty() || c.id == "launcher.help";
            assert!(!here || shown || minor, "{}", c.id);
        }
    }
}
