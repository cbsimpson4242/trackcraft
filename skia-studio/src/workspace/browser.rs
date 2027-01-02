// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing for the browser: the panel beside the arrangement, the window over
//! it, and the form for descriptions. Its state lives in `studio/browser.rs`.
use super::*;
use crate::{
    session::library::{
        query::{Facet, Order},
        Item, What,
    },
    studio::browser::{Form, Key, Part, Place, RESULTS},
};

/// Width of the panel.
pub const PANEL: f32 = 304.;
/// Height of a result, which has two lines.
const ROW: f32 = 34.;
const VALUE: f32 = 18.;
#[path = "inside.rs"]
pub mod inside;

const VALUES: usize = 6;
/// What lies above the results, in the panel and in the window.
const HEAD_PANEL: f32 = 122.;
const HEAD_POPUP: f32 = 248.;
const FOOT_POPUP: f32 = 36.;
const DETAILS: f32 = 142.;
const LEAST: f32 = 560.;
const FIELD: f32 = 34.;

/// The panel keeps the details of a result out where there is little room.
fn details(h: f32) -> f32 {
    if h >= HEAD_PANEL + DETAILS + 4. * ROW {
        DETAILS
    } else {
        0.
    }
}
/// Results in view in a panel this high.
pub fn panel_rows(h: f32) -> usize {
    ((h - HEAD_PANEL - details(h) - 2.) / ROW).max(1.) as usize
}
fn popup_height(h: f32) -> f32 {
    // Before the first drawing nobody knows how high the window is.
    let h = if h < 300. { LEAST } else { h };
    (h - 48.).min(820.)
}
pub fn popup_rows(h: f32) -> usize {
    ((popup_height(h) - HEAD_POPUP - FOOT_POPUP - 4.) / ROW).max(1.) as usize
}
/// Share of the width of the window for a column. In the smallest window they are
/// points: as many as the longest name there that comes with the program needs,
/// beside the number of its results.
fn share(f: Facet) -> f32 {
    match f {
        Facet::Collection => 106.,
        Facet::Kind => 118.,
        Facet::Category => 128.,
        Facet::Tag => 89.,
        Facet::Creator => 92.,
        Facet::Device => 130.,
        Facet::Key => 90.,
        Facet::Tempo => 115.,
        Facet::Rating => 118.,
        Facet::Source => 98.,
    }
}
/// Values of a column in view in the window.
pub fn value_rows() -> usize {
    VALUES
}

