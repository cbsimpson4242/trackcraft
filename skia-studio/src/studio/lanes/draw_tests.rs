// SPDX-License-Identifier: GPL-3.0-or-later
//! What lanes look like at the smallest and at a usual size, in every theme and
//! at other scales, and how long a frame takes with a great many of them.
use super::super::shell_tests::*;
use super::*;
use crate::{
    audio::automation::Shape,
    paint::{audit, Draw, Fonts},
    theme::{Theme, FAINT},
};
use skia_safe::surfaces;

const BAR_LEN: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);

fn wave(phase: u64, n: u64) -> Vec<Point> {
    let point = |k: u64| {
        let v = 0.5 + 0.35 * ((k * 5 + phase * 3) as f32 * 0.7).sin();
        let shapes = [
            Shape::Linear,
            Shape::Curve(0.6),
            Shape::Hold,
            Shape::smooth(0.7),
        ];
        Point::new(k * BAR_LEN / 2, v, shapes[(k % 4) as usize])
    };
    (0..n).map(point).collect()
}
/// The demo song with four lanes on its first track, one of them folded, one
/// curve off, and one setting held by hand.
fn stage() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    let all = auto::list(&a.now.session, FIRST);
    let insert = |p: &&Param| matches!(p, Param::Insert { .. });
    let own: Vec<Param> = [Param::Volume, Param::Pan, Param::Mute]
        .into_iter()
        .chain(all.iter().find(insert).cloned())
        .collect();
    for (k, p) in own.iter().enumerate() {
        a.strand_show(FIRST, p.clone())?;
        let steps = a.strand_scale(FIRST, p).unwrap().steps() > 0;
        let mut points = wave(k as u64, 9);
        if steps {
            for (n, q) in points.iter_mut().enumerate() {
                (q.value, q.shape) = ((n % 2) as f32, Shape::Hold);
            }
        }
        auto::store(&mut a.now.session, FIRST, p, points)?;
    }
    a.now.session.with_shelf(FIRST, |f| {
        f.rows[2].folded = true;
        f.off.push(own[1].clone());
        f.held.push(own[3].clone());
    });
    a.span = 8 * BAR_LEN;
    a.strand_give(Place::new(FIRST, Param::Volume));
    a.arrange.strands.put(FIRST, &Param::Volume, vec![BAR_LEN]);
    a.arrange_refresh();
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
type Scene = (&'static str, fn(&mut Studio) -> Result<()>);
const SCENES: [Scene; 13] = [
    ("points", |_| Ok(())),
    ("a cover", |a| {
        a.strand_leave()?;
        a.arrange.tracks.clear();
        a.now.session.with_shelf(FIRST, |f| {
            f.cover = Some(Param::Volume);
            f.shut = true;
        });
        a.arrange_refresh();
        Ok(())
    }),
    ("the list", |a| a.strand_choose(FIRST)),
    ("a filtered list", |a| {
        a.strand_choose(Owner::PROJECT)?;
        a.strand_find("vol");
        Ok(())
    }),
    ("marked time", |a| {
        a.strand_tool(Tool::Range);
        let l = &mut a.arrange.strands;
        l.chosen.clear();
        l.mark = Some((BAR_LEN, 3 * BAR_LEN));
        l.marked = vec![(FIRST, Param::Volume), (FIRST, Param::Pan)];
        Ok(())
    }),
    ("shapes", |a| {
        a.strand_tool(Tool::Shape);
        a.arrange.strands.wave = Wave::Random;
        a.strand_key(Key::Mark)?;
        a.strand_key(Key::Use)
    }),
    ("a pen", |a| {
        a.strand_tool(Tool::Pencil);
        a.strand_key(Key::Use)?;
        a.strand_key(Key::Raise(1))
    }),
    ("the tempo", |a| {
        a.cursor = 2 * BAR_LEN;
        a.tempo_lane_toggle()?;
        a.strand_give(Place::new(Owner::PROJECT, Param::Tempo));
        a.strand_key(Key::Insert)?;
        a.strand_key(Key::Raise(1))?;
        let all = auto::list(&a.now.session, Owner::PROJECT);
        let other = all.into_iter().find(|p| *p != Param::Tempo);
        a.strand_show(Owner::PROJECT, other.unwrap())
    }),
    ("other kinds", |a| {
        for (k, layer) in auto::Layer::ALL.into_iter().enumerate() {
            let p = Param::Volume.kind(Some(layer));
            a.strand_kind_here(Some(layer))?;
            auto::store(&mut a.now.session, FIRST, &p, wave(k as u64 + 5, 9))?;
        }
        a.strand_write_here()?;
        a.arrange_refresh();
        Ok(())
    }),
    ("automation clips", |a| clips(a, true)),
    ("points in clips", |a| clips(a, false)),
    ("handles", |a| {
        let l = &mut a.arrange.strands;
        l.put(
            FIRST,
            &Param::Volume,
            vec![BAR_LEN, 3 * BAR_LEN / 2, 2 * BAR_LEN],
        );
        l.put(FIRST, &Param::Pan, vec![BAR_LEN, 2 * BAR_LEN]);
        l.pull = Some((0, Pull::Top));
        Ok(())
    }),
    ("write modes", |a| {
        a.strand_set_mode(FIRST, 2);
        a.strand_set_mode(Owner::Track(1), 3);
        a.now.session.with_shelf(FIRST, |f| f.deaf = true);
        Ok(())
    }),
];
/// Clips with everything that is shown about them: named, coloured, linked,
/// looped, slower, muted and selected.
fn clips(a: &mut Studio, about: bool) -> Result<()> {
    let s = &mut a.now.session;
    let (p, bar) = (Param::Volume, BAR_LEN);
    let at = |at: u64| session::autoclips::Place {
        owner: FIRST,
        param: p.clone(),
        at,
    };
    s.make_block(FIRST, &p, (0, bar))?;
    s.each_block(&[at(0)], true, |b| {
        (b.name, b.color) = ("Swell".into(), 4);
        true
    })?;
    s.place_blocks(&[at(0)], Some(true), |_| Some(at(bar)))?;
    s.place_blocks(&[at(0)], Some(false), |_| Some(at(2 * bar)))?;
    s.place_blocks(&[at(0)], Some(false), |_| Some(at(5 * bar)))?;
    s.place_blocks(&[at(0)], Some(false), |_| Some(at(7 * bar)))?;
    s.edit_blocks(FIRST, &p, |h, g| {
        h.stretch(2 * bar, 3 * bar / 2, &g.map)?;
        h.again(5 * bar, 1, &g.map)
    })?;
    s.each_block(&[at(7 * bar)], false, |b| {
        (b.muted, b.name) = (true, String::new());
        true
    })?;
    s.with_shelf(FIRST, |f| {
        f.rows[0].blocks = about;
        f.rows[0].height = 72;
    });
    a.arrange.strands.drop_marks();
    a.arrange.strands.blocks.picked = vec![at(2 * bar)];
    a.arrange_refresh();
    Ok(())
}
fn frame(a: &mut Studio, fonts: &Fonts, (w, h): (f32, f32), scale: f32) {
    let size = ((w * scale) as i32, (h * scale) as i32);
    let mut surface = surfaces::raster_n32_premul(size).unwrap();
    a.tick().unwrap();
    a.refresh_tools(h);
    surface.canvas().scale((scale, scale));
    // As in the window: nobody can ask where things are while they are drawn.
    let mut hits = std::mem::take(&mut a.hits);
    hits.clear();
    crate::workspace::draw(
        &mut Draw {
            canvas: surface.canvas(),
            fonts,
            hits: &mut hits,
            sx: scale,
            sy: scale,
        },
        &a.view(),
        w,
        h,
    );
    a.hits = hits;
}
/// The handles around selected points are drawn where the pointer finds them.
#[test]
fn handles_are_drawn_where_they_are_taken_hold_of() -> Result<()> {
    let mut a = stage()?;
    a.dress(Theme::Dark, 0);
    let spots = |a: &mut Studio| {
        see(a);
        let bitmap = look(a, SIZES[0]);
        let l = [0, 1].map(|n| a.strand_frame(n));
        let pulls = l.into_iter().flatten().flat_map(|f| f.pulls());
        let ink = |x: f32, y: f32| bitmap.get_color((x as i32, y as i32));
        pulls.map(|(_, x, y)| ink(x, y)).collect::<Vec<_>>()
    };
    assert!(spots(&mut a).is_empty());
    let l = &mut a.arrange.strands;
    let times = vec![BAR_LEN, 3 * BAR_LEN / 2, 2 * BAR_LEN];
    l.put(FIRST, &Param::Volume, times.clone());
    l.put(FIRST, &Param::Pan, times);
    let ink = skia_safe::Color::from(0xFF00_0000 | crate::theme::lookup(crate::theme::TEXT));
    let all = spots(&mut a);
    assert_eq!(all.len(), 16);
    assert!(all.iter().all(|c| *c == ink), "{all:?} for {ink:?}");
    Ok(())
}

#[test]
fn lanes_are_readable_and_in_place_in_every_theme_and_scale() -> Result<()> {
    let fonts = fonts();
    let (mut poor, mut count) = (vec![], 0);
    let sizes = [(1160., 740.), (1440., 900.)];
    let looks = [
        (Theme::Dark, 1.),
        (Theme::Light, 1.),
        (Theme::HighContrast, 1.),
        (Theme::Dark, 1.25),
        (Theme::Light, 1.5),
    ];
    for (name, scene) in SCENES {
        for size in sizes {
            for (theme, scale) in looks {
                let mut a = stage()?;
                a.dress(theme, 0);
                scene(&mut a)?;
                frame(&mut a, &fonts, size, scale);
                audit::begin();
                frame(&mut a, &fonts, size, scale);
                let need = if theme == Theme::HighContrast {
                    7.
                } else {
                    4.5
                };
                for (text, color, r) in audit::end() {
                    count += 1;
                    if color != FAINT && r < need {
                        poor.push(format!("{r:.2} {theme:?} {name}: {text}"));
                    }
                }
                let l = &a.arrange.strands;
                for h in &a.hits {
                    let right = h.x >= -0.1 && h.x + h.w <= size.0 + 0.1;
                    let inside = right && h.y >= -0.1 && h.y + h.h <= size.1 + 0.1;
                    if !inside {
                        poor.push(format!("{name}: {h:?} is outside"));
                    }
                    // What can be pointed at is where the pointer looks for it.
                    let Action::Arrange(Spot::Strand(Part::Graph(n))) = h.action else {
                        continue;
                    };
                    let (x, y, w, _) = a.strand_rect(n.into()).unwrap();
                    if (x - h.x).abs() > 0.6 || (w - h.w).abs() > 0.6 || h.y < y - 0.6 {
                        poor.push(format!("{name}: {h:?} is not at {x} {y}"));
                    }
                }
                assert!(l.seen.iter().all(|s| s.h > 0.));
            }
        }
    }
    poor.dedup();
    assert!(count > 5_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}
/// 25 tracks with 20 lanes each, and 2,000 points in every one of them.
fn crowd() -> Result<Studio> {
    let mut a = wide(25)?;
    let s = &mut a.now.session;
    for i in 0..s.tracks.len() {
        let owner = Owner::Track(i);
        let sound = &mut s.tracks[i].lane.sound;
        for kind in [
            crate::audio::sound::Kind::Eq,
            crate::audio::sound::Kind::Compressor,
            crate::audio::sound::Kind::Lowpass,
        ] {
            let end = sound.len().checked_sub(1);
            sound.insert(end, crate::audio::sound::Module::new(kind))?;
        }
        let all: Vec<Param> = auto::list(s, owner)
            .into_iter()
            .filter(|p| auto::fixed(s, owner, p).is_none())
            .filter(|p| auto::info(s, owner, p).is_some_and(|i| i.scale.steps() == 0))
            .take(20)
            .collect();
        assert_eq!(all.len(), 20);
        for (k, p) in all.iter().enumerate() {
            let point = |n: u64| {
                let v = 0.5 + 0.4 * ((n * 7 + k as u64) as f32 * 0.37).sin();
                let shape = if n % 4 == 1 {
                    Shape::Curve(0.4)
                } else {
                    Shape::Linear
                };
                Point::new(n * 192, v, shape)
            };
            auto::store(s, owner, p, (0..2_000).map(point).collect())?;
        }
        s.with_shelf(owner, |f| {
            for p in &all {
                f.open(p);
            }
        });
    }
    let s = a.now.session.clone();
    let mut a = Studio::from_session(s, "Many".into());
    a.span = 4 * BAR_LEN;
    see(&mut a);
    Ok(a)
}
/// Milliseconds for the best of some rounds, and for the slowest.
fn times(n: usize, mut f: impl FnMut(usize)) -> (f64, f64) {
    let (mut best, mut worst) = (f64::MAX, 0f64);
    for k in 0..n {
        let t = crate::audio::pace::Watch::start();
        f(k);
        let ms = t.elapsed().as_secs_f64() * 1000.;
        (best, worst) = (best.min(ms), worst.max(ms));
    }
    (best, worst)
}
#[test]
fn five_hundred_lanes_of_two_thousand_points_scroll_and_edit_smoothly() -> Result<()> {
    let mut a = crowd()?;
    assert_eq!(a.arrange.strands.seen.len(), 500);
    let fonts = fonts();
    // What the processor does for a frame that the graphics card then draws.
    let record = |a: &mut Studio| {
        let mut recorder = skia_safe::PictureRecorder::new();
        let bounds = skia_safe::Rect::from_wh(1920., 1080.);
        let canvas = recorder.begin_recording(bounds, false);
        a.tick().unwrap();
        a.refresh_tools(1080.);
        let mut hits = vec![];
        let mut d = Draw {
            canvas,
            fonts: &fonts,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        };
        crate::workspace::draw(&mut d, &a.view(), 1920., 1080.);
        a.hits = hits;
    };
    let mut slow = vec![];
    let slack = if cfg!(debug_assertions) { 12. } else { 1. };
    let mut check = |name: &str, (best, worst): (f64, f64), limit: f64| {
        println!("{name}: {best:.2} ms, at most {worst:.2} ms");
        if best > limit * slack {
            slow.push(format!("{name} took {best:.1} ms"));
        }
    };
    record(&mut a);
    let still = times(12, |_| record(&mut a));
    check("A frame without a change", still, 16.);
    let scroll = times(40, |k| {
        a.scroll_to(k as f32 * 700.);
        record(&mut a);
    });
    check("A frame while scrolling through 500 lanes", scroll, 16.);
    let slide = times(20, |k| {
        a.start = k as u64 * 12_000;
        record(&mut a);
    });
    check("A frame while scrolling in time", slide, 16.);
    a.start = 0;
    a.span = 48_000;
    a.scroll_to(0.);
    record(&mut a);
    // A point is dragged. Every step of it is heard and drawn. The points of the
    // second lane lie in an automation clip, which begins again from what it was
    // with each step.
    let lanes = a.arrange.strands.seen.iter().enumerate();
    let own: Vec<usize> = lanes.filter(|s| !s.1.place.cover).map(|s| s.0).collect();
    let clip = a.arrange.strands.seen[own[1]].place.clone();
    let long = (0, 2_000 * 192);
    a.now.session.make_block(clip.owner, &clip.param, long)?;
    // Its points are shown and not the clip, which the pointer would take.
    a.now.session.with_shelf(clip.owner, |f| {
        let row = f.at(&clip.param).unwrap();
        f.rows[row].blocks = false;
    });
    record(&mut a);
    for (n, what) in [(own[0], "a point"), (own[1], "a point of an automation clip")] {
        let place = a.arrange.strands.seen[n].place.clone();
        let held = a.now.session.held(place.owner, &place.param).is_some();
        assert_eq!(held, n == own[1]);
        let points = |a: &Studio| a.strand_points(place.owner, &place.param).to_vec();
        let was = points(&a);
        let (left, _, wide, _) = a.strand_rect(n).unwrap();
        let x = left + wide * was[100].at as f32 / a.span as f32;
        let y = a.strand_height_of(n, was[100].value);
        let press = times(1, |_| a.press(x, y).unwrap());
        check(&format!("Taking hold of {what}"), press, 60.);
        let drag = times(20, |k| {
            a.motion(x, y - 4. - k as f32);
            record(&mut a);
        });
        check(&format!("A frame while dragging {what}"), drag, 16.);
        let now = points(&a);
        let gone: Vec<_> = was.iter().filter(|p| !now.contains(p)).collect();
        assert_eq!(gone, [&was[100]], "that one and no other has moved");
        assert!(now.iter().any(|p| p.at == was[100].at));
        let drop = times(1, |_| a.release().unwrap());
        check("Letting go of it", drop, 60.);
    }
    let key = times(6, |_| {
        a.strand_key(Key::Raise(1)).unwrap();
        record(&mut a);
    });
    check("A key that raises a point, with its frame", key, 60.);
    a.strand_choose(FIRST)?;
    let list = times(8, |_| record(&mut a));
    check("A frame with the list of settings", list, 25.);
    assert!(slow.is_empty(), "{slow:?}");
    Ok(())
}
