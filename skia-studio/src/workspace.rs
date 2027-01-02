// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace presentation. Reads a `View`, paints it and registers hits.
use crate::{
    audio::automation as auto,
    bridge::{Action, Tab, Tool, View},
    lang::{self, known, own, say, Show},
    paint::Draw,
    session::{
        folders::{Row, HUES},
        launcher::MAX_COLOR,
        Bpm, Clip, Device, Fx, Instrument, Note, Section, Track, BAR, PEAK, RATE, STEP,
    },
    studio::{
        arrange,
        commands::{self, key_of},
        mixer as strips,
        modulation::{PAGE as MODULATORS, STRIP},
        notelook::{Ink, Tint},
        piano::Part as Keys,
    },
    theme::*,
    touch::room,
};
use std::borrow::Cow;

#[path = "workspace/clip.rs"]
pub mod audio;
#[path = "workspace/browser.rs"]
pub mod browser;
#[path = "workspace/again.rs"]
mod again;
#[path = "workspace/autoclips.rs"]
mod autoclips;
#[path = "workspace/blocks.rs"]
mod blocks;
#[path = "workspace/clips.rs"]
mod clips;
#[path = "workspace/comment.rs"]
mod comment;
#[path = "workspace/controllers.rs"]
mod controllers;
#[path = "workspace/curve.rs"]
mod curve;
#[path = "workspace/curves.rs"]
mod curves;
#[path = "workspace/tables.rs"]
mod tables;
#[path = "workspace/device.rs"]
mod device;
#[path = "workspace/dialog.rs"]
mod dialog;
#[path = "workspace/entry.rs"]
mod entry;
#[path = "workspace/carried.rs"]
pub mod carried;
#[path = "workspace/events.rs"]
mod events;
#[path = "workspace/exchange.rs"]
mod exchange;
#[path = "workspace/help.rs"]
pub mod help;
#[path = "workspace/tools.rs"]
mod hands;
#[path = "workspace/fingers.rs"]
mod fingers;
#[path = "workspace/hosted.rs"]
mod hosted;
#[path = "workspace/keys_page.rs"]
mod keys_page;
#[path = "workspace/inspector.rs"]
mod inspector;
#[path = "workspace/instrument.rs"]
mod instrument;
#[path = "workspace/launcher.rs"]
mod launcher;
#[path = "workspace/behind.rs"]
mod behind;
#[path = "workspace/legend.rs"]
mod legend;
#[path = "workspace/layers.rs"]
mod layers;
#[path = "workspace/mixer.rs"]
mod mixer;
#[path = "workspace/modulation.rs"]
mod modulation;
#[path = "workspace/nest.rs"]
mod nest;
#[path = "workspace/notefx.rs"]
mod notefx;
#[path = "workspace/notice.rs"]
mod notice;
#[path = "workspace/notetools.rs"]
mod notetools;
#[path = "workspace/overview.rs"]
mod overview;
#[path = "workspace/palette.rs"]
pub mod palette;
#[path = "workspace/patch.rs"]
mod patch;
#[path = "workspace/pins.rs"]
mod pins;
#[path = "workspace/piano.rs"]
mod piano;
#[path = "workspace/pitch.rs"]
mod pitch;
#[path = "workspace/radial.rs"]
mod radial;
#[path = "workspace/roll.rs"]
mod roll;
#[cfg(test)]
pub(crate) use roll::note_face;
#[path = "workspace/rows.rs"]
mod rows;
#[path = "workspace/sampler.rs"]
mod sampler;
#[path = "workspace/slices.rs"]
mod slices;
#[path = "workspace/lanes.rs"]
mod strands;
#[path = "workspace/start.rs"]
mod start;
#[path = "workspace/strips.rs"]
mod strips_more;
#[path = "workspace/templates.rs"]
pub mod templates;
#[path = "workspace/stretch.rs"]
mod stretch;
#[path = "workspace/sync_mark.rs"]
mod sync_mark;
#[path = "workspace/tabs.rs"]
mod tabs;
#[path = "workspace/stems.rs"]
mod stems;
#[path = "workspace/takes.rs"]
mod takes;
#[path = "workspace/tempo.rs"]
mod tempo_lane;
#[path = "workspace/waves.rs"]
mod waves;
#[path = "workspace/window.rs"]
pub mod window;

/// Track identity, shared by headers, clips, mixer and notes.
const COLORS: [u32; 6] = [ORANGE, TEAL, BLUE, VIOLET, PINK, GREEN];

/// Row of open projects, and the transport below it.
const PROJECTS: f32 = 26.;
const HEADER: f32 = 52.;
pub const TOP: f32 = PROJECTS + HEADER;
const TOOLS: f32 = 36.;
/// Strips of the ruler: markers, bars, then time.
fn flag_h() -> f32 {
    room::or(15., 36.)
}
const BARS: f32 = 20.;
fn ruler_h() -> f32 {
    flag_h() + BARS + 14.
}
pub const HEAD: f32 = 176.;
pub const FOOT: f32 = 24.;
fn scroll_h() -> f32 {
    room::or(16., 30.)
}
/// Divider between the arrangement and the dock.
fn grip_h() -> f32 {
    room::or(6., 14.)
}
/// Height of the panel with piano keys, above the status line.
pub const PIANO: f32 = 92.;
pub use fingers::lens;
pub use pins::PINS;
pub use radial::STRIP_KEYS;
#[cfg(test)]
pub use help::note_words;
/// Shortest dock that still holds every panel.
const DOCK_MIN: f32 = 216.;
/// Shortest arrangement that keeps six usable rows.
pub const ARRANGE_MIN: f32 = 326.;
/// Zero-based page opened by F4 and by F8.
const MIDI: usize = 3;
const HELP: usize = 7;
/// Graphical pages opened by F10, F11 and F12.
const LAUNCHER: usize = 9;
const CURVE: usize = 10;
const PATCH: usize = 11;
const KEYS: usize = crate::studio::touch::board::KEYS;
const START: &str = "Ctrl+I imports audio, R records, F4 opens MIDI, 3 shows notes.";
const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// The whole window. The arrangement or the mixer lies between the header and
/// the status line, the inspector at its left, and whatever covers it all is
/// drawn last, so that its hits come first.
pub fn draw(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    window(d, v, w, h);
    radial::ring(d, v, w, h);
    fingers::glass(d, v, |d| window(d, v, w, h));
}
fn window(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    crate::paint::fitting::begin();
    crate::paint::fitting::within(d, |d| layers(d, v, w, h));
}
fn layers(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    wear(v.look);
    room::set(v.studio.touch_mode());
    d.rect(0., 0., w, h, 0., INK);
    // The piano keys take their room from everything but the status line.
    let whole = h;
    let strip = v.studio.touch_strip();
    // So does the bar of pinned commands below them.
    let pins = v.studio.pins_room();
    let h = h - strip - pins - if v.piano.panel { PIANO } else { 0. };
    panels(d, v, w, h);
    tabs::draw(d, v, w);
    below(d, PROJECTS, |d| header(d, v, w));
    if v.piano.panel {
        piano::draw(d, v, 0., h - FOOT, w, PIANO);
    }
    let h = whole;
    if pins > 0. {
        pins::draw(d, v, w, h - FOOT - strip - pins);
    }
    hands::mark(d, v, w, h);
    footer(d, v, w, h - FOOT);
    d.over();
    curves::draw(d, v, w, h - strip);
    tables::draw(d, v, w, h - strip);
    d.over();
    browser::over(d, v, w, h - v.studio.touch_floor());
    browser::carried(d, v);
    // The help explains what lies below it, also the window of the browser.
    d.over();
    help::draw(d, v, w, h);
    // A key for the other hand stays within reach over all of these.
    if strip > 0. {
        radial::strip(d, v, w, h - FOOT - strip);
    }
    d.over();
    entry::draw(d, v, w, h);
    d.over();
    dialog::draw(d, v, w, h);
    d.over();
    comment::draw(d, v, w, h);
    d.over();
    palette::draw(d, v, w, h);
    let piano = if v.piano.panel { PIANO } else { 0. };
    d.over();
    notice::draw(d, v, w, h - FOOT - strip - pins - piano);
}
/// What lies between the header and the status line.
fn panels(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let left = v.layout.left();
    // The browser takes its room at the right of the work.
    let side = v.studio.browser_width();
    if v.layout.mixing() {
        let row = if v.studio.sway_strip() { STRIP } else { 0. };
        let (x, first) = (left + 1., d.hits.len());
        mixer::draw(d, v, x, TOP, w - x - side, h - FOOT - TOP - row);
        if row > 0. {
            modulation::page_marks(d, v, first);
            modulation::strip(d, v, x, w - x - side, h - FOOT - row);
        }
        window::button(d, v, w - 34. - side, TOP + 10.);
        inspector::draw(d, v, TOP, h - FOOT - TOP);
    } else {
        let split = h - FOOT - dock(h, v.dock_height, v.layout.least());
        // The patch canvas may take the whole window.
        if split > TOP {
            rows::arrangement(d, v, left + 1., TOP, w - left - 1. - side, split - TOP);
            // The divider reaches further up for a finger.
            inspector::draw(d, v, TOP, split - TOP - room::or(0., 20.));
        }
        // A window may have its pages elsewhere.
        if split < h - FOOT {
            let grip = grip_h();
            lower(d, v, w, split + grip, h - FOOT - split - grip);
            divider(d, v, w, split);
        }
    }
    browser::panel(d, v, w);
}
/// Draw something further down, by whole pixels so that it stays sharp.
fn below(d: &mut Draw<'_>, by: f32, draw: impl FnOnce(&mut Draw<'_>)) {
    let by = d.py(by);
    let first = d.hits.len();
    d.canvas.save();
    d.canvas.translate((0., by));
    crate::paint::fitting::apart(d, draw);
    d.canvas.restore();
    d.hits[first..].iter_mut().for_each(|h| h.y += by);
}
/// Dock height including its divider. Zero asks for the automatic size, less
/// for so much more than that, and infinity for all there is, or for none if it
/// is negative. Otherwise the arrangement keeps `least`.
pub fn dock(h: f32, want: f32, least: f32) -> f32 {
    if want == f32::INFINITY {
        return h - FOOT - TOP;
    }
    if want == f32::NEG_INFINITY {
        return 0.;
    }
    // Pages that ask for more get a row of it. The settings are not worked with
    // for long, and get two.
    let lent = match want {
        w if w == -SETTINGS => LENT,
        w if w < 0. => LENT / 2.,
        _ => 0.,
    };
    let least = least - lent;
    let most = (h - FOOT - TOP - least).max(DOCK_MIN);
    let want = if want > 0. {
        want
    } else {
        (h * 0.33).clamp(273., 325.) - want
    };
    want.clamp(DOCK_MIN, most)
}
/// Height that is left for the rows of the arrangement.
pub fn lanes(h: f32, dock: f32) -> f32 {
    (h - FOOT - dock - TOP - TOOLS - ruler_h() - scroll_h()).max(22.)
}
fn divider(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    let hot = heat(v, Action::Resize);
    let grip = grip_h();
    d.rect(0., y, w, grip, 0., INK);
    d.rect(0., y + 1., w, grip - 2., 0., mix(RAISED, FAINT, hot));
    let mid = y + (grip - 2.) / 2.;
    d.rect(w / 2. - 18., mid, 36., 2., 0., mix(FAINT, TEXT, hot));
    if room::on() {
        d.hit(Action::Resize, 0., y + grip - room::LEAST, w, room::LEAST);
        return;
    }
    // Reaches past the visible bar, up to the tab hit area.
    d.hit(Action::Resize, 0., y - 2., w, grip + 4.);
}

// ---------------------------------------------------------------- helpers