/// The panel at the right, below the header.
pub(super) fn panel(d: &mut Draw<'_>, v: &View<'_>, w: f32) {
    if v.studio.browser.shown != Some(Place::Panel) || v.studio.browser_width() == 0. {
        return;
    }
    let (x, y, h) = (d.px(w - PANEL), TOP, v.studio.panel_height());
    if h < ROW {
        return;
    }
    let b = &v.studio.browser;
    let keys = v.studio.browser_keyed() && !v.studio.browser_over();
    d.rect(x, y, PANEL, h, 0., PANEL_FACE);
    d.rect(x, y, 1., h, 0., if keys { RED } else { EDGE });
    d.hit(Action::Library(Part::Panel), x, y, PANEL, h);
    d.clip(x, y, PANEL, h);
    let (left, width) = (x + 9., PANEL - 18.);
    d.bold(left, y + 16., 12., "Browser", if keys { TEXT } else { MID });
    let mut right = x + PANEL - 8.;
    let keyed = [
        (Key::Close, "Close", false),
        (Key::Swap, "Window", false),
        (Key::All, if v.studio.parading() { "Stop" } else { "All" }, v.studio.parading()),
        (Key::Auto, "Hear", v.settings.browser.hear),
        (Key::Fit, "In tempo", v.settings.browser.fit),
    ];
    // As wide while it says "Stop", so that nothing beside it moves.
    let wide = |(k, label, _): &(Key, &'static str, bool)| {
        let word = if *k == Key::All { "Stop" } else { label };
        d.measure(word, 10.).max(d.measure(label, 10.)) + 10.
    };
    let wide = keyed.each_ref().map(wide);
    // Longer words share the room that the heading leaves.
    let free = right - left - d.measure_bold("Browser", 12.) - 10. - 3. * keyed.len() as f32;
    let share = (free / wide.iter().sum::<f32>()).min(1.);
    for ((k, label, lit), kw) in keyed.into_iter().zip(wide) {
        let kw = kw * share;
        right -= kw;
        small(d, v, k, right, y + 6., kw, label, lit);
        right -= 3.;
    }
    if let Some(i) = &b.inside {
        inside::panel(d, v, i, (x, y, PANEL, h), keys);
        return d.restore();
    }
    let search = |d: &mut Draw<'_>| {
        let on = keys && b.focus == RESULTS;
        field(
            d,
            left,
            y + 32.,
            width,
            28.,
            &b.filter.text,
            "Search names, tags, creators",
            on,
        );
        if on && b.fresh {
            // The next letter takes its place.
            let old = fit(d, &b.filter.text, 12., width - 24.);
            let ow = d.measure(&old, 12.);
            d.rect(d.px(left + 8.), y + 37., ow + 4., 18., 2., LIT);
            d.text(left + 10., y + 46., 12., &old, HOT);
        }
        d.hit(Action::Library(Part::Field), left, y + 32., width, 28.);
    };
    search(d);
    // One column at a time, in place of the results.
    let column = (b.focus < RESULTS).then_some(b.focus);
    let cy = y + 66.;
    arrow(d, v, Key::Across(-1), left, cy, b.focus > 0);
    arrow(
        d,
        v,
        Key::Across(1),
        left + width - 24.,
        cy,
        b.focus < RESULTS,
    );
    let (title, side) = match column {
        Some(k) => (
            say(Facet::ALL[k].name()).to_string(),
            say("Enter chooses").to_string(),
        ),
        None if b.filter.count() == 0 => (say("Results").into(), say("Filters: arrows").into()),
        None => (say("Results").into(), count(b.filter.count(), "filter")),
    };
    d.bezel(left + 28., cy, width - 56., 22., 4., EDGE, WELL);
    d.text(left + 37., cy + 11., 11., &title, TEXT);
    d.right(left + width - 37., cy + 11., 10., &side, MID);
    let a = Action::Library(Part::Do(Key::Side(1)));
    d.hit(a, left + 28., cy, width - 56., 22.);
    summary(d, v, left, y + 94., width);
    let top = y + HEAD_PANEL;
    let shown = panel_rows(h);
    match column {
        Some(k) => {
            let row = ROW * shown as f32;
            let fit = (row / 24.) as usize;
            values(d, v, k, (left, top, width), 24., shown.min(fit), keys);
        }
        None => {
            results(d, v, (left, top, width), shown, keys);
        }
    }
    let low = details(h);
    if low > 0. {
        let ly = y + h - low;
        d.rect(x + 1., ly, PANEL - 1., 1., 0., RULE);
        if let Some(item) = b.item() {
            let sound = (left, ly + 8., width, low - 12.);
            about(d, v, item, sound, true);
        }
    }
    d.restore();
}
const PANEL_FACE: u32 = crate::theme::PANEL;

