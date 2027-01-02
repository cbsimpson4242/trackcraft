// SPDX-License-Identifier: GPL-3.0-or-later
//! What a hosted plug-in looks like in the row of devices: its first
//! parameters in its own words, and how it is doing.
use super::*;
use crate::audio::{
    automation::{self, Owner, Param},
    plugins::{
        live::{self, Status},
        Plugin,
    },
};

/// How the plug-in is doing, and whether that is bad news.
fn state(p: &Plugin) -> (String, bool) {
    match live::find(p.uid()).map(|i| (i.status(), i.load())) {
        None => (say("Not loaded").into(), false),
        Some((Status::Loading, _)) => (say("Loading").into(), false),
        Some((Status::Failed(_), _)) => (say("Stopped. Reload it on its page").into(), true),
        Some((Status::Running, load)) => (told!("{load:.1}% of a core", load = load * 100.), false),
    }
}
/// The body of its card, below the title.
#[allow(clippy::too_many_arguments)]
pub(super) fn card(
    d: &mut Draw<'_>,
    v: &View<'_>,
    p: &Plugin,
    module: u16,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let owner = Owner::Track(v.selected);
    let (text, bad) = state(p);
    let row = 18.;
    let rows = ((h - row) / row).max(0.) as usize;
    for (i, q) in p.params().iter().take(rows).enumerate() {
        let cy = y + row * (i as f32 + 0.5);
        let param = Param::Hosted { module, id: q.id };
        let value = automation::info(v.session, owner, &param)
            .zip(automation::read(v.session, owner, &param))
            .map_or(String::new(), |(info, value)| info.scale.show(value));
        let value = fit(d, &value, 10., w * 0.45);
        let used = d.measure(&value, 10.);
        let name = fit(d, &q.name, 10., w - used - 8.);
        d.text(x, cy, 10., &name, MID);
        d.right(x + w, cy, 10., &value, TEXT);
    }
    let more = p.params().len().saturating_sub(rows);
    let text = match more {
        0 => text,
        n if bad => told!("{text}, {n} more", text, n),
        n => told!("{n} more, {text}", n, text),
    };
    let text = fit(d, &text, 10., w);
    d.text(x, y + h - row / 2., 10., &text, if bad { HOT } else { DIM });
}
