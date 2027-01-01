// SPDX-License-Identifier: GPL-3.0-or-later
//! What clips of the arrangement hold: notes and sound with every repeat, the
//! marks of loops and links, and the parts that another clip covers.
use super::*;

/// Clips from the bottom to the top. Later ones cover those that began before,
/// in the picture as in the sound. One that is switched off lies beneath the
/// others that begin where it does, unless it is `picked`.
pub(super) fn order(t: &Track, picked: impl Fn(usize) -> bool) -> Vec<usize> {
    let clips = &t.lane.clips;
    let mut all: Vec<usize> = (0..clips.len()).collect();
    if clips.windows(2).any(|w| w[0].start >= w[1].start) {
        all.sort_by_key(|&i| (clips[i].start, !clips[i].off || picked(i), i));
    }
    all
}

/// Everything between two pixels of a clip that has its own area `y`, `h`.
pub(super) struct Body {
    pub l: f32,
    pub r: f32,
    pub y: f32,
    pub h: f32,
    pub body: u32,
    pub hue: u32,
    pub still: Still,
}
/// Notes and sound of a clip, up to the frame where another one takes over.
pub(super) fn content(
    d: &mut Draw<'_>,
    axis: &Axis,
    t: &Track,
    (c, end): (&Clip, u64),
    score: Option<&Score<'_>>,
    b: &Body,
) {
    let window = |x: f32| axis.frame(x).max(0.) as u64;
    let seen = (window(b.l), (window(b.r) + 1).min(end));
    if seen.1 <= seen.0 {
        return;
    }
    let most = ((b.r - b.l) / 3.) as usize + 2;
    if c.reel.is_some() {
        let ink = mix(b.body, b.hue, 0.72);
        let r = b.r.min(axis.at(end as f64) - 1.);
        return waveform(d, axis, t, c, (b.l, r), b.y, b.h, ink, false);
    }
    let Some(parts) = t.laid_between(c, seen, most) else {
        // Rounds too short to tell apart: a band says that something is there.
        let mid = d.py(b.y + b.h / 2.);
        let ink = mix(b.body, b.hue, 0.6);
        let r = b.r.min(axis.at(end as f64));
        d.rect(b.l, mid - 2., (r - b.l).max(1.), 4., 0., ink);
        return;
    };
    let wave = mix(b.body, b.hue, if score.is_some() { 0.24 } else { 0.72 });
    for c in &parts {
        let l = b.l.max(axis.at(c.start as f64) + 1.);
        let r = b.r.min(axis.at(c.end().min(end) as f64) - 1.);
        // What is stored beside notes is the sound of the instruments of the
        // program. It says nothing of a track that something else plays.
        if score.is_none() || !elsewhere(t) {
            waveform(d, axis, t, c, (l, r), b.y, b.h, wave, score.is_some());
        }
        if let Some(score) = score {
            notes(d, axis, (c, end), score, b);
        }
    }
}
/// Whether a plug-in, a container or gear plays the notes of a track, or
/// nothing does.
fn elsewhere(t: &Track) -> bool {
    let l = &t.lane;
    l.instrument().is_some() || l.rigged().is_some() || l.midi.output.is_some() || l.mute_keys()
}
/// The wave of a clip alone, behind something else.
pub(super) fn ghost(
    d: &mut Draw<'_>,
    axis: &Axis,
    t: &Track,
    (c, end): (&Clip, u64),
    (l, r): (f32, f32),
    (y, h): (f32, f32),
    ink: u32,
) {
    let window = |x: f32| axis.frame(x).max(0.) as u64;
    let seen = (window(l), (window(r) + 1).min(end));
    if seen.1 <= seen.0 {
        return;
    }
    if c.reel.is_some() {
        let r = r.min(axis.at(end as f64));
        return waveform(d, axis, t, c, (l, r), y, h, ink, true);
    }
    for c in t
        .laid_between(c, seen, (r - l) as usize)
        .unwrap_or_default()
    {
        let l = l.max(axis.at(c.start as f64));
        let r = r.min(axis.at(c.end().min(end) as f64));
        waveform(d, axis, t, &c, (l, r), y, h, ink, true);
    }
}
fn notes(d: &mut Draw<'_>, axis: &Axis, (c, end): (&Clip, u64), score: &Score<'_>, b: &Body) {
    let (y, h) = (b.y, b.h);
    let span = (score.high - score.low).max(11) as f32;
    let nh = (h / (span + 1.)).clamp(2., 6.);
    let at = |f: f64| axis.at(c.start as f64 + f - c.offset as f64);
    let source = |x: f32| axis.frame(x) - c.start as f64 + c.offset as f64;
    let stop = (c.offset + c.len.min(end.saturating_sub(c.start))) as f64;
    let first = source(b.l).max(c.offset as f64);
    let last = source(b.r).min(stop);
    if last <= first {
        return;
    }
    let budget = (axis.px(last - first) * 1.5) as usize + 16;
    for n in score.visible(c, first, last, budget) {
        let attack = score.frame(c, n.tick);
        let from = attack.max(first);
        let to = score.frame(c, n.tick + n.len).min(last);
        let struck = attack >= from;
        if to <= from || (score.kind == Instrument::Drums && !struck) {
            continue;
        }
        let (x, nw) = (at(from), (at(to) - at(from) - 1.).max(1.));
        let ny = y + (h - nh) * (1. - (n.key - score.low) as f32 / span);
        let force = n.velocity as f32 / 127.;
        let ink = match score.ink.plain() {
            true => mix(b.hue, LIFT, 0.1 + force * 0.45),
            false => b.still.shade(mix(score.ink.of(&n), LIFT, force * 0.2)),
        };
        match score.kind {
            // Drums are struck, so only the attack carries meaning.
            Instrument::Drums => d.rect(x, ny, nw.min(3.), nh, 0., ink),
            Instrument::Synth | Instrument::Patch => d.rect(x, ny, nw, nh, 1., ink),
            // Sampler notes show a bright trigger and a softer body.
            Instrument::Sampler => {
                d.rect(x, ny, nw, nh, 1., mix(b.body, ink, 0.7));
                if struck {
                    d.rect(x, ny, nw.min(2.), nh, 0., mix(ink, LIFT, 0.5));
                }
            }
        }
    }
}