fn color(i: usize) -> u32 {
    COLORS[i % COLORS.len()]
}
/// A chosen colour. Zero goes by position, the last six are the colours that
/// positions give, and those between are the colours of clips.
pub fn tint(choice: u8, place: usize) -> u32 {
    match choice {
        0 => color(place),
        n if n <= MAX_COLOR => launcher::swatch(n),
        n => color((n - MAX_COLOR - 1) as usize % HUES as usize),
    }
}
/// Colour of a track.
fn hue(v: &View<'_>, i: usize) -> u32 {
    let t = v.session.tracks.get(i);
    tint(t.map_or(0, |t| t.lane.look.color), i)
}
fn clip_hue(v: &View<'_>, i: usize, c: &Clip) -> u32 {
    match c.cue().color {
        0 => hue(v, i),
        n => launcher::swatch(n),
    }
}
fn polar(cx: f32, cy: f32, r: f32, deg: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    (cx + r * c, cy + r * s)
}
/// 0 idle, 0.5 hovered, 1 pressed.
fn heat(v: &View<'_>, a: Action) -> f32 {
    if v.active == Some(a) {
        1.
    } else if v.hover == Some(a) && v.active.is_none() {
        0.5
    } else {
        0.
    }
}
#[cfg_attr(test, track_caller)]
fn trim(label: &str, size: f32, max: f32, measure: impl Fn(&str, f32) -> f32) -> String {
    use crate::paint::fitting;
    // In another language it gets smaller first, when it is drawn.
    if measure(label, size) <= max || fitting::smaller_fits(label, size, max, &measure) {
        return label.into();
    }
    let measure = |s: &str| measure(s, size);
    // Then there may be a shorter wording for it.
    if let Some(short) = lang::shorter(label).filter(|s| measure(s) <= max) {
        crate::paint::fitting::cut(label, &short);
        return short.into();
    }
    let mut chars: Vec<char> = label.chars().collect();
    let mut short = String::new();
    while chars.pop().is_some() {
        short = chars.iter().collect::<String>().trim_end().to_string() + "…";
        if measure(&short) <= max {
            break;
        }
        short.clear();
    }
    crate::paint::fitting::cut(label, &short);
    #[cfg(test)]
    crate::paint::marks::short(label, &short);
    crate::paint::words::short(label, &short);
    short
}
/// A text that says less than another one, which a note tells as a whole.
#[cfg_attr(test, track_caller)]
fn shortened(whole: String, rest: String) -> String {
    crate::paint::fitting::cut(&whole, &rest);
    #[cfg(test)]
    crate::paint::marks::short(&whole, &rest);
    crate::paint::words::short(&whole, &rest);
    rest
}
/// With a capital letter in front.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
}
/// The width that each of some things may have at most, so that all of them have
/// room together.
fn even(widths: impl Iterator<Item = f32>, room: f32) -> f32 {
    let mut all: Vec<f32> = widths.collect();
    all.sort_by(f32::total_cmp);
    let mut left = room;
    for (n, w) in all.iter().enumerate() {
        let each = left / (all.len() - n) as f32;
        if *w > each {
            return each;
        }
        left -= w;
    }
    f32::MAX
}
/// The room that a label may take of a line with a value at its end. In English
/// that is all of it. In another language, where both are longer, the shorter one
/// is left whole and the other one gives way.
fn share(d: &Draw<'_>, label: impl Show, value: &str, sizes: (f32, f32), room: f32, gap: f32) -> f32 {
    if lang::now().is_none() || value.is_empty() {
        return room;
    }
    let (l, v) = (d.measure(label, sizes.0), d.measure(own(value), sizes.1));
    let room = room - gap;
    match (l + v <= room, v <= room / 2.) {
        (true, _) | (_, true) => room - v,
        _ => l.min(room / 2.),
    }
}
#[cfg_attr(test, track_caller)]
fn fit(d: &Draw<'_>, label: impl Show, size: f32, max: f32) -> String {
    trim(&label.said(), size, max, |s, size| d.measure(own(s), size))
}
#[cfg_attr(test, track_caller)]
fn fit_bold(d: &Draw<'_>, label: impl Show, size: f32, max: f32) -> String {
    trim(&label.said(), size, max, |s, size| d.measure_bold(own(s), size))
}
/// Sizes for a text that has little room, down to the smallest in use.
const SIZES: [f32; 5] = [11., 10.5, 10., 9.5, 9.];
/// A text as large as there is room for, up to `size`. It is cut only if the
/// smallest is too large as well.
#[cfg_attr(test, track_caller)]
fn snug(d: &Draw<'_>, label: impl Show, size: f32, max: f32) -> (String, f32) {
    let label = &label.said();
    let size = largest(size, |s| d.measure(label, s) <= max);
    (fit(d, label, size, max), size)
}
#[cfg_attr(test, track_caller)]
fn snug_bold(d: &Draw<'_>, label: impl Show, size: f32, max: f32) -> (String, f32) {
    let label = &label.said();
    let size = largest(size, |s| d.measure_bold(label, s) <= max);
    (fit_bold(d, label, size, max), size)
}
fn largest(size: f32, fits: impl Fn(f32) -> bool) -> f32 {
    let smaller = SIZES.into_iter().filter(|s| *s < size);
    let last = SIZES[SIZES.len() - 1].min(size);
    let mut all = std::iter::once(size).chain(smaller);
    all.find(|s| fits(*s)).unwrap_or(last)
}
/// The first of several ways to say something that there is room for, or
/// nothing.
fn told<T: Show + Copy>(d: &Draw<'_>, ways: &[T], size: f32, max: f32) -> (T, f32) {
    let all = ways.iter().flat_map(|w| [size, size - 1.].map(|s| (*w, s)));
    let mut all = all.filter(|(w, s)| d.measure(w, *s) <= max);
    // Without room there is nothing. Of the longer words of another language the
    // beginning is left, and a note says the rest.
    let least = if lang::now().is_some() && max >= 40. { size - 1. } else { 0. };
    all.next().unwrap_or((ways[ways.len() - 1], least))
}
/// Frames in one beat of the meter, where it goes fastest.
fn beat(s: &Section) -> f64 {
    s.unit() * s.bpm.max(s.to).beat()
}
/// Bar, beat and sixteenth under the tempo and meter in force at `frame`.
fn bars(v: &View<'_>, frame: u64) -> String {
    let (bar, beat, part) = v.session.section(frame).spell(frame);
    format!("{bar}.{beat}.{part}")
}
fn clock(frame: u64) -> String {
    let ms = frame * 1000 / RATE as u64;
    lang::decimal(format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000))
}
fn db(x: f64) -> String {
    if x < 0.001 {
        say("-inf dB").into()
    } else {
        // Avoid printing negative zero at unity.
        told!("{what:.1} dB", what = (200. * x.log10()).round() / 10. + 0.)
    }
}
fn pan_text(p: f64) -> String {
    let n = (p * 100.).round() as i32;
    match n {
        0 => "C".into(),
        n if n < 0 => told!("{what} L", what = -n),
        n => told!("{n} R", n),
    }
}
/// Meter position over -54..+6 dB.
fn meter_at(x: f32) -> f32 {
    ((20. * x.max(1e-6).log10() + 54.) / 60.).clamp(0., 1.)
}
fn audible(v: &View<'_>, t: &Track) -> bool {
    let free = t.lane.solo || t.lane.routing.safe;
    !t.lane.mute && (free || !v.session.tracks.iter().any(|t| t.lane.solo))
}
/// Selected track, or the nearest one. None in an empty session.
fn current<'a>(v: &View<'a>) -> Option<(usize, &'a Track)> {
    let tracks = &v.session.tracks;
    let i = v.selected.min(tracks.len().checked_sub(1)?);
    Some((i, &tracks[i]))
}
pub fn key_name(key: u8) -> String {
    told!("{what}{with}", what = NAMES[key as usize % 12], with = key as i32 / 12 - 1)
}
/// General MIDI percussion name, where the drum kit has one.
fn drum_name(key: u8) -> Option<&'static str> {
    Some(match key {
        35 | 36 => "Kick",
        37 => "Rim",
        38 | 40 => "Snare",
        39 => "Clap",
        41 | 43 | 45 | 47 | 48 | 50 => "Tom",
        42 => "Cl hat",
        44 => "Ped hat",
        46 => "Op hat",
        49 | 57 => "Crash",
        51 | 59 => "Ride",
        52 => "China",
        53 => "Bell",
        55 => "Splash",
        _ => return None,
    })
}
/// Height of the title of a clip that is so high. None if it is all title.
pub fn title_of(h: f32) -> Option<f32> {
    (h >= 25.).then(|| 15f32.min(h * 0.45))
}
/// What a key of this track strikes, if its instrument has names for them.
pub fn hit_name(t: &Track, key: u8) -> Option<String> {
    // A plug-in that plays it knows best.
    if let Some(name) = crate::studio::guests::key_called(t, key) {
        return Some(name);
    }
    let s = t.lane.sequence.as_ref()?;
    match &s.patch {
        Some(p) => p.pad_of(key).and_then(|i| p.pad_name(i)),
        None if s.percussive() => drum_name(key).map(|n| say(n).into()),
        None => None,
    }
}
/// The instrument from the collection that this track plays.
fn collected(t: &Track) -> Option<String> {
    if let Some(r) = t.lane.rigged() {
        return Some(r.title().into());
    }
    if let Some(p) = t.lane.instrument() {
        return Some(p.name());
    }
    let patch = t.lane.sequence.as_ref()?.patch.as_ref()?;
    Some(say(patch.kind.name()).into())
}
/// What plays this lane's notes. None for a plain audio lane.
fn instrument(t: &Track) -> Option<Instrument> {
    match &t.lane.sequence {
        Some(s) if s.percussive() => Some(Instrument::Drums),
        Some(s) => Some(s.instrument),
        None => (!t.lane.notes.is_empty()).then_some(Instrument::Synth),
    }
}
/// Volume and pan of a track, from its curves where it has them.
fn level_of(v: &View<'_>, i: usize) -> [f64; 2] {
    let l = &v.session.tracks[i].lane;
    let moving = v.auto.strips.get(i).copied().flatten();
    moving.unwrap_or([l.volume, l.pan])
}
fn peak(v: &View<'_>, i: usize) -> f32 {
    v.peaks.get(i).copied().unwrap_or(0.)
}
/// Clip gain at a source frame, following fades and the gain envelope.
fn fade(c: &Clip, src: f64) -> f32 {
    c.shade(src.max(0.) as u64)
}
/// Raised key cap. `lit` fills it with `accent`.
#[allow(clippy::too_many_arguments)]
fn key(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, lit: bool, accent: u32, heat: f32) {
    key_face(d, x, y, w, h, lit, accent, heat);
    // A light that is hardly brighter than the key needs a sign of its own.
    if lit && crate::theme::ratio(accent, KEY) < 3. {
        d.rect(x + 4., y + h - 4., w - 8., 2., 0., HOT);
    }
}
#[allow(clippy::too_many_arguments)]
fn key_face(
    d: &mut Draw<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    lit: bool,
    accent: u32,
    heat: f32,
) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, h + uy, 4., KEY_EDGE);
    let face = if lit { accent } else { KEY };
    let lift = mix(face, LIFT, if lit { 0.22 } else { 0.14 });
    d.rect(x + ux, y + uy, w - 2. * ux, h - 2. * uy, 3., lift);
    let face = if heat >= 1. {
        mix(face, INK, 0.3)
    } else {
        mix(face, LIFT, heat * 0.18)
    };
    d.rect(x + ux, y + 2. * uy, w - 2. * ux, h - 3. * uy, 3., face);
}
/// Icon key with optional label. Disabled keys stay visible but take no hits.
#[allow(clippy::too_many_arguments)]
fn button(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: impl Show,
    lit: bool,
    enabled: bool,
) {
    let label = &label.said();
    let hot = if enabled { heat(v, a) } else { 0. };
    // Running transport is solid. Mode toggles stay quieter.
    let solid = matches!(a, Action::Play | Action::Record);
    key(d, x, y, w, h, lit, if solid { RED } else { LIT }, hot);
    let ink = match (enabled, lit) {
        (false, _) => FAINT,
        (true, true) if solid => ON_RED,
        (true, true) => HOT,
        (true, false) => TEXT,
    };
    let cx = if label.is_empty() {
        x + w / 2.
    } else {
        x + 15.
    };
    // The record dot stays red until the whole key turns red.
    let armed = a == Action::Record && enabled && !lit;
    icon(d, a, cx, y + h / 2., if armed { RED } else { ink });
    if !label.is_empty() {
        d.text(x + 27., y + h / 2., 11., label, ink);
    }
    if enabled {
        d.hit(a, x, y, w, h);
    }
}
fn icon(d: &mut Draw<'_>, a: Action, x: f32, y: f32, c: u32) {
    let (x, y) = (d.px(x), d.py(y));
    let tri = |d: &mut Draw<'_>, x: f32, y: f32, dx: f32, dy: f32| {
        // Tip along (dx, dy), base across it.
        d.poly(
            &[
                (x + dx, y + dy),
                (x - dx * 0.6 + dy, y - dy * 0.6 - dx),
                (x - dx * 0.6 - dy, y - dy * 0.6 + dx),
            ],
            c,
        )
    };
    match a {
        Action::Play => d.poly(&[(x - 5., y - 6.5), (x + 7., y), (x - 5., y + 6.5)], c),
        Action::Stop => d.rect(x - 5., y - 5., 10., 10., 1., c),
        Action::Record => d.circle(x, y, 5.5, c),
        Action::Loop => {
            d.elbow(
                &[(x - 7., y + 1.), (x - 7., y - 4.), (x + 4., y - 4.)],
                1.6,
                c,
            );
            d.elbow(
                &[(x + 7., y - 1.), (x + 7., y + 4.), (x - 4., y + 4.)],
                1.6,
                c,
            );
            tri(d, x + 4., y - 4., 3.4, 0.);
            tri(d, x - 4., y + 4., -3.4, 0.);
        }
        Action::Undo | Action::Redo => {
            let s = if a == Action::Undo { 1. } else { -1. };
            if s > 0. {
                d.arc(x, y + 1., 5., 190., 230., 1.6, c);
            } else {
                d.arc(x, y + 1., 5., -10., -230., 1.6, c);
            }
            tri(d, x - 5. * s, y, 0., 3.4);
        }
        Action::Save => {
            d.rect(x - 6., y - 6., 12., 12., 2., c);
            d.rect(x - 3., y - 6., 6., 4., 0., KEY);
            d.rect(x - 4., y + 1., 8., 5., 0., KEY);
            d.rect(x + 1., y - 5., 1., 2., 0., c);
        }
        Action::Export => {
            d.elbow(
                &[
                    (x - 6., y + 2.),
                    (x - 6., y + 6.),
                    (x + 6., y + 6.),
                    (x + 6., y + 2.),
                ],
                1.6,
                c,
            );
            d.elbow(&[(x, y + 2.), (x, y - 3.)], 1.6, c);
            tri(d, x, y - 3., 0., -3.8);
        }
        Action::Snap => {
            d.arc(x, y + 1., 4.5, 0., 180., 3., c);
            d.rect(x - 6., y - 5., 3., 6., 0., c);
            d.rect(x + 3., y - 5., 3., 6., 0., c);
        }
        Action::ZoomIn | Action::ZoomOut => {
            // Lens centre sits mid-hairline, so the sign inside is symmetric.
            let (ux, uy) = d.unit();
            let (cx, cy) = (x - 1. + ux / 2., y - 1. + uy / 2.);
            d.arc(cx, cy, 4.8, 0., 360., 1.4, c);
            d.line(cx + 3.8, cy + 3.8, x + 6., y + 6., 2., c);
            d.rect(x - 3., y - 1., 4. + ux, uy, 0., c);
            if a == Action::ZoomIn {
                d.rect(x - 1., y - 3., ux, 4. + uy, 0., c);
            }
        }
        Action::Fit => {
            d.rect(x - 7., y - 5., 2., 10., 0., c);
            d.rect(x + 5., y - 5., 2., 10., 0., c);
            d.rect(x - 3., y - 1., 6., 2., 0., c);
            tri(d, x - 2.6, y, -2.6, 0.);
            tri(d, x + 2.6, y, 2.6, 0.);
        }
        Action::Split => {
            d.rect(x - 7., y - 4., 5., 8., 1., c);
            d.rect(x + 2., y - 4., 5., 8., 1., c);
            d.rect(x - 1., y - 7., 2., 14., 0., c);
        }
        Action::Duplicate => {
            d.elbow(
                &[
                    (x - 2., y + 4.),
                    (x - 6., y + 4.),
                    (x - 6., y - 5.5),
                    (x + 2., y - 5.5),
                    (x + 2., y - 3.),
                ],
                1.3,
                c,
            );
            d.rect(x - 2., y - 2., 8., 8., 1., c);
        }
        Action::Delete => {
            d.rect(x - 6., y - 5., 12., 2., 0., c);
            d.rect(x - 2., y - 7., 4., 2., 0., c);
            d.path(
                &[
                    (x - 4., y - 2.),
                    (x - 3.3, y + 6.),
                    (x + 3.3, y + 6.),
                    (x + 4., y - 2.),
                ],
                1.4,
                c,
            );
            d.rect(x - 1., y - 1., 2., 5., 0., c);
        }
        Action::Previous => tri(d, x, y, -4., 0.),
        Action::Next => tri(d, x, y, 4., 0.),
        Action::ScrollUp => tri(d, x, y, 0., -4.),
        Action::ScrollDown => tri(d, x, y, 0., 4.),
        _ => {}
    }
}
/// Small mute or solo key.
fn latch(d: &mut Draw<'_>, v: &View<'_>, a: Action, x: f32, y: f32, w: f32, h: f32) {
    let (label, on, accent) = match a {
        Action::Mute(i) => ("M", v.session.tracks[i].lane.mute, RED),
        Action::Solo(i) => {
            let l = &v.session.tracks[i].lane;
            ("S", v.studio.solo_lit(l.solo, l.routing.cue), AMBER)
        }
        _ => return,
    };
    let label = match (w > 40., label) {
        (true, "M") => "Mute",
        (true, _) => "Solo",
        _ => label,
    };
    key(d, x, y, w, h, on, accent, heat(v, a));
    let c = if on { ON_AMBER } else { MID };
    d.center(x + w / 2., y + h / 2., 11., label, c);
    if matches!(a, Action::Solo(i) if v.session.tracks[i].lane.routing.safe) {
        safe(d, x, y, w, on);
    }
    d.hit(a, x, y, w, h);
}
/// Marks a solo key whose strip no other solo silences: a bar along its top.
fn safe(d: &mut Draw<'_>, x: f32, y: f32, w: f32, lit: bool) {
    d.rect(
        x + 3.,
        y + 2.,
        w - 6.,
        2.,
        1.,
        if lit { ON_AMBER } else { AMBER },
    );
}
/// Machined rotary control. `value` is 0..1, `origin` is where the arc starts.
#[allow(clippy::too_many_arguments)]
fn dial(
    d: &mut Draw<'_>,
    cx: f32,
    cy: f32,
    r: f32,
    value: f32,
    origin: f32,
    accent: u32,
    ticks: usize,
    heat: f32,
) {
    let (start, sweep, s) = (135., 270., r / 28.5);
    let value = value.clamp(0., 1.);
    let end = start + sweep * value;
    let hot = mix(accent, LIFT, 0.3 + heat * 0.3);
    if ticks > 0 {
        for i in 0..=ticks {
            let major = i % 5 == 0;
            let a = start + sweep * i as f32 / ticks as f32;
            let (p, q) = (
                polar(cx, cy, 32.5 * s, a),
                polar(cx, cy, if major { 36.5 } else { 34.8 } * s, a),
            );
            d.line(
                p.0,
                p.1,
                q.0,
                q.1,
                1.,
                if major { TICK_MAJOR } else { TICK },
            );
        }
    }
    let track = (3.5 * s).max(2.);
    d.arc(cx, cy, r, start, sweep, track + 2., INK);
    d.arc(cx, cy, r, start, sweep, track, EDGE);
    let from = start + sweep * origin;
    if (end - from).abs() > 0.5 {
        d.arc(cx, cy, r, from, end - from, track, accent);
    }
    let p = polar(cx, cy, r, end);
    d.circle(p.0, p.1, (2.8 * s).max(1.6), hot);
    // Cap: contact shadow, satin skirt, knurl, recessed face.
    d.circle(cx, cy + 2.5 * s, 24. * s, SHADOW);
    d.circle(cx, cy, 23.5 * s, SHADOW_DEEP);
    let n = if s < 0.6 { 3 } else { 8 };
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let c = mix(mix(KNURL, KNURL_HOT, heat), SKIRT, t);
        d.circle(cx, cy + (-0.8 + 1.4 * t) * s, (22.5 - 2.8 * t) * s, c);
    }
    if s >= 0.6 {
        for i in 0..30 {
            let a = end + i as f32 * 12.;
            let (p, q) = (polar(cx, cy, 18.8 * s, a), polar(cx, cy, 21.4 * s, a));
            d.line(p.0, p.1, q.0, q.1, 1., KNURL_LINE);
        }
        d.circle(cx, cy + 0.6 * s, 17. * s, CAP_EDGE);
        for i in 0..8 {
            let t = i as f32 / 7.;
            d.circle(
                cx,
                cy + t * s,
                (16.4 - 6. * t) * s,
                mix(CAP_TOP, CAP_LOW, t),
            );
        }
        d.arc(cx, cy, 15.9 * s, 205., 130., 1., CAP_SHINE);
    }
    let (p, q) = (polar(cx, cy, 7. * s, end), polar(cx, cy, 18.5 * s, end));
    d.line(p.0, p.1, q.0, q.1, (4.5 * s).max(2.6), CAP_EDGE);
    d.line(p.0, p.1, q.0, q.1, (2.5 * s).max(1.5), TEXT);
}
/// Labelled dial with end stops and a readout well.
#[allow(clippy::too_many_arguments)]
fn control(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    cx: f32,
    cy: f32,
    r: f32,
    title: impl Show,
    value: f32,
    readout: impl Show,
    ends: (&str, &str),
    accent: u32,
) {
    let title = &title.said();
    let readout = &readout.said();
    let hot = heat(v, a);
    d.center(
        cx,
        cy - r * 1.28 - 12.,
        11.,
        title,
        if hot > 0. { TEXT } else { MID },
    );
    dial(d, cx, cy, r, value, 0., accent, 20, hot);
    modulation::dial_marks(d, v, a, cx, cy, r);
    d.center(cx - r * 0.98, cy + r * 1.2, 10., known(ends.0), DIM);
    d.center(cx + r * 0.98, cy + r * 1.2, 10., known(ends.1), DIM);
    let y = cy + r * 1.28 + 11.;
    let rim = if hot > 0. { FAINT } else { EDGE };
    if v.studio.plain_focus() == Some(a) {
        d.bezel(cx - 39., y - 3., 78., 26., 5., TEXT, WELL);
    }
    d.bezel(cx - 36., y, 72., 20., 4., rim, WELL);
    d.center(cx, y + 10., 11., readout, TEXT);
    d.hit(
        a,
        cx - r * 1.35,
        cy - r * 1.28 - 20.,
        r * 2.7,
        r * 2.56 + 52.,
    );
}
/// Horizontal centre-detent pan slider.
fn pan(d: &mut Draw<'_>, v: &View<'_>, i: usize, x: f32, cy: f32, w: f32, accent: u32) {
    let a = Action::Pan(i);
    let hot = heat(v, a);
    let p = level_of(v, i)[1].clamp(-1., 1.) as f32;
    d.hit(a, x - 4., cy - 9., w + 8., 18.);
    let (x, cy) = (d.px(x), d.py(cy));
    let mid = d.px(x + w / 2.);
    let at = d.px(mid + p * (w / 2. - 4.));
    let ux = d.unit().0;
    d.rect(x, cy - 2., w, 4., 2., INK);
    d.rect(x + 1., cy - 1., w - 2., 2., 0., KEY_EDGE);
    d.rect(mid.min(at), cy - 1., (at - mid).abs(), 2., 0., accent);
    d.rect(mid, cy - 5., ux, 10., 0., FAINT);
    // One hairline wider than even, so the groove is truly central.
    d.rect(at - 4., cy - 6., 8. + ux, 13., 2., INK);
    d.rect(
        at - 3.,
        cy - 5.,
        6. + ux,
        10.,
        1.5,
        mix(PAN_THUMB, TEXT, hot),
    );
    d.rect(at, cy - 4., ux, 8., 0., FADER_LINE);
}
/// Linear channel fader. `max` is full-scale gain, matching the drag range.
#[allow(clippy::too_many_arguments)]
fn fader(
    d: &mut Draw<'_>,
    v: &View<'_>,
    a: Action,
    x: f32,
    y: f32,
    h: f32,
    value: f32,
    max: f32,
    accent: u32,
) {
    let hot = heat(v, a);
    d.hit(a, x - 40., y - 12., 58., h + 24.);
    let x = d.px(x);
    for (label, gain) in [
        ("+12", 3.981),
        ("+6", 2.),
        ("+3", 1.4125),
        ("0", 1.),
        ("-6", 0.5012),
        ("-12", 0.2512),
        ("-inf", 0f32),
    ] {
        if gain > max {
            continue;
        }
        let ty = d.py(y + h * (1. - gain / max));
        let c = if gain == 1. { MID } else { FADER_TICK };
        d.rect(x - 16., ty, 32., 1., 0., c);
        // A low fader has no room for every number of its scale.
        let near = |g: f32| (gain - g).abs() * h / max < 10.;
        if ![0., 1.].contains(&gain) && [0., 0.5012, 1.].iter().any(|g| *g != gain && near(*g)) {
            continue;
        }
        d.right(
            x - 20.,
            ty + 0.5,
            10.,
            label,
            if gain == 1. { TEXT } else { DIM },
        );
    }
    d.rect(x - 3., y - 3., 6., h + 6., 3., INK);
    d.rect(x + 2., y - 1., 1., h + 2., 0., EDGE);
    let at = d.py(y + h * (1. - (value / max).clamp(0., 1.)));
    d.rect(x - 1., at, 2., y + h - at, 0., accent);
    d.rect(x - 13., at - 9., 26., 22., 3., INK);
    d.rect(x - 12., at - 10., 24., 20., 3., FADER_RIM);
    d.shade(
        x - 12.,
        at - 8.,
        24.,
        8.,
        mix(FADER_TOP, FADER_HOT, hot),
        FADER_FACE,
    );
    d.shade(x - 12., at, 24., 8., FADER_LOW, FADER_LIP);
    for k in [-6., -4., 4., 6.] {
        d.rect(x - 9., at + k, 18., 1., 0., FADER_LINE);
    }
    d.rect(
        x - 12.,
        at - 1.,
        24.,
        2.,
        0.,
        mix(accent, LIFT, 0.25 + hot * 0.4),
    );
}

