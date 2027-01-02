// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of devices: a card for everything in the chain on show, and the
//! gaps between them that something new goes into. What it shows and in which
//! order comes from `studio/nest/row.rs`.
use super::{
    device::{frame, module_card, shown_lane},
    *,
};
use crate::studio::{
    device::Part,
    nest::{
        self,
        cards::Tool,
        drag::Mark,
        row::{Piece, Plan},
        tree::{Item, Row},
    },
};

type Area = (f32, f32, f32, f32);
const GAP: f32 = 14.;
/// Cards get no narrower than this for their weight before the row scrolls. An
/// instrument with a filter, a drive and a delay fits into 1160 points.
const LEAST: f32 = 72.;
/// The foot of a card with its controls.
pub(super) const FOOT: f32 = 22.;

/// A size with the pointer, and what it has to be for a finger.
fn or(plain: f32) -> f32 {
    room::or(plain, room::LEAST.max(plain))
}
fn act(part: nest::Part) -> Action {
    Action::Nest(part)
}
/// Where everything of the row is, from the left edge of the first piece.
struct Line {
    plan: Plan,
    /// Left edge and width of every piece.
    at: Vec<(f32, f32)>,
    /// The piece of each card.
    cards: Vec<usize>,
    /// Left and right edge of the view.
    from: f32,
    to: f32,
    first: usize,
    last: usize,
    scrolls: bool,
}
impl Line {
    fn new(v: &View<'_>, left: f32, w: f32) -> Self {
        let s = v.studio;
        let plan = s.plan();
        let gap = or(GAP);
        let lane = shown_lane(v);
        let weigh = |r: &Row| match r.item {
            _ if s.slim(r) => 0.66f32,
            Item::Module(_) => 2.5,
            Item::Insert(i) => match lane.chain.get(i).map(|x| x.fx) {
                Some(Fx::Filter) => 3.3,
                Some(Fx::Drive) => 2.3,
                _ => 4.2,
            },
            Item::Chain(..) => 0.8,
            _ => 1.1,
        };
        let weight = |p: &Piece| match p {
            Piece::Card(i) => plan.rows.get(*i).map_or(0., weigh),
            Piece::Gap(_) => 0.,
        };
        let all: f32 = plan.pieces.iter().map(weight).sum();
        let gaps = gap * plan.gaps.len() as f32;
        let count = plan.rows.len();
        let unit = ((w - left - 12. - gaps) / all.max(0.1)).min(190.);
        let scrolls = count > 0 && unit < LEAST;
        let unit = if scrolls { 108. } else { unit };
        let (from, to) = if scrolls {
            (left + 38., w - 38.)
        } else {
            (left + 6., w - 6.)
        };
        // The widest one is in view as a whole in a narrow pane, too.
        let most = (to - from - gap).max(200.);
        let mut x = 0.;
        let mut at = vec![];
        let mut cards = vec![0; count];
        for (n, p) in plan.pieces.iter().enumerate() {
            let wide = match p {
                Piece::Gap(_) => gap,
                Piece::Card(i) => {
                    cards[*i] = n;
                    (weight(p) * unit).min(most).round()
                }
            };
            at.push((x, wide));
            x += wide;
        }
        let mut line = Self { plan, at, cards, from, to, first: 0, last: count, scrolls };
        if scrolls {
            let end = x;
            let limit = (0..count).find(|&i| end - line.start(i) <= to - from + 0.5);
            let limit = limit.unwrap_or(count - 1);
            v.device.limit.set(limit);
            line.first = v.device.scroll.min(limit);
            let x = line.start(line.first);
            let whole = |&i: &usize| {
                let (left, wide) = line.at[line.cards[i]];
                left + wide - x <= to - from + 0.5
            };
            let fits = (line.first..count).take_while(whole).count();
            line.last = line.first + fits.max(1);
        } else {
            v.device.limit.set(0);
        }
        v.device.room.set((line.last - line.first).max(1));
        line
    }
    /// Where the view begins for a card: with the gap ahead of it.
    fn start(&self, card: usize) -> f32 {
        let n = self.cards.get(card).copied().unwrap_or(0);
        let before = n.checked_sub(1).filter(|&n| matches!(self.plan.pieces[n], Piece::Gap(_)));
        // From the first card on everything that is there.
        let n = if card == 0 { 0 } else { before.unwrap_or(n) };
        self.at.get(n).map_or(0., |p| p.0)
    }
}
/// "Devices 2 to 4 of 9" once there are more than fit.
pub(super) fn range(v: &View<'_>, w: f32) -> Option<String> {
    let l = Line::new(v, super::nest::width(w), w);
    let count = l.plan.rows.len();
    l.scrolls.then(|| {
        format!("Devices {} to {} of {count}", l.first + 1, l.last.min(count))
    })
}
/// The device behind the last one that there is room for. Half its dials would
/// only be in the way, so it says its name and comes into view with a click.
fn ahead(d: &mut Draw<'_>, v: &View<'_>, name: &str, (x, y, w, h): Area) {
    if w < 40. {
        return;
    }
    let a = Action::Device(Part::Scroll(1));
    let hot = heat(v, a);
    d.bezel(x, y, w, h, 6., PLATE_RIM, PLATE);
    d.hit(a, x, y, w, h);
    let lines = palette::wrap(d, name, 11., w - 12.);
    let top = y + h / 2. - (lines.len() as f32 - 1.) * 7.;
    for (n, line) in lines.iter().enumerate() {
        let ink = if hot > 0. { TEXT } else { MID };
        d.center(x + w / 2., top + n as f32 * 14., 11., line, ink);
    }
}
/// The devices of the chain on show, between two edges.
pub(super) fn row(d: &mut Draw<'_>, v: &View<'_>, left: f32, w: f32, y: f32, h: f32) {
    let l = Line::new(v, left, w);
    let nest = v.studio.nested();
    let focus = nest.focus && nest.cards && !v.arrange.focus && !v.inspector.focus;
    d.hit(Action::Device(Part::Row), left + 1., y, w - left - 1., h);
    if focus {
        d.rect(left + 1., y, w - left - 1., 2., 0., HOT);
    }
    if l.plan.rows.len() == usize::from(l.plan.lead) {
        bare(d, v, left, w, y, h);
    }
    if l.scrolls {
        d.clip(l.from, y, l.to - l.from, h);
    }
    let shift = l.from - l.start(l.first);
    let accent = hue(v, v.selected);
    // What a container holds lies on a ground of its own.
    for s in l.plan.spans.iter().rev() {
        let Some(((a, _), (b, wide))) = l.at.get(s.from).copied().zip(l.at.get(s.to - 1).copied())
        else {
            continue;
        };
        let (x, end) = ((a + shift).max(l.from - 4.), (b + wide + shift).min(l.to + 4.));
        let step = s.depth.min(3) as f32 * 1.5;
        if end > x {
            let face = mix(PANEL, accent, 0.1 + 0.05 * s.depth.min(4) as f32);
            d.bezel(x, y + 3. + step, end - x, h - 6. - 2. * step, 7., EDGE, face);
        }
    }
    let chosen = v.studio.card_at(&l.plan);
    let begin = l.start(l.first);
    for (n, p) in l.plan.pieces.iter().enumerate() {
        let (at, wide) = l.at[n];
        let x = d.px(at + shift);
        if at < begin - 0.5 {
            continue;
        }
        if x >= l.to {
            break;
        }
        let hits = d.hits.len();
        match *p {
            Piece::Gap(i) => gap(d, v, &l.plan, i, (x, y + 9., wide, h - 18.)),
            Piece::Card(i) => {
                let r = &l.plan.rows[i];
                let room = l.to - x;
                let mut cw = wide;
                // The last one draws in a little before it gives up its dials.
                // In a window below the smallest display it is cut, or they
                // would be far.
                if i > l.first && room < cw && room > cw * 0.6 {
                    cw = room;
                }
                if i > l.first && w > 1000. && cw > room + 0.5 {
                    ahead(d, v, &r.name, (x, y + 9., room, h - 18.));
                    break;
                }
                card(d, v, i, r, (x, y + 9., cw, h - 18.));
                marked(d, v, i, r, (x, y + 9., cw, h - 18.));
                if chosen == Some(i) {
                    d.rect(x + 2., y + 4., cw - 4., 2., 1., if focus { HOT } else { accent });
                }
            }
        }
        // Nothing beyond the edge can be touched.
        for hit in &mut d.hits[hits..] {
            hit.w = hit.w.min(l.to - hit.x).max(0.);
        }
        let mut at = 0;
        d.hits.retain(|hit| {
            at += 1;
            at <= hits || hit.w > 0.
        });
    }
    if !l.scrolls {
        return;
    }
    d.restore();
    for (step, x, more) in [
        (-1, left + 9., l.first > 0),
        (1, w - 33., l.first < v.device.limit.get()),
    ] {
        let a = Action::Device(Part::Scroll(step));
        let (top, tall) = (y + 9., h - 18.);
        let heat = if more { heat(v, a) } else { 0. };
        key(d, x, top, 24., tall, false, RED, heat);
        let (cx, cy, s) = (x + 12., top + tall / 2., step as f32);
        let c = if more { TEXT } else { FAINT };
        let arrow = [
            (cx - 3. * s, cy - 6.),
            (cx + 4. * s, cy),
            (cx - 3. * s, cy + 6.),
        ];
        d.poly(&arrow, c);
        d.hit(a, x, top, 24., tall);
    }
}
/// What stands there before there is a device.
fn bare(d: &mut Draw<'_>, v: &View<'_>, left: f32, w: f32, y: f32, h: f32) {
    let (title, body) = match v.studio.way().path().is_empty() {
        true => (
            "No devices on this track",
            "The plus at the left puts one here. Ctrl+B looks for sounds and effects.",
        ),
        false => ("No devices in this layer", "The plus puts one here."),
    };
    let x = (left + w) / 2.;
    d.center(x, y + h / 2. - 9., 14., title, TEXT);
    d.center(x, y + h / 2. + 12., 11., body, MID);
}
/// The way of the sound between two cards, and a plus where something can go.
fn gap(d: &mut Draw<'_>, v: &View<'_>, plan: &Plan, i: usize, (x, y, w, h): Area) {
    let a = act(nest::Part::Gap(i));
    let takes = plan.gaps[i].why.is_none();
    let hot = heat(v, a);
    let (cx, cy) = (d.px(x + w / 2.), d.py(y + h / 2.));
    d.rect(x, cy - 1., w, 2., 0., FAINT);
    d.hit(a, x, y, w, h);
    // Fingers have no way to come near, so for them it is always there. So it
    // is where nothing else shows that something can go.
    let first = plan.rows.len() == usize::from(plan.lead);
    if let Some(over) = v.studio.carrying() {
        if matches!(over.mark, Mark::Gap(g) if g == i) {
            let ink = if over.to.is_ok() { HOT } else { DIM };
            d.rect(cx - 1.5, y - 4., 3., h + 8., 1.5, ink);
        }
        return;
    }
    if hot <= 0. && !room::on() && !first {
        return;
    }
    let r = or(w).min(26.) / 2. - 1.;
    let (rim, face, ink) = match takes {
        true => (EDGE, mix(KEY, LIFT, hot * 0.4), TEXT),
        false => (FAINT, PANEL, DIM),
    };
    if hot > 0. {
        d.rect(cx - 1., y, 2., h, 1., if takes { HOT } else { FAINT });
    }
    d.circle(cx, cy, r, rim);
    d.circle(cx, cy, r - 1., face);
    let arm = (r * 0.55).round();
    d.rect(cx - arm, cy - 1., 2. * arm, 2., 0., ink);
    if takes {
        d.rect(cx - 1., cy - arm, 2., 2. * arm, 0., ink);
    }
}
/// A card that is on its way is veiled, and one that would take what is carried
/// has a frame.
fn marked(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w, h): Area) {
    let Some(c) = v.studio.nested().carry.as_ref().filter(|c| c.begun) else {
        return;
    };
    if c.has(v.selected, r) {
        d.veil(x, y, w, h, 50);
    }
    if let Some(over) = c.over.as_ref().filter(|o| matches!(o.mark, Mark::Card(c) if c == i)) {
        outline(d, (x, y, w, h), if over.to.is_ok() { HOT } else { DIM });
    }
}
fn outline(d: &mut Draw<'_>, (x, y, w, h): Area, ink: u32) {
    for (x, y, w, h) in [
        (x, y, w, 2.),
        (x, y + h - 2., w, 2.),
        (x, y, 2., h),
        (x + w - 2., y, 2., h),
    ] {
        d.rect(x, y, w, h, 0., ink);
    }
}
/// What is on its way, beside the pointer, with where it would go or why it
/// cannot.
pub(super) fn carried(d: &mut Draw<'_>, v: &View<'_>, w: f32, h: f32) {
    let Some(c) = v.studio.nested().carry.as_ref().filter(|c| c.begun) else {
        return;
    };
    if !v.studio.carried_here() {
        return;
    }
    let mut lines = vec![];
    let mut copy = false;
    if let Some(over) = &c.over {
        if let Mark::Area(hit) = over.mark {
            let ink = if over.to.is_ok() { HOT } else { DIM };
            outline(d, (hit.x, hit.y, hit.w, hit.h), ink);
        }
        copy = over.copy;
        let says = over.to.as_ref().err().unwrap_or(&over.name);
        lines = palette::wrap(d, says, 10., 240.);
    }
    let name = match copy {
        true => format!("Copy of {}", c.name()),
        false => c.name(),
    };
    let name = fit(d, &name, 11., 240.);
    let wide = lines.iter().map(|l| d.measure(l, 10.)).fold(d.measure(&name, 11.), f32::max);
    let (bw, bh) = ((wide + 20.).ceil(), 22. + 14. * lines.len() as f32);
    let x = d.px((c.at.0 + 14.).min(w - bw - 4.).max(4.));
    let y = d.py((c.at.1 + 12.).min(h - bh - 4.).max(4.));
    d.bezel(x, y, bw, bh, 4., EDGE, RAISED);
    d.text(x + 10., y + 11., 11., &name, TEXT);
    for (n, line) in lines.iter().enumerate() {
        d.text(x + 10., y + 26. + 14. * n as f32, 10., line, MID);
    }
}
fn card(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w, h): Area) {
    if v.studio.slim(r) {
        return slim(d, v, i, r, (x, y, w, h));
    }
    let foot = match h > 120. {
        true => or(FOOT),
        false => 0.,
    };
    let lane = shown_lane(v);
    match r.item {
        Item::Module(id) => {
            if let Some(n) = lane.sound.index_of(id) {
                module_card(d, v, n, x, y, w, h, foot);
            }
        }
        Item::Insert(n) => {
            // Dials follow their curves.
            let own = v.auto.chain.as_ref();
            let own = own.filter(|_| v.studio.way().path().is_empty());
            if let Some(dev) = own.unwrap_or(&lane.chain).get(n) {
                // The card itself lies below everything on it.
                d.hit(act(nest::Part::Card(i)), x, y, w, h);
                device(d, v, n, dev, (x, y, w, h), foot);
            }
        }
        _ => plain(d, v, i, r, (x, y, w, h)),
    }
    fold(d, v, i, r, (x, y, w));
    if foot > 0. {
        tools(d, v, i, r, (x, y + h - foot, w, foot));
    }
}
/// The arrow at the right end of a header.
fn fold(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w): (f32, f32, f32)) {
    if !Tool::Fold.on(r) {
        return;
    }
    let a = act(nest::Part::Tool(i, Tool::Fold));
    let (cx, cy) = (x + w - 13., y + 15.);
    let ink = mix(MID, TEXT, heat(v, a) * 2.);
    let arrow = match r.folded == Some(true) || v.studio.slim(r) {
        true => [(cx - 3., cy - 5.), (cx + 4.5, cy), (cx - 3., cy + 5.)],
        false => [(cx - 5., cy - 3.), (cx + 5., cy - 3.), (cx, cy + 4.5)],
    };
    d.poly(&arrow, ink);
    let wide = or(22.);
    d.hit(a, x + w - wide, y, wide, or(28.));
}
/// Controls along the foot, as many as there is room for with their words.
fn tools(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w, h): Area) {
    let all = Tool::FOOT.into_iter().filter(|t| t.on(r));
    let words = Tool::FOOT.iter().map(|t| d.measure(t.name(), 9.));
    let least = or(words.fold(0., f32::max) + 8.);
    let fits = ((w - 9.) / (least + 3.)) as usize;
    let all: Vec<Tool> = all.take(fits).collect();
    if all.is_empty() {
        return;
    }
    let each = ((w - 9.) / all.len() as f32).min(90.);
    for (n, t) in all.into_iter().enumerate() {
        let a = act(nest::Part::Tool(i, t));
        let kx = d.px(x + 6. + n as f32 * each);
        key(d, kx, y, each - 3., h - 5., false, RED, heat(v, a));
        d.center(kx + (each - 3.) / 2., y + (h - 5.) / 2., 9., t.name(), TEXT);
        d.hit(a, kx, y - 1., each - 3., h);
    }
}
fn ink_of(r: &Row) -> u32 {
    if r.on && !r.off && !r.rests { TEXT } else { MID }
}
fn power(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y): (f32, f32)) {
    let a = match r.item {
        Item::Insert(n) => Action::ToggleFx(n),
        _ => act(nest::Part::Tool(i, Tool::Power)),
    };
    key(d, x + 7., y + 6., 20., 18., false, RED, heat(v, a));
    lamp(d, x + 17., y + 15., r.on && !r.off && !r.rests);
    d.hit(a, x, y, or(30.), or(28.));
}
/// A folded card: its switch and its name from top to bottom.
fn slim(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w, h): Area) {
    let a = act(nest::Part::Card(i));
    frame(d, x, y, w, h, heat(v, a));
    d.hit(a, x, y, w, h);
    if r.power {
        power(d, v, i, r, (x, y));
    }
    fold(d, v, i, r, (x, y, w));
    words(d, r, (x + 6., y + 36., w - 12., h - 42.), None);
}
/// The name of a card in as many lines as it needs, and below it what it is.
fn words(d: &mut Draw<'_>, r: &Row, (x, y, w, h): Area, below: Option<&str>) {
    let lines = palette::wrap(d, &r.name, 11., w);
    let most = ((h / 14.) as usize).max(1);
    let mut ty = y + 7.;
    for line in lines.iter().take(most) {
        let line = fit(d, line, 11., w);
        d.center(x + w / 2., ty, 11., &line, ink_of(r));
        ty += 14.;
    }
    let Some(below) = below else { return };
    ty += 4.;
    for line in palette::wrap(d, below, 9., w) {
        if ty + 6. > y + h {
            break;
        }
        d.center(x + w / 2., ty, 9., &line, MID);
        ty += 12.;
    }
}
/// A device without a picture: what it is called, and what it is.
fn plain(d: &mut Draw<'_>, v: &View<'_>, i: usize, r: &Row, (x, y, w, h): Area) {
    let a = act(nest::Part::Card(i));
    frame(d, x, y, w, h, heat(v, a));
    d.hit(a, x, y, w, h);
    let mut left = 10.;
    if r.power {
        power(d, v, i, r, (x, y));
        left = 32.;
    }
    let room = w - left - 24.;
    let whole = d.measure_bold(&r.name, 10.) <= room;
    if whole {
        let (name, size) = snug_bold(d, &r.name, 12., room);
        d.bold(x + left, y + 15., size, &name, ink_of(r));
        if r.off {
            let long = d.measure_bold(&name, size);
            rows::struck(d, x + left, y + 15., long);
        }
    }
    let lead = i == 0 && v.studio.plan().lead;
    let kind = match r.item {
        Item::Cell(_) if lead => "The layer that these devices are in. Click to go out",
        Item::Cell(_) => "Layer. Click to see its devices",
        Item::Chain(..) => "Chain",
        Item::Notes(_) | Item::Player(_) => "Note effect",
        Item::Rig => "Container of instruments",
        Item::Patch => "Patch",
        Item::Plugin => "Plug-in",
        Item::Instrument => "Instrument",
        Item::Module(_) | Item::Insert(_) => "Effect",
    };
    let below = match (r.off, r.note.as_str()) {
        (true, _) => "Deactivated".into(),
        (_, note) if note.is_empty() || note == kind => kind.to_string(),
        (_, note) => format!("{kind}. {note}"),
    };
    let area = (x + 8., y + 38., w - 16., h - 44. - or(FOOT));
    match whole {
        true => {
            let mut ty = area.1 + area.3 / 2. - 8.;
            for line in palette::wrap(d, &below, 10., area.2) {
                if ty + 6. > area.1 + area.3 {
                    break;
                }
                d.center(x + w / 2., ty, 10., &line, MID);
                ty += 14.;
            }
        }
        false => words(d, r, area, Some(&below)),
    }
}
