// SPDX-License-Identifier: GPL-3.0-or-later
//! A tour of the pages for sounds, notes and patches: whether they can be read
//! in every theme, and fit at every scale of the interface.
use super::{shell_tests::*, *};
use crate::{
    audio::{
        instruments::{self, percussion, Kind as Player, Patch as Sound, Way, Zone},
        modular::{Kind as Module, Node, Patch, Region, Remark},
    },
    bridge::Tab as Page,
    paint::{self, audit},
    session::{
        key::Key,
        notefx::{Chain, Device, Kind as Effect, Program},
        sequence_track, Note, Sequence, Voice,
    },
    theme::{self, Theme},
};
use skia_safe::surfaces;

type Visit<'a> = &'a mut dyn FnMut(&mut Studio, &str);

/// Two tracks with notes and a key that changes, one of them for drums.
fn stage() -> Result<Studio> {
    let mut q = Sequence::new(120, 2);
    q.notes = (0..12)
        .map(|i| Note {
            tick: i * 160,
            key: 60 + (i * 7 % 24) as u8,
            len: 140,
            velocity: 40 + i as u8 * 7,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut kit = q.clone();
    kit.instrument = session::Instrument::Drums;
    let mut s = Session {
        tracks: vec![
            sequence_track("Lead".into(), q, Voice::Saw, 0, &[])?,
            sequence_track("Kit".into(), kit, Voice::Saw, 0, &[])?,
        ],
        ..Session::default()
    };
    s.tonal.set(0, Some(Key::new(9, 1)));
    s.tonal.change(96_000, Some(Key::new(3, 0)))?;
    let mut a = Studio::from_session(s, "Pages".into());
    a.midi.roll.audition = false;
    Ok(a)
}
fn play(a: &mut Studio, p: Sound) -> Result<()> {
    let bank = match p.kind {
        Player::Sampler => {
            let sound = |i: usize| (i as f32 * 0.02).sin() * (1. - (i % 24_000) as f32 / 24_000.);
            vec![session::bank::keep(
                &(0..192_000).map(sound).collect::<Vec<_>>(),
            )?]
        }
        _ => vec![],
    };
    let mut seq = a.now.session.tracks[0].sequence()?;
    seq.play_with(p);
    a.now.session.reinstrument(0, seq, bank)?;
    a.now.track = 0;
    a.open_instrument()?;
    a.refresh_tools(740.);
    Ok(())
}
fn players() -> Vec<(String, Sound)> {
    let mut all = vec![];
    for way in Way::ALL {
        let mut p = Sound::new(Player::Sampler);
        p.zones = (0..3u8)
            .map(|i| {
                let mut z = Zone::new(format!("Take {}", i + 1), 0, 96_000, 48 + i * 12);
                (z.low, z.high) = (36 + i * 12, 47 + i * 12);
                (z.way, z.beats) = (way, 4.);
                z.marks = (1..4).map(|k| k * 24_000).collect();
                for (slice, which, v) in [(1, 0, 0.5), (2, 1, -1.), (3, 2, 1.)] {
                    z.set_worth(slice, which, v);
                }
                z
            })
            .collect();
        all.push((format!("sampler {}", way.name()), p));
    }
    for m in [1, 9, 17, 25] {
        let mut p = Sound::new(Player::Drum);
        p.dress_alone(m);
        all.push((format!("drum {}", percussion::NAMES[m]), p));
    }
    let mut p = Sound::new(Player::Drums);
    for m in 1..16 {
        p.dress(m, m);
    }
    all.push(("pads".into(), p));
    for kind in Player::ALL {
        if !matches!(kind, Player::Sampler | Player::Drum | Player::Drums) {
            all.push((
                format!("{kind:?}"),
                instruments::factory(kind).swap_remove(0),
            ));
        }
    }
    all
}
fn written(mut p: Patch) -> Patch {
    p.remarks = vec![
        Remark {
            at: [2, 1],
            text: "Turn this\nfor more".into(),
            large: false,
        },
        Remark {
            at: [2, 6],
            text: "Voices".into(),
            large: true,
        },
    ];
    p.regions = (0..3)
        .map(|i| Region {
            at: [i * 14, 10],
            size: [13, 12],
            colour: i as u8 * 4,
            title: format!("Part {i}"),
        })
        .collect();
    p
}

/// Shows every page once, with something on it.
fn tour(theme: Theme, contrast: i8, visit: Visit) -> Result<()> {
    let mut a = stage()?;
    a.dress(theme, contrast);
    for (name, p) in players() {
        play(&mut a, p)?;
        let pages = a.panel.tools.iter().find(|t| t.label == "Page");
        let first = pages.context("no page")?.value.clone();
        for n in 0..40 {
            a.refresh_tools(740.);
            let now = a.panel.tools.iter().find(|t| t.label == "Page");
            let now = now.context("no page")?.value.clone();
            if n > 0 && now == first {
                break;
            }
            visit(&mut a, &format!("{name}, {now}"));
            a.midi_tool(0, 1)?;
        }
    }
    // Note tools beside the notes and beside drums, with the key and without.
    for track in [0, 1] {
        a.action(Select(track))?;
        a.action(Tab(Page::Notes))?;
        visit(&mut a, "notes");
        keys(&mut a, "D")?;
        for page in 0..6 {
            visit(&mut a, &format!("note tools {page} of track {track}"));
            keys(&mut a, "Tab")?;
        }
        a.perform(commands::index("tools.steps"))?;
        visit(&mut a, "step input");
        a.perform(commands::index("tools.steps"))?;
        keys(&mut a, "Esc")?;
    }
    a.action(Select(0))?;
    a.open_note_effects()?;
    for kind in Effect::ALL {
        let mut d = Device::new(kind);
        d.pattern();
        let seq = a.now.session.tracks[0].lane.sequence.as_mut();
        seq.context("no notes")?.fx = Chain(vec![d]);
        visit(&mut a, &format!("note effect {}", kind.name()));
    }
    let seq = a.now.session.tracks[0].lane.sequence.as_mut();
    seq.context("no notes")?.fx = Chain(vec![Device {
        patch: Some(Program::new(written(Patch::notes()))?),
        ..Device::new(Effect::Patch)
    }]);
    // A patch with modules of every sort, a few at a time.
    a.action(Tab(Page::Tools(11)))?;
    for part in Module::ALL.chunks(28) {
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        for (i, kind) in part.iter().enumerate() {
            let mut n = Node::new(*kind);
            n.at = Some([(i % 7) as i16 * 12, (i / 7) as i16 * 12]);
            p.add(n)?;
        }
        a.now.session.tracks[0].lane.modular = written(p);
        a.patch_key(patch::Key::Fit, false)?;
        visit(&mut a, &format!("modules from {}", part[0].name()));
    }
    for key in [patch::Key::Load, patch::Key::Add] {
        a.patch_key(key, false)?;
        visit(&mut a, &format!("{key:?}"));
        keys(&mut a, "Esc")?;
    }
    a.now.session.tracks[0].lane.modular = Patch::default();
    a.patch.home = patch::Home::Notes(0);
    visit(&mut a, "patch of notes");
    Ok(())
}

#[test]
fn newer_pages_are_readable_in_every_theme_and_contrast() -> Result<()> {
    let mut poor = std::collections::BTreeMap::new();
    let mut count = 0;
    for theme in Theme::ALL {
        for contrast in [0, 3] {
            let need = match theme {
                Theme::HighContrast => 7.,
                _ => 4.5,
            };
            tour(theme, contrast, &mut |a, name| {
                see(a);
                audit::begin();
                see(a);
                for (text, color, r) in audit::end() {
                    count += 1;
                    if color != theme::FAINT && r < need {
                        poor.insert(format!("{theme:?} {contrast} {name}: \"{text}\""), r);
                    }
                }
            })?;
        }
    }
    assert!(count > 5_000, "only {count} texts seen");
    let list: Vec<String> = poor.iter().map(|(k, r)| format!("{r:.2} {k}")).collect();
    assert!(
        list.is_empty(),
        "{} hard to read:\n{}",
        list.len(),
        list.join("\n")
    );
    Ok(())
}

/// A fixed scale leaves the pages as little room as they ever have. Everything
/// that can be pointed at lies in the window, and texts are as clear as before.
#[test]
fn newer_pages_fit_at_every_scale() -> Result<()> {
    let fonts = fonts();
    let mut poor = vec![];
    let mut count = 0;
    for scale in [1.25f32, 1.5, 2.] {
        let (w, h) = (1160f32, 740f32);
        tour(Theme::Dark, 0, &mut |a, name| {
            a.tick().unwrap();
            a.refresh_tools(h);
            for round in 0..2 {
                let size = ((w * scale) as i32, (h * scale) as i32);
                let mut surface = surfaces::raster_n32_premul(size).unwrap();
                surface.canvas().scale((scale, scale));
                let mut hits = vec![];
                if round == 1 {
                    audit::begin();
                }
                crate::workspace::draw(
                    &mut paint::Draw {
                        canvas: surface.canvas(),
                        fonts: &fonts,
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
            for (text, color, r) in audit::end() {
                count += 1;
                if color != theme::FAINT && r < 4.5 {
                    poor.push(format!("{r:.2} {scale} {name}: {text}"));
                }
            }
            for x in &a.hits {
                let inside =
                    x.x >= -0.1 && x.y >= -0.1 && x.x + x.w <= w + 0.1 && x.y + x.h <= h + 0.1;
                if !inside {
                    poor.push(format!("{scale} {name}: {x:?} is outside"));
                }
            }
        })?;
    }
    assert!(count > 2_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}