// ---------------------------------------------------------------- top bar

fn header(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    d.shade(0., 0., w, HEADER - 1., HEADER_TOP, HEADER_LOW);
    d.rect(0., 0., w, 1., 0., BAR_SHINE);
    d.rect(0., HEADER - 1., w, 1., 0., INK);
    // The transport needs its place in the smallest window.
    if w >= 1024. {
        d.rect(12., 14., 24., 24., 5., INK);
        d.rect(12., 13., 24., 24., 5., HOT);
        d.rect(12., 14., 24., 23., 5., RED);
        for (x, h) in [(17., 7.), (20., 14.), (23., 5.), (26., 11.), (29., 7.)] {
            d.rect(x, 25.5 - h / 2., 2., h, 1., LOGO_INK);
        }
    }

    // Right group first, so the transport can yield to it.
    let right = w - 418.;
    button(
        d,
        v,
        Action::Undo,
        right,
        12.,
        30.,
        27.,
        "",
        false,
        v.can_undo,
    );
    button(
        d,
        v,
        Action::Redo,
        right + 33.,
        12.,
        30.,
        27.,
        "",
        false,
        v.can_redo,
    );
    button(
        d,
        v,
        Action::Save,
        right + 72.,
        12.,
        96.,
        27.,
        "Save",
        false,
        true,
    );
    button(
        d,
        v,
        Action::Export,
        right + 172.,
        12.,
        74.,
        27.,
        "Export",
        false,
        !v.session.tracks.is_empty(),
    );
    master(d, v, right + 260.);

    let span = 3. * 38. + 8. + 164. + 262.;
    let x = ((w - span) / 2.).min(right - span - 14.);
    button(d, v, Action::Stop, x, 10., 35., 31., "", false, true);
    button(
        d,
        v,
        Action::Play,
        x + 38.,
        10.,
        35.,
        31.,
        "",
        v.playing,
        v.playing || !v.session.tracks.is_empty(),
    );
    button(
        d,
        v,
        Action::Loop,
        x + 76.,
        10.,
        35.,
        31.,
        "",
        v.looping,
        true,
    );
    button(
        d,
        v,
        Action::Record,
        x + 114.,
        10.,
        78.,
        31.,
        "Record",
        v.recording,
        true,
    );
    let ix = x + 202.;
    if v.piano.on {
        // The letters play. That has to be plain wherever one looks.
        let a = Action::Piano(Keys::Letters);
        d.rect(ix - 1., 7., 70., 17., 4., INK);
        d.rect(ix, 8., 68., 15., 3., mix(HOT, LIFT, heat(v, a) * 0.3));
        let label = told!("Keys {octave_name}", octave_name = v.piano.octave_name());
        d.center(ix + 34., 15.5, 10., &label, ink_on(HOT));
        d.hit(a, ix - 1., 4., 70., 21.);
    } else {
        d.text(ix, 17., 10., "In", if v.recording { TEXT } else { MID });
        let c = if v.input_peak > 1. { HOT } else { TEXT };
        d.right(ix + 68., 17., 10., db(v.input_peak as f64), c);
    }
    level(d, ix, 26., 16, v.input_peak, v.studio.law().gain(v.input_peak));
    let left = x;
    let x = x + 286.;
    d.rect(x, 7., 262., 38., 5., BAR_EDGE);
    d.bezel(
        x,
        6.,
        262.,
        38.,
        5.,
        if v.recording { RED } else { INK },
        WELL,
    );
    // High bar numbers and long meters step down in size to stay in their cell.
    let position = bars(v, v.cursor);
    let size = [17., 15., 13.]
        .into_iter()
        .find(|s| d.measure_bold(&position, *s) <= 80.)
        .unwrap_or(11.);
    d.bold(
        x + 12.,
        20.,
        size,
        &position,
        if v.playing { HOT } else { TEXT },
    );
    d.text(x + 12., 36., 10., "Bar", DIM);
    d.rect(x + 96., 13., 1., 24., 0., EDGE);
    d.text(x + 106., 20., 13., clock(v.cursor), TEXT);
    d.text(x + 106., 36., 10., "Time", DIM);
    sync_mark::draw(d, v, x + 184., 36.);
    d.rect(x + 188., 13., 1., 24., 0., EDGE);
    tempo_lane::values(d, v, x + 189.);
    if v.recording {
        d.right(x + 88., 36., 10., "REC", HOT);
    }

    let room = left - 14. - 46.;
    if room < 74. {
        return;
    }
    d.bold(46., 19., 13., "TrackCraft", TEXT);
    let title = fit(d, own(v.title), 11., room - 14.);
    d.text(46., 35., 11., &title, MID);
    if v.dirty {
        let end = 46. + d.measure(&title, 11.);
        d.circle(end + 8., 35., 2.5, RED);
    }
}
fn master(d: &mut Draw<'_>, v: &View<'_>, x: f32) {
    let hot = heat(v, Action::Master);
    d.rect(x - 8., 10., 1., 31., 0., INK);
    d.rect(x - 7., 10., 1., 31., 0., EDGE);
    dial(
        d,
        x + 15.,
        26.,
        12.5,
        v.session.master / 1.5,
        0.,
        RED,
        0,
        hot,
    );
    d.text(
        x + 34.,
        13.,
        10.,
        "Master",
        if hot > 0. { TEXT } else { MID },
    );
    let peak = v.master_peak;
    let c = if peak > 1. { HOT } else { TEXT };
    d.right(x + 148., 13., 10., db(peak as f64), c);
    let law = v.studio.law();
    level(d, x + 33., 20., 28, peak, law.gain(peak));
    for (g, label) in law.few() {
        let tx = x + 35. + law.at(*g) * 112.;
        d.rect(tx, 32., 1., 3., 0., FAINT);
        d.center(tx, 40., 9., label, DIM);
    }
    d.hit(Action::Master, x - 2., 8., 34., 36.);
}
/// Horizontal meter in a well, `4 * n + 4` wide.
fn level(d: &mut Draw<'_>, x: f32, y: f32, n: usize, peak: f32, at: f32) {
    d.rect(x, y, n as f32 * 4. + 4., 11., 2., INK);
    let gap = d.unit().0;
    for i in 0..n {
        let t = (i + 1) as f32 / n as f32;
        let on = peak > 0.002 && at >= t - 0.5 / n as f32;
        let c = match on {
            false => METER_OFF,
            true if t > 0.9 => TEXT,
            true => mix(METER_LOW, HOT, t),
        };
        let from = x + 2. + i as f32 * 4.;
        let (l, r) = (d.px(from), d.px(from + 4.));
        d.rect(l, y + 2., r - l - gap, 7., 0., c);
    }
}