/// The notes of a slot, small and in one colour.
pub(super) fn small(
    d: &mut Draw<'_>,
    axis: &Axis,
    c: &Clip,
    score: &Score<'_>,
    (l, r, y, h): (f32, f32, f32, f32),
    ink: u32,
) {
    let (first, last) = (c.offset as f64, (c.offset + c.len) as f64);
    let span = (score.high - score.low).max(11) as f32;
    let nh = (h / (span + 1.)).clamp(1.5, 4.);
    let at = |f: f64| axis.at(c.start as f64 + f - first).clamp(l, r);
    let plain = score.ink.plain();
    if !plain {
        // Colours that say something are seen on their own ground.
        d.rect(l, y - 1., r - l, h + 2., 1., WELL);
    }
    let budget = ((r - l) * 1.5) as usize + 16;
    for n in score.visible(c, first, last, budget) {
        let (a, b) = (score.frame(c, n.tick), score.frame(c, n.tick + n.len));
        if b <= first || a >= last {
            continue;
        }
        let x = at(a);
        let ny = y + (h - nh) * (1. - (n.key - score.low) as f32 / span);
        let ink = if plain { ink } else { score.ink.of(&n) };
        d.rect(x, ny, (at(b) - x - 0.5).max(1.), nh, 0., ink);
    }
}

/// A line with a notch at either end wherever a clip starts over.
pub(super) fn turns(d: &mut Draw<'_>, axis: &Axis, t: &Track, c: &Clip, b: &Body) {
    if !c.loops() {
        return;
    }
    let window = |x: f32| axis.frame(x).max(0.) as u64;
    let most = ((b.r - b.l) / 5.) as usize + 1;
    let ink = mix(b.hue, LIFT, 0.5);
    let (ux, _) = d.unit();
    let Some(all) = t.turns_between(c, (window(b.l), window(b.r) + 1), most) else {
        // Too close for lines of their own.
        d.rect(b.l, b.y, b.r - b.l, 2., 0., ink);
        d.rect(b.l, b.y + b.h - 2., b.r - b.l, 2., 0., ink);
        return;
    };
    for f in all {
        let x = d.px(axis.at(f as f64));
        d.rect(x, b.y, ux, b.h, 0., mix(b.body, ink, 0.55));
        let n = 4f32.min(b.h / 3.);
        d.poly(
            &[(x - n, b.y), (x + n + ux, b.y), (x + ux / 2., b.y + n)],
            ink,
        );
        let low = b.y + b.h;
        d.poly(
            &[(x - n, low), (x + n + ux, low), (x + ux / 2., low - n)],
            ink,
        );
    }
}

/// The part behind the start of another clip is not heard. Its outline stays,
/// as the clip can be drawn or moved out from there.
pub(super) fn covered(d: &mut Draw<'_>, axis: &Axis, (c, end): (&Clip, u64), b: &Body) {
    if end >= c.end() {
        return;
    }
    let l = d.px(b.l.max(axis.at(end as f64)));
    if l >= b.r {
        return;
    }
    d.rect(l, b.y, b.r - l, b.h, 0., mix(WELL, b.hue, 0.07));
    let ink = mix(WELL, b.hue, 0.28);
    // Slanted lines that stay put while scrolling.
    let gap = 9.;
    let first = ((axis.start / axis.span * axis.w as f64) % gap as f64) as f32;
    let mut x = axis.x - first + ((l - b.h - axis.x) / gap).floor() * gap;
    d.clip(l, b.y, b.r - l, b.h);
    while x < b.r {
        d.line(x, b.y + b.h, x + b.h, b.y, 1., ink);
        x += gap;
    }
    d.restore();
}

/// Two rings in each other: this clip shares its notes with others. Returns the
/// room it takes.
pub(super) fn link(d: &mut Draw<'_>, x: f32, cy: f32, size: f32, ink: u32, ground: u32) -> f32 {
    let (w, h) = (size * 0.8, size * 0.5);
    let (ux, uy) = d.unit();
    let y = d.py(cy - h / 2.);
    for (i, x) in [x, x + w * 0.62].into_iter().enumerate() {
        let (x, y, w, h) = d.snap(x, y, w, h);
        d.rect(x, y, w, h, h / 2., ink);
        d.rect(
            x + ux,
            y + uy,
            w - 2. * ux,
            h - 2. * uy,
            h / 2. - uy,
            ground,
        );
        if i == 1 {
            // The first ring passes through the second.
            d.rect(x - ux, cy - uy / 2., w * 0.45, uy, 0., ink);
        }
    }
    w * 1.62 + 5.
}