/// Whatever covers everything else.
pub(super) fn over(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let b = &v.studio.browser;
    let room = help::beside_panel(v, w);
    if b.shown == Some(Place::Popup) {
        cover(d, w, h);
        popup(d, v, room, h);
    }
    if let Some(form) = &b.form {
        cover(d, w, h);
        fields(d, v, form, room, h);
    }
}
/// A result on its way, over the panel that it would be put in.
pub(super) fn carried(d: &mut Draw<'_>, v: &View<'_>) {
    let b = &v.studio.browser;
    let here = v.studio.carried_here();
    if let Some(i) = b.inside.as_ref().filter(|_| here) {
        inside::carried(d, i);
    }
    if let Some(c) = b.carry.as_ref().filter(|c| c.begun && here) {
        if let Some((_, h)) = c.goal {
            d.rect(h.x, h.y, h.w, 2., 0., RED);
            d.rect(h.x, h.y + h.h - 2., h.w, 2., 0., RED);
            d.rect(h.x, h.y, 2., h.h, 0., RED);
            d.rect(h.x + h.w - 2., h.y, 2., h.h, 0., RED);
        }
        let name = fit(d, c.item.called(), 11., 200.);
        let nw = d.measure(&name, 11.) + 20.;
        let (x, y) = (d.px(c.at.0 + 12.), d.py(c.at.1 + 10.));
        d.bezel(x, y, nw, 22., 4., EDGE, RAISED);
        d.text(x + 10., y + 11., 11., &name, TEXT);
    }
}
fn count(n: usize, one: &'static str) -> String {
    arrange::count(n, one)
}
fn cover(d: &mut Draw<'_>, w: f32, h: f32) {
    d.veil(0., 0., w, h, 150);
    d.hit(Action::Library(Part::Backdrop), 0., 0., w, h);
}
fn window(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    d.bezel(x - 1., y - 1., w + 2., h + 2., 9., INK, INK);
    d.bezel(x, y, w, h, 8., FRAME, PANEL_FACE);
    d.hit(Action::Library(Part::Panel), x, y, w, h);
}
#[allow(clippy::too_many_arguments)]
pub(super) fn field(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32, text: impl Show, empty: &str, on: bool) {
    let said = text.said();
    let text: &str = &said;
    d.bezel(x, y, w, h, 4., if on { MID } else { EDGE }, WELL);
    let cy = y + h / 2.;
    let left = x + 10.;
    let room = w - 20.;
    // The end that is typed stays in view.
    let mut shown: &str = text;
    while d.measure(own(shown), 12.) > room && !shown.is_empty() {
        let next = shown.char_indices().nth(1).map_or(shown.len(), |c| c.0);
        shown = &shown[next..];
    }
    if text.is_empty() {
        let empty = fit(d, known(empty), 12., room - 4.);
        d.text(left + 4., cy, 12., &empty, DIM);
    } else {
        d.text(left, cy, 12., own(shown), TEXT);
    }
    if on {
        let end = d.px(left + d.measure(own(shown), 12.) + 1.);
        d.caret(end, cy - 8., 16.);
    }
}
#[allow(clippy::too_many_arguments)]
fn small(d: &mut Draw<'_>, v: &View<'_>, k: Key, x: f32, y: f32, w: f32, label: impl Show, lit: bool) {
    let label = &label.said();
    let a = Action::Library(Part::Do(k));
    key(d, x, y, w, 19., lit, LIT, heat(v, a));
    d.center(
        x + w / 2.,
        y + 10.,
        10.,
        label,
        if lit { HOT } else { TEXT },
    );
    d.hit(a, x, y, w, 20.);
}
fn arrow(d: &mut Draw<'_>, v: &View<'_>, k: Key, x: f32, y: f32, on: bool) {
    let a = Action::Library(Part::Do(k));
    key(
        d,
        x,
        y,
        24.,
        21.,
        false,
        LIT,
        if on { heat(v, a) } else { 0. },
    );
    let way = if matches!(k, Key::Across(d) if d < 0) {
        -1.
    } else {
        1.
    };
    let (cx, cy, ink) = (x + 12., y + 11., if on { TEXT } else { FAINT });
    d.poly(
        &[
            (cx + 4. * way, cy),
            (cx - 3. * way, cy - 4.5),
            (cx - 3. * way, cy + 4.5),
        ],
        ink,
    );
    if on {
        d.hit(a, x, y, 24., 22.);
    }
}
/// How many there are, and how they are sorted.
fn summary(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32) {
    let b = &v.studio.browser;
    let mut text = b.total();
    if b.busy() {
        let files = b.found.as_ref().map_or(0, |f| f.from.files);
        text = told!("{text}, reading {count}", text, count = count(files, "file"));
    }
    if !b.marked.is_empty() {
        text = told!("{marked} marked", marked = b.marked.len());
    }
    let label = told!("Sort: {order}", order = b.order.name());
    let widest = Order::ALL.iter().map(|o| d.measure(o.name(), 10.));
    let kw = widest.fold(0., f32::max) + d.measure("Sort: ", 10.) + 16.;
    let text = fit(d, &text, 11., w - kw - 10.);
    d.text(x + 1., y + 10., 11., &text, MID);
    small(d, v, Key::Order(1), x + w - kw, y, kw, &label, false);
}
pub(super) fn thumb(
    d: &mut Draw<'_>,
    (x, y, h): (f32, f32, f32),
    top: usize,
    shown: usize,
    count: usize,
    bar: bool,
) {
    if count <= shown || shown == 0 {
        return;
    }
    let size = (h * shown as f32 / count as f32).max(24.).min(h);
    let at = (h - size) * top as f32 / (count - shown) as f32;
    d.rect(x, y, 4., h, 2., WELL);
    d.rect(x, y + at.min(h - size), 4., size, 2., FAINT);
    if bar {
        d.hit(Action::Library(Part::Bar), x - 4., y, 12., h);
    }
}
/// The values of a column, with how many results each has.
fn values(
    d: &mut Draw<'_>,
    v: &View<'_>,
    k: usize,
    (x, y, w): (f32, f32, f32),
    line: f32,
    shown: usize,
    keys: bool,
) {
    let b = &v.studio.browser;
    let all = b.column(k);
    let (at, top) = b.values[k];
    let chosen = b.filter.chosen(Facet::ALL[k]);
    let size = if line > 20. { 11. } else { 10. };
    let room = w - if all.len() > shown { 7. } else { 0. };
    for (n, (name, count)) in all.iter().skip(top).take(shown).enumerate() {
        let ry = y + n as f32 * line;
        let a = Action::Library(Part::Value(k as u8, n as u16));
        let on = chosen.contains(name);
        let here = keys && b.focus == k && top + n == at;
        if on {
            d.rect(x, ry, room, line - 1., 3., TINT);
            d.rect(x + 1., ry + 3., 2., line - 7., 0., RED);
        } else if heat(v, a) > 0. {
            d.rect(x, ry, room, line - 1., 3., RAISED);
        }
        if here {
            frame(d, x, ry, room, line - 1.);
        }
        let cy = ry + (line - 1.) / 2.;
        let number = count.to_string();
        d.right(x + room - 4., cy, 9., &number, DIM);
        let (name, size) = snug(d, Facet::ALL[k].word(name), size, room - 16. - d.measure(&number, 9.));
        let ink = match (on, *count) {
            (true, _) => TEXT,
            (_, 0) => DIM,
            _ => MID,
        };
        d.text(x + 7., cy, size, &name, ink);
        d.hit(a, x, ry, room, line);
    }
    if all.is_empty() {
        // Beside the help, the columns are narrow.
        let fits = |t: &&'static str| d.measure(t, 10.) <= w - 11.;
        let word = ["Nothing yet", "None"].into_iter().find(fits);
        d.text(x + 7., y + line / 2., 10., word.unwrap_or("-"), DIM);
    }
    thumb(
        d,
        (x + w - 4., y, line * shown as f32),
        top,
        shown,
        all.len(),
        false,
    );
}
/// A line around what the keys are on, for eyes that cannot tell the fills
/// apart.
fn frame(d: &mut Draw<'_>, x: f32, y: f32, w: f32, h: f32) {
    let ((x, y, w, h), (ux, uy)) = (d.snap(x, y, w, h), d.unit());
    d.rect(x, y, w, uy, 0., TEXT);
    d.rect(x, y + h - uy, w, uy, 0., TEXT);
    d.rect(x, y, ux, h, 0., TEXT);
    d.rect(x + w - ux, y, ux, h, 0., TEXT);
}
/// A full star, or only the outline of one.
fn star(d: &mut Draw<'_>, x: f32, y: f32, full: bool, c: u32) {
    let r = if full { 6. } else { 5.5 };
    let point = |i: usize| {
        let r = if i.is_multiple_of(2) { r } else { r * 0.45 };
        polar(x, y, r, i as f32 * 36. - 90.)
    };
    let all: Vec<_> = (0..11).map(point).collect();
    match full {
        true => d.poly(&all, c),
        false => d.path(&all, 1., c),
    }
}
/// One colour for each family of things.
fn hue_of(what: What) -> u32 {
    use crate::session::preset::Kind as K;
    match what {
        What::Device => MID,
        What::Preset(K::Instrument | K::Patch) => TEAL,
        What::Preset(K::Kit | K::Drum | K::Pattern) => ORANGE,
        What::Preset(K::Notes | K::Modulator | K::Curve | K::Shape | K::Table) => VIOLET,
        What::Preset(K::Track | K::Clip) => PINK,
        What::Preset(_) => BLUE,
        What::Sample | What::Midi => GREEN,
        What::Project | What::Plugin => RED,
    }
}
fn round(x: f64) -> String {
    let x = (x * 100.).round() / 100.;
    told!("{x}", x)
}
/// What matters about a result of this kind.
pub fn facts(i: &Item) -> String {
    let mut out = vec![say(i.what.name()).to_string()];
    let a = &i.about;
    if !a.category.is_empty() {
        out.push(lang::known(&a.category).words().into());
    }
    let f = &i.facts;
    if i.what == What::Sample && f.seconds > 0. {
        out.push(told!("{seconds:.2} s", seconds = f.seconds));
    }
    if f.beats > 0. {
        let beats = round(f.beats);
        out.push(counted!(
            lang::whole(f.beats),
            "{beats} beat",
            "{beats} beats",
            beats
        ));
    }
    if f.notes > 0 {
        out.push(count(f.notes as usize, "note"));
    }
    if f.samples > 0 && i.what != What::Sample {
        out.push(count(f.samples as usize, "sample"));
    }
    if a.tempo > 0. {
        out.push(told!("{what} BPM", what = round(a.tempo as f64)));
    }
    if !a.key.is_empty() {
        out.push(a.key.clone());
    }
    if let Some(s) = &i.sound {
        out.push(match s.channels {
            1 => say("Mono").into(),
            2 => say("Stereo").into(),
            n => told!("{n} channels", n),
        });
        out.push(told!("{what} kHz", what = round(s.rate as f64 / 1000.)));
    }
    let named = |d: &&String| **d != a.name;
    out.extend(i.devices.iter().filter(named).take(2).cloned());
    out.join("  •  ")
}
fn results(d: &mut Draw<'_>, v: &View<'_>, (x, y, w): (f32, f32, f32), shown: usize, keys: bool) {
    let b = &v.studio.browser;
    let all = b.count();
    let room = w - if all > shown { 8. } else { 0. };
    let heard = v.studio.hearing().map(|h| h.0);
    for n in 0..shown.min(all.saturating_sub(b.top)) {
        let at = b.top + n;
        let Some(i) = b.found.as_ref().and_then(|f| f.item(at)) else {
            break;
        };
        let ry = y + n as f32 * ROW;
        let a = Action::Library(Part::Row(n as u16));
        let (h, on, marked) = (ROW - 2., at == b.at, b.marked.contains(&i.id));
        if on {
            d.bezel(x, ry, room, h, 4., mix(RED, INK, 0.35), TINT);
            if keys && b.focus == RESULTS {
                d.rect(x + 1., ry + 5., 3., h - 10., 1., RED);
            }
        } else if heat(v, a) > 0. || marked {
            d.rect(x, ry, room, h, 4., RAISED);
        }
        d.hit(a, x, ry, room, ROW);
        let hue = hue_of(i.what);
        match marked {
            true => {
                // A tick says it without a colour.
                d.elbow(
                    &[(x + 8., ry + 11.), (x + 11., ry + 14.), (x + 16., ry + 7.)],
                    1.8,
                    TEXT,
                );
            }
            false if heard == Some(i.about.name.as_str()) => {
                d.poly(
                    &[(x + 9., ry + 6.5), (x + 16., ry + 11.), (x + 9., ry + 15.5)],
                    hue,
                );
            }
            false => d.circle(x + 12., ry + 11., 3.5, hue),
        }
        let end = x + room;
        let s = Action::Library(Part::Star(n as u16));
        let ink = match (i.favourite, heat(v, s) > 0.) {
            (true, _) => ORANGE,
            (false, true) => TEXT,
            (false, false) => DIM,
        };
        star(d, end - 12., ry + 11., i.favourite, ink);
        d.hit(s, end - 24., ry, 24., 22.);
        let mut stars = 0.;
        if i.about.rating > 0 {
            let text = format!("{}/5", i.about.rating);
            stars = d.measure(&text, 10.) + 6.;
            d.right(end - 25., ry + 11., 10., &text, DIM);
        }
        let mut room = room;
        if !i.facts.picture.is_empty() {
            // Below the star, a small picture of a curve.
            let wide = 40.;
            let area = (end - 25. - stars - wide, ry + 6., wide, ROW - 14.);
            curves::picture(d, &i.facts.picture, area, hue);
            room -= wide + 8.;
        }
        let ink = if i.trouble.is_some() { DIM } else { TEXT };
        if i.what == What::Project && i.trouble.is_none() {
            // A project opens like a folder.
            let l = Action::Library(Part::Look(n as u16));
            let kw = d.measure("Inside", 10.) + 14.;
            let bx = d.px(end - 28. - stars - kw);
            key(d, bx, ry + 2., kw, 19., false, LIT, heat(v, l));
            d.center(bx + kw / 2., ry + 12., 10., "Inside", TEXT);
            d.hit(l, bx, ry, kw, 22.);
            stars += kw + 6.;
        }
        let name = fit(d, i.called(), 12., room - 52. - stars);
        d.text(x + 23., ry + 11., 12., &name, ink);
        // Words as well as a colour say that it cannot be used.
        let (text, ink) = match &i.trouble {
            Some(why) => (lang::known(why).words().into(), HOT),
            None => (facts(i), MID),
        };
        let text = fit(d, &text, 10., room - 32.);
        d.text(x + 23., ry + 25., 10., &text, ink);
    }
    if all == 0 {
        let (title, body) = match (b.busy(), b.filter.is_empty()) {
            (true, _) => ("One moment", "Folders are being read"),
            (_, false) => ("Nothing matches", "Ctrl+Backspace clears the search"),
            _ => ("Nothing here yet", "Add folders in the settings"),
        };
        d.center(x + w / 2., y + 40., 13., title, TEXT);
        d.center(x + w / 2., y + 60., 11., body, MID);
    }
    let tall = shown as f32 * ROW;
    thumb(d, (x + w - 4., y, tall), b.top, shown, all, true);
}
/// Lines of text that fit into a width.
fn wrap(d: &Draw<'_>, text: impl Show, size: f32, w: f32, most: usize) -> Vec<String> {
    let text = text.show();
    let mut out: Vec<String> = vec![];
    for word in text.split_whitespace() {
        let longer = out.last().map(|l| told!("{l} {word}", l = own(l), word = own(word)));
        match longer.filter(|l| d.measure(l, size) <= w) {
            Some(l) => *out.last_mut().unwrap() = l,
            None if out.len() == most => {
                let last = out.last_mut().unwrap();
                *last = fit(d, format!("{last} {word}"), size, w);
                break;
            }
            None => out.push(fit(d, own(word), size, w)),
        }
    }
    out
}
/// Everything that is known of the chosen result, and what can be done.
fn about(
    d: &mut Draw<'_>,
    v: &View<'_>,
    i: &Item,
    (x, y, w, h): (f32, f32, f32, f32),
    tight: bool,
) {
    let end = y + h - 26.;
    let mut ty = y + 7.;
    let title = if tight { 12. } else { 15. };
    let name = fit_bold(d, i.called(), title, w - 4.);
    d.bold(x, ty, title, &name, TEXT);
    ty += if tight { 16. } else { 23. };
    let a = &i.about;
    if !i.facts.picture.is_empty() && end - ty > 60. {
        let tall = if tight { 34f32 } else { 84. }.min(end - ty - 40.);
        let wide = w.min(if tight { 90. } else { 220. });
        screen(d, x, ty, wide, tall);
        let area = (x + 6., ty + 5., wide - 12., tall - 10.);
        curves::picture(d, &i.facts.picture, area, VIOLET);
        ty += tall + if tight { 8. } else { 14. };
    }
    let mut lines: Vec<(String, u32)> = vec![];
    if let Some(why) = &i.trouble {
        lines.push((lang::known(why).words().into(), HOT));
    }
    lines.push((facts(i), MID));
    let mut made = vec![];
    if !a.creator.is_empty() {
        made.push(told!("By {creator}", creator = a.creator));
    }
    if !a.date.is_empty() {
        made.push(a.date.clone());
    }
    if a.rating > 0 {
        made.push(count(a.rating as usize, "star"));
    }
    if i.uses > 0 {
        made.push(told!(
            "Used {what}",
            what = if i.uses == 1 {
                say("once").into()
            } else {
                told!("{uses} times", uses = i.uses)
            }
        ));
    }
    if !made.is_empty() {
        lines.push((made.join("  •  "), MID));
    }
    if !a.tags.is_empty() {
        lines.push((told!("Tags: {tags}", tags = lang::tags(&a.tags)), MID));
    }
    if !a.comment.is_empty() {
        lines.push((lang::known(&a.comment).words().into(), TEXT));
    }
    if !tight {
        if i.devices.len() > 2 {
            lines.push((told!("With {devices}", devices = i.devices.join(", ")), MID));
        }
        lines.push((told!("From {place}", place = known(i.place())), DIM));
    }
    let (size, step) = if tight { (10., 14.) } else { (11., 17.) };
    'all: for (text, ink) in &lines {
        for l in wrap(d, text, size, w, if tight { 2 } else { 6 }) {
            if ty + step / 2. > end - 4. {
                break 'all;
            }
            d.text(x, ty, size, &l, *ink);
            ty += step;
        }
        ty += if tight { 0. } else { 5. };
    }
    let hearing = v.studio.hearing().is_some();
    let play = if hearing { "Stop" } else { "Hear" };
    let mut bx = x;
    let goal = v.studio.browser.goal.is_some();
    let project = i.what == What::Project;
    for (k, label) in [
        match project {
            true => (Key::Inside, "Look inside"),
            false => (Key::Hear, play),
        },
        (Key::Use(false), if project { "Open" } else if goal { "Replace" } else { "Use" }),
        (Key::Describe, "Describe"),
        (Key::Collect, "Collect"),
    ] {
        let kw = d.measure(label, 10.) + 18.;
        small(d, v, k, bx, end + 4., kw, label, k == Key::Hear && hearing);
        bx += kw + 5.;
    }
    if bx + 74. < x + w {
        // The level of what is heard here, which the song has no part in.
        let level = v.settings.browser.level;
        let text = told!("{level}%", level);
        let lx = x + w - 74.;
        small(d, v, Key::Level(-1), lx, end + 4., 18., "-", false);
        d.center(lx + 37., end + 14., 10., &text, MID);
        small(d, v, Key::Level(1), lx + 56., end + 4., 18., "+", false);
    }
}