// ------------------------------------------------------------ arrangement

#[derive(Clone)]
struct Axis {
    x: f32,
    w: f32,
    start: f64,
    span: f64,
}
impl Axis {
    fn at(&self, frame: f64) -> f32 {
        self.x + ((frame - self.start) / self.span * self.w as f64) as f32
    }
    fn frame(&self, x: f32) -> f64 {
        self.start + (x - self.x) as f64 / self.w as f64 * self.span
    }
    fn px(&self, frames: f64) -> f32 {
        (frames / self.span * self.w as f64) as f32
    }
}

/// First steps for an empty session, over the lanes. Under a tall panel its
/// lines move closer together, and then the title goes.
fn welcome(d: &mut Draw<'_>, v: &View<'_>, cx: f32, (top, bottom): (f32, f32)) {
    let room = (bottom - top - 4.).min(164.);
    let titled = room >= 102.;
    let head = if titled { (room * 0.27).round() } else { 2. };
    let line = ((room - head) / 3.).floor().min(36.);
    let tall = (line - 4.).min(32.);
    let (w, h) = (392., head + line * 3. + if room < 164. { 2. } else { 12. });
    let (x, y) = (cx - w / 2., d.py((top + bottom - h) / 2.));
    d.bezel(x, y, w, h, 6., EDGE, PANEL);
    if titled {
        d.bold(x + 18., y + head * 0.55, 14., "Add your first track", TEXT);
    }
    let midi = Action::Tab(Tab::Tools(MIDI));
    let notes = match key_of(v, Action::Tab(Tab::Notes)) {
        k if k.is_empty() => say("Open MIDI tools, then Notes").into(),
        k => told!("Open MIDI tools, then {k} for the note grid", k),
    };
    for (n, (a, label, action)) in [
        (
            Action::Browse,
            say("Import audio, or drop a file here").into(),
            None,
        ),
        (
            Action::Record,
            say("Record from your input").to_string(),
            Some(Action::Record),
        ),
        (midi, notes, Some(midi)),
    ]
    .into_iter()
    .enumerate()
    {
        let keys = key_of(v, a);
        let ry = y + head + n as f32 * line;
        let mid = ry + tall / 2.;
        if let Some(a) = action {
            let hot = heat(v, a);
            d.rect(x + 10., ry, w - 20., tall, 4., mix(RAISED, FAINT, hot * 0.6));
            icon(d, Action::Next, x + w - 24., mid, MID);
            d.hit(a, x + 10., ry, w - 20., tall);
        }
        let cap = (tall - 2.).min(20.);
        d.bezel(x + 18., mid - cap / 2., 52., cap, 3., FAINT, WELL);
        let keys = fit(d, &keys, 11., 48.);
        d.center(x + 44., mid, 11., &keys, TEXT);
        let (label, size) = snug(d, &label, 12., w - 84. - if action.is_some() { 36. } else { 18. });
        d.text(x + 84., mid, size, &label, TEXT);
    }
}

fn toolbar(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32) {
    let several = v.arrange.clips.len();
    let timed = v.arrange.on == arrange::On::Time && v.arrange.range.is_some();
    d.shade(x, y, w, TOOLS - 1., STRIP_TOP, PANEL);
    d.rect(x, y + TOOLS - 1., w, 1., 0., INK);
    let (cy, h) = (y + 6., 23.);
    let clip = v
        .session
        .tracks
        .get(v.selected)
        .and_then(|t| t.lane.clips.get(v.clip))
        .filter(|c| !c.is_blank());
    let has = clip.is_some() || timed;
    // The engine splits inside a clip only.
    let inside =
        several > 1 || timed || clip.is_some_and(|c| c.start < v.cursor && v.cursor < c.end());
    let mut at = hands::arrange(d, v, x + 8., cy, h);
    let wide = room::or(28., 34.);
    let mut rx = x + w - 38. - wide * 5. - 20.;
    // Marked time has edits of its own in this place.
    let range = v.arrange.range.filter(|_| timed);
    if range.is_some() {
        at = hands::range(d, v, at, cy, h, rx - 20.);
    }
    // Names have to give way to the tools in a narrow window.
    let named = w > room::or(1180., 1340.);
    let own = [
        (Action::Split, lang::twice::arm::SPLIT_CLIP, 62., inside),
        (Action::Duplicate, "Duplicate", 92., has),
        (Action::Delete, "Delete", 72., has),
    ];
    let help = help::begins(v, x + w);
    for (a, label, bw, on) in own.into_iter().filter(|_| range.is_none()) {
        let (label, bw) = if named { (label, bw) } else { ("", wide) };
        // Beside the browser on a small screen the last ones have no room.
        // They have their keys.
        if at + bw > rx - 6. {
            break;
        }
        // Nor is there half of one beside the help.
        if help.is_some_and(|x| at < x && x < at + bw) {
            break;
        }
        button(d, v, a, at, cy, bw, h, label, false, on);
        at += bw + 4.;
    }
    window::button(d, v, x + w - 34., y + 5.);
    at += rows::key_button(d, v, at + 8., cy, h, rx - at - 24.);
    let info = match (range, clip) {
        (Some((a, b)), _) => told!("Marked  {bars} to {bars2}", bars = bars(v, a), bars2 = bars(v, b)),
        (None, Some(_)) if several > 1 => told!("{several} clips selected", several),
        (None, Some(c)) => told!(
            "Clip {clip}  {bars} to {bars2}",
            clip = v.clip + 1,
            bars = bars(v, c.start),
            bars2 = bars(v, c.end())
        ),
        _ => String::new(),
    };
    if d.measure(&info, 11.) < rx - at - 24. {
        d.text(at + 12., y + 17.5, 11., &info, MID);
    }
    for a in [
        Action::Previous,
        Action::Next,
        Action::ZoomOut,
        Action::ZoomIn,
        Action::Fit,
    ] {
        button(d, v, a, rx, cy, wide, h, "", false, true);
        rx += wide + if a == Action::Next { 12. } else { 2. };
    }
}

/// Labelled and finest grid steps in beats, thinned until each has room.
fn steps(axis: &Axis, bf: f64, meter: f64) -> (f64, f64) {
    let grow = |least: f32| {
        let mut step = meter;
        while axis.px(step * bf) < least && step < 1e6 {
            step *= 2.;
        }
        step
    };
    let bar = grow(52.);
    // Half bars only divide an even meter.
    let half = if meter > 2. && meter % 2. == 0. {
        2.
    } else {
        1.
    };
    let fine = [0.25, 0.5, 1., half]
        .into_iter()
        .find(|s| *s <= meter && axis.px(s * bf) >= 9.)
        .unwrap_or_else(|| grow(9.));
    (bar, fine.min(bar))
}
/// One grid line, placed in beats of the meter from the last meter change.
struct Line {
    x: f32,
    beat: f64,
    /// Labelled and finest steps in beats.
    bar: f64,
    fine: f64,
}
/// Frame where a section's lines stop. The last tempo runs on past the music.
fn until(sections: &[Section], i: usize) -> f64 {
    if i + 1 < sections.len() {
        sections[i].end as f64
    } else {
        f64::INFINITY
    }
}
/// Visible grid lines, restarting at every meter change. Sections
/// too narrow to see share a line, so a dense map costs no more than a wide view.
fn lines(axis: &Axis, sections: &[Section], mut f: impl FnMut(usize, Line)) {
    // Labels start at their line, so lines just out of view still count.
    let from = axis.start - 160. / axis.w.max(1.) as f64 * axis.span;
    let first = sections
        .partition_point(|s| s.end as f64 <= axis.start)
        .min(sections.len().saturating_sub(1));
    let mut last = f32::NEG_INFINITY;
    for (i, s) in sections.iter().enumerate().skip(first) {
        let start = s.frame as f64;
        if start > axis.start + axis.span {
            break;
        }
        let bf = beat(s);
        let (bar, fine) = steps(axis, bf, s.meter.max(1) as f64);
        let stop = until(sections, i);
        let end = axis.at(stop);
        // Beats are counted from the last meter change, in whatever tempo.
        let lead = s.lead / s.unit();
        // Its first frame is a whole one, so it may lie just beside its beat.
        let skip = match from > start {
            true => ((lead + s.gone(from) / s.unit()) / fine).floor(),
            false => (lead / fine - 1e-6).ceil(),
        } as u64;
        let goes_on = sections.get(i + 1).is_some_and(|n| n.lead > 0.);
        for n in skip..skip + 4000 {
            let beat = n as f64 * fine;
            let at = s.after(beat * s.unit() - s.lead);
            let x = axis.at(at);
            // The next section's own first line wins over a near miss.
            let late = match goes_on {
                true => at + 1. >= stop,
                false => beat > lead && (at + 1. >= stop || end - x < 4.),
            };
            if x > axis.x + axis.w || late {
                break;
            }
            if end - x >= 4. || x - last >= 4. {
                last = x;
                f(i, Line { x, beat, bar, fine });
            }
        }
    }
}
/// What a section changes. Empty when the whole session keeps one tempo.
fn change(sections: &[Section], i: usize) -> String {
    let s = &sections[i];
    let before = i.checked_sub(1).map(|k| &sections[k]);
    let tempo = before.map_or(sections.len() > 1, |b| b.to != s.bpm);
    let meter = before.map_or(sections.len() > 1, |b| {
        (b.meter, b.under) != (s.meter, s.under)
    });
    match (tempo, meter) {
        (true, true) => told!("{bpm} BPM  {signature}", bpm = s.bpm, signature = s.signature()),
        (true, false) => told!("{bpm} BPM", bpm = s.bpm),
        (false, true) => s.signature(),
        _ => String::new(),
    }
}
fn each(axis: &Axis, step: f64, mut f: impl FnMut(u64, f32)) {
    let first = (axis.start / step).floor().max(0.) as u64;
    // Bounded even if a session carries an extreme tempo.
    for n in first..first + 4000 {
        let x = axis.at(n as f64 * step);
        if x > axis.x + axis.w {
            break;
        }
        if x > axis.x - 80. {
            f(n, x);
        }
    }
}
fn grid(d: &mut Draw<'_>, axis: &Axis, sections: &[Section], y: f32, h: f32) {
    lines(axis, sections, |i, l| {
        let c = if i > 0 && l.beat == 0. {
            // Tempo and meter changes stand out from ordinary bars.
            GRID_CHANGE
        } else if l.beat % l.bar == 0. {
            GRID_BAR
        } else if l.beat % 1. == 0. && l.fine < 1. {
            GRID_BEAT
        } else {
            GRID_LOW
        };
        d.rect(l.x, y, 1., h, 0., c);
    });
}
fn ruler(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, sections: &[Section], x: f32, y: f32) {
    rows::corner(d, v, x, y);
    rows::flags(d, v, axis, y);
    // Bars and time lie below the strip of markers.
    let y = y + flag_h();
    let hot = heat(v, Action::Seek);
    d.shade(
        axis.x,
        y,
        axis.w,
        20.,
        mix(RULER_TOP, RIM_LOW, hot),
        RULER_LOW,
    );
    let tall = ruler_h() - flag_h();
    d.rect(axis.x, y + 20., axis.w, tall - 20., 0., BASE);
    d.rect(axis.x, y + tall - 1., axis.w, 1., 0., INK);
    rows::marked(d, v, axis, y + BARS, tall - BARS);
    d.clip(axis.x, y, axis.w, tall);
    // Labels stay clear of the previous one and inside their own section.
    let mut clear = f32::NEG_INFINITY;
    lines(axis, sections, |i, l| {
        let (s, x) = (&sections[i], l.x);
        let limit = axis.at(until(sections, i));
        let (px, meter) = (axis.px(beat(s)), s.meter.max(1) as u64);
        let whole = l.beat % 1. == 0.;
        let bar = s.bar + l.beat as u64 / meter;
        let quarter = l.beat as u64 % meter + 1;
        let (label, size, c) = if l.beat % l.bar == 0. {
            d.rect(x, y, 1., 20., 0., BAR_TICK);
            (bar.to_string(), 11., TEXT)
        } else {
            let t = if whole { 6. } else { 3. };
            d.rect(x, y + 20. - t, 1., t, 0., BEAT_TICK);
            // Close zoom has no bar line in view, so name beats and sixteenths.
            if whole && l.fine <= 1. && px >= 60. {
                (format!("{bar}.{quarter}"), 10., MID)
            } else if !whole && l.fine == 0.25 && px / 4. >= 60. {
                let six = (l.beat.fract() * 4.) as u64 + 1;
                (format!("{bar}.{quarter}.{six}"), 10., DIM)
            } else {
                return;
            }
        };
        let end = x + 5. + d.measure(&label, size);
        let tag = if l.beat == 0. {
            change(sections, i)
        } else {
            String::new()
        };
        if i > 0 && l.beat == 0. {
            // Flagged line, still visible where its label has no room.
            d.rect(x, y, 1., tall - 1., 0., TEXT);
            d.rect(x, y, 4., 3., 0., TEXT);
        }
        if x + 5. < clear || end + 2. > limit {
            return;
        }
        d.text(x + 5., y + 9., size, &label, c);
        clear = end + 4.;
        if !tag.is_empty() {
            let w = d.measure(&tag, 10.) + 10.;
            if end + 6. + w + 3. <= limit {
                d.bezel(end + 6., y + 2., w, 15., 3., FAINT, WELL);
                d.text(end + 11., y + 9.5, 10., &tag, TEXT);
                clear = end + 6. + w + 4.;
            }
        }
    });
    let sec = RATE as f64;
    let step = [
        0.1, 0.25, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 1800.,
    ]
    .into_iter()
    .find(|s| axis.px(s * sec) >= 72.)
    .unwrap_or(3600.);
    each(axis, step * sec, |n, x| {
        let s = n as f64 * step;
        d.rect(x, y + 20., 1., 5., 0., FAINT);
        let (m, r) = ((s / 60.) as u64, s % 60.);
        let label = if step < 1. {
            told!("{m}:{r:05.2}", m, r)
        } else {
            told!("{m}:{r:02.0}", m, r)
        };
        d.text(x + 5., y + 27., 10., &label, DIM);
    });
    d.restore();
}
/// Notes of one lane, summarised once per frame and shared by all its clips.
struct Score<'a> {
    notes: Cow<'a, [Note]>,
    /// Notes too long for the short look-back each clip uses.
    long: Vec<usize>,
    low: u8,
    high: u8,
    /// Source frames per tick.
    scale: f64,
    swing: f64,
    kind: Instrument,
    ink: Ink<'a>,
}
/// Longest note a clip finds by looking back from its first visible tick.
const REACH: u32 = BAR * 4;

