// SPDX-License-Identifier: GPL-3.0-or-later
//! Straight edges, text and hit areas at the scales that displays have.
use super::{
    display_page::tests::{drawn, known, SCALES},
    shell_tests::*,
    *,
};
use crate::{
    paint::{audit, Draw},
    theme,
};
use skia_safe::Bitmap;
use std::collections::BTreeSet;

/// Straight runs longer than this at 100% are lines or edges and not letters.
const RUN: f32 = 26.;

/// A picture as its colours, row by row.
pub(super) struct Picture {
    w: usize,
    h: usize,
    all: Vec<u32>,
}
impl Picture {
    pub(super) fn of(b: &Bitmap) -> Self {
        let (w, h) = (b.width() as usize, b.height() as usize);
        let map = b.peek_pixels().unwrap();
        let all: &[u32] = map.pixels().unwrap();
        assert_eq!(map.row_bytes(), w * 4);
        let all = all.iter().map(|c| c & 0xFF_FFFF).collect();
        Self { w, h, all }
    }
    /// The same with rows for columns.
    fn turned(&self) -> Self {
        let at = |i: usize| self.all[(i % self.h) * self.w + i / self.h];
        Self {
            w: self.h,
            h: self.w,
            all: (0..self.all.len()).map(at).collect(),
        }
    }
    /// Lines of one or two pixels that go down, `run` or longer: where, how
    /// long, their colour and those on both sides.
    fn lines(&self, run: f32) -> Vec<(usize, usize, usize, [u32; 3])> {
        let mut out = vec![];
        let at = |x: usize, y: usize| {
            let i = y * self.w + x;
            let wide = usize::from(self.all[i] == self.all[i + 1]);
            [self.all[i - 1], self.all[i], self.all[i + 1 + wide]]
        };
        for x in 1..self.w - 2 {
            let mut from = 0;
            for y in 1..=self.h {
                if y < self.h && at(x, y) == at(x, from) {
                    continue;
                }
                let c = at(x, from);
                if (y - from) as f32 >= run && c[1] != c[0] && c[1] != c[2] {
                    out.push((x, from, y - from, c));
                }
                from = y;
            }
        }
        out
    }
}
/// `c` is a mix of its neighbours, as a column is that a line covers in part.
fn mixed([a, c, b]: [u32; 3]) -> bool {
    let part = |c: u32, k: i32| (c >> (8 * k) & 255) as f32;
    let (mut share, mut wide) = (0f32, 0f32);
    for k in 0..3 {
        let d = part(b, k) - part(a, k);
        if d.abs() > wide.abs() {
            (wide, share) = (d, (part(c, k) - part(a, k)) / d);
        }
    }
    let same = |k| {
        let want = part(a, k) + share * (part(b, k) - part(a, k));
        (want - part(c, k)).abs() <= 2.
    };
    // Gradients differ by little from row to row.
    wide.abs() >= 24. && (0.08..=0.92).contains(&share) && (0..3).all(same)
}
/// `c` is the colour of a line on even ground, and not the one it was given.
fn thinned([a, c, b]: [u32; 3]) -> bool {
    let part = |c: u32, k: i32| (c >> (8 * k) & 255) as i32;
    let far = |a, b| (0..3).map(|k| (part(a, k) - part(b, k)).abs()).max();
    far(a, b) <= Some(2) && far(a, c) >= Some(24)
}
/// Every line of a page that is covered in part. `known` are colours that the
/// page has at 100%, where nothing can be.
pub(super) fn soft(p: &Picture, known: &BTreeSet<u32>, s: f32) -> Vec<String> {
    let mut out = vec![];
    for (p, way) in [(p, "column"), (&p.turned(), "row")] {
        for (x, y, n, c) in p.lines(RUN * s) {
            if !known.contains(&c[1]) && (mixed(c) || thinned(c)) {
                out.push(format!("{way} {x} from {y}, {n} long: {c:06X?}"));
            }
        }
    }
    out
}
/// Colours of straight lines and of everything that was filled.
pub(super) fn colours(p: &Picture, fills: BTreeSet<u32>) -> BTreeSet<u32> {
    let turned = p.turned();
    let all = p.lines(RUN).into_iter().chain(turned.lines(RUN));
    let mut out: BTreeSet<u32> = all.map(|l| l.3[1]).collect();
    out.extend(fills);
    out
}