fn popup(d: &mut Draw<'_>, v: &View<'_>, (from, w): (f32, f32), h: f32) {
    let b = &v.studio.browser;
    let keyed = v.studio.browser_keyed() && b.form.is_none();
    let (pw, ph) = ((w - 48.).min(1180.), popup_height(h).min(h - 8.));
    let (x, y) = (d.px(from + (w - pw) / 2.), d.py((h - ph) / 2.));
    window(d, x, y, pw, ph);
    let (left, width) = (x + 14., pw - 28.);
    let title = match &b.goal {
        Some(g) => told!("Replace {name} on {place}", name = g.name, place = g.place),
        None => say("Browser").into(),
    };
    let set = &v.settings.browser;
    let mut right = left + width;
    let mut keys = vec![
        (Key::Close, "Cancel", false),
        (Key::Swap, "Panel", false),
        (Key::All, if v.studio.parading() { "Stop" } else { "All in turn" }, v.studio.parading()),
        (Key::Auto, "Hear", set.hear),
        (Key::Fit, "In tempo", set.fit),
    ];
    if b.goal.is_some() {
        keys.push((Key::Keep, "Keep mappings", set.keep));
    }
    for (k, label, lit) in keys {
        let kw = d.measure(label, 10.) + 16.;
        right -= kw;
        small(d, v, k, right, y + 11., kw, label, lit);
        right -= 5.;
    }
    let title = fit_bold(d, &title, 14., right - left - 10.);
    d.bold(left, y + 21., 14., &title, TEXT);
    if let Some(i) = &b.inside {
        return inside::popup(d, v, i, (x, y, pw, ph, h), keyed);
    }
    let empty = "Search names, tags, creators and comments";
    let on = b.focus == RESULTS && keyed;
    field(d, left, y + 42., width, 32., &b.filter.text, empty, on);
    d.hit(Action::Library(Part::Field), left, y + 42., width, 32.);
    // All columns at once.
    let top = y + 84.;
    let whole: f32 = Facet::ALL.into_iter().map(share).sum();
    let mut from = left;
    for (k, f) in Facet::ALL.iter().enumerate() {
        let cx = d.px(from);
        let step = width * share(*f) / whole;
        from += step;
        let cw = step - 6.;
        let a = Action::Library(Part::Column(k as u8));
        let chosen = b.filter.chosen(*f).len();
        let here = b.focus == k;
        d.bezel(
            cx,
            top,
            cw,
            22. + VALUE * VALUES as f32,
            4.,
            if here { MID } else { RULE },
            BASE,
        );
        let ink = if here || chosen > 0 { TEXT } else { MID };
        let name = fit_bold(d, f.name(), 10., cw - 26.);
        d.bold(cx + 7., top + 10.5, 10., &name, ink);
        if chosen > 0 {
            d.right(cx + cw - 7., top + 10.5, 10., chosen.to_string(), HOT);
        }
        d.hit(a, cx, top, cw, 20.);
        values(d, v, k, (cx + 2., top + 20., cw - 4.), VALUE, VALUES, keyed);
    }
    let side = (width * 0.34).max(250.);
    let list = width - side - 16.;
    summary(d, v, left, y + HEAD_POPUP - 28., list);
    let shown = popup_rows(h);
    let from = y + HEAD_POPUP;
    results(d, v, (left, from, list), shown, keyed);
    let sx = left + list + 16.;
    d.rect(sx - 8., from - 26., 1., shown as f32 * ROW + 26., 0., RULE);
    if let Some(i) = b.item() {
        let room = (sx, from - 22., side, shown as f32 * ROW + 20.);
        about(d, v, i, room, false);
    }
    let fy = y + ph - FOOT_POPUP;
    d.rect(x + 1., fy, pw - 2., 1., 0., RULE);
    let help = "Tab: filters   •   Ctrl+Space: hear   •   Enter: use   •   Esc: cancel";
    let hw = d.measure(help, 10.);
    d.right(left + width, fy + 18., 10., help, MID);
    let status = fit(d, own(v.status), 11., width - hw - 20.);
    d.text(left, fy + 18., 11., &status, TEXT);
}