fn score(t: &Track, tint: Tint) -> Option<Score<'_>> {
    let kind = instrument(t)?;
    if t.lane.has_appended_audio || t.media.frames == 0 {
        return None;
    }
    let (notes, scale) = match &t.lane.sequence {
        Some(s) => (
            Cow::Borrowed(s.notes.as_slice()),
            s.frames() as f64 / s.ticks().max(1) as f64,
        ),
        None => {
            let mut notes: Vec<Note> = t
                .lane
                .notes
                .iter()
                .map(|&(step, key, velocity)| Note {
                    expression: Default::default(),
                    ops: Default::default(),
                    tick: step as u32 * STEP,
                    key,
                    len: STEP,
                    velocity,
                })
                .collect();
            notes.sort_unstable();
            (Cow::Owned(notes), t.media.frames as f64 / BAR as f64)
        }
    };
    let (mut low, mut high, mut long) = (127, 0, vec![]);
    for (i, n) in notes.iter().enumerate() {
        (low, high) = (low.min(n.key), high.max(n.key));
        if n.len > REACH {
            long.push(i);
        }
    }
    Some(Score {
        notes,
        long,
        low: low.min(high),
        high,
        scale,
        swing: t.lane.swing as f64 / 100.,
        kind,
        ink: Ink::new(tint, Some(t), 0),
    })
}
impl Score<'_> {
    /// Source frame of a tick, delayed by swing exactly as it is rendered.
    fn frame(&self, c: &Clip, tick: u32) -> f64 {
        let (pair, half) = (STEP * 2, STEP as f64);
        let p = (tick % pair) as f64;
        let warped = if p < half {
            p * (1. + self.swing)
        } else {
            half * (1. + self.swing) + (p - half) * (1. - self.swing)
        };
        let at = (tick - tick % pair) as f64 + warped;
        match &c.flow {
            Some(f) => f.frame(at) as f64,
            None => at * self.scale,
        }
    }
    /// At most about `budget` notes from each group that may sound between two
    /// source frames. Dense passages are thinned by a pick that stays put while
    /// scrolling.
    fn visible(&self, c: &Clip, from: f64, to: f64, budget: usize) -> Vec<Note> {
        let tick = |x: f64| match &c.flow {
            Some(f) => f.tick(x),
            None => x / self.scale,
        };
        let first = (tick(from).max(0.) as u32).saturating_sub(STEP + REACH);
        let last = tick(to).max(0.) as u32 + STEP;
        let a = self.notes.partition_point(|n| n.tick < first);
        let b = a + self.notes[a..].partition_point(|n| n.tick < last);
        let mut out = vec![];
        let mut pick = |a: usize, b: usize, get: &dyn Fn(usize) -> Note| {
            let stride = (b - a).div_ceil(budget.max(1)).next_power_of_two();
            for block in a / stride..b.div_ceil(stride) {
                let i = block * stride + block * 7919 % stride;
                if (a..b).contains(&i) {
                    out.push(get(i));
                }
            }
        };
        pick(0, self.long.len(), &|i| self.notes[self.long[i]]);
        pick(a, b, &|i| self.notes[i]);
        out
    }
}

