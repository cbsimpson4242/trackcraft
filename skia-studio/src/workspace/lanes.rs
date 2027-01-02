// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation in the arrangement: lanes below rows and below the ruler with
//! their bars, one curve over the clips, the switch beside every name, and the
//! list that finds a setting. What is shown is worked out in `studio/lanes.rs`.
use super::{curve::Envelope, *};
use crate::{
    audio::automation::{self as auto, Owner, Param},
    session::lanes::rules::Rule,
    studio::{
        arrange::Part as Spot,
        strands::{
            self,
            blocks::Deed,
            Do, How, Part, Seen, Tool, Zone, BAR as STRIP_H,
        },
        Studio,
    },
};

pub(super) fn describe(part: Part) -> &'static str {
    match part {
        Part::Open(_) => "Show or hide the automation lanes here, right-click finds a setting",
        Part::Bar(_) => "Click gives these lanes the keys, right-click finds a setting",
        Part::Add(_) => "Find a setting and open its lane",
        Part::Reads(_) => "Follow the curves here, or leave every control where it is",
        Part::Mode(_) => {
            "What moved controls write while playing: nothing, touch, latch or write. Right-click goes back"
        }
        Part::Back(_) => "Hand what was moved by hand here back to its curves",
        Part::Tool(t) => t.about(),
        Part::Do(Do::Wave) => "The shape that is repeated, right-click for the one before",
        Part::Do(Do::Period) => "How long one shape is, right-click makes it shorter",
        Part::Do(Do::Depth) => "How far a shape goes, right-click makes it less",
        Part::Do(Do::Seed) => "Other random steps, right-click for the ones before",
        Part::Do(Do::Close) => "How closely few points follow what was drawn, right-click for closer",
        Part::Do(Do::Anchor) => "What stays in place while values are scaled",
        Part::Do(Do::Way) => "The line after the selected points: straight, hold, ease or S-shape",
        Part::Do(Do::Reverse) => "Turn the marked time or the selected points around",
        Part::Do(Do::Mirror) => "Turn values upside down",
        Part::Do(Do::Thin) => "Remove points that hardly matter",
        Part::Do(Do::Range) => {
            "How far the selected points may land from their values, anew each time. Right-click makes it less"
        }
        Part::Do(Do::Dice) => "Other places for the points inside their random ranges",
        Part::Do(Do::Again) => "Repeat the marked time after itself, right-click asks how often",
        Part::Do(Do::Follow) => {
            "Take the curves of lanes without a rule of their own along when clips are moved, copied, split or deleted"
        }
        Part::Rule(_) | Part::Do(Do::Rule) => {
            "What this lane does when clips or time are moved: as the project has it, follow, stay or locked. Right-click goes back"
        }
        Part::Name(_) => {
            "Click gives this lane the keys, drag moves it among the others, double-click folds it, right-click changes its height"
        }
        Part::Fold(_) => "Fold or unfold this lane",
        Part::Shut(_) => "Remove this lane. Its curve stays",
        Part::Power(_) => "Switch this curve off or on, or hand its setting back to it",
        Part::Device(_) => "Open what this setting belongs to",
        Part::Kind(_) => {
            "Open the lane of another kind of curve: the value itself, one that moves it up and down, or one that scales it"
        }
        Part::Blocks(_) => Deed::Mode.about(),
        Part::Do(Do::Block(deed)) => deed.about(),
        Part::Into(_) => "Let the control of this setting write into this curve",
        Part::Edge(_) => "Drag to change the height of this lane, right-click for the next usual one",
        Part::Graph(_) => "Edit this curve",
        Part::Pick(_) => "Open the lane of this setting",
        Part::Turn(_) => "More settings",
        Part::Used => "List only settings that have a curve",
        Part::Last => "The setting that was moved last",
        Part::Every => "Open a lane for every setting that has a curve",
        Part::List => "Type to find a setting",
    }
}
/// The same with the name and value of what is pointed at.
pub(super) fn spoken(v: &View<'_>, part: Part) -> String {
    let l = &v.arrange.strands;
    let about = describe(part);
    let owner = |o: Owner| v.studio.strand_owner(o);
    match part {
        Part::Graph(n) => {
            let Some(s) = l.seen.get(usize::from(n)) else {
                return String::new();
            };
            let (group, name) = v.studio.strand_name(s.place.owner, &s.place.param);
            let about = match (v.studio.blocky(&s.place), l.pull) {
                (true, _) => v.studio.blocks_about(),
                (_, Some(p)) => p.1.about(),
                _ => v.studio.strand_hand_tool().about(),
            };
            told!("{group} • {name}   •   {about}", group, name, about)
        }
        Part::Name(n)
        | Part::Fold(n)
        | Part::Shut(n)
        | Part::Power(n)
        | Part::Device(n)
        | Part::Kind(n)
        | Part::Into(n)
        | Part::Rule(n)
        | Part::Blocks(n) => {
            let Some(s) = l.seen.get(usize::from(n)) else {
                return String::new();
            };
            let (group, name) = v.studio.strand_name(s.place.owner, &s.place.param);
            told!("{group} • {name}: {about}", group, name, about)
        }
        Part::Open(o) | Part::Add(o) | Part::Reads(o) | Part::Mode(o) | Part::Back(o) => {
            told!("{owner}: {about}", owner = owner(o), about)
        }
        _ => crate::lang::say(about).into(),
    }
}
pub(super) fn action(p: Part) -> Action {
    Action::Arrange(Spot::Strand(p))
}
/// Colour of the curves of an owner.
pub(super) fn ink_of(v: &View<'_>, owner: Owner) -> u32 {
    let folder = |id: u16| v.session.folders.iter().position(|f| f.bus == id);
    match owner.host() {
        Owner::Track(i) | Owner::Clip(i, _) => hue(v, i),
        Owner::Slot(..) => COOL_BLUE,
        Owner::PROJECT => COOL_BLUE,
        Owner::Bus(id) => folder(id)
            .map(|k| rows::folder_hue(v, k))
            .filter(|c| *c != rows::NEUTRAL)
            .unwrap_or(COOL_BLUE),
    }
}
/// The three kinds of curve have a colour each. That of a setting's own curve
/// is the one of its track.
fn kind_ink(kind: Option<auto::Layer>, own: u32) -> u32 {
    match kind {
        None => own,
        Some(auto::Layer::Add) => CURVE_ADD,
        Some(auto::Layer::Scale) => CURVE_SCALE,
    }
}
/// A small key with a word on it.
#[allow(clippy::too_many_arguments)]
fn press(
    d: &mut Draw<'_>,
    v: &View<'_>,
    p: Part,
    x: f32,
    y: f32,
    w: f32,
    label: impl Show,
    lit: bool,
    accent: u32,
) {
    let label = &label.said();
    let a = action(p);
    key(d, x, y, w, 16., lit, accent, heat(v, a));
    let ink = match (lit, accent) {
        (true, LIT) => HOT,
        (true, _) => ON_AMBER,
        _ => MID,
    };
    d.center(x + w / 2., y + 8.5, 10., label, ink);
    d.hit(a, x, y - 1., w, 18.);
}
pub(super) fn triangle(d: &mut Draw<'_>, x: f32, y: f32, shut: bool, ink: u32) {
    let (x, y) = (d.px(x), d.py(y));
    match shut {
        true => d.poly(&[(x - 2., y - 4.), (x + 4., y), (x - 2., y + 4.)], ink),
        false => d.poly(&[(x - 4., y - 2.), (x + 4., y - 2.), (x, y + 4.)], ink),
    }
}

