// SPDX-License-Identifier: GPL-3.0-or-later
//! Where notes land that were written on a line: some before it if the effect
//! may be early, the others behind it.
use super::*;

/// Notes in the picture. Any would do, as chance spreads them evenly.
const NOTES: usize = 24;

pub(super) fn draw(d: &mut Draw<'_>, n: &NoteDevice<'_>, (x, y, w, h): Area, accent: u32) {
    let (late, early) = (n.device.get(0) as f32, n.device.get(4) as f32);
    let louder = n.device.get(1) as f32;
    // At least so many milliseconds on either side.
    let far = late.max(early).max(20.) * 1.15;
    let at = |ms: f32| x + w * (0.5 + ms / far / 2.);
    let (top, low) = (y + 14., y + h - 32.);
    let (from, to) = (d.px(at(-early)), d.px(at(late)));
    let (ux, uy) = d.unit();
    d.rect(
        from,
        top,
        (to - from).max(ux),
        low - top,
        0.,
        mix(WELL, accent, 0.18),
    );
    d.rect(x, d.py(low), w, uy, 0., FAINT);
    let mid = (top + low) / 2.;
    for i in 0..NOTES {
        // Spread over the width without a rule that one could see.
        let share = (i as f32 * 0.618_034).fract();
        let loud = (i as f32 * 0.414_214).fract() * 2. - 1.;
        let px = at(share * (late + early) - early);
        let py = mid - loud * louder / 100. * (low - top) / 2.;
        let ink = if share * (late + early) < early {
            TEXT
        } else {
            accent
        };
        d.circle(px, py, 2.5, ink);
    }
    let line = d.px(at(0.));
    d.rect(line, top - 4., ux, low - top + 8., 0., MID);
    d.center(line, y + 4., 9., "Written", DIM);
    if early > 0. {
        // Each stands below its end, but for the line in the middle.
        let text = told!("{early} ms before", early);
        let wide = d.measure(&text, 9.);
        d.text(from.min(line - 6. - wide).max(x), low + 9., 9., &text, MID);
    }
    let text = told!("{late} ms after", late);
    let wide = d.measure(&text, 9.);
    d.right(
        to.max(line + 6. + wide).min(x + w),
        low + 9.,
        9.,
        &text,
        MID,
    );
    let wait = crate::session::notefx::Chain(vec![n.device.clone()]).wait_ms(n.bpm);
    let text = match wait > 0. {
        true => told!("Live keys wait {wait:.0} ms", wait),
        false => say("Live keys never wait").into(),
    };
    d.center(x + w / 2., low + 23., 10., &text, MID);
}