/// How far something steps back because it is not heard.
#[derive(Clone, Copy, PartialEq)]
enum Still {
    Heard,
    Muted,
    Off,
}
impl Still {
    fn shade(self, c: u32) -> u32 {
        match self {
            Self::Heard => c,
            Self::Muted => mix(c, ASH, 0.72),
            // What is deactivated is further away than what is only muted.
            Self::Off => mix(mix(c, ASH, 0.72), WELL, 0.45),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn clip(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    (i, k): (usize, usize),
    t: &Track,
    (c, end): (&Clip, u64),
    score: Option<&Score<'_>>,
    y: f32,
    h: f32,
) {
    let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
    let (vl, vr) = (l.max(axis.x), r.min(axis.x + axis.w));
    if vr <= vl {
        return;
    }
    if c.is_blank() {
        return;
    }
    let score = score.filter(|_| t.keys(c));
    let several = !v.arrange.clips.is_empty();
    let first = i == v.selected && k == v.clip;
    let on = if several {
        v.arrange.picked(i, k)
    } else {
        first
    };
    let live = audible(v, t) && !c.silent;
    let off = c.off || t.lane.rest.track;
    let still = match (live, off) {
        (_, true) => Still::Off,
        (false, _) => Still::Muted,
        _ => Still::Heard,
    };
    let hue = still.shade(clip_hue(v, i, c));
    let hot = heat(v, Action::Clip(i, k));
    // Keep rounded corners off-screen only as far as needed for huge clips.
    let (sl, sr) = (l.max(axis.x - 8.), (r - 1.).min(axis.x + axis.w + 8.));
    let w = (sr - sl).max(1.);
    let rad = 3f32.min(w / 2.);
    let body = mix(WELL, hue, 0.2 + hot * 0.08);
    d.rect(sl, y, w, h, rad, if on { TEXT } else { mix(INK, hue, 0.5) });
    // Even border on every side, one step heavier when selected.
    let (ux, uy) = d.unit();
    let edge = if on { 2. } else { 1. };
    let ((sl, sy, w, sh), (bx, by)) = (d.snap(sl, y, w, h), (ux * edge, uy * edge));
    if w > 2. * bx {
        d.rect(sl + bx, sy + by, w - 2. * bx, sh - 2. * by, rad - 1., body);
    }
    // A low clip is all title.
    let bar = title_of(h).unwrap_or(h - 2. * by);
    let cap = mix(hue, LIFT, if on { 0.18 } else { hot * 0.12 });
    if w > 2. * bx {
        d.rect(sl + bx, sy + by, w - 2. * bx, bar, 1., cap);
    }
    let (wy, wh) = (y + bar + 3., h - bar - 6.);
    d.clip(vl, y, vr - vl, h);
    let midi = score.is_some();
    let area = clips::Body {
        l: vl.max(l + 1.),
        r: vr.min(r - 2.),
        y: wy,
        h: wh,
        body,
        hue,
        still,
    };
    clips::content(d, axis, t, (c, end), score, &area);
    let inner = clips::Body {
        y: y + bar + by,
        h: h - bar - 2. * by,
        ..area
    };
    clips::covered(d, axis, (c, end), &inner);
    clips::turns(d, axis, t, c, &inner);
    stretch::waiting(d, v, (i, c), &inner);
    let at = |f: u64| axis.at(c.start as f64 + f as f64 - c.offset as f64);
    if on && !midi {
        audio::ticks(d, v, c, (vl, vr), (wy, wh), &at);
    }
    for (span, rise, shape) in [
        (c.fade_in, true, c.level.shape.0),
        (c.fade_out, false, c.level.shape.1),
    ] {
        if let Some((a, b)) = span.filter(|(a, b)| b > a) {
            let ink = mix(hue, LIFT, 0.55);
            audio::curve(d, (at(a), at(b)), (wy, wh), rise, shape, ink);
        }
    }
    if vr - vl > 26. && d.whole(y + 1. + bar / 2., 10.) {
        let max = vr - vl - 14.;
        let own = match c.cue().name.as_str() {
            "" => &t.lane.name,
            name => name,
        };
        let name = if c.off {
            told!("{name} (deactivated)", name = known(own))
        } else if c.silent {
            told!("{name} (muted)", name = known(own))
        } else {
            own.to_string()
        };
        let size = if bar >= 14. { 11. } else { 10. };
        let played = collected(t).unwrap_or_default();
        let hosted = t.lane.rigged().is_some() || t.lane.instrument().is_some();
        let tag = match score.map(|s| s.kind) {
            Some(_) if t.lane.mute_keys() => "Notes",
            Some(_) if hosted => &played,
            Some(Instrument::Drums) => "Drums",
            Some(Instrument::Sampler) => "Sampler",
            Some(Instrument::Synth) => "Synth",
            Some(Instrument::Patch) => &played,
            None => "",
        };
        // A low bar has no room below the tail of a letter.
        let mid = y + bar / 2. + if bar >= 14. { 1. } else { 0. };
        let sign = match c.linked() && max > 40. {
            true => clips::link(d, vl + 8., mid, size, ink_on(cap), cap),
            false => 0.,
        };
        // Its own curves, by what they do to those of the track.
        let kinds = c.curve_signs();
        if !kinds.is_empty() && max > 60. {
            d.text(vl + 8. + sign, mid, size, &kinds, ink_on(cap));
        }
        let sign = match !kinds.is_empty() && max > 60. {
            true => sign + d.measure(&kinds, size) + 5.,
            false => sign,
        };
        // A name makes room for the sign of a stretch mode.
        let (tag, keep) = match midi {
            true => (tag, 0.),
            false => stretch::tag(d, c, max - sign - d.measure(&name, size), max),
        };
        let name = fit(d, &name, size, max - sign - keep);
        d.text(vl + 8. + sign, mid, size, &name, ink_on(cap));
        let mut used = d.measure(&name, size) + sign + 12.;
        if !tag.is_empty() && used + d.measure(lang::own(tag), 10.) + 4. < max {
            d.right(vr - 8., mid, 10., lang::own(tag), ink_on(cap));
            used += d.measure(lang::own(tag), 10.) + 8.;
        }
        // Behind the name, or in a line of its own over the wave.
        let ink = mix(cap, ink_on(cap), 0.7);
        let at = vl + 8. + sign + d.measure(&name, size) + 12.;
        comment::beside(d, &c.comment, at, y + 1. + bar / 2., max - used, ink);
    }
    comment::corner(d, &c.comment, vr - 1., y + uy, ink_on(cap));
    d.restore();
    d.hit(Action::Clip(i, k), vl, y, vr - vl, h);
    let events = !midi && events::tall(v, (i, k), c, inner.h);
    if events {
        events::strip(d, v, axis, (i, k), c, &inner);
    }
    if let Some(done) = v.studio.split_of(t, c) {
        stems::progress(d, done, (vl, vr), (y + bar + by, h - bar - 2. * by));
    }

    // Trim grips: only where the real edge is in view.
    let grip = 8f32.min((r - l) / 4.);
    if grip < 2. {
        return;
    }
    for (a, edge, x0) in [
        (Action::Left(i, k), l, l),
        (Action::Right(i, k), r - 1., r - 1. - grip),
    ] {
        if edge < axis.x || edge > axis.x + axis.w {
            continue;
        }
        let hot = heat(v, a);
        if hot > 0. {
            d.rect(x0, y, grip, h, 2., TEXT);
            d.rect(x0 + grip / 2. - ux / 2., y + h / 2. - 6., 1., 12., 0., INK);
        } else if grip >= 6. {
            let c = if on { TEXT } else { mix(body, hue, 0.9) };
            d.rect(
                x0 + grip / 2. - 1.,
                y + bar + (h - bar) / 2. - 6.,
                2.,
                12.,
                1.,
                c,
            );
        }
        let a0 = x0.max(axis.x);
        // Below the title the edges are those of the events.
        let h = if events { bar } else { h };
        d.hit(a, a0, y, (x0 + grip).min(axis.x + axis.w) - a0, h);
    }
    let alone = on && !several;
    audio::handles(d, v, axis, (i, k), c, (y + bar + uy, h - bar), alone);
}
/// One mirrored silhouette per clip, with a brighter core for depth.
#[allow(clippy::too_many_arguments)]
fn waveform(
    d: &mut Draw<'_>,
    axis: &Axis,
    t: &Track,
    c: &Clip,
    (l, r): (f32, f32),
    y: f32,
    h: f32,
    ink: u32,
    ghost: bool,
) {
    let media = t.media_of(c);
    let peaks = &media.peaks;
    if peaks.is_empty() || r - l < 1. || h < 3. {
        return;
    }
    let src = |x: f32| (axis.frame(x) - c.start as f64 + c.offset as f64).max(0.);
    let bin = axis.px(PEAK as f64);
    // One sample per physical column, and a silent line of whole pixels.
    let step = 1. / d.sx;
    if c.reel.is_some() && bin > step {
        // Close up, every event has a wave of its own.
        let window = |x: f32| axis.frame(x).max(0.) as u64;
        let parts = c.stretches((window(l), window(r) + 1), (r - l) as usize + 2);
        for e in parts.unwrap_or_default() {
            let l = l.max(axis.at(e.start as f64));
            let r = r.min(axis.at(e.end() as f64));
            waveform(d, axis, t, &e, (l, r), y, h, ink, ghost);
        }
        return;
    }
    let from = (l * d.sx).floor();
    let n = (r * d.sx - from).ceil() as usize;
    let thin = d.unit().1 / 2.;
    let mid = d.py(y + h / 2. - thin) + thin;
    let mut top = Vec::with_capacity(n * 2 + 2);
    let mut core = Vec::with_capacity(n * 2 + 2);
    for i in 0..=n {
        let x = ((from + i as f32) * step).clamp(l, r);
        let p = if c.reel.is_some() {
            c.crest(media, (src(x) as u64, src(x + step) as u64))
        } else if bin > step {
            // Zoomed past the peak resolution: join bin centres.
            let f = (src(x) / PEAK as f64 - 0.5).max(0.);
            let a = (f as usize).min(peaks.len() - 1);
            let b = (a + 1).min(peaks.len() - 1);
            peaks[a] + (peaks[b] - peaks[a]) * f.fract() as f32
        } else {
            let a = ((src(x) / PEAK as f64) as usize).min(peaks.len() - 1);
            let b = ((src(x + step) / PEAK as f64) as usize).clamp(a + 1, peaks.len().max(a + 1));
            peaks[a..b].iter().copied().fold(0., f32::max)
        };
        // Soft curve keeps quiet material readable.
        let p = (p * fade(c, src(x))).clamp(0., 1.).powf(0.6);
        let a = (p * h / 2.).max(thin);
        top.push((x, a));
        core.push((x, a * 0.5));
    }
    let shape = |half: &[(f32, f32)]| -> Vec<(f32, f32)> {
        let up = half.iter().map(|&(x, a)| (x, mid - a));
        up.chain(half.iter().rev().map(|&(x, a)| (x, mid + a)))
            .collect()
    };
    d.poly(&shape(&top), ink);
    if !ghost {
        d.poly(&shape(&core), mix(ink, LIFT, 0.28));
    }
}

fn lamp(d: &mut Draw<'_>, x: f32, y: f32, on: bool) {
    d.circle(x, y, 5., INK);
    if on {
        d.circle(x, y, 4., LAMP_RIM);
        d.circle(x, y, 3., RED);
        d.circle(x - 0.7, y - 0.8, 1.1, SPARK);
    } else {
        hollow(d, x, y, 4.);
    }
}
/// Where one was, while the keys are somewhere else: its corners, where the
/// focus has all four sides.
fn corners(d: &mut Draw<'_>, (x, y, w, h): (f32, f32, f32, f32), c: u32) {
    let (x, y, w, h) = d.snap(x, y, w, h);
    let (ux, uy) = d.unit();
    let (l, t) = ((w / 4.).clamp(2. * ux, 6.), (h / 4.).clamp(2. * uy, 6.));
    for (cx, lx) in [(x, x), (x + w - ux, x + w - l)] {
        for (cy, ly) in [(y, y), (y + h - uy, y + h - t)] {
            d.rect(lx, cy, l, uy, 0., c);
            d.rect(cx, ly, ux, t, 0., c);
        }
    }
}
/// What is off is a ring and not only darker.
fn hollow(d: &mut Draw<'_>, x: f32, y: f32, r: f32) {
    d.circle(x, y, r, MID);
    d.circle(x, y, r - 1., WELL);
}

// ------------------------------------------------------------ lower panel

fn lower(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    d.rect(0., y, w, h, 0., BASE);
    d.shade(0., y, w, room::or(30., 36.), BAR_HIGH, BAR_LOW);
    d.rect(0., y, w, 1., 0., BAR_EDGE);
    d.rect(0., y + room::or(30., 36.), w, 1., 0., INK);
    let end = tabs(d, v, w, y);
    if let Some((i, t)) = current(v).filter(|_| v.tab != Tab::Mixer && w - end > 116.) {
        let mut label = t.lane.name.clone();
        if let Some(range) = device::range(v, w).filter(|_| v.tab == Tab::Devices) {
            // The name gives way, and then the word that the tab says as well.
            let room = (w - end - 76.).min(320.);
            let [range, short] = range;
            let whole = told!("{range}, {label}", range, label);
            let all = [whole, range, short];
            let fits = |l: &&String| d.measure(l, 11.) <= room;
            label = all.iter().find(fits).unwrap_or(&all[2]).clone();
        }
        let name = fit(d, &label, 11., (w - end - 76.).min(320.));
        let x = w - 42. - d.measure(&name, 11.);
        d.text(x, y + 16., 11., &name, TEXT);
        d.rect(x - 14., y + 12., 8., 8., 2., hue(v, i));
    }
    window::button(d, v, w - 34., y + 4.);
    let bar = room::or(31., 37.);
    let (y, h) = (y + bar, h - bar);
    let row = v.studio.sway_strip();
    let h = if row { h - STRIP } else { h };
    let first = d.hits.len();
    let bar = hands::strip(d, v, w, y, h);
    let (y, h) = (y + bar, h - bar);
    match v.tab {
        Tab::Devices => devices(d, v, w, y, h),
        Tab::Mixer => mixer::draw(d, v, 0., y, w, h),
        Tab::Notes if carried::help(d, v, w, y, h) => {}
        Tab::Notes if v.studio.events_shown() => events::draw(d, v, w, y, h),
        Tab::Notes if audio::shown(v) => audio::draw(d, v, w, y, h),
        Tab::Notes => roll::draw(d, v, w, y, h),
        Tab::Tools(page) => tools(d, v, page, w, y, h),
    }
    if row {
        modulation::page_marks(d, v, first);
        modulation::strip(d, v, 0., w, y + h);
    }
}
/// Panel tabs, each with its shortcut. Returns the right edge.
fn tabs(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) -> f32 {
    // Long keys stay out of the narrow tabs. The status line names them.
    let short = |tab| {
        let key = key_of(v, Action::Tab(tab));
        if key.chars().count() > 3 || w < 1100. {
            String::new()
        } else {
            key
        }
    };
    let mut all = vec![
        (Tab::Devices, short(Tab::Devices), "Devices"),
        (Tab::Mixer, short(Tab::Mixer), "Mixer"),
        (
            Tab::Notes,
            short(Tab::Notes),
            if audio::shown(v) || v.studio.events_shown() {
                "Audio"
            } else {
                "Notes"
            },
        ),
    ];
    for (i, page) in v.pages.iter().enumerate() {
        all.push((Tab::Tools(i), short(Tab::Tools(i)), page));
    }
    // Words of another language may need the room of the keys.
    let long = |all: &[(Tab, String, &str)]| {
        let one = |(_, k, l): &(Tab, String, &str)| d.measure(own(k), 9.) + 17. + d.measure(known(l), 11.);
        all.iter().map(one).sum::<f32>() > w - 166.
    };
    if lang::now().is_some() && long(&all) {
        all.iter_mut().for_each(|a| a.1.clear());
    }
    // Key, gap and label.
    let widths: Vec<f32> = all
        .iter()
        .map(|(_, k, l)| d.measure(k, 9.) + 6. + d.measure(known(l), 11.))
        .collect();
    let count = all.len() as f32;
    let gaps = count * 3. + 14.;
    // Leave room for the track name. Padding gives way first, then labels.
    let room = w - 12. - 140. - gaps;
    let sum = widths.iter().sum::<f32>();
    let pad = ((room - sum) / count).clamp(8., 24.);
    let scale = (room / (sum + pad * count)).min(1.);
    // Of long words in another language the longest give way first.
    let most = match lang::now().is_some() && scale < 1. {
        true => even(widths.iter().map(|w| w + pad), room),
        false => f32::MAX,
    };
    let mut x = 12.;
    for (n, ((tab, key, label), natural)) in all.iter().zip(widths).enumerate() {
        if n == 3 {
            d.rect(x + 5., y + 9., 1., 14., 0., EDGE);
            x += 14.;
        }
        let tw = if most < f32::MAX { (natural + pad).min(most) } else { (natural + pad) * scale };
        let tab = *tab;
        let (on, hot) = (v.tab == tab, heat(v, Action::Tab(tab)));
        let (high, mid) = (room::or(28., 34.), y + room::or(17., 20.));
        if on {
            let ((x, y, w, h), (ux, uy)) = (d.snap(x, y + 4., tw, high), d.unit());
            d.rect(x, y, w, h, 4., EDGE);
            d.rect(x + ux, y + uy, w - 2. * ux, h - uy, 3., BASE);
            d.rect(x + ux, y, w - 2. * ux, 2., 1., RED);
        } else if hot > 0. {
            d.rect(x, y + 5., tw, 23., 4., TAB_HOVER);
        }
        let kw = d.measure(key, 9.) + 6.;
        let label = fit(d, known(label), 11., tw - kw - 7.);
        let at = x + (tw - kw - d.measure(&label, 11.)) / 2.;
        let lit = on || hot > 0.;
        d.text(at, mid, 9., key, if lit { MID } else { DIM });
        d.text(at + kw, mid, 11., &label, if lit { TEXT } else { MID });
        d.hit(Action::Tab(tab), x, y + 2., tw, high);
        x += tw + 3.;
    }
    x
}
/// Titled group panel of a tool page.
fn card(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, title: impl Show) {
    let title = &title.said();
    d.bezel(x, y, w, h, 5., EDGE, PANEL);
    let least = SIZES[SIZES.len() - 1];
    let long = d.measure_bold(title, least) > w - 20.;
    match title.rsplit_once(' ').filter(|_| long) {
        Some((a, b)) => {
            for (part, down) in [(a, 9.), (b, 20.)] {
                let part = fit_bold(d, own(part), least, w - 20.);
                d.bold(x + 10., y + down, least, &part, TEXT);
            }
        }
        None => {
            let (title, size) = snug_bold(d, title, 11., w - 20.);
            d.bold(x + 10., y + 13., size, &title, TEXT);
        }
    }
}
fn tools(d: &mut Draw<'_>, v: &View<'_>, page: usize, w: f32, y: f32, h: f32) {
    match page {
        0 if v.studio.start_shown() => return start::draw(d, v, w, y, h),
        0 if v.studio.stock_shown() => return templates::draw(d, v, w, y, h),
        LAUNCHER => return launcher::draw(d, v, w, y, h),
        MODULATORS if !v.tools.is_empty() => return modulation::draw(d, v, w, y, h),
        CURVE => return curve::draw(d, v, w, y, h),
        KEYS => return keys_page::draw(d, v, w, y, h),
        MIDI if !v.tools.is_empty() => {
            if let Some(p) = v.studio.control_panel() {
                return controllers::draw(d, v, &p, w, y, h);
            }
            if let Some(n) = v.note.as_ref().filter(|n| notefx::draws(n)) {
                return notefx::draw(d, v, n, w, y, h);
            }
            if v.studio.container_open() {
                return nest::container(d, v, w, y, h);
            }
            if let Some(s) = &v.instrument {
                return instrument::draw(d, v, s, w, y, h);
            }
        }
        PATCH if !v.patch.list && !v.session.tracks.is_empty() => {
            return patch::draw(d, v, w, y, h);
        }
        _ if v.device.open => return device::draw(d, v, w, y, h),
        _ if v.results.is_some() => return exchange::draw(d, v, w, y, h),
        _ => {}
    }
    if v.tools.is_empty() {
        let name = v.pages.get(page).copied().unwrap_or("This page");
        let body = if v.session.tracks.is_empty() {
            START
        } else {
            "Select another track or clip to change what this page offers."
        };
        empty(d, w, y, h, &told!("{name} has no controls here", name = known(name)), body);
        return;
    }
    if page == 0 && v.tools[0].group == "Display system" {
        // Its cards say more than others, and share columns early.
        return tiles(d, v, w, y, h, 210., 4);
    }
    tiles(d, v, w, y, h, NARROW, MANY);
}
/// Height of a control and of the cards that hold them.
fn row_height(v: &View<'_>, h: f32) -> (f32, f32) {
    let cards = v.tools.chunk_by(|a, b| a.group == b.group);
    let rows = cards.map(|c| folded(c.len(), h).1).max().unwrap_or(4).max(4) as f32;
    let row = ((h - 48.) / rows).min(48.);
    (row, rows * row + 32.)
}
/// How many columns a card with so many controls needs so that none gets too
/// low, and how many rows it has then.
fn folded(count: usize, h: f32) -> (usize, usize) {
    let fit = (((h - 48.) / FLAT) as usize).max(4);
    let columns = count.div_ceil(fit).max(1);
    (columns, count.div_ceil(columns))
}
/// The controls of a page over a width that starts at the left edge.
fn cards(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    tiles(d, v, w, y, h, 0., MANY);
}
/// The same with cards that share a column where they would be narrower than
/// `least`, as long as there are more columns than `many`.
fn tiles(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32, least: f32, many: usize) {
    // Consecutive tools with one heading share a card, keeping their indices.
    let mut groups: Vec<Vec<(usize, &Tool)>> = vec![];
    for (i, tool) in v.tools.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if g[0].1.group == tool.group => g.push((i, tool)),
            _ => groups.push(vec![(i, tool)]),
        }
    }
    // A long card may have two columns of its own.
    let parts = |c: &[Vec<(usize, &Tool)>]| folded(c[0].len(), h).0;
    let units = |all: &[Vec<Vec<(usize, &Tool)>>]| all.iter().map(|c| parts(c)).sum::<usize>();
    let wide = |n: usize| ((w - 24. - 10. * (n as f32 - 1.)) / n as f32).min(360.);
    let rows = |c: &[Vec<(usize, &Tool)>]| c.iter().map(|g| folded(g.len(), h).1).sum::<usize>();
    let most = groups.iter().map(|g| folded(g.len(), h).1).max().unwrap_or(0);
    // What is left for a row below so many headings.
    let share = |cards: usize, rows: usize| (h - 6. - 42. * cards as f32) / rows as f32;
    // Short neighbours share it. The order of the controls stays.
    let joined = |low: f32| {
        let mut columns: Vec<Vec<_>> = groups.iter().map(|g| vec![g.clone()]).collect();
        while columns.len() > many && wide(units(&columns)) < least {
            let both = |i: &usize| rows(&columns[*i]) + rows(&columns[*i + 1]);
            let cards = |i: &usize| columns[*i].len() + columns[*i + 1].len();
            let fits = |i: &usize| {
                let row = share(cards(i), both(i));
                let short = parts(&columns[*i]) + parts(&columns[*i + 1]) == 2;
                short && (row >= low || both(i) <= most && row >= FLAT)
            };
            let pairs = (0..columns.len() - 1).filter(fits);
            let Some(i) = pairs.min_by_key(both) else {
                break;
            };
            let next = columns.remove(i + 1);
            columns[i].extend(next);
        }
        columns
    };
    let gapped = |columns: &[Vec<Vec<(usize, &Tool)>>]| {
        let unit = wide(units(columns));
        let across = |c: &Vec<_>| (unit + 10.) * parts(c) as f32 - 10.;
        if unit >= least {
            return (columns.iter().map(across).collect::<Vec<f32>>(), 10.);
        }
        // No room for equal ones: each is as wide as what it says.
        let need = |t: &Tool| d.measure(&t.label, 11.) + d.measure(&t.value, 11.) + 48.;
        let most = |c: &Vec<Vec<(usize, &Tool)>>| {
            let all = c.iter().flatten().map(|(_, t)| need(t));
            all.fold(SLIM, f32::max).ceil() * parts(c) as f32
        };
        let needs: Vec<f32> = columns.iter().map(most).collect();
        let gap = 8.;
        let room = w - 24. - gap * (needs.len() as f32 - 1.);
        (shared(&needs, room), gap)
    };
    let lowest = |columns: &[Vec<Vec<(usize, &Tool)>>]| {
        let joint = columns.iter().filter(|c| c.len() > 1);
        // A heading and a gap more for every card below the first.
        joint.fold(row_height(v, h).0, |row, c| row.min(share(c.len(), rows(c))))
    };
    // Whether every name and every value finds room, below or beside the other.
    let says = |columns: &[Vec<Vec<(usize, &Tool)>>]| {
        let row = lowest(columns);
        let two = row - spare(row) >= TWICE;
        let (widths, _) = gapped(columns);
        columns.iter().zip(widths).all(|(c, cw)| {
            let inner = (cw - 8.) / parts(c) as f32 - 31.;
            c.iter().flatten().all(|(_, t)| {
                let (a, b) = (d.measure(&t.label, TINY), d.measure(&t.value, TINY));
                if two { a.max(b) <= inner } else { a + b + 8. <= inner }
            })
        })
    };
    // Lower rows only where that leaves more to read.
    let mut columns = joined(LOW[0]);
    if !says(&columns) {
        let low = joined(LOW[1]);
        if says(&low) {
            columns = low;
        }
    }
    let (widths, gap) = gapped(&columns);
    let (y, row, mut tall) = (y + 8., lowest(&columns), row_height(v, h).1);
    if columns.iter().any(|c| c.len() > 1) {
        // As high as the highest column with such rows.
        let height = |c: &Vec<_>| rows(c) as f32 * row + 42. * c.len() as f32 - 10.;
        let least = most.max(4) as f32 * row + 32.;
        tall = columns.iter().map(height).fold(least, f32::max);
    }
    let mut x = 12.;
    for (column, cw) in columns.iter().zip(widths) {
        let mut top = y;
        for (k, group) in column.iter().enumerate() {
            let (parts, deep) = folded(group.len(), h);
            let h = match k + 1 == column.len() {
                true => y + tall - top,
                false => d.py(group.len() as f32 * row + 32.),
            };
            card(d, x, top, cw, h, group[0].1.group);
            let own = (cw - 8.) / parts as f32;
            for (n, (i, t)) in group.iter().enumerate() {
                let (c, r) = ((n / deep) as f32, (n % deep) as f32);
                let high = row - spare(row);
                tool(d, v, *i, t, x + 8. + c * own, top + 26. + r * row, own - 8., high);
            }
            top += h + 10.;
        }
        x += cw + gap;
    }
}
/// Divide `room` among columns that need so much. What is left goes to all of
/// them, and what is missing comes from the widest.
fn shared(needs: &[f32], room: f32) -> Vec<f32> {
    let sum: f32 = needs.iter().sum();
    if sum <= room {
        let more = (room - sum) / needs.len() as f32;
        return needs.iter().map(|n| n + more).collect();
    }
    let (mut order, mut left) = (needs.to_vec(), room);
    order.sort_by(f32::total_cmp);
    let mut most = 0.;
    for (i, n) in order.iter().enumerate() {
        most = left / (order.len() - i) as f32;
        if *n > most {
            break;
        }
        left -= n;
    }
    needs.iter().map(|n| n.min(most)).collect()
}
/// Cards narrower than this cut some of what they say. A page with no more
/// than so many cards stays as it is.
const NARROW: f32 = 200.;
/// The narrowest card that is still easy to hit.
const SLIM: f32 = 168.;
const MANY: usize = 6;
/// The lowest rows that can still be read and hit, with the gap below them: as
/// a rule, and where a page says more that way.
const LOW: [f32; 2] = [23., 20.5];
/// The gap below a row. Where rows are low it gives way first.
fn spare(row: f32) -> f32 {
    (row - 18.).clamp(2.5, 5.)
}
/// A control of this height has its value below its name.
const TWICE: f32 = 20.;
/// The smallest letters of a control.
const TINY: f32 = SIZES[SIZES.len() - 1];
/// The least height of a row whose text stays on its control.
const FLAT: f32 = 18.5;
/// What the settings need above the usual height, so that short cards can
/// share a column.
pub const SETTINGS: f32 = 84.;
/// What they may take from the least height of the arrangement for that. Other
/// pages that ask for more than the usual height get half of it.
const LENT: f32 = 45.;
/// The label and the value of a control in shorter words, and the size at which
/// both have room.
fn shorter(d: &Draw<'_>, t: &Tool, room: f32) -> Option<(String, String, f32)> {
    lang::now()?;
    let short = |text: &str| lang::shorter(text).map_or_else(|| text.into(), String::from);
    let (label, value) = (short(&t.label.said()), short(&t.value));
    let wide = |s: f32| d.measure(own(&label), s) + d.measure(own(&value), s);
    let size = SIZES.into_iter().find(|s| !value.is_empty() && wide(*s) <= room)?;
    Some((label, value, size))
}
#[allow(clippy::too_many_arguments)]
fn tool(d: &mut Draw<'_>, v: &View<'_>, i: usize, t: &Tool, x: f32, y: f32, w: f32, h: f32) {
    let a = Action::Tool(i);
    if v.focus == Some(i) {
        // Ring sits outside the key, clear of its own border.
        d.rect(x - 3., y - 2., w + 6., h + 5., 5., TEXT);
        d.rect(x - 1., y - 0.5, w + 2., h + 2., 4., INK);
    }
    key_face(d, x, y, w, h, t.active, LIT, heat(v, a));
    if t.active {
        // Shape as well as colour marks an active control.
        d.rect(x + 4., y + 6., 3., h - 11., 1., HOT);
    }
    if t.level > 0. {
        let c = if t.level >= 1. { HOT } else { RED };
        d.rect(x + 13., y + h - 5., (w - 23.) * t.level.min(1.), 2., 0., c);
    }
    let (left, inner, cy) = (x + 13., w - 23., y + h / 2.);
    let gap = 8.;
    let ink = if t.active { HOT } else { MID };
    // Half the name of a key helps nobody. It gives way to the label.
    let keys = ["Ctrl+", "Alt+", "Shift+"].map(|k| say(k).trim_end_matches('+'));
    let key = keys.iter().any(|k| t.value.strip_prefix(k).is_some_and(|rest| rest.starts_with(' ')));
    let both = |d: &Draw<'_>, size: f32| {
        let used = d.measure(&t.value, size);
        d.measure(&t.label, size) + if used > 0. { used + gap } else { 0. }
    };
    let fits = SIZES.into_iter().find(|s| both(d, *s) <= inner);
    let least = SIZES[SIZES.len() - 1];
    // A choice in words is shown whole or not at all, or in its shorter wording.
    let less = match d.measure(&t.value, least) <= inner {
        true => None,
        false => lang::shorter(&t.value),
    };
    let says = less.as_deref().unwrap_or(&t.value);
    let choice = t.value.starts_with(char::is_alphabetic) && d.measure(own(says), least) <= inner;
    // Two lines need more height where letters have signs above them.
    let signs = lang::now().is_some() && !(t.label.said().is_ascii() && t.value.is_ascii());
    let low = if signs { 22. } else { TWICE };
    if let Some(size) = fits.filter(|s| !key || *s == SIZES[0]) {
        d.text(left, cy, size, &t.label, TEXT);
        d.right(left + inner, cy, size, &t.value, ink);
    } else if !key && h >= low {
        // One below the other, and a long one in two lines where they fit.
        let mut lines = vec![];
        let label = t.label.said();
        for (text, ink) in [(&*label, TEXT), (&*t.value, ink)] {
            let long = d.measure(own(text), least) > inner;
            match text.rsplit_once(' ').filter(|_| long && h >= 34.) {
                Some((a, b)) => lines.extend([(a, ink), (b, ink)]),
                None => lines.push((text, ink)),
            }
        }
        if h < 46. {
            lines.truncate(3);
        }
        let low = (h * 0.46).min(14.).min((h - 2.) / lines.len() as f32);
        // Signs above the letters keep off the tails of the line before.
        let step = if signs { low.max((h / lines.len() as f32).min(12.)) } else { low };
        let mut at = cy - step * (lines.len() as f32 - 1.) / 2.;
        for (text, ink) in lines {
            let (text, size) = snug(d, own(text), 10f32.min(low - 1.).max(least), inner);
            d.text(left, at, size, &text, ink);
            at += step;
        }
    } else if let Some((label, value, size)) = shorter(d, t, inner - gap).filter(|_| !key) {
        // Longer words have a shorter wording for where there is so little room.
        d.text(left, cy, size, &label, TEXT);
        d.right(left + inner, cy, size, &value, ink);
    } else if !key
        && choice
        && (says.contains(' ') || d.measure(&t.label, least) > inner + 6.)
    {
        // Too low for both. A choice in some words says by itself what it is of.
        // One word, such as On or Open, could be anybody's.
        let (value, size) = snug(d, own(says), 11., inner);
        d.text(left, cy, size, &value, ink);
    } else {
        // A name that needs it goes closer to the edge. In another language a
        // label and a value that are both too long share the room.
        let near = d.measure(&t.label, least) > inner;
        let (alone, size) = snug(d, &t.label, 11., inner + if near { 6. } else { 0. });
        let cut = *alone != *t.label.said();
        let (label, size) = match lang::now().is_some() && !key && !choice && cut {
            true => snug(d, &t.label, 11., share(d, &t.label, &t.value, (9., 9.), inner, gap)),
            false => (alone, size),
        };
        d.text(left, cy, size, &label, TEXT);
        let spare = inner - d.measure(&label, size) - gap;
        if !key && !choice && spare > 24. {
            let value = fit(d, &t.value, size, spare);
            d.right(left + inner, cy, size, &value, ink);
        }
    }
    modulation::tool_marks(d, v, i, x, y, w, h);
    d.hit(a, x, y, w, h);
}
fn empty(d: &mut Draw<'_>, w: f32, y: f32, h: f32, title: impl Show, body: impl Show) {
    let title = &title.said();
    let body = &body.said();
    d.center(w / 2., y + h / 2. - 9., 14., title, TEXT);
    d.center(w / 2., y + h / 2. + 12., 11., body, MID);
}
pub fn fx_name(fx: Fx) -> &'static str {
    match fx {
        Fx::Filter => "Filter",
        Fx::Drive => "Drive",
        Fx::Delay => "Delay",
        Fx::Dry => "Dry",
    }
}
/// Dial position and calibrated readout for a device's main parameter.
fn amount(dev: &Device) -> (f32, String) {
    let a = dev.amount;
    match dev.fx {
        Fx::Filter => (
            ((a.max(30.) / 30.).ln() / (20000f64 / 30.).ln()) as f32,
            if a >= 1000. {
                told!("{number:.2} kHz", number = a / 1000.)
            } else {
                told!("{a:.0} Hz", a)
            },
        ),
        Fx::Drive => ((a / 24.) as f32, told!("{a:.1} dB", a)),
        Fx::Delay => (((a - 0.0625) / 1.9375) as f32, told!("{a:.2} beats", a)),
        Fx::Dry => (0., String::new()),
    }
}

