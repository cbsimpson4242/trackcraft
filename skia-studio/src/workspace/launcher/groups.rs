// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of folders in the launcher: the name with what its tracks do, and a
//! key for every scene that is for these tracks alone.
use super::*;
use crate::session::folders::Folder;
use std::ops::Range;

/// How far the names in a folder are moved in.
const STEP_IN: f32 = 7.;
/// The widest mark of a clip.
const DOT: f32 = 9.;

/// Bands of the folders around a row. Returns the room they take.
pub(super) fn nest(d: &mut Draw<'_>, v: &View<'_>, inside: u16, x: f32, y: f32, h: f32) -> f32 {
    let path = v.session.folder_path(inside);
    let shown = path.len().min(6);
    for (n, id) in path.iter().take(shown).enumerate() {
        let k = v.session.folders.iter().position(|f| f.id == *id);
        let c = mix(INK, rows::folder_hue(v, k.unwrap_or(0)), 0.55);
        let (x, y, w, h) = d.snap(x + n as f32 * STEP_IN, y, STEP_IN - 2., h);
        d.rect(x, y, w, h, 0., c);
    }
    shown as f32 * STEP_IN
}
/// What the tracks of a folder do, in words.
fn doing(v: &View<'_>, tracks: Range<usize>, row: usize) -> (String, bool) {
    let live = v.live;
    let all = tracks.len();
    let sounds = |i: &usize| live.sounding(*i).is_some();
    let playing = tracks.clone().filter(sounds).count();
    let owned = tracks.clone().any(|i| live.holds(i)) || live.owns(row);
    let waits = tracks.clone().any(|i| live.waits(i)) || live.queued(row);
    if playing == 0 && sounds(&row) {
        return ("Automation".into(), true);
    }
    match (all, playing) {
        (0, _) => ("Empty".into(), false),
        (_, 0) if waits => ("Starting".into(), false),
        (_, 0) if owned => ("Stopped".into(), false),
        (_, 0) => ("Arrangement".into(), false),
        _ => (format!("{playing} of {all} playing"), true),
    }
}

pub(super) fn label(
    d: &mut Draw<'_>,
    v: &View<'_>,
    f: &Folder,
    k: usize,
    (x, y, h): (f32, f32, f32),
) {
    let live = v.live;
    let step = nest(d, v, f.parent, x, y, h);
    let (x, w) = (x + step, Layout::LABEL - 6. - step);
    let (part, c) = (Part::GroupLabel(f.id), rows::folder_hue(v, k));
    let on = live.head && live.folder == Some(f.id);
    let base = mix(
        if on { FOLDER_ON } else { FOLDER },
        c,
        if on { 0.2 } else { 0.08 },
    );
    let face = mix(base, LIFT, warm(v, part) * 0.1);
    d.bezel(x, y, w, h, 3., if on { c } else { EDGE }, face);
    d.rect(x + 1., y + 1., if on { 6. } else { 4. }, h - 2., 0., c);
    put(d, part, x, y, w, h);
    let cy = y + h / 2.;
    let tracks = v.session.folder_tracks(f.id);
    let row = Rail::Bus(f.bus).number();
    let owned = tracks.clone().any(|i| live.holds(i)) || live.owns(row);
    let waits = tracks.clone().any(|i| live.waits(i)) || live.queued(row);
    let mut kx = x + w - 3.;
    for (part, enabled) in [
        (Part::GroupBack(f.id), owned),
        (Part::GroupStop(f.id), owned || waits),
    ] {
        kx -= 22.;
        let kh = (h - 5.).min(24.);
        let ky = cy - kh / 2.;
        if enabled {
            key(d, kx, ky, 20., kh, false, RED, warm(v, part));
            put(d, part, kx, ky, 20., kh);
        }
        let ink = if enabled { MID } else { OFF_ICON };
        match part {
            Part::GroupBack(_) => icon(d, Action::Previous, kx + 10., cy, ink),
            _ => d.rect(kx + 6.5, cy - 3.5, 7., 7., 0., ink),
        }
    }
    let two = h >= 34.;
    let ny = if two { cy - 7. } else { cy };
    let fold = Part::GroupFold(f.id);
    let ink = mix(MID, TEXT, warm(v, fold) * 2.);
    let (tx, ty) = (d.px(x + 15.), d.py(ny));
    // Down while it is open, to the right while it is folded.
    let triangle = if f.folded {
        [(tx - 2., ty - 4.), (tx + 4., ty), (tx - 2., ty + 4.)]
    } else {
        [(tx - 4., ty - 2.), (tx + 4., ty - 2.), (tx, ty + 4.)]
    };
    d.poly(&triangle, ink);
    put(d, fold, x + 6., y, 18., h);
    let room = kx - x - 30.;
    let name = fit_bold(d, &f.name, 11., room);
    let ink = if tracks.is_empty() { DIM } else { TEXT };
    d.bold(x + 24., ny, 11., &name, ink);
    if two {
        let (text, sounds) = doing(v, tracks, row);
        let text = fit(d, &text, 9., room);
        let ink = match (sounds, on) {
            (true, false) => HOT,
            (true, true) => TEXT,
            _ => DIM,
        };
        d.text(x + 24., cy + 8., 9., &text, ink);
    }
}