fn fields(d: &mut Draw<'_>, v: &View<'_>, f: &Form, (from, w): (f32, f32), h: f32) {
    let pw = (w - 48.).min(560.);
    let ph = 118. + f.fields.len() as f32 * FIELD;
    let (x, y) = (d.px(from + (w - pw) / 2.), d.py(((h - ph) / 2.).max(0.)));
    window(d, x, y, pw, ph);
    let (left, width) = (x + 18., pw - 36.);
    let title = fit_bold(d, &f.title, 14., width);
    d.bold(left, y + 22., 14., &title, TEXT);
    let lines = wrap(d, &f.note, 11., width, 1);
    if let Some(l) = lines.first() {
        d.text(left, y + 44., 11., l, MID);
    }
    let top = y + 60.;
    for (k, one) in f.fields.iter().enumerate() {
        let fy = top + k as f32 * FIELD;
        let on = k == f.at && v.studio.browser_keyed();
        d.text(left, fy + 14., 11., one.name, if on { TEXT } else { MID });
        let turns = !one.choices.is_empty();
        let fw = width - 90. - if turns { 56. } else { 0. };
        field(d, left + 90., fy, fw, 28., &one.text, &one.hint, on);
        d.hit(
            Action::Library(Part::Input(k as u8)),
            left,
            fy,
            90. + fw,
            FIELD - 2.,
        );
        if turns {
            for (n, way) in [-1., 1.].into_iter().enumerate() {
                let a = Action::Library(Part::Turn(k as u8, way as i32));
                let bx = left + width - 52. + n as f32 * 28.;
                key(d, bx, fy + 3., 24., 21., false, LIT, heat(v, a));
                let (cx, cy) = (bx + 12., fy + 14.);
                d.poly(
                    &[
                        (cx + 4. * way, cy),
                        (cx - 3. * way, cy - 4.5),
                        (cx - 3. * way, cy + 4.5),
                    ],
                    TEXT,
                );
                d.hit(a, bx, fy + 3., 24., 22.);
            }
        }
    }
    let by = y + ph - 38.;
    let mut right = left + width;
    for (k, label) in [(Key::Use(false), f.action), (Key::Close, "Cancel")] {
        let kw = (d.measure(label, 11.) + 28.).max(76.);
        right -= kw;
        let a = Action::Library(Part::Do(k));
        key(d, right, by, kw, 25., k != Key::Close, LIT, heat(v, a));
        d.center(
            right + kw / 2.,
            by + 13.,
            11.,
            label,
            if k == Key::Close { TEXT } else { HOT },
        );
        d.hit(a, right, by, kw, 26.);
        right -= 8.;
    }
    let status = fit(d, own(v.status), 10., right - left);
    d.text(left, by + 13., 10., &status, MID);
}
/// What a part does, for the status line.
pub(super) fn describe(p: Part) -> String {
    let fixed = match p {
        Part::Backdrop => "Cancel",
        Part::Panel => "",
        Part::Field => "Type to search. Ctrl+Backspace clears the search and all filters",
        Part::Column(_) => "Choose from this column. A second click lets go of its filters",
        Part::Value(..) => "Show only results like this, or let go of it",
        Part::Row(_) => "Click hears it, a double-click uses it, dragging puts it where you like",
        Part::Star(_) => "Add to favorites, or take it out",
        Part::Look(_) => "See what is in this project, and bring some of it into this one",
        Part::Bar => "Scroll the results",
        Part::Input(_) => "Type here. Left and Right go through what is on offer",
        Part::Turn(..) => "Go through what is on offer",
        Part::Do(k) => match k {
            Key::Across(_) | Key::Side(_) => "Go to another column of filters, or the results",
            Key::Use(_) => "Use this. On the form it confirms",
            Key::Close => "Close",
            Key::Hear => "Hear the chosen result, or stop",
            Key::Describe => "Change name, category, tags and more, for all marked results",
            Key::Order(_) => "Sort by something else. A right click goes back one",
            Key::All => "Hear all results one after the other, or stop",
            Key::Auto => "Hear every result as it is chosen",
            Key::Fit => "Samples follow the tempo of the song and begin on a beat",
            Key::Level(_) => "Level of what is heard here. The song is not changed",
            Key::Keep => "Curves, mappings and modulation go on with the new device",
            Key::Swap => "Go from the panel to the window and back",
            Key::Inside => "See what is in this project, and bring some of it into this one",
            Key::Mark => "Mark this, to use several at once",
            Key::Collect => "Put the marked results into a collection, or take them out",
            _ => "Use this control",
        },
    };
    say(fixed).into()
}
