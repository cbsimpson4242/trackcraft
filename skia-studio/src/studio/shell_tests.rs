// SPDX-License-Identifier: GPL-3.0-or-later
//! Helpers for tests that use the window as a person does: a frame is drawn on
//! a CPU surface, and pointer and keys go to what was drawn.
use super::*;
use crate::{paint, workspace};
use keymap::Chord;
use skia_safe::{surfaces, Bitmap};
use std::collections::BTreeSet;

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
/// Names that somebody gave, which no language has.
pub fn names(a: &Studio) -> BTreeSet<String> {
    fn names(v: &serde_json::Value, out: &mut BTreeSet<String>) {
        match v {
            serde_json::Value::Object(all) => {
                for (k, v) in all {
                    match v.as_str() {
                        Some(s) if ["name", "title"].contains(&k.as_str()) => {
                            out.insert(s.into());
                        }
                        _ => names(v, out),
                    }
                }
            }
            serde_json::Value::Array(all) => all.iter().for_each(|v| names(v, out)),
            _ => {}
        }
    }
    // What the pictures of these tests were given: projects, templates, scenes
    // and what the machine calls its parts.
    let made = ["Harbour", "Quartet", "Synth", "Scene 1", "Main speakers", "1 DP-1", "2 eDP-1", "This is made up", "Wayland", "tsc",
        "Demo", "Untitled", "Mix.wav", "drums", "Music", "Song", "Filter", "MP3 320 kbps 48 kHz", "Ogg Vorbis q6 48 kHz", "Opus 160 kbps 48 kHz",
        "Strings", "Open it slowly", "in the second half",
        // The first line of a wavetable's name, which has two.
        "Triangle starts",
        // The language is called so in every language.
        "English"];
    // How a clip is stretched, in two letters.
    let signs = crate::session::stretch::Mode::ALL.map(crate::studio::stretch::sign);
    let mut all: BTreeSet<String> = made.map(String::from).into();
    all.extend(signs.map(String::from));
    all.insert("{project} - {track} - {marker}".into());
    all.insert(a.title.clone());
    let s = &a.now.session;
    let lanes: Vec<_> = s.tracks.iter().map(|t| &t.lane).collect();
    let parts = serde_json::json!([lanes, s.routing, s.folders, s.launcher, s.cues]);
    names(&parts, &mut all);
    // Sounds that come with the program have names of their own.
    let sounds = crate::session::library::factory::all();
    all.extend(sounds.iter().filter(|i| i.what != crate::session::library::What::Device).map(|i| i.about.name.clone()));
    all.extend(audio::wavetable::supply::ALL.iter().map(|t| t.name.to_string()));
    // An expression for one is typed as it is in every language.
    all.extend(["sin(tau * x + 3 * y * sin(2 * tau * x))".to_string()]);
    all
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