type Way = fn(&mut Studio) -> Result<()>;
/// The main pages.
const PAGES: [(&str, Way); 14] = [
    ("devices", |a| a.action(Action::Tab(Tab::Devices))),
    ("mixer", |a| a.action(Action::Tab(Tab::Mixer))),
    ("notes", |a| a.action(Action::Tab(Tab::Notes))),
    ("session", |a| a.action(Action::Tab(Tab::Tools(0)))),
    ("clip", |a| a.action(Action::Tab(Tab::Tools(2)))),
    ("midi", |a| a.action(Action::Tab(Tab::Tools(3)))),
    ("launch", |a| a.perform(commands::index("go.launcher"))),
    ("time", |a| a.action(Action::Tab(Tab::Tools(8)))),
    ("automation", |a| a.action(Action::Tab(Tab::Tools(10)))),
    ("patch", |a| a.action(Action::Tab(Tab::Tools(11)))),
    ("settings", |a| a.open_settings()),
    ("display", |a| a.open_display()),
    ("palette", |a| keys(a, "Ctrl+K")),
    ("full mixer", |a| a.perform(commands::index("view.mix"))),
];

#[test]
fn a_line_that_is_covered_in_part_is_found() {
    let mut surface = skia_safe::surfaces::raster_n32_premul((60, 60)).unwrap();
    let mut paint = skia_safe::Paint::default();
    for (at, wide, soft_ones) in [(20., 1., 0), (20.5, 1., 1), (20.25, 1., 1), (20.25, 2., 2)] {
        let canvas = surface.canvas();
        canvas.clear(skia_safe::Color::BLACK);
        paint
            .set_color(skia_safe::Color::WHITE)
            .set_anti_alias(true);
        canvas.draw_rect(skia_safe::Rect::from_xywh(at, 5., wide, 50.), &paint);
        let mut b = Bitmap::new();
        b.alloc_pixels_flags(&surface.image_info());
        assert!(surface.read_pixels_to_bitmap(&b, (0, 0)));
        let p = Picture::of(&b);
        let found = soft(&p, &BTreeSet::from([0, 0xFF_FFFF]), 1.);
        assert_eq!(found.len(), soft_ones, "{at} {found:?}");
    }
    assert!(mixed([0, 0x808080, 0xFFFFFF]) && !mixed([0, 0x80FF80, 0xFFFFFF]));
    assert!(!mixed([0x101010, 0x141414, 0x181818]));
}