/// The switch stands in every head that has something to say about curves, and
/// in the chosen one. Other heads keep the room for their names.
pub(super) fn marked(v: &View<'_>, owner: Owner) -> bool {
    let shelf = v.session.shelf(owner);
    let open = !shelf.shown().is_empty() || shelf.cover.is_some() || shelf.deaf;
    open || v.studio.strand_own_mode(owner) > 0 || v.session.hidden(owner) > 0
}

/// The switch beside a name. Its letter says how moves are written, and a dot
/// that there are curves in lanes that are not open.
#[allow(clippy::too_many_arguments)]
pub(super) fn switch(d: &mut Draw<'_>, v: &View<'_>, owner: Owner, x: f32, y: f32, w: f32, h: f32) {
    let a = action(Part::Open(owner));
    let shelf = v.session.shelf(owner);
    let mode = v.studio.strand_own_mode(owner);
    let (letter, accent, lit) = match mode {
        0 if !shelf.held.is_empty() => ("A", AMBER, true),
        0 => ("A", LIT, !shelf.shown().is_empty() || shelf.cover.is_some()),
        1 => ("T", RED, true),
        2 => ("L", RED, true),
        _ => ("W", RED, true),
    };
    key(d, x, y, w, h, lit, accent, heat(v, a));
    let ink = match (lit, accent) {
        (true, LIT) => HOT,
        (true, _) => ON_AMBER,
        _ => MID,
    };
    let (cx, cy) = (x + w / 2., y + h / 2.);
    d.center(cx, cy, 11., letter, ink);
    if shelf.deaf {
        rows::struck(d, cx - 5., cy, 10.);
    }
    if v.session.hidden(owner) > 0 {
        d.circle(x + w - 1.5, y + 1.5, 3.5, INK);
        d.circle(x + w - 1.5, y + 1.5, 2.5, HOT);
    }
    d.hit(a, x, y, w, h);
}