/// The key of a scene for the tracks of a folder.
pub(super) fn scene(
    d: &mut Draw<'_>,
    v: &View<'_>,
    f: &Folder,
    j: usize,
    (x, y, w, h): (f32, f32, f32, f32),
) {
    let (s, live) = (v.session, v.live);
    let part = Part::Group(f.id, j);
    let tracks = s.folder_tracks(f.id);
    let bus = s.sweep(Rail::Bus(f.bus), j).filter(|_| f.bus != 0);
    let mut filled: Vec<usize> = tracks.clone().filter(|i| !s.slot_free(*i, j)).collect();
    filled.extend(bus.map(|_| Rail::Bus(f.bus).number()));
    let now = live.state_of(numbers(s, Some(f.id)), j);
    let hot = warm(v, part);
    let bounds = d.snap(x, y, w, h);
    let (sx, sy, sw, sh) = bounds;
    let (ux, uy) = d.unit();
    put(d, part, x, y, w, h);
    let lit = matches!(now, Now::Playing | Now::Stopping | Now::Recording);
    let face = match filled.is_empty() {
        true => mix(WELL, FAINT, hot * 0.1),
        false => mix(FOLDER, LIFT, if lit { 0.12 } else { 0. } + hot * 0.12),
    };
    let rim = if lit { HOT } else { EDGE };
    d.rect(sx, sy, sw, sh, 3., rim);
    d.rect(sx + ux, sy + uy, sw - 2. * ux, sh - 2. * uy, 2., face);
    let idle = now == Now::Idle;
    if !(filled.is_empty() && idle) {
        let tall = h >= 24.;
        let cy = if tall { y + h / 2. - 3. } else { y + h / 2. };
        let ink = match now {
            Now::Armed | Now::Recording => REC,
            Now::Playing => HOT,
            _ => TEXT,
        };
        if now == Now::Playing {
            for (k, tall) in [5., 9., 6.].into_iter().enumerate() {
                d.rect(x + 7. + k as f32 * 3., cy + 4. - tall, 2., tall, 0., ink);
            }
        } else {
            mark(d, now, x + 11., cy, ink);
        }
        let n = filled.len();
        // The tracks of one key begin together, unless clips have a grid of
        // their own. Then it tells of the first one.
        let first = filled.iter().filter(|i| live.state(**i, j) == now);
        let first = first.min_by(|a, b| {
            let until = |i: &usize| live.until(*i, j).unwrap_or(f64::MAX);
            until(a).total_cmp(&until(b))
        });
        let turn = match now {
            Now::Queued | Now::Stopping => first.and_then(|i| live.told(*i, j)),
            _ => None,
        };
        let word = match now {
            Now::Queued => "Queued".to_string(),
            Now::Stopping => "Stopping".into(),
            Now::Recording => "Recording".into(),
            _ => format!("{n} clip{}", if n == 1 { "" } else { "s" }),
        };
        let short = if word.contains(' ') {
            n.to_string()
        } else {
            word[..4].into()
        };
        let texts = match turn {
            Some([long, _]) => [format!("{word} {long}"), long],
            None => [word, short],
        };
        // The folder's own automation is told apart from the clips.
        let own = match bus {
            Some(_) if w > 60. => sweeps::sign(d, x + 21., cy, ink),
            _ => 0.,
        };
        say(d, &texts, x + 21. + own, cy, w - 26. - own, ink);
        if tall && !filled.is_empty() {
            // One mark for every clip, in the colour that it has below.
            let room = w - 12.;
            let each = (room / n as f32).min(DOT + 3.);
            for (k, i) in filled.iter().enumerate() {
                let rail = Rail::numbered(*i).unwrap_or(Rail::Track(*i));
                let c = match (rail, s.sweep(rail, j)) {
                    (_, Some(x)) => sweeps::hue_in(v, rail, x),
                    (Rail::Track(i), None) => {
                        let clip = s.tracks[i].lane.slot(j);
                        hue_of(v, clip.map_or(0, |c| c.cue().color), i)
                    }
                    (rail, None) => sweeps::tint(v, rail),
                };
                let at = d.snap(
                    x + 6. + k as f32 * each,
                    y + h - 8.,
                    (each - 2.).max(1.),
                    3.,
                );
                d.rect(at.0, at.1, at.2, at.3, 0., c);
            }
        }
    }
    if live.head && live.folder == Some(f.id) && live.slot == j {
        // While the settings have the keys, only mark what they belong to.
        match live.chip.is_none() {
            true => outline(d, bounds, TEXT),
            false => corners(d, bounds, FAINT),
        }
    }
}

pub(super) fn describe(v: &View<'_>, part: Part) -> String {
    let (Part::Group(id, _)
    | Part::GroupLabel(id)
    | Part::GroupFold(id)
    | Part::GroupStop(id)
    | Part::GroupBack(id)) = part
    else {
        return String::new();
    };
    let Some(f) = v.session.folder(id) else {
        return String::new();
    };
    let name = &f.name;
    match part {
        Part::Group(_, j) => {
            let s = v.session;
            let own = s.sweep(Rail::Bus(f.bus), j).filter(|_| f.bus != 0);
            let empty = s.folder_tracks(id).all(|i| s.slot_free(i, j));
            if let (Some(x), true) = (own, empty) {
                let does = sweeps::told(v, (Rail::Bus(f.bus), j), x);
                return format!("Scene {}, {name}: {does}", j + 1);
            }
            if empty {
                return format!("{name} has no clip in scene {}", j + 1);
            }
            let to = "drag to the ruler or a track to write it there";
            format!("Launch scene {} on the tracks of {name} only, {to}", j + 1)
        }
        Part::GroupLabel(_) => format!("Select the scenes of {name}"),
        Part::GroupFold(_) if f.folded => format!("Show the tracks of {name}"),
        Part::GroupFold(_) => format!("Hide the tracks of {name}"),
        Part::GroupStop(_) => format!("Stop the launched clips of {name}"),
        _ => format!("Return the tracks of {name} to the arrangement"),
    }
}