fn devices(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32, h: f32) {
    if current(v).is_none() {
        empty(d, w, y, h, "No track to shape yet", START);
        return;
    }
    let list = nest::width(w);
    nest::panel(d, v, list, y, h);
    device::row(d, v, list, w, y, h);
}
#[allow(clippy::too_many_arguments)]
fn device(d: &mut Draw<'_>, v: &View<'_>, k: usize, dev: &Device, x: f32, y: f32, w: f32, h: f32) {
    let ((sx, sy, sw, sh), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    let (ix, iw) = (sx + ux, sw - 2. * ux);
    d.rect(sx, sy + uy, sw, sh + uy, 6., INK);
    d.bezel(x, y, w, h, 6., PLATE_RIM, PLATE);
    d.rect(ix, sy + uy, iw, 12., 5., PLATE_TOP);
    d.shade(ix, sy + 6., iw, sh - 12., PLATE_TOP, PLATE);
    let ry = d.py(y + 29.);
    d.rect(ix, ry, iw, uy, 0., SEAM);
    d.rect(ix, ry + uy, iw, uy, 0., GLINT);
    let a = Action::ToggleFx(k);
    key(d, x + 9., y + 6., 46., 18., false, RED, heat(v, a));
    lamp(d, x + 20., y + 15., dev.enabled);
    d.text(
        x + 30.,
        y + 15.,
        10.,
        if dev.enabled { "On" } else { "Off" },
        TEXT,
    );
    d.hit(a, x + 6., y + 3., 52., 24.);
    d.bold(
        x + 66.,
        y + 15.,
        12.,
        fx_name(dev.fx),
        if dev.enabled { TEXT } else { MID },
    );
    let kind = match dev.fx {
        Fx::Filter => "Low pass 12 dB/oct",
        Fx::Drive => "Soft saturation",
        Fx::Delay => "Tempo synced echo",
        Fx::Dry => "",
    };
    let named = d.measure_bold(fx_name(dev.fx), 12.);
    let (kind, size) = told(d, &[kind], 11., w - 90. - named);
    d.right(x + w - 12., y + 15., size, kind, DIM);

    let accent = if dev.enabled { RED } else { IDLE };
    let r = ((h - 128.) / 2.5).clamp(26., 38.);
    let cy = y + 31. + (h - 31.) / 2. - 5.;
    let (value, readout) = amount(dev);
    let (gy, gh) = (y + 40., h - 50.);
    let act = Action::Amount(k);
    match dev.fx {
        Fx::Filter => {
            control(
                d,
                v,
                act,
                x + 60.,
                cy,
                r,
                "Cutoff",
                value,
                &readout,
                ("30", "20k"),
                accent,
            );
            response(d, dev, x + 122., gy, w - 134., gh, accent);
        }
        Fx::Drive => {
            control(
                d,
                v,
                act,
                x + 58.,
                cy,
                r,
                "Drive",
                value,
                &readout,
                ("0", "24"),
                accent,
            );
            transfer(d, dev, x + 116., gy, w - 128., gh, accent);
        }
        Fx::Delay => {
            // Three dials beside each other, also in a narrow pane.
            let step = (r * 2.9).max(88.).min((w - 112.) / 2.);
            let r = r.min(step / 2.6);
            control(
                d,
                v,
                act,
                x + 56.,
                cy,
                r,
                "Time",
                value,
                &readout,
                ("1/16", "2"),
                accent,
            );
            let fb = told!("{feedback:.0} %", feedback = dev.feedback);
            let f = Action::Feedback(k);
            control(
                d,
                v,
                f,
                x + 56. + step,
                cy,
                r,
                "Feedback",
                dev.feedback as f32 / 85.,
                &fb,
                ("0", "85"),
                accent,
            );
            let m = told!("{mix:.0} %", mix = dev.mix);
            let a = Action::Mix(k);
            control(
                d,
                v,
                a,
                x + 56. + step * 2.,
                cy,
                r,
                "Mix",
                dev.mix as f32 / 100.,
                &m,
                ("0", "100"),
                accent,
            );
            let gx = x + 56. + step * 2.5 + 8.;
            echoes(d, dev, gx, gy, x + w - 12. - gx, gh, accent);
        }
        Fx::Dry => {}
    }
}
fn screen(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    let ((x, y, w, h), uy) = (d.snap(x, y, w, h), d.unit().1);
    d.rect(x, y + uy, w, h, 4., SCREEN_EDGE);
    d.bezel(x, y, w, h, 4., INK, WELL);
}
/// The engine's biquad low pass, evaluated at its own coefficients.
fn gain_db(cutoff: f64, freq: f64) -> f64 {
    let fs = RATE as f64;
    let tau = std::f64::consts::TAU;
    let w0 = tau * cutoff.min(fs * 0.49) / fs;
    let alpha = w0.sin() / (2. * 10f64.powf(1. / 20.));
    let c = w0.cos();
    let (b, a0) = ((1. - c) / 2., 1. + alpha);
    let w = tau * freq / fs;
    let (re, im) = (
        a0 - 2. * c * w.cos() + (1. - alpha) * (2. * w).cos(),
        2. * c * w.sin() - (1. - alpha) * (2. * w).sin(),
    );
    // |1 + 2z + z^2| = 2 + 2 cos w
    20. * (b * (2. + 2. * w.cos()) / re.hypot(im)).max(1e-9).log10()
}
fn response(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 28., y + 7., x + w - 8., y + h - 18.);
    let fx = |f: f64| l + (r - l) * ((f / 20.).ln() / 1000f64.ln()) as f32;
    let dy = |g: f64| t + (b - t) * ((12. - g) / 48.) as f32;
    let mut curve = vec![];
    let n = (r - l) as usize;
    for i in 0..=n {
        let f = 20. * 1000f64.powf(i as f64 / n.max(1) as f64);
        let g = gain_db(dev.amount, f);
        curve.push((l + i as f32, dy(g.clamp(-36., 12.))));
        if g < -36. {
            break;
        }
    }
    let end = curve.last().map_or(l, |p| p.0);
    let mut fill = curve.clone();
    fill.extend([(end, b), (l, b)]);
    d.poly(&fill, if dev.enabled { TINT } else { GHOST_FILL });
    for g in [12, 0, -12, -24, -36] {
        let yy = d.py(dy(g as f64));
        d.rect(
            l,
            yy,
            r - l,
            1.,
            0.,
            if g == 0 { ZERO_LINE } else { SCREEN_LINE },
        );
        let label = if g > 0 {
            told!("+{g}", g)
        } else {
            g.to_string()
        };
        d.right(l - 5., yy + 0.5, 9., &label, DIM);
    }
    // A narrow card has room for the tens alone.
    let tight = fx(100.) - fx(50.) < 24.;
    for (f, label) in [
        (50., "50"),
        (100., "100"),
        (200., ""),
        (500., "500"),
        (1000., "1k"),
        (2000., ""),
        (5000., "5k"),
        (10000., "10k"),
    ] {
        let xx = d.px(fx(f));
        d.rect(xx, t, 1., b - t, 0., SCREEN_GRID);
        if !(tight && label.starts_with('5')) {
            d.center(xx, b + 9., 9., label, DIM);
        }
    }
    let cx = fx(dev.amount.clamp(20., 20000.));
    let left = cx - d.unit().0 / 2.;
    let mut yy = t;
    while yy < b {
        d.rect(left, yy, 1., 2., 0., mix(WELL, accent, 0.65));
        yy += 5.;
    }
    d.path(&curve, 5., mix(WELL, accent, 0.3));
    d.path(&curve, 2., accent);
    let cy = dy(gain_db(dev.amount, dev.amount.min(20000.)).clamp(-36., 12.));
    d.circle(cx, cy, 5.5, WELL);
    d.circle(cx, cy, 4.5, TEXT);
    d.circle(cx, cy, 2.5, accent);
}
/// Saturation curve as rendered: tanh over a clamped input, then -4 dB.
fn transfer(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 8., y + 8., x + w - 8., y + h - 18.);
    let (cx, cy) = ((l + r) / 2., (t + b) / 2.);
    for i in 0..=4 {
        let k = i as f32 / 4.;
        let c = if i == 2 { ZERO_LINE } else { SCREEN_GRID };
        d.rect(l + (r - l) * k, t, 1., b - t, 0., c);
        d.rect(l, t + (b - t) * k, r - l, 1., 0., c);
    }
    let pre = 10f32.powf(dev.amount as f32 / 20.);
    let post = 10f32.powf(-4. / 20.);
    let mut curve = vec![];
    let n = (r - l) as usize;
    for i in 0..=n {
        let q = i as f32 / n.max(1) as f32 * 2. - 1.;
        let o = (q * pre).clamp(-1., 1.).tanh() * post;
        curve.push((l + i as f32, cy - o / 0.55 * (b - t) / 2.));
    }
    let mut fill = curve.clone();
    fill.extend([(r, cy), (l, cy)]);
    d.poly(&fill, if dev.enabled { TINT } else { GHOST_FILL });
    d.path(&curve, 5., mix(WELL, accent, 0.3));
    d.path(&curve, 2., accent);
    d.circle(cx, cy, 2., TEXT);
    crate::paint::fitting::caption("In to out", w.max(52.));
    d.center(cx, b + 9., 10., "In to out", DIM);
}
/// Dry hit and its repeats, positioned in beats at their mixed levels.
fn echoes(d: &mut Draw<'_>, dev: &Device, x: f32, y: f32, w: f32, h: f32, accent: u32) {
    if w < 60. {
        return;
    }
    screen(d, x, y, w, h);
    let (l, t, r, b) = (x + 12., y + 10., x + w - 10., y + h - 18.);
    let beats = if dev.amount > 1. { 8. } else { 4. };
    let at = |k: f32| l + (r - l) * k / beats;
    for k in 0..=beats as usize {
        let xx = d.px(at(k as f32));
        d.rect(xx, t, 1., b - t, 0., LINE_LOW);
        if beats < 5. || k % 2 == 0 {
            d.center(xx, b + 9., 10., k.to_string(), DIM);
        }
    }
    d.rect(l, b, r - l, 1., 0., ZERO_LINE);
    let (mix_, fb) = (dev.mix as f32 / 100., dev.feedback as f32 / 100.);
    // Square root spread keeps the tail of a quiet mix legible.
    let tall = |g: f32| (b - t) * g.clamp(0., 1.).sqrt();
    let mut tips = vec![];
    let mut n = 1;
    while n <= 128 && n as f32 * dev.amount as f32 <= beats {
        let g = mix_ * fb.powi(n - 1);
        if g < 0.0005 {
            break;
        }
        tips.push((at(n as f32 * dev.amount as f32), tall(g)));
        n += 1;
    }
    if tips.len() > 1 {
        let line: Vec<_> = tips.iter().map(|&(x, g)| (x, b - g)).collect();
        d.path(&line, 1., mix(WELL, accent, 0.45));
    }
    let dry = tall(1. - mix_);
    d.rect(l - 1.5, b - dry, 3., dry, 1., MID);
    for (x, g) in tips {
        let x = d.px(x);
        d.rect(x - 3., b - g, 6., g, 1., mix(WELL, accent, 0.4));
        d.rect(x - 1., b - g, 2., g, 1., accent);
        d.circle(x, b - g, 2.8, mix(accent, LIFT, 0.3));
    }
}