/// Everything below a row: its bar and its lanes, from the top of the row on.
/// `edge` is where the rows come into view, which a bar does not leave.
#[allow(clippy::too_many_arguments)]
pub(super) fn below(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    row: Option<usize>,
    y: f32,
    (edge, bottom): (f32, f32),
) {
    let l = &v.arrange.strands;
    for (n, s) in l.seen.iter().enumerate() {
        let at = y + s.top;
        let cell = s.place.cell;
        let here = s.row == row && !s.place.cover && !cell && s.place.param != Param::Tempo;
        if here && at < bottom && at + s.h > edge {
            lane(d, v, axis, sections, (n, s), at);
        }
    }
    for b in l.bars.iter().filter(|b| b.row == row) {
        // The bar stays for as long as one of its lanes is in view.
        let mine = l.seen.iter().rev();
        let mine = mine.filter(|s| s.row == row && !s.place.cover && !s.place.cell);
        let last = { mine }.find(|s| s.place.owner == b.owner);
        let end = last.map_or(b.top + STRIP_H, |s| s.top + s.h);
        let at = (y + b.top).max(edge.min(y + end - STRIP_H));
        if at < bottom && at + STRIP_H > edge {
            bar(d, v, axis, b.owner, at);
        }
    }
}
/// What belongs to all lanes of an owner, and the tools.
fn bar(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, owner: Owner, y: f32) {
    let l = &v.arrange.strands;
    let shelf = v.session.shelf(owner);
    let x = axis.x - HEAD;
    let a = action(Part::Bar(owner));
    let ours = l.at.as_ref().is_some_and(|p| p.owner == owner && !p.cell);
    let base = mix(BAR_LOW, LIFT, heat(v, a) * 0.05);
    d.rect(x, y, HEAD + axis.w, STRIP_H - 1., 0., base);
    d.rect(x, y + STRIP_H - 1., HEAD + axis.w, 1., 0., INK);
    d.rect(x, y, 4., STRIP_H - 1., 0., ink_of(v, owner));
    d.hit(a, x, y, HEAD + axis.w, STRIP_H - 1.);
    let ky = y + 2.;
    let mut at = x + 8.;
    let mode = v.studio.strand_own_mode(owner);
    let name = if mode == 0 { "Write –" } else { curve::MODES[mode] };
    // Longer words of another language get the room of the head.
    let mut wide = [34., 36., 46., 36.];
    if lang::now().is_some() {
        let words = ["Add", "Read", name, "Back"];
        let need: Vec<f32> = (0..4).map(|i| (d.measure(known(words[i]), 10.) + 8.).max(wide[i])).collect();
        let count = if shelf.held.is_empty() { 3 } else { 4 };
        let most = even(need[..count].iter().copied(), HEAD - 12. - 3. * count as f32);
        wide = std::array::from_fn(|i| need[i].min(most).floor());
    }
    press(d, v, Part::Add(owner), at, ky, wide[0], "Add", false, LIT);
    at += wide[0] + 3.;
    press(
        d,
        v,
        Part::Reads(owner),
        at,
        ky,
        wide[1],
        "Read",
        !shelf.deaf,
        LIT,
    );
    at += wide[1] + 3.;
    press(d, v, Part::Mode(owner), at, ky, wide[2], name, mode > 0, RED);
    at += wide[2] + 3.;
    if !shelf.held.is_empty() {
        press(d, v, Part::Back(owner), at, ky, wide[3], "Back", true, AMBER);
    }
    let end = axis.x + axis.w - 6.;
    let at = axis.x + 8.;
    if !ours {
        let n = shelf
            .shown()
            .iter()
            .filter(|r| r.param != Param::Tempo)
            .count();
        let text = match (n, owner) {
            (0, _) => say("A curve lies over the clips").into(),
            (n, Owner::PROJECT) => told!("{what} of the master", what = arrange::count(n, "lane")),
            (n, Owner::Bus(_)) => {
                told!(
                    "{what} of {strand_owner}",
                    what = arrange::count(n, "lane"),
                    strand_owner = v.studio.strand_owner(owner)
                )
            }
            (n, _) => arrange::count(n, "lane"),
        };
        let text = fit(d, &text, 10., (end - at).max(0.));
        d.text(at, y + 10.5, 10., &text, DIM);
        return;
    }
    tools(d, v, owner, (at, end, ky));
}
/// What can be done to the lane with the focus, in a bar from `at` to `end`.
pub(super) fn tools(d: &mut Draw<'_>, v: &View<'_>, owner: Owner, (at, end, ky): (f32, f32, f32)) {
    let l = &v.arrange.strands;
    let mut at = at;
    let room = end - at;
    // A key takes the room of its word, for as long as there is some.
    let mut put = |d: &mut Draw<'_>, p: Part, label: &'static str, lit: bool| {
        let w = (d.measure(label, 10.) + 14.).round();
        if at + w <= end {
            press(d, v, p, at, ky, w, label, lit, LIT);
        }
        at += w + 3.;
    };
    let blocky = l.at.as_ref().is_some_and(|p| v.studio.blocky(p));
    if blocky {
        for deed in autoclips::buttons(d, room, l.blocks.page) {
            put(d, Part::Do(Do::Block(deed)), deed.name(), deed == Deed::Mode);
        }
        return;
    }
    let hand = v.studio.strand_hand_tool();
    let mut keys: Vec<(Part, String, bool)> = Tool::ALL.map(|t| (Part::Tool(t), say(t.name()).into(), t == hand)).into();
    keys.push((Part::Do(Do::Follow), say("With clips").into(), v.session.strands.follow));
    if let Some(p) = l.at.as_ref().filter(|p| p.param != Param::Tempo) {
        let (name, own) = v.studio.strand_rule_name(p.owner, &p.param);
        keys.push((Part::Do(Do::Rule), say(name).into(), own));
    }
    let mut what: Vec<(Do, String)> = vec![];
    match hand {
        Tool::Point => {
            let place = l.at.as_ref().filter(|p| p.owner == owner);
            let way = place.map(|p| v.studio.strand_way_name(p));
            what.push((Do::Way, lang::say(way.unwrap_or("Straight")).into()));
            what.push((Do::Thin, say("Thin").into()));
            what.push((Do::Range, say("Random").into()));
            what.push((Do::Dice, say("New dice").into()));
        }
        Tool::Range => {
            what.push((
                Do::Anchor,
                told!("Around {anchor}", anchor = lang::lower(l.anchor.name())),
            ));
            what.push((Do::Reverse, say("Reverse").into()));
            what.push((Do::Mirror, say("Mirror").into()));
            what.push((Do::Thin, say("Thin").into()));
            what.push((Do::Again, say("Repeat").into()));
            what.push((Do::Block(Deed::Make), say(Deed::Make.name()).into()));
        }
        Tool::Pencil => what.push((Do::Close, told!("Within {close:.1}%", close = l.close * 100.))),
        Tool::Shape => {
            what.push((Do::Wave, say(l.wave.name()).into()));
            what.push((Do::Period, say(strands::period_name(l.period)).into()));
            what.push((Do::Depth, told!("Depth {depth:.0}%", depth = l.depth * 100.)));
            if l.wave == crate::session::lanes::draw::Wave::Random {
                what.push((Do::Seed, told!("Steps {seed}", seed = l.seed)));
            }
            what.push((
                Do::Anchor,
                told!("From {anchor}", anchor = lang::lower(l.anchor.name())),
            ));
        }
        Tool::Line | Tool::Knife | Tool::Erase => {}
    }
    let first = keys.len();
    keys.extend(what.into_iter().map(|(p, label)| (Part::Do(p), label, false)));
    let natural = |d: &Draw<'_>, label: &String| (d.measure(label, 10.) + 14.).round();
    // The words of another language get narrower keys before one has no place.
    let most = match lang::now().is_some() {
        true => even(keys.iter().map(|k| natural(d, &k.1)), room - 8. - 3. * keys.len() as f32).max(26.),
        false => f32::MAX,
    };
    for (n, (p, label, lit)) in keys.into_iter().enumerate() {
        if n == first {
            at += 8.;
        }
        let w = natural(d, &label).min(most.floor());
        if at + w <= end {
            press(d, v, p, at, ky, w, &label, lit, LIT);
        }
        at += w + 3.;
    }
}
/// One lane with its name.
fn lane(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    (n, s): (usize, &Seen),
    y: f32,
) {
    name(d, v, (n, s), axis.x - HEAD, y);
    let h = s.h - 1.;
    d.rect(axis.x, y + h, axis.w, 1., 0., INK);
    ground(d, v, axis, sections, (n, s), (y, h));
}
/// The same below a strip of the mixer, which has its name above it.
pub(super) fn field(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    (n, s): (usize, &Seen),
    y: f32,
) {
    ground(d, v, axis, sections, (n, s), (y, s.h));
}
fn ground(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    (n, s): (usize, &Seen),
    (y, h): (f32, f32),
) {
    d.rect(axis.x, y, axis.w, h, 0., mix(WELL, INK, 0.3));
    d.clip(axis.x, y, axis.w, h);
    // The clips behind it, for what happens when.
    if let Owner::Track(i) = s.place.owner {
        for c in v.session.tracks[i]
            .lane
            .clips
            .iter()
            .filter(|c| !c.is_blank())
        {
            let (l, r) = (axis.at(c.start as f64), axis.at(c.end() as f64));
            let (l, r) = (l.max(axis.x), r.min(axis.x + axis.w));
            if r > l {
                d.rect(l, y, r - l, h, 0., mix(WELL, clip_hue(v, i, c), 0.08));
            }
        }
    }
    grid(d, axis, sections, y, h);
    curve_in(d, v, axis, sections, (n, s), y);
    d.restore();
    d.hit(action(Part::Graph(n as u16)), axis.x, y, axis.w, h);
}
/// Beside a lane: its setting, where that is now, and what can be done to it.
fn name(d: &mut Draw<'_>, v: &View<'_>, (n, s): (usize, &Seen), x: f32, y: f32) {
    let l = &v.arrange.strands;
    let (owner, param) = (s.place.owner, &s.place.param);
    let id = n as u16;
    let on = l.at.as_ref() == Some(&s.place);
    let keys = on && v.studio.strands_ready();
    let c = ink_of(v, owner);
    let me = action(Part::Name(id));
    let base = if on {
        mix(PANEL, c, 0.2)
    } else {
        mix(PANEL, INK, 0.25)
    };
    let h = s.h - 1.;
    d.rect(x, y, HEAD, h, 0., mix(base, LIFT, heat(v, me) * 0.06));
    d.rect(x, y + h, HEAD, 1., 0., INK);
    d.rect(
        x,
        y,
        if on { 6. } else { 4. },
        h,
        0.,
        if keys { TEXT } else { c },
    );
    d.hit(me, x, y, HEAD, h);
    let (group, label) = v.studio.strand_name(owner, param);
    let shelf = v.session.shelf(owner);
    let held = shelf.held.contains(param);
    let sleeps = v.session.setting_rests(owner, param);
    let on_air = v.session.reads(owner, param) && !sleeps;
    let now = v
        .studio
        .strand_value(owner, param, v.studio.strand_now(owner, param));
    // The lines keep together at the top of a high lane.
    let p = match s.folded {
        true => y + h / 2.,
        false => y + (h * 0.3).clamp(9., 15.),
    };
    let fold = action(Part::Fold(id));
    let ink = mix(MID, TEXT, heat(v, fold) * 2.);
    // For fingers beside the edge of the panel at the left, which reaches here.
    let shift = crate::touch::room::or(0., 12.);
    triangle(d, x + 15. + shift, p, s.folded, ink);
    d.hit(fold, x + 6. + shift, p - 9., 18., 18.);
    let now = fit(d, &now, 10., 62.);
    let used = d.measure(&now, 10.);
    let ink = if held { AMBER_INK } else { TEXT };
    d.right(x + HEAD - 8., p, 10., &now, ink);
    let room = HEAD - 26. - 14. - used - shift;
    let text = if on { fit_bold } else { fit }(d, &label, 11., room);
    let ink = if on_air { TEXT } else { DIM };
    match on {
        true => d.bold(x + 25. + shift, p, 11., &text, ink),
        false => d.text(x + 25. + shift, p, 11., &text, ink),
    }
    if s.folded {
        return;
    }
    let q = p + (h * 0.45).clamp(12., 17.);
    let kh = 13.;
    let ky = q - kh / 2.;
    let mut right = x + HEAD - 7.;
    let mut small = |d: &mut Draw<'_>, p: Part, w: f32, lit: bool, accent: u32| {
        right -= w;
        let a = action(p);
        key(d, right, ky, w, kh, lit, accent, heat(v, a));
        d.hit(a, right, ky - 1., w, kh + 2.);
        let at = right + w / 2.;
        right -= 3.;
        at
    };
    let at = small(d, Part::Shut(id), 16., false, LIT);
    rows::cross(d, at, q, MID);
    let at = small(d, Part::Device(id), 16., false, LIT);
    // A window that opens.
    let (ax, ay) = (d.px(at), d.py(q));
    let (ux, uy) = d.unit();
    d.rect(ax - 4., ay - 3., 8., 2. * uy, 0., MID);
    d.rect(ax - 4., ay + 3., 8. + ux, uy, 0., MID);
    d.rect(ax - 4., ay - 3., ux, 6., 0., MID);
    d.rect(ax + 4., ay - 3., ux, 6., 0., MID);
    let off = shelf.off.contains(param);
    let own_rule = shelf.rule(param).is_some();
    let (w, word) = match (held, off) {
        (true, _) => (32., "Back"),
        (_, true) => (24., "Off"),
        _ => (24., "On"),
    };
    let accent = if held { AMBER } else { LIT };
    let at = small(d, Part::Power(id), w, held || !off, accent);
    let ink = match (held, off) {
        (true, _) => ON_AMBER,
        (_, true) => MID,
        _ => HOT,
    };
    d.center(at, q, 10., word, ink);
    if *param != Param::Tempo {
        let kind = param.layer();
        let at = small(d, Part::Kind(id), 16., false, LIT);
        let ink = if kind.is_some() { TEXT } else { MID };
        d.center(at, q, 11., kind.map_or("=", |k| k.sign()), ink);
        let on = v.studio.blocky(&s.place);
        let at = small(d, Part::Blocks(id), 16., on, LIT);
        let ink = if on { HOT } else { MID };
        // Two blocks in a row.
        for x in [at - 5., at + 1.] {
            d.rect(x, q - 2.5, 4., 5., 1., ink);
        }
        let at = small(d, Part::Rule(id), 16., own_rule, LIT);
        rule_mark(d, at, q, v.session.clip_rule(owner, param), if own_rule { HOT } else { MID });
        if v.studio.strand_several(owner, param) {
            let on = v.studio.strand_written(owner, param);
            let at = small(d, Part::Into(id), 14., false, LIT);
            d.circle(at, q, 3.5, if on { RED } else { FAINT });
            if !on {
                d.circle(at, q, 2., KEY);
            }
        }
    }
    let group = if sleeps {
        told!("Resting • {group}", group)
    } else {
        group
    };
    let room = right - x - 28. - shift;
    // Two letters of it say nothing.
    let (group, size) = match room < 60. {
        true => { let (g, s) = told(d, &[own(&group)], 10., room); (g.0.to_string(), s) }
        false => snug(d, &group, 10., room),
    };
    d.text(x + 25. + shift, q, size, &group, DIM);
    // The lower edge sets the height.
    let edge = action(Part::Edge(id));
    let hot = heat(v, edge);
    if hot > 0. {
        d.rect(x, y + h - 2., HEAD, 3., 0., mix(FAINT, TEXT, hot));
    }
    // For fingers with all the room below the keys.
    let above = crate::touch::room::or(3., (y + h - ky - kh - 2.).clamp(3., 10.));
    d.hit(edge, x, y + h - above, HEAD, above + 2.);
}
/// The sign of what a lane does when clips move: an arrow, a pin or a lock.
fn rule_mark(d: &mut Draw<'_>, x: f32, y: f32, rule: Rule, ink: u32) {
    let (x, y) = (d.px(x), d.py(y));
    let (ux, uy) = d.unit();
    match rule {
        Rule::Follows => {
            d.rect(x - 4., y, 7., uy, 0., ink);
            d.poly(&[(x + 1., y - 3.), (x + 4.5, y + uy / 2.), (x + 1., y + 3. + uy)], ink);
        }
        Rule::Stays => {
            d.rect(x - 3., y - 4., 6. + ux, uy, 0., ink);
            d.rect(x, y - 4., ux, 8., 0., ink);
            d.rect(x - 3., y + 4., 6. + ux, uy, 0., ink);
        }
        Rule::Locked => {
            d.rect(x - 4., y - 0.5, 8., 5., 1., ink);
            d.rect(x - 2.5, y - 4., 5., ux, 0., ink);
            d.rect(x - 2.5, y - 4., ux, 4., 0., ink);
            d.rect(x + 2.5 - ux, y - 4., ux, 4., 0., ink);
        }
    }
}
/// The curve over the clips of a row.
pub(super) fn cover(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    row: usize,
    y: f32,
) {
    let mut seen = v.arrange.strands.seen.iter().enumerate();
    let Some((n, s)) = seen.find(|(_, s)| s.row == Some(row) && s.place.cover) else {
        return;
    };
    let y = y + s.top;
    // A clip whose events have the keys has the pointer too. Everywhere else
    // the curve is on top, and clips are held by their titles.
    let right = axis.x + axis.w;
    let clear = v.studio.events_on_top().and_then(|(i, k)| {
        let mine = v.arrange.rows.get(row)?.row == crate::session::folders::Row::Track(i);
        let c = v.session.tracks.get(i)?.lane.clips.get(k)?;
        let at = |f: u64| axis.at(f as f64).clamp(axis.x, right);
        mine.then(|| (at(c.start), at(c.end())))
    });
    let (l, r) = clear.unwrap_or((right, right));
    let parts = [(axis.x, l), (r, right)];
    for (a, b) in parts {
        d.wash(a, y, b - a, s.h, WELL, 110);
    }
    d.clip(axis.x, y, axis.w, s.h);
    curve_in(d, v, axis, sections, (n, s), y);
    d.restore();
    for (a, b) in parts.into_iter().filter(|p| p.1 > p.0) {
        d.hit(action(Part::Graph(n as u16)), a, y, b - a, s.h);
    }
    // What it is, at the left edge.
    let (group, name) = v.studio.strand_name(s.place.owner, &s.place.param);
    let now = v.studio.strand_now(s.place.owner, &s.place.param);
    let now = v.studio.strand_value(s.place.owner, &s.place.param, now);
    if s.h >= 24. {
        let text = fit(d, &told!("{group} • {name}   {now}", group, name, now), 10., axis.w * 0.5);
        let w = d.measure(&text, 10.) + 12.;
        d.bezel(axis.x + 4., y + 2., w, 15., 3., EDGE, PANEL);
        d.text(axis.x + 10., y + 9.5, 10., &text, TEXT);
        d.hit(action(Part::Name(n as u16)), axis.x + 4., y + 2., w, 15.);
    }
}
/// A curve with its points and everything that is being done to it.
fn curve_in(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    sections: &[Section],
    (n, s): (usize, &Seen),
    y: f32,
) {
    let (owner, param) = (s.place.owner, &s.place.param);
    let points = v.studio.strand_points(owner, param);
    let room = Studio::strand_room(param).min(s.h * 0.2);
    let title = v.studio.strand_title(s);
    let own = kind_ink(param.layer(), ink_of(v, owner));
    autoclips::under(d, v, axis, (s, own), y);
    let e = Envelope {
        points: &points,
        rest: v.studio.strand_rest(owner, param),
        y: y + title + room,
        h: s.h - title - 2. * room,
        range: v.studio.strand_reach(param),
        map: (*param == Param::Tempo).then_some(sections),
    };
    if s.h >= 44. && !s.place.cover {
        d.rect(axis.x, d.py(e.at(0.5)), axis.w, 1., 0., LINE_THIN);
    }
    let on_air = v.session.reads(owner, param) && !v.session.setting_rests(owner, param);
    let hot = heat(v, action(Part::Graph(n as u16)));
    let ink = match (on_air, points.is_empty()) {
        (false, _) => FAINT,
        (_, true) => DIM,
        _ => mix(
            own,
            LIFT,
            0.25 + hot * 0.25,
        ),
    };
    let line = e.trace(axis, d.sx);
    if let Some(layer) = param.layer() {
        // Filled from where it changes nothing, which a value never is.
        let zero = d.py(e.at(layer.neutral()));
        let mut area = line.clone();
        if let (Some(a), Some(b)) = (line.first(), line.last()) {
            area.extend([(b.0, zero), (a.0, zero)]);
            d.glaze(&area, ink, if on_air { 0.28 } else { 0.1 });
        }
        let (step, long) = match layer {
            auto::Layer::Add => (9., 5.),
            auto::Layer::Scale => (4., 2.),
        };
        let mut x = axis.x;
        while x < axis.x + axis.w && !s.folded {
            d.rect(x, zero, long, 1., 0., mix(WELL, ink, 0.75));
            x += step;
        }
    }
    if s.folded {
        curve::band(d, &e, axis, ink, 0.26);
        let (line, wide) = d.level(line, 1.2);
        d.path(&line, wide, ink);
        return;
    }
    let chosen = v.arrange.strands.times(owner, param);
    match v.studio.blocky(&s.place) {
        true => drop(curve::band(d, &e, axis, ink, 0.26)),
        false => curve::ranges(d, &e, axis, chosen, ink),
    }
    d.rimmed(line, 1.8, 1.1, ink);
    let by_slot = v.live.covered_by(owner, param).is_some();
    if by_slot || !on_air && !points.is_empty() {
        // Where the setting really is.
        let here = e.at(v.studio.strand_now(owner, param));
        let mut x = axis.x;
        while x < axis.x + axis.w {
            d.rect(x, d.py(here), 6., 1., 0., AMBER_INK);
            x += 10.;
        }
    }
    if let Owner::Track(i) = owner {
        let ink = mix(ink, LIFT, 0.35);
        own_curves(d, v, axis, &e, (i, param), (y, s.h), ink);
    }
    if !v.studio.blocky(&s.place) {
        handles(d, axis, &e, chosen, ink);
        frame(d, v, axis, &e, (n, s), y);
    }
    autoclips::over(d, v, axis, sections, &e, (n, s, own), y);
    working(d, v, axis, &e, (n, s), y);
}
/// Where a clip has a curve of its own for a setting, that one is heard and
/// the one of the track rests, unless it is a relative one. It is drawn with
/// every repeat of its clip.
fn own_curves(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    e: &Envelope<'_>,
    (i, param): (usize, &Param),
    (y, h): (f32, f32),
    ink: u32,
) {
    let t = &v.session.tracks[i];
    let has = |c: &Clip| {
        let mut all = c.curves.iter();
        all.any(|x| x.param == *param && !x.points.is_empty())
    };
    if !t.lane.clips.iter().any(has) {
        return;
    }
    let seen = (axis.start.max(0.) as u64, (axis.start + axis.span) as u64 + 1);
    let ends = t.clip_ends();
    let ux = d.unit().0;
    for (c, end) in t.lane.clips.iter().zip(ends).filter(|(c, _)| has(c)) {
        let out = end <= c.start || end <= seen.0 || c.start >= seen.1;
        if out || c.silent || c.trails() {
            continue;
        }
        let part = curve::cut_axis(axis, axis.at(c.start as f64), axis.at(end as f64));
        if part.w <= 0. {
            continue;
        }
        let most = (part.w / 6.) as usize + 2;
        let Some(all) = auto::heard(&t.lane, c, param, (seen.0, seen.1.min(end)), most) else {
            continue;
        };
        // One that is laid over the track's goes on beside it.
        if param.layer().is_none() {
            d.wash(part.x, y, part.w, h, WELL, 120);
        }
        for at in all.turns.iter().filter(|_| all.points.is_some()) {
            let x = d.px(axis.at(*at as f64));
            d.rect(x, y, ux, h, 0., mix(WELL, ink, 0.4));
        }
        match &all.points {
            Some(points) => {
                let own = Envelope { points, ..*e };
                curve::band(d, &own, &part, ink, 0.26);
                let line = own.trace(&part, d.sx);
                d.rimmed(line, 1.5, 1., ink);
            }
            None => {
                let mid = d.py(e.at(0.5));
                d.rect(part.x, mid - 1., part.w, 3., 0., ink);
            }
        }
    }
}
/// Points, but not where they are too close to tell apart.
fn handles(d: &mut Draw<'_>, axis: &Axis, e: &Envelope<'_>, chosen: &[u64], ink: u32) {
    let seen = e.seen(axis);
    let near = |a: usize, b: usize| axis.px((seen[b].at - seen[a].at) as f64) < 7.;
    for (n, p) in seen.iter().enumerate() {
        let picked = chosen.binary_search(&p.at).is_ok();
        let crowded = n > 0 && near(n - 1, n) && (n + 1 == seen.len() || near(n, n + 1));
        if crowded && !picked {
            continue;
        }
        let (px, py) = (axis.at(p.at as f64), e.at(p.value));
        d.circle(px, py, if picked { 6. } else { 5. }, INK);
        // Filled and larger, so that it does not rest on colour.
        d.circle(
            px,
            py,
            if picked { 5. } else { 3.8 },
            if picked { TEXT } else { ink },
        );
        if !picked {
            d.circle(px, py, 1.8, INK);
        }
    }
}
/// The frame around selected points, with its handles.
fn frame(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    e: &Envelope<'_>,
    (n, s): (usize, &Seen),
    y: f32,
) {
    let (x, up) = (|at| axis.at(at as f64), |value| e.at(value));
    let room = (y + v.studio.strand_title(s), y + s.h);
    let Some(f) = v.studio.strand_framed(n, &x, &up, room) else {
        return;
    };
    let (l, r) = (f.left.max(axis.x - 9.), f.right.min(axis.x + axis.w + 9.));
    if r <= l || s.h < 24. {
        return;
    }
    let (t, b) = (f.top, f.bottom);
    let (ux, uy) = d.unit();
    for y in [t, b - uy] {
        d.rect(l, y, r - l, uy, 0., MID);
    }
    for x in [l, r - ux] {
        d.rect(x, t, ux, b - t, 0., MID);
    }
    let on = v.studio.strand_pulls(n);
    for (pull, x, y) in f.pulls() {
        let (x, y) = (d.px(x), d.py(y));
        let hot = on == Some(pull);
        // Larger for fingers, as the place that takes them is.
        let half = if hot { 4. } else { 3. } * crate::touch::room::or(1., 2.);
        let ink = if hot { HOT } else { TEXT };
        let (w, h) = match pull {
            strands::Pull::Top | strands::Pull::Bottom => (half * 2.5, half),
            strands::Pull::Side(_) => (half, half * 2.5),
            strands::Pull::Corner(_) => (half, half),
        };
        d.rect(x - w - 1., y - h - 1., 2. * w + 2., 2. * h + 2., 0., INK);
        d.rect(x - w, y - h, 2. * w, 2. * h, 0., ink);
    }
}
/// Marked time, the pen, and the value under the pointer. The tempo lane shows
/// the same.
pub(super) fn working(
    d: &mut Draw<'_>,
    v: &View<'_>,
    axis: &Axis,
    e: &Envelope<'_>,
    (n, s): (usize, &Seen),
    y: f32,
) {
    let l = &v.arrange.strands;
    let (owner, param) = (s.place.owner, &s.place.param);
    let (ux, uy) = d.unit();
    if let Some((from, to)) = l.mark.filter(|_| l.marks(owner, param)) {
        let (a, b) = (axis.at(from as f64), axis.at(to as f64));
        let (left, right) = (a.max(axis.x), b.min(axis.x + axis.w));
        if right > left {
            d.wash(left, y, right - left, s.h, LIFT, 24);
            for x in [a, b - ux] {
                d.rect(x, y, ux, s.h, 0., TEXT);
            }
            // The top scales, and its corners tilt, where the lane is about points.
            let points = !v.studio.blocky(&s.place);
            if points {
                d.rect(left, y, right - left, 2. * uy, 0., MID);
            }
            if points && s.h >= 24. {
                for x in [a, b - 5.] {
                    d.rect(x, y, 5., 5., 0., TEXT);
                }
            }
        }
        let here = l.over.is_some_and(|o| o.0 == n) && l.how().is_none();
        if let Some(z) = l.zone.filter(|_| here) {
            let (x, zy, w, h) = match z {
                Zone::Top => (left, y, right - left, 4.),
                Zone::Corner(false) => (a - 1., y, 9., 9.),
                Zone::Corner(true) => (b - 8., y, 9., 9.),
                Zone::Edge(false) => (a - 1., y, 3., s.h),
                Zone::Edge(true) => (b - 2., y, 3., s.h),
                Zone::Body => (left, y, 0., 0.),
            };
            if w > 0. {
                d.rect(x, zy, w, h, 0., HOT);
            }
        }
    }
    if let Some((at, value)) = l.pen.filter(|_| l.at.as_ref() == Some(&s.place)) {
        let (x, py) = (d.px(axis.at(at as f64)), d.py(e.at(value)));
        d.rect(x - 7., py, 15., uy, 0., HOT);
        d.rect(x, py - 7., ux, 15., 0., HOT);
    }
    let Some((_, at, value)) = l.over.filter(|o| o.0 == n) else {
        return;
    };
    let blocky = v.studio.blocky(&s.place);
    let cuts = matches!(l.how(), None | Some(How::Cut(..)));
    if blocky && !(v.studio.strand_hand_tool() == Tool::Knife && cuts) {
        return;
    }
    if matches!(
        l.how(),
        Some(How::Band(..) | How::Mark(_) | How::MarkAll(_))
    ) {
        return;
    }
    let hand = v.studio.strand_hand_tool();
    let (x, py) = (axis.at(at as f64), e.at(value));
    if hand == Tool::Knife {
        // It cuts here, and the line stays as it is.
        let px = d.px(x);
        d.rect(px - ux, y, 3. * ux, s.h - 1., 0., INK);
        d.rect(px, y, ux, s.h - 1., 0., HOT);
    } else if l.how().is_none() && l.mark.is_none() && hand != Tool::Range {
        d.circle(x, py, 2.5, TEXT);
    }
    let text = v.studio.strand_value(owner, param, value);
    let mut text = told!("{text}   {bars}", text, bars = bars(v, at));
    // A lane below a strip may have no room for the place in time.
    if s.place.cell && d.measure(&text, 10.) + 14. > axis.w {
        text = v.studio.strand_value(owner, param, value);
    }
    let w = d.measure(&text, 10.) + 12.;
    let x = match x + 12. + w > axis.x + axis.w {
        true => x - 12. - w,
        false => x + 12.,
    };
    // Nor for any of it beside the pointer. Then it is above or below.
    let tight = x < axis.x;
    let x = x.max(axis.x + 1.);
    let up = if tight && py - 20. < y + 1. { py + 8. } else { py - 20. };
    let ty = up.clamp(y + 1., (y + s.h - 17.).max(y + 1.));
    d.bezel(x, ty, w, 15., 3., EDGE, PANEL);
    d.text(x + 6., ty + 7.5, 10., &text, TEXT);
}
/// The frame around points, and the place of a lane that is being moved.
pub(super) fn over(d: &mut Draw<'_>, v: &View<'_>, axis: &Axis, tops: impl Fn(usize) -> f32) {
    let l = &v.arrange.strands;
    let ours = l.at.as_ref().is_some_and(|p| !p.cell);
    if let Some((a, b)) = l.band().filter(|_| ours) {
        let (x, r) = (axis.at(a.0).max(axis.x), axis.at(b.0).min(axis.x + axis.w));
        if r > x {
            d.wash(x, a.1, r - x, b.1 - a.1, LIFT, 22);
            rows::frame(d, x, a.1, r - x, b.1 - a.1, TEXT);
        }
    }
    let (Some(How::Order(to)), Some(at)) = (l.how(), &l.at) else {
        return;
    };
    let shelf = v.session.shelf(at.owner);
    let place = |i: usize| {
        let param = &shelf.rows.get(i)?.param;
        let mine = |s: &Seen| s.place.owner == at.owner && !s.place.cover;
        let n = l
            .seen
            .iter()
            .position(|s| mine(s) && s.place.param == *param)?;
        Some((tops(n), l.seen[n].h))
    };
    let y = place(*to).map(|p| p.0);
    let y = y.or_else(|| place(to.checked_sub(1)?).map(|p| p.0 + p.1));
    if let Some(y) = y {
        d.rect(axis.x - HEAD, y - 1., HEAD + axis.w, 2., 0., HOT);
    }
}

