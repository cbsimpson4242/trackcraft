// SPDX-License-Identifier: GPL-3.0-or-later
//! Helpers for tests that use the window as a person does: a frame is drawn on
//! a CPU surface, and pointer and keys go to what was drawn.
use super::*;
use crate::{paint, workspace};
use keymap::Chord;
use skia_safe::{surfaces, Bitmap};

pub const SIZES: [(u32, u32); 2] = [(1440, 900), (1160, 740)];

/// Draws a whole frame, as the main loop does.
pub fn look(a: &mut Studio, (w, h): (u32, u32)) -> Bitmap {
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
    a.tick().unwrap();
    a.refresh_tools(h as f32);
    // As in the window: nobody can ask where things are while they are drawn.
    let mut hits = std::mem::take(&mut a.hits);
    hits.clear();
    workspace::draw(
        &mut paint::Draw {
            canvas: surface.canvas(),
            fonts: &fonts(),
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        },
        &a.view(),
        w as f32,
        h as f32,
    );
    a.hits = hits;
    let mut out = Bitmap::new();
    out.alloc_pixels_flags(&surface.image_info());
    assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
    out
}
pub fn fonts() -> paint::Fonts {
    paint::Fonts::new().unwrap()
}
pub fn see(a: &mut Studio) {
    look(a, SIZES[0]);
}
pub fn find(a: &Studio, action: Action) -> Hit {
    let found = a.hits.iter().rfind(|h| h.action == action);
    *found.unwrap_or_else(|| panic!("nothing on show does {action:?}"))
}
pub fn middle(h: Hit) -> (f32, f32) {
    (h.x + h.w / 2., h.y + h.h / 2.)
}
pub fn click(a: &mut Studio, action: Action) -> Result<()> {
    see(a);
    let (x, y) = middle(find(a, action));
    a.press(x, y)?;
    a.release()
}
pub fn drag(a: &mut Studio, from: (f32, f32), to: (f32, f32)) -> Result<()> {
    a.press(from.0, from.1)?;
    for k in 1..=4 {
        let t = k as f32 / 4.;
        a.motion(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    }
    a.release()
}
pub fn key(a: &mut Studio, k: &str) -> Result<()> {
    a.key(Chord::parse(k).expect("a key"), false)
}
/// Several keys one after the other, with spaces between them.
pub fn keys(a: &mut Studio, all: &str) -> Result<()> {
    all.split_whitespace()
        .try_for_each(|k| key(a, &k.replace('_', " ")))
}
/// Take the next row that can be had of the list that a control has opened, if
/// it has. That has to be what a step of the control comes to.
pub fn go_on(a: &mut Studio) -> Result<()> {
    let Some(c) = &a.desk.choices else {
        return Ok(());
    };
    let n = c.rows.len();
    let from = c.now.map_or(0, |i| i + 1);
    let next = (from..from + n).map(|i| i % n).find(|i| c.rows[*i].why.is_none());
    let next = next.context("Nothing can be taken")?;
    let at = c.found.iter().position(|i| *i == next).context("It is not in view")?;
    a.choices_go(at)?;
    key(a, "Enter")
}
/// Hold modifiers for the next clicks and drags.
pub fn hold(a: &mut Studio, held: &str) {
    a.modifiers(
        held.contains("Shift"),
        held.contains("Ctrl"),
        held.contains("Alt"),
    );
}
pub fn steps(a: &Studio) -> usize {
    a.undo.len()
}
/// The mix as it is heard, one channel.
pub fn render(s: &Session) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("mix.wav");
    audio::export(s, &p)?;
    let mut r = hound::WavReader::open(p)?;
    let all: Vec<f32> = r.samples::<f32>().step_by(2).collect::<Result<_, _>>()?;
    Ok(all)
}
pub fn near(a: &[f32], b: &[f32], most: f32) {
    assert_eq!(a.len(), b.len());
    let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let worst = worst.fold(0f32, f32::max);
    assert!(worst <= most, "differs by {worst}");
}
/// Where a frame is in the lanes, and the middle of a row.
pub fn at(a: &Studio, frame: u64, row: usize) -> (f32, f32) {
    let h = find(a, Action::Arrange(arrange::Part::Field));
    let x = h.x + (frame as f64 - a.start as f64) as f32 / a.span as f32 * h.w;
    let high = a.arrange.own.get(row).unwrap_or(&a.arrange.heights[row]);
    let y = h.y + a.arrange.above(row) - a.arrange.above(a.first) + high / 2.;
    (x, y)
}
/// The song of an editor, for tests outside of it.
pub fn song_in(a: &mut Studio) -> &mut Session {
    &mut a.now.session
}
/// A project with this many short, silent tracks.
pub fn wide(n: usize) -> Result<Studio> {
    let one = session::create("Track".into(), |w| {
        for k in 0..48_000 {
            let x = (k as f32 * 0.02).sin() * 0.05;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    let mut s = Session::default();
    for i in 0..n {
        let mut t = one.clone();
        t.lane.name = format!("Track {}", i + 1);
        let clip = |k: u64| session::Clip {
            start: k * 48_000,
            offset: 12_000,
            len: 24_000,
            ..session::Clip::default()
        };
        t.lane.clips = (0..8).map(clip).collect();
        s.tracks.push(t);
    }
    Ok(Studio::from_session(s, "Wide".into()))
}
/// Draw a page in every theme, at common sizes and scales. All text has to be
/// readable, and nothing to click lies outside of the window.
pub fn everywhere(a: &mut Studio, check: impl Fn(&[Hit], (f32, f32))) -> Result<()> {
    use crate::theme::{self, Theme};
    let fonts = fonts();
    for (theme, contrast) in Theme::ALL.iter().flat_map(|t| [(*t, 0), (*t, 3)]) {
        a.dress(theme, contrast);
        for (w, tall, scale) in [
            (1160f32, 740f32, 1f32),
            (1440., 900., 1.),
            (1160., 740., 1.25),
            (1160., 740., 2.),
        ] {
            a.tick()?;
            a.refresh_tools(tall);
            let size = ((w * scale) as i32, (tall * scale) as i32);
            let mut surface = skia_safe::surfaces::raster_n32_premul(size).unwrap();
            surface.canvas().scale((scale, scale));
            let mut hits = vec![];
            paint::audit::begin();
            workspace::draw(
                &mut paint::Draw {
                    canvas: surface.canvas(),
                    fonts: &fonts,
                    hits: &mut hits,
                    sx: scale,
                    sy: scale,
                },
                &a.view(),
                w,
                tall,
            );
            for (text, color, r) in paint::audit::end() {
                let need = if theme == Theme::HighContrast { 7. } else { 4.5 };
                assert!(
                    color == theme::FAINT || r >= need,
                    "{r:.2} {theme:?} {contrast} {scale}: {text}"
                );
            }
            for h in &hits {
                assert!(
                    h.x >= -1. && h.y >= -1. && h.x + h.w <= w + 1. && h.y + h.h <= tall + 1.,
                    "{:?} is outside at {w}x{tall}",
                    h.action
                );
            }
            check(&hits, (w, tall));
        }
    }
    Ok(())
}