/// Tracks with clips and no sound in them: where a sound keeps its level, the
/// edge of its curve is straight and still belongs between two pixels.
pub(super) fn quiet() -> Result<Studio> {
    let one = session::create("Track".into(), |w| {
        (0..96_000).try_for_each(|_| Ok(w.write_sample(0f32)?))
    })?;
    let mut s = Session::default();
    for i in 0..3 {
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
    Ok(Studio::from_session(s, "Quiet".into()))
}
/// A colour behind a list that lies over the page, however that is rounded.
pub(super) fn dimmed(c: u32, veil: u8) -> Vec<u32> {
    let part = |k: u32| ((c >> (8 * k) & 255) as f32 * (255. - veil as f32) / 255.) as u32;
    let up = |n: u32| (0..3).map(|k| (part(k) + (n >> k & 1)) << (8 * k)).sum();
    (0..8).map(up).collect()
}
/// No page has a straight line with half-covered pixels beside it.
#[test]
fn the_main_pages_have_sharp_edges_between_whole_scales() -> Result<()> {
    let mut wrong = vec![];
    for theme in [theme::Theme::Dark, theme::Theme::Light] {
        for (name, open) in PAGES {
            let mut a = quiet()?;
            known(&mut a, true);
            a.dress(theme, 0);
            open(&mut a)?;
            drawn(&mut a, (1160, 740), 1.);
            audit::watch_fills();
            let first = Picture::of(&drawn(&mut a, (1160, 740), 1.));
            let mut known = colours(&first, audit::fills());
            if name == "palette" {
                // What is behind it is seen through a veil.
                let veiled = known.iter().flat_map(|c| dimmed(*c, 150)).collect::<Vec<_>>();
                known.extend(veiled);
            }
            for s in [1.25, 1.5, 2.] {
                drawn(&mut a, (1160, 740), s);
                let p = Picture::of(&drawn(&mut a, (1160, 740), s));
                assert_eq!(p.w, (1160. * s) as usize);
                // A few of each tell enough.
                for line in soft(&p, &known, s).iter().take(4) {
                    wrong.push(format!("{name}, {theme:?}, {s}: {line}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// Draws on a surface of its own with so many pixels for one unit.
fn at_scale(s: f32, f: impl FnOnce(&mut Draw)) -> Picture {
    let mut surface = skia_safe::surfaces::raster_n32_premul((400, 200)).unwrap();
    let canvas = surface.canvas();
    canvas.clear(skia_safe::Color::BLACK);
    canvas.scale((s, s));
    f(&mut Draw {
        canvas,
        fonts: &fonts(),
        hits: &mut vec![],
        sx: s,
        sy: s,
    });
    let mut b = Bitmap::new();
    b.alloc_pixels_flags(&surface.image_info());
    assert!(surface.read_pixels_to_bitmap(&b, (0, 0)));
    Picture::of(&b)
}
/// A hairline is a whole number of pixels, the same wherever it is, and one
/// pixel up to 150%.
#[test]
fn hairlines_are_whole_pixels_at_every_scale() {
    for (s, want) in SCALES.into_iter().zip([1, 1, 1, 2, 2, 2]) {
        for k in 0..40 {
            let x = 10. + k as f32 * 0.37;
            let p = at_scale(s, |d| {
                assert_eq!((d.unit().0 * s).round() as usize, want);
                assert!((d.unit().0 * s).fract().abs() < 1e-4);
                d.rect(x, 5., 1., 40., 0., theme::TEXT);
                d.line(x + 40., 5., x + 40., 45., 1., theme::TEXT);
            });
            let row = (20. * s) as usize * p.w;
            let lit: Vec<usize> = (0..p.w).filter(|x| p.all[row + x] != 0).collect();
            // Every pixel is either all of it or none.
            let tones: BTreeSet<u32> = lit.iter().map(|x| p.all[row + x]).collect();
            if s != 1. {
                assert_eq!(tones.len(), 1, "{s} {x}");
                assert_eq!(lit.len(), 2 * want, "{s} {x}");
            }
            let first = lit.iter().take_while(|i| **i < lit[0] + 8).count();
            assert_eq!(first, want, "{s} {x}");
        }
    }
}
/// Letters begin on a whole pixel, and sit on one.
#[test]
fn text_begins_on_whole_pixels_at_every_scale() {
    for s in SCALES {
        for k in 0..20 {
            let (x, y) = (7. + k as f32 * 0.61, 20. + k as f32 * 0.43);
            at_scale(s, |d| {
                let (px, py) = (d.px(x) * s, d.py(y) * s);
                assert!((px - px.round()).abs() < 1e-3 && (py - py.round()).abs() < 1e-3);
                assert!((px - x * s).abs() <= 0.51 && (py - y * s).abs() <= 0.51);
            });
        }
        // The stem of an "l" is as sharp on the left at any place, so the same
        // letter looks the same.
        let looks: BTreeSet<Vec<u32>> = (0..20)
            .map(|k| {
                let x = 10. + k as f32 * 0.29;
                let p = at_scale(s, |d| d.text(x, 20., 12., "ll", theme::TEXT));
                let row = (20. * s) as usize * p.w;
                let line = &p.all[row..row + p.w];
                let from = line.iter().position(|c| *c != 0).unwrap();
                line[from..from + 8].to_vec()
            })
            .collect();
        assert_eq!(looks.len(), 1, "{s}");
    }
}
/// What is pressed is what is drawn there, at every scale and in every corner.
#[test]
fn hits_are_where_they_are_drawn_at_fractional_scales() -> Result<()> {
    use crate::{Viewport, LEAST};
    let (w, h) = (1160, 740);
    for s in SCALES {
        for wayland in [true, false] {
            let mut a = wide(2)?;
            a.action(Action::Tab(Tab::Mixer))?;
            let size = ((w as f32 * s).round() as u32, (h as f32 * s).round() as u32);
            drawn(&mut a, (w, h), s);
            // Wayland counts points, X11 pixels.
            let (window, unit) = if wayland { ((w, h), 1.) } else { (size, s) };
            let (v, spot, dense) = Viewport::on(window, size, unit, None, LEAST, 0.);
            assert!((dense - s).abs() < 1e-3, "{dense} {s}");
            assert!((v.width - w as f32).abs() < 1. && (v.height - h as f32).abs() < 1.);
            for hit in a.hits.clone() {
                let to = |x: f32, y: f32| (x * spot.scale(), y * spot.scale());
                let inside = [
                    (hit.x + 0.6, hit.y + 0.6),
                    (hit.x + hit.w - 0.6, hit.y + hit.h - 0.6),
                ];
                for (x, y) in inside {
                    let (px, py) = to(x, y);
                    // SDL hands out whole numbers on X11.
                    let (px, py) = if wayland {
                        (px, py)
                    } else {
                        (px.round(), py.round())
                    };
                    let (bx, by) = spot.at(px, py);
                    assert!((bx - x).abs() <= 0.51 && (by - y).abs() <= 0.51);
                    let there = a.hit(bx, by).map(|h| h.action);
                    assert_eq!(there, a.hit(x, y).map(|h| h.action), "{s} {hit:?}");
                }
            }
        }
    }
    Ok(())
}
/// The window goes to a display of another scale: the page has the same size,
/// more pixels, and the pointer is right at once.
#[test]
fn a_window_that_changes_displays_is_laid_out_again() -> Result<()> {
    use crate::{Viewport, LEAST};
    let mut a = wide(2)?;
    known(&mut a, true);
    let id = a.window_ids()[0];
    let mut seen = vec![];
    for (display, s) in [(0, 1.), (1, 1.5), (0, 1.), (1, 2.)] {
        let size = ((1160. * s) as u32, (740. * s) as u32);
        let (v, spot, dense) = Viewport::on((1160, 740), size, 1., None, LEAST, 0.);
        a.window_scaled(id, v.scale);
        a.window_drawn(id, (display, dense, spot.scale()));
        assert_eq!((v.width.round(), v.height.round()), (1160., 740.));
        let p = Picture::of(&drawn(&mut a, (1160, 740), s));
        assert_eq!((p.w, p.h), (size.0 as usize, size.1 as usize));
        let k = find(&a, Select(1));
        seen.push([k.x, k.y, k.w, k.h].map(|n| n.round()));
        let (x, y) = middle(k);
        assert_eq!(spot.at(x * spot.scale(), y * spot.scale()), (x, y));
        a.open_display()?;
        a.refresh_tools(740.);
        let t = a.panel.tools.iter().find(|t| t.group == "Each window");
        let want = format!("{:.0}% • no. {}", s * 100., display + 1);
        assert_eq!(t.context("The window")?.value, want);
        a.action(Action::Tab(Tab::Devices))?;
    }
    assert!(seen.windows(2).all(|p| p[0] == p[1]), "{seen:?}");
    // On X11 the window keeps its pixels when the desktop changes its density.
    let (v, ..) = Viewport::on((2320, 1480), (2320, 1480), 1., None, LEAST, 0.);
    let (w, ..) = Viewport::on((2320, 1480), (2320, 1480), 2., None, LEAST, 0.);
    assert_eq!((w.width, w.height, w.sx), (1160., 740., 2.));
    assert!(v.width >= w.width);
    Ok(())
}