// ------------------------------------------------------------ status line

fn hint(a: Action) -> &'static str {
    match a {
        Action::Play => "Play or pause",
        Action::Stop => "Stop playback",
        Action::Loop => "Loop the arrangement",
        Action::Save => "Save the project",
        Action::Export => "Export a new audio file to Music/TrackCraft/Skia",
        Action::Undo => "Undo the last edit",
        Action::Redo => "Redo the last undone edit",
        Action::Snap => "Snap edits to the grid",
        Action::ZoomIn => "Zoom in on the timeline",
        Action::ZoomOut => "Zoom out of the timeline",
        Action::Fit => "Fit the arrangement in view",
        Action::Split => "Split the selected clip at the playhead",
        Action::Duplicate => "Duplicate the selected clip",
        Action::Delete => "Delete the selected clip",
        Action::Record => "Start or stop recording",
        Action::Resize => "Drag up or down to resize the panels",
        Action::Tool(_) | Action::Activate(_) => "Use this control",
        Action::Focus(_) => "Move focus",
        Action::New => "New project",
        Action::Browse => "Open files",
        Action::Tab(_) => "Show this panel",
        Action::Select(_) => {
            "Click selects, drag moves this track, Ctrl or Shift+click selects more"
        }
        Action::Mute(_) => "Mute this track",
        Action::Solo(_) => {
            "Solo this track, Shift+click it alone, Ctrl+click beside others, right-click keeps it from being silenced"
        }
        Action::Volume(_) => {
            "Drag up or down to set track volume. In the mixer, right-click sets 0 dB"
        }
        Action::Pan(_) => "Drag left or right to pan",
        Action::Master => "Drag up or down to set master volume",
        Action::ToggleFx(_) => "Turn this device on or off",
        Action::Amount(_) | Action::Feedback(_) | Action::Mix(_) => "Drag up or down to adjust",
        Action::Seek => "Click or drag to move the playhead. The seconds below mark time",
        Action::Clip(..) => {
            "Drag to move, also to other tracks. Ctrl+drag copies, Ctrl or Shift+click selects more"
        }
        Action::FadeIn(..) => "Drag to fade in, right-click for another curve",
        Action::FadeOut(..) => "Drag to fade out, right-click for another curve",
        Action::Left(..) => "Drag to trim the start, with Alt to stretch",
        Action::Right(..) => "Drag to trim the end, with Alt to stretch",
        Action::ScrollUp => "Show earlier tracks",
        Action::ScrollDown => "Show later tracks",
        Action::Previous => "Scroll the timeline left",
        Action::Next => "Scroll the timeline right",
        Action::Curve => {
            "Click adds or moves a point, Shift+drag selects, Alt+drag bends, right click deletes"
        }
        Action::Auto(part) => curve::describe(part),
        Action::Arrange(part) => rows::describe(part),
        Action::Strip(part) => mixer::describe(part),
        Action::Project(part) => tabs::describe(part),
        Action::Start(part) => start::describe(part),
        Action::Stock(part) => templates::describe(part),
        Action::Window(part) => crate::studio::windows::describe(part),
        Action::Piano(part) => piano::describe(part),
        Action::Touch(part) => fingers::describe(part),
        Action::Tempo(part) => tempo_lane::describe(part),
        Action::Inspect(part) => inspector::describe(part),
        Action::Hand(part) => hands::describe(part),
        _ => "Use this control",
    }
}
/// The same for the ears, see `studio/access/names.rs`.
pub fn said(v: &View<'_>, a: Action) -> String {
    spoken(v, a)
}
/// What a spot does, in one line. Tool text is spelled out in full, since a
/// narrow key may shorten it.
fn spoken(v: &View<'_>, a: Action) -> String {
    match a {
        Action::Tool(i) => match v.tools.get(i) {
            Some(t) if t.value.is_empty() => told!("{group}, {label}", group = t.group, label = t.label),
            Some(t) => told!("{group}, {label}: {value}", group = t.group, label = t.label, value = t.value),
            None => String::new(),
        },
        Action::Roll(part) => roll::describe(v, part),
        Action::Grid(part) => launcher::describe(v, part),
        Action::Cell(i) => instrument::describe(v, i),
        Action::Sampler(part) => sampler::describe(v, part),
        Action::Device(part) => device::describe(v, part),
        Action::Nest(part) => v.studio.nest_about(part),
        Action::Rows(part) => notefx::rows::describe(v, part),
        Action::Pins(part) => crate::studio::pins::describe(part),
        Action::Patch(part) => patch::describe(v, part),
        Action::Sway(part) => modulation::describe(v, part),
        Action::Wave(part) => audio::describe(v, part),
        Action::Event(part) => events::describe(v, part),
        Action::Carried(part) => carried::describe(v, part),
        Action::Strip(part) => mixer::spoken(v, part),
        Action::Arrange(arrange::Part::Strand(part)) => strands::spoken(v, part),
        Action::Overlay(_) => String::new(),
        Action::Curves(part) => curves::describe(v, part),
        Action::Tables(part) => tables::describe(v, part),
        Action::Library(part) => browser::describe(part),
        a => say(hint(a)).into(),
    }
}
/// Processor load of the engine, up to `right`. Returns what is left. A mark
/// stays at the highest load, and late blocks are counted beside it.
fn load(d: &mut Draw<'_>, v: &View<'_>, right: f32, y: f32) -> f32 {
    let Some(r) = v.load else { return right };
    let open = Action::Command(commands::index("go.engine") as u16);
    let label = match r.late {
        0 => told!("Load {now:.0}%", now = r.now * 100.),
        n => told!("Load {now:.0}%, {n} late", now = r.now * 100., n),
    };
    // Room for three digits, so that nothing beside it moves with the load.
    let room = d.measure(&label, 11.).max(d.measure("Load 100%", 11.));
    let bar = 40.;
    let x = d.px(right - room - bar - 22.);
    let (cy, hot) = (y + FOOT / 2. + 0.5, heat(v, open));
    let late = r.late > 0 || r.peak >= 1.;
    let ink = if late { HOT } else { mix(DIM, TEXT, hot) };
    d.text(x + bar + 8., cy, 11., &label, ink);
    let (bx, by, bw, bh) = d.snap(x, y + 9., bar, 7.);
    d.rect(bx, by, bw, bh, 0., COST_WELL);
    let full = |at: f32| at.clamp(0., 1.) * bw;
    if r.now > 0.002 {
        let c = if r.now >= 1. { HOT } else { RED };
        d.rect(bx, by, full(r.now), bh, 0., c);
    }
    let ux = d.unit().0;
    let mark = full(r.peak).max(ux) - ux;
    d.rect(bx + mark, by, ux, bh, 0., if late { HOT } else { TEXT });
    d.hit(open, x - 4., y + 1., bar + room + 16., FOOT - 1.);
    x - 12.
}
fn footer(d: &mut Draw<'_>, v: &View<'_>, w: f32, y: f32) {
    d.rect(0., y, w, FOOT, 0., STATUS);
    d.rect(0., y, w, 1., 0., STATUS_EDGE);
    let cy = y + FOOT / 2. + 0.5;
    let live = v.playing || v.recording;
    d.circle(15., cy, 3., if live { RED } else { FAINT });
    // The way to every action, for the pointer and as a reminder of its key.
    let open = Action::Command(commands::index("help.palette") as u16);
    let label = match key_of(v, open) {
        k if k.is_empty() => say("Commands").into(),
        k => told!("Commands  {k}", k),
    };
    let bw = d.measure(&label, 11.) + 20.;
    let bx = w - bw - 6.;
    key(d, bx, y + 3., bw, FOOT - 5., false, RED, heat(v, open));
    d.center(bx + bw / 2., cy, 11., &label, TEXT);
    d.hit(open, bx, y + 1., bw, FOOT - 1.);
    // What fader moves do, while they are written.
    let (state, color) = match v.auto.mode {
        _ if v.piano.on => (say("Letters play notes, Esc ends").to_string(), HOT),
        0 => {
            let own = v.session.chosen.hz();
            let own = crate::audio::khz(own);
            match v.converted {
                None => (told!("{own} stereo", own), DIM),
                Some(rate) => (told!("{own}, device {rate}", own, rate = crate::audio::khz(rate)), DIM),
            }
        }
        n => {
            let what = if v.auto.writing { "writing" } else { "armed" };
            (told!("{with} {what}", with = curve::MODES[n], what), HOT)
        }
    };
    d.right(bx - 12., cy, 11., &state, color);
    let right = bx - 24. - d.measure(&state, 11.);
    let right = load(d, v, right, y);
    // Focus speaks up only while its page is showing.
    let page = matches!(v.tab, Tab::Tools(_));
    let focus = v.focus.filter(|_| page).map(Action::Tool);
    let about = v.active.or(v.hover).or(focus).map(|a| {
        let mut text = match a {
            _ if sync_mark::at(a) => sync_mark::describe(v),
            // These are registered actions, which say it better.
            Action::Command(_) | Action::Tab(_) => String::new(),
            Action::Tool(_) if v.tab == Tab::Tools(HELP) => String::new(),
            Action::Hand(p) if p != crate::studio::tools::Part::Strip => String::new(),
            a => hands::use_of(v, a).map_or_else(|| spoken(v, a), Into::into),
        };
        if let Some(help) = commands::explain(v, a) {
            let tool = matches!(a, Action::Tool(_));
            if text.is_empty() {
                text = help.about;
            } else if tool && !help.about.is_empty() {
                text = told!("{text}   •   {about}", text, about = help.about);
            }
            if !help.keys.is_empty() {
                text = told!("{text} ({keys})", text, keys = help.keys);
            }
        }
        text
    });
    let about = about.filter(|t| !t.is_empty());
    // What was said last has the whole line unless something else is told.
    let room = if about.is_some() { w * 0.45 } else { right - 38. };
    let status = fit(d, own(v.status), 11., room);
    d.text(26., cy, 11., &status, TEXT);
    if let Some(text) = about {
        let text = fit(d, &text, 11., right - 26. - d.measure(&status, 11.) - 30.);
        d.right(right, cy, 11., &text, MID);
    }
}