// ----------------------------------------------------------------- the list

const LINE: f32 = 20.;
const COLUMN: f32 = 270.;

/// The list of everything that can have a lane, over the clips.
pub(super) fn chooser(d: &mut Draw<'_>, v: &View<'_>, x: f32, y: f32, w: f32, h: f32) {
    let l = &v.arrange.strands;
    let Some(f) = &l.finder else { return };
    let w = (w - 16.).min(640.);
    let list = v.studio.strand_list();
    let columns = (w / COLUMN).floor().max(1.) as usize;
    let most = ((h - 78. - 10.) / LINE).floor().max(2.) as usize;
    // As high as the list needs, but it does not jump about while one types.
    let rows = list.len().div_ceil(columns).clamp(8, 18).min(most);
    let h = 78. + rows as f32 * LINE;
    let (x, y) = (d.px(x + 8.), d.py(y + 6.));
    d.rect(x - 1., y - 1., w + 2., h + 2., 7., INK);
    d.bezel(x, y, w, h, 6., FRAME, PANEL);
    d.hit(action(Part::List), x, y, w, h);
    let field = 230f32.min(w * 0.45);
    d.bezel(x + 8., y + 8., field, 24., 3., HOT, WELL);
    let typed = fit(d, &f.filter, 12., field - 30.);
    let cy = y + 20.;
    match typed.is_empty() {
        true => d.text(x + 24., cy, 11., "Type to filter", DIM),
        false => d.text(x + 18., cy, 12., &typed, TEXT),
    }
    let caret = x + 19. + d.measure(&typed, 12.);
    d.caret(d.px(caret), y + 13., 14.);
    let count = list.len();
    let page = rows * columns;
    let at = f.at.min(count.saturating_sub(1));
    let first = at / page * page;
    let mut end = x + w - 8.;
    if count > page {
        for (n, icon_) in [(1, Action::Next), (-1, Action::Previous)] {
            let a = action(Part::Turn(n * page as i16));
            end -= 26.;
            key(d, end, y + 8., 26., 24., false, RED, heat(v, a));
            icon(d, icon_, end + 13., cy, TEXT);
            d.hit(a, end, y + 8., 26., 24.);
            end -= 4.;
        }
        let text = format!("{}/{}", at / page + 1, count.div_ceil(page));
        d.right(end - 4., cy, 10., &text, DIM);
        end -= 14. + d.measure(&text, 10.);
    }
    let text = told!(
        "{what} of {strand_owner}",
        what = arrange::count(count, "setting"),
        strand_owner = v.studio.strand_owner(f.owner)
    );
    let text = fit(d, &text, 11., end - x - field - 26.);
    d.text(x + field + 18., cy, 11., &text, MID);

    // Short ways to what is mostly wanted.
    let ky = y + 41.;
    let mut kx = x + 8.;
    let last = l
        .touched
        .as_ref()
        .map(|t| v.studio.strand_name(t.0, &t.1).1);
    let last = last.map_or(told!("Last moved: none"), |n| told!("Last moved: {n}", n));
    for (p, label, lit) in [
        (Part::Used, told!("With a curve"), f.used),
        (Part::Last, fit(d, &last, 10., 180.), false),
        (Part::Every, told!("A lane for every curve"), false),
    ] {
        let label = &label;
        let kw = d.measure(label, 10.) + 16.;
        press(d, v, p, kx, ky, kw, label, lit, LIT);
        kx += kw + 5.;
    }
    let top = y + 66.;
    let cw = (w - 6.) / columns as f32;
    let some = &list[first.min(count)..(first + page).min(count)];
    let mut group = String::new();
    for (n, item) in v.studio.strand_items(some).into_iter().enumerate() {
        let (ix, iy) = (
            x + 8. + (n / rows) as f32 * cw,
            top + (n % rows) as f32 * LINE,
        );
        let (iw, k) = (cw - 10., first + n);
        let (on, a) = (k == at, action(Part::Pick(k as u16)));
        match on {
            true => d.bezel(ix, iy, iw, LINE - 1., 3., HOT, LIT),
            false if heat(v, a) > 0. => d.rect(ix, iy, iw, LINE - 1., 3., RAISED),
            _ => {}
        }
        let cy = iy + (LINE - 1.) / 2.;
        let head = item.group != group || n % rows == 0;
        let wide = iw * 0.4;
        if head {
            let name = fit(d, &item.group, 11., wide - 16.);
            d.text(ix + 8., cy, 11., &name, if on { TEXT } else { DIM });
        }
        let value = fit(d, &item.value, 10., iw * 0.25);
        let used = d.measure(&value, 10.);
        d.right(ix + iw - 8., cy, 10., &value, if on { TEXT } else { DIM });
        let name = fit(d, &item.name, 11., iw - wide - used - 20.);
        d.text(
            ix + wide,
            cy,
            11.,
            &name,
            if item.fixed { DIM } else { TEXT },
        );
        if item.used {
            d.circle(ix + wide - 7., cy, 2.5, HOT);
        }
        d.hit(a, ix, iy, iw, LINE);
        group = item.group;
    }
    if count == 0 {
        let cy = top + rows as f32 * LINE / 2.;
        let title = if f.used {
            "Nothing here has a curve yet"
        } else {
            "Nothing has this name here"
        };
        d.center(x + w / 2., cy - 9., 13., title, TEXT);
        let body = "Backspace makes the filter shorter. Escape closes the list.";
        d.center(x + w / 2., cy + 11., 11., body, MID);
    }
}
