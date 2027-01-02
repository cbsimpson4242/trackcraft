// SPDX-License-Identifier: GPL-3.0-or-later
//! Straight edges, text fields and hit areas at the scales between whole ones,
//! in every window that there can be: several panels, further windows, the touch
//! layout, and what lies over them.
use super::*;
use crate::{
    paint::audit,
    session::{
        elastic::Edit,
        stretch::{Mode, Style},
    },
    studio::{
        display_page::tests::known,
        sharp_tests::{colours, dimmed, quiet, soft, Picture},
    },
    theme, Viewport, LEAST,
};
use std::collections::BTreeSet;

const BETWEEN: [f32; 3] = [1.25, 1.5, 1.75];
/// Marks what lies over a page, and how dark that makes the page.
const OVER: &str = " over ";
const VEILS: [u8; 4] = [150, 120, 90, 60];

/// A window of so many points on a display with `dense` pixels for each.
fn dense(a: &mut Studio, id: u32, size: (u32, u32), dense: f32) -> (Bitmap, Viewport) {
    let pixels = |n: u32| (n as f32 * dense).round() as u32;
    let all = (pixels(size.0), pixels(size.1));
    let least = a.window_least().unwrap_or(LEAST);
    let (v, ..) = Viewport::on(size, all, 1., a.fixed_scale(), least, 0.);
    let mut surface = surfaces::raster_n32_premul((all.0 as i32, all.1 as i32)).unwrap();
    surface.canvas().scale((v.sx, v.sy));
    a.window_paint(id, surface.canvas(), &fonts(), (v.sx, v.sy), (v.width, v.height));
    let mut out = Bitmap::new();
    out.alloc_pixels_flags(&surface.image_info());
    assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
    (out, v)
}
/// Lines that are covered in part in any window of this program.
fn blurred(a: &mut Studio, what: &str, size: (u32, u32)) -> Vec<String> {
    let mut wrong = vec![];
    a.tick().unwrap();
    for (w, id) in a.window_ids().into_iter().enumerate() {
        dense(a, id, size, 1.);
        audit::watch_fills();
        let first = Picture::of(&dense(a, id, size, 1.).0);
        let mut fine: BTreeSet<u32> = colours(&first, audit::fills());
        if what.contains(OVER) {
            // What is behind it is seen through a veil.
            let seen = |c| VEILS.iter().flat_map(move |v| dimmed(c, *v));
            let veiled: Vec<_> = fine.iter().copied().flat_map(seen).collect();
            fine.extend(veiled);
        }
        for s in BETWEEN {
            dense(a, id, size, s);
            let p = Picture::of(&dense(a, id, size, s).0);
            for line in soft(&p, &fine, s).iter().take(6) {
                wrong.push(format!("{what}, window {w}, {s}: {line}"));
            }
        }
        dense(a, id, size, 1.);
    }
    wrong
}
pub fn made(profile: &str, look: theme::Theme) -> Result<Studio> {
    let mut a = quiet()?;
    known(&mut a, true);
    a.dress(look, 0);
    a.windows_start(TWO.to_vec());
    a.windows_use(profile)?;
    side_by_side(&mut a);
    seen(&mut a);
    Ok(a)
}

/// Panels are moved into their place in a window. That is by whole pixels, or
/// everything in them would be soft.
#[test]
fn every_window_layout_has_sharp_edges_between_whole_scales() -> Result<()> {
    let mut wrong = vec![];
    for profile in PROFILES {
        for look in [theme::Theme::Dark, theme::Theme::Light] {
            let mut a = made(profile, look)?;
            for size in SIZES {
                wrong.extend(blurred(&mut a, &format!("{profile:?} {look:?}"), size));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

pub type Way = fn(&mut Studio) -> Result<()>;
const PAN: crate::audio::automation::Param = crate::audio::automation::Param::Balance;
/// The mixer with curves that its strips follow, or do not.
fn mixing(a: &mut Studio) -> Result<()> {
    use crate::audio::automation::{self as auto, Owner, Param, Point, Shape};
    let at = |t, v| Point::new(t, v, Shape::Linear);
    let line = vec![at(0, 0.2), at(48_000, 0.2), at(96_000, 0.7), at(192_000, 0.7)];
    for (i, p) in [(0, Param::Volume), (1, PAN), (1, Param::Volume)] {
        auto::store(&mut a.now.session, Owner::Track(i), &p, line.clone())?;
    }
    a.strand_touch(Owner::Track(1), &Param::Volume);
    run(a, "go.mixer")?;
    a.arrange.focus = false;
    a.layout.strips.lanes = 132;
    Ok(())
}
/// The row of devices with note effects, a container and a card in it.
fn rowed(a: &mut Studio) -> Result<()> {
    use crate::{
        audio::sound::Kind as Sound,
        session::{notefx::Kind as Note, rig::Way},
        studio::nest::{edits::{New, Where}, tree::Item},
    };
    steps(a, Note::Chord)?;
    a.now.session.tracks[0].lane.sound = Default::default();
    a.tidy();
    for (new, to) in [
        (New::Module(Sound::Gain), Where::Behind),
        (New::Module(Sound::Chain), Where::Behind),
        (New::Module(Sound::Reverb), Where::Inside),
    ] {
        a.nest_add(new, to)?;
    }
    run(a, "go.devices")?;
    a.tree_go(Way::default(), Item::Instrument);
    a.card_enter()?;
    seen(a);
    Ok(())
}
/// Somebody to list: a track that goes by the key of another one.
fn listening(a: &mut Studio) -> Result<()> {
    use crate::{audio::automation::Owner, session::listening::Who};
    let tap = a.now.session.source_of(Owner::Track(0))?;
    a.now.track = 0;
    a.now.session.listen(Who::Channel(Owner::Track(1)), Some(tap))
}
/// The launcher with every setting in use, and this page of them.
fn launching(a: &mut Studio, page: usize) -> Result<()> {
    use crate::session::launcher::After;
    a.now.track = 0;
    a.now.clip = 0;
    run(a, "launcher.pin")?;
    a.now.session.edit_slot(0, 0, |c| {
        c.set_cue(|q| (q.next, q.chance) = (Some(After::Random), 50))
    })?;
    a.now.session.launcher.take_bars = 16;
    a.now.session.launcher.rounds = session::takes::rounds::Rounds::Count(16);
    a.prefs.set.edits = settings::Edits::Round;
    a.live.capture = true;
    run(a, "go.launcher")?;
    a.live.leaf = page;
    Ok(())
}
/// What the pages and lists of later days have to show.
pub const SHOWN: [(&str, Way); 88] = [
    ("row of devices", rowed),
    ("row of devices, layers of an instrument", |a| {
        use crate::studio::nest::edits::{New, Where};
        rowed(a)?;
        a.nest_add(New::Rig(session::rig::Kind::Layers), Where::Around)?;
        a.card_enter()
    }),
    ("row of devices, a card on its way", |a| {
        use crate::studio::nest;
        rowed(a)?;
        let card = Action::Nest(nest::Part::Card(0));
        let count = a.window_ids().len();
        let w = (0..count).find(|w| a.window_hits(*w).iter().any(|h| h.action == card));
        let w = w.context("no row")?;
        let (x, y) = spot(a, w, card);
        // Beside itself nothing would change, so it goes as far as it can.
        let gaps = a.window_hits(w).into_iter().filter_map(|h| match h.action {
            Action::Nest(nest::Part::Gap(_)) => Some((h.x + h.w / 2., h.y + h.h / 2.)),
            _ => None,
        });
        let to = gaps.max_by(|a, b| a.0.total_cmp(&b.0)).context("no gap")?;
        let id = a.window_ids()[w];
        a.window_enter(id);
        a.window_press(x, y)?;
        a.window_motion(id, to.0, to.1);
        ensure!(a.carrying().is_some(), "Nothing is carried: {}", a.status);
        Ok(())
    }),
    ("browser for another device", |a| {
        rowed(a)?;
        run(a, "row.replace")?;
        crate::studio::browser::tests::settle(a)
    }),
    ("question about a device", |a| {
        rowed(a)?;
        a.swap_for_test()
    }),
    ("pinned commands", |a| pinned(a, 4)),
    ("pinned commands in need of room", |a| {
        pinned(a, 30)?;
        run(a, "pins.focus")
    }),
    ("palette of shortcut sets", |a| run(a, "keyset.list")),
    ("display system", |a| run(a, "go.display")),
    ("files out", |a| run(a, "go.files-out")),
    ("sync", |a| run(a, "go.sync")),
    ("sync to midi", |a| run(a, "go.sync-midi")),
    ("plug-ins", |a| run(a, "plugin.page")),
    ("listening", |a| {
        listening(a)?;
        run(a, "source.listeners")
    }),
    ("palette of sources", |a| {
        use crate::{audio::automation::Owner, session::listening::Who};
        listening(a)?;
        a.source_ask(Who::Channel(Owner::Track(1)))
    }),
    ("audio", |a| run(a, "go.audio-device")),
    ("audio connectors", |a| run(a, "go.audio-connectors")),
    ("audio hardware", |a| run(a, "go.audio-hardware")),
    ("audio in use", |a| run(a, "go.audio-used")),
    ("several audio devices", |a| run(a, "go.audio-set")),
    ("audio system check", |a| run(a, "go.audio-check")),
    ("stem types", |a| {
        a.now.track = 0;
        run(a, "stem.drums")?;
        run(a, "view.stems")
    }),
    ("events", |a| {
        a.now.track = 0;
        a.now.clip = 0;
        run(a, "go.notes")?;
        a.arrange.focus = false;
        run(a, "audio.events")
    }),
    ("stretch modes", |a| {
        a.now.track = 0;
        a.now.clip = 0;
        run(a, "go.notes")?;
        run(a, "stretch.page")?;
        ensure!(a.stretch_shown(), "No stretch page: {}", a.status);
        Ok(())
    }),
    ("a curve of a stretch setting", |a| {
        a.now.track = 0;
        a.now.clip = 0;
        let fit = [Edit::Mode(Mode::Hits), Edit::Length(36_000)];
        for edit in fit {
            a.now.session.elastic(0, 0, edit)?;
        }
        run(a, "go.notes")?;
        a.arrange.focus = false;
        run(a, "audio.events")?;
        seen(a);
        run(a, "stretch.page")?;
        // Past the modes to the first of their settings.
        for _ in 0..30 {
            if run(a, "stretch.curve").is_ok() {
                ensure!(a.events_shown(), "No curve: {}", a.status);
                return Ok(());
            }
            run(a, "stretch.down")?;
        }
        anyhow::bail!("No setting to mark: {}", a.status)
    }),
    ("a zone that is stretched", |a| stretched(a, true)),
    ("a pad that is stretched", |a| stretched(a, false)),
    ("zone map", |a| zones(a, |p| matches!(p, sampler::Part::Map))),
    ("recording of a zone", |a| zones(a, |p| matches!(p, sampler::Part::Wave))),
    ("slices of a zone", |a| zones(a, |p| matches!(p, sampler::Part::Cut(_)))),
    ("strips of pads", |a| zones(a, |p| matches!(p, sampler::Part::Strip(..)))),
    ("equalizer", |a| {
        use crate::audio::sound::{Kind, Module};
        let lane = &mut a.now.session.tracks[0].lane;
        lane.sound.enabled = true;
        lane.sound.insert(None, Module::new(Kind::EqPlus)).context("No room")?;
        a.tidy();
        a.now.track = 0;
        a.open_device(0)?;
        seen(a);
        run(a, "device.add-band")
    }),
    ("event curves", carrying),
    ("settings for curves", |a| {
        carrying(a)?;
        run(a, "curves.choose")
    }),
    ("automation clips", |a| {
        use crate::audio::automation::{self as auto, Owner, Param, Point, Shape};
        let at = |t, v| Point::new(t, v, Shape::Linear);
        let (own, p) = (Owner::Track(0), Param::Volume);
        auto::store(&mut a.now.session, own, &p, vec![at(0, 0.2), at(192_000, 0.7)])?;
        a.now.session.make_block(own, &p, (48_000, 96_000))?;
        a.strand_show(own, p)
    }),
    ("takes of a slot", |a| {
        a.slot_with_takes()?;
        run(a, "launcher.takes")
    }),
    ("automation in slots", |a| {
        a.slots_with_automation()?;
        run(a, "go.launcher")
    }),
    ("automation of a slot", |a| {
        a.slots_with_automation()?;
        run(a, "go.launcher")?;
        run(a, "launcher.automation")
    }),
    ("pal of patterns", |a| {
        (a.now.track, a.now.clip) = (0, 0);
        run(a, "clips.pattern")
    }),
    ("keys", |a| run(a, "go.keys")),
    ("pads for fingers", |a| {
        kit(a)?;
        a.prefs.set.board = settings::Board::Kit;
        run(a, "go.keys")
    }),
    ("last bank of pads", |a| {
        kit(a)?;
        a.open_instrument()
    }),
    ("touch and pen", |a| run(a, "go.touch")),
    ("ring", |a| run(a, "touch.ring")),
    ("lanes", |a| {
        use crate::audio::automation::{self as auto, Owner, Param, Point, Shape};
        let at = |t, v| Point::new(t, v, Shape::Linear);
        let line = vec![at(0, 0.2), at(48_000, 0.2), at(96_000, 0.7), at(192_000, 0.7)];
        auto::store(&mut a.now.session, Owner::Track(0), &Param::Pan, line)?;
        a.strand_show(Owner::Track(0), Param::Pan)
    }),
    ("mixer lanes", |a| {
        mixing(a)?;
        a.strand_show(crate::audio::automation::Owner::Track(1), PAN)
    }),
    ("tall meters", |a| {
        mixing(a)?;
        run(a, "mixer.tall")?;
        for (k, l) in a.mixer.tracks.iter_mut().enumerate() {
            let level = 0.9 / (k + 1) as f32;
            (l.top, l.clip) = (Some(level * 1.3), k == 0);
        }
        Ok(())
    }),
    ("pictures of devices", |a| {
        mixing(a)?;
        run(a, "mixer.pictures")
    }),
    ("layers unfolded", |a| {
        mixing(a)?;
        let i = 1;
        let notes = session::sequence::Sequence::new(120, 1);
        a.now.session.tracks[i].lane.sequence.get_or_insert(notes);
        let (top, kind) = (Default::default(), crate::session::rig::Kind::Layers);
        a.now.session.tracks[i].add_rig(top, kind, 0)?;
        a.mixer_refresh();
        let own = |s: &mixer::Strip| s.lane == mixer::Lane::Track(i);
        let n = a.mixer.strips.iter().position(own).unwrap();
        a.mixer_select(n)?;
        run(a, "mixer.fold")
    }),
    ("remote controls on strips", |a| {
        mixing(a)?;
        run(a, "mixer.knobs")
    }),
    ("mixer list", |a| {
        mixing(a)?;
        run(a, "mixer.show")
    }),
    ("curve window", |a| drawn_curve(a)),
    ("pictures of curves", |a| {
        drawn_curve(a)?;
        a.curves_key(curves::Key::Side)
    }),
    ("texts and frames", |a| {
        written(a)?;
        run(a, "patch.fit")?;
        run(a, "patch.next-mark")
    }),
    ("wavetable window", |a| wavetable(a, tables::Face::Wave)),
    ("pictures of wavetables", |a| {
        wavetable(a, tables::Face::Tables)
    }),
    ("instrument with further oscillators", |a| {
        sounding(a, audio::instruments::Kind::Parts)?;
        // The first page has the oscillator.
        a.midi.inst.page = 0;
        Ok(())
    }),
    ("expression for a wavetable", |a| {
        wavetable(a, tables::Face::Wave)?;
        run(a, "bench.formula")
    }),
    ("first steps above a tall panel", |a| {
        a.now.session.tracks.clear();
        a.tidy();
        run(a, "view.edit")
    }),
    ("hits by their names", |a| {
        kit(a)?;
        run(a, "go.notes")
    }),
    ("step rows", |a| steps(a, session::notefx::Kind::Rows)),
    ("strokes", |a| steps(a, session::notefx::Kind::Strum)),
    ("histograms", |a| {
        a.pick_clips(vec![(0, 0), (1, 0)]);
        seen(a);
        run(a, "view.inspect")?;
        ensure!(!a.inspector.spread.lines().is_empty(), "No histograms");
        Ok(())
    }),
    ("start page", |a| {
        homely(a, |a, _| run(a, "go.start"))
    }),
    ("templates", |a| {
        homely(a, |a, _| run(a, "go.templates"))
    }),
    ("form", |a| run(a, "track.new")),
    ("browser in a project", |a| {
        homely(a, |a, dir| a.inside_open(dir.join("Harbour.tcs")))
    }),
    ("palette", |a| run(a, "help.palette")),
    ("choices of an output", |a| choosing(a, mixer::Spot::Output)),
    ("choices of a new send", |a| {
        choosing(a, mixer::Spot::Volume)?;
        keys(a, "N")
    }),
    ("choices of a setting", |a| {
        run(a, "go.settings")?;
        seen(a);
        let like = |t: &crate::bridge::Tool| t.label == "Follow playhead";
        let k = a.panel.tools.iter().position(like).context("No such setting")?;
        a.panel.focus = Some(k);
        keys(a, "Enter")?;
        ensure!(a.desk.choices.is_some(), "No list: {}", a.status);
        Ok(())
    }),
    ("projects", |a| run(a, "project.recent")),
    ("help", |a| run(a, "help.manual")),
    ("browser", |a| {
        keys(a, "Ctrl+B")?;
        crate::studio::browser::tests::settle(a)
    }),
    ("comment", |a| run(a, "comment.track")),
    ("keys for notes", |a| run(a, "help.notes")),
    ("keys for audio clips", |a| run(a, "help.audio")),
    ("keys for curves", |a| run(a, "help.automation")),
    ("keys for clips and scenes", |a| run(a, "help.launcher")),
    ("launcher", |a| launching(a, 0)),
    ("launcher, further settings", |a| launching(a, 1)),
    ("launcher, last settings", |a| launching(a, 2)),
    ("launcher, settings of a scene", |a| {
        launching(a, 0)?;
        run(a, "launcher.previous-track")
    }),
    ("launcher, a slot that records", |a| {
        launching(a, 0)?;
        run(a, "launcher.next")?;
        run(a, "launcher.arm")
    }),
    ("keys for patches", |a| run(a, "help.patch")),
    ("modules for a patch", |a| {
        run(a, "go.patch")?;
        seen(a);
        run(a, "patch.add")
    }),
    ("keys for events", |a| {
        seen(a);
        run(a, "audio.events")?;
        seen(a);
        run(a, "events.help")
    }),
    ("keys for event curves", |a| {
        carrying(a)?;
        run(a, "curves.help")
    }),
];
/// The mixer with buses that play to each other, and the list of what its first
/// strip can play to.
fn choosing(a: &mut Studio, spot: mixer::Spot) -> Result<()> {
    use crate::audio::routing::Output;
    mixing(a)?;
    for n in 0..14 {
        a.now.session.routing.add(&format!("Return with a long name {n}"))?;
    }
    let n = a.now.session.routing.buses.len();
    let to = a.now.session.routing.buses[n - 1].id;
    a.now.session.routing.buses[n - 2].output = Output::Bus(to);
    a.tidy();
    a.mixer_refresh();
    // The last but one plays to the last, which cannot play to it.
    let lane = match spot {
        mixer::Spot::Output => mixer::Lane::Bus(to),
        _ => mixer::Lane::Track(0),
    };
    let at = a.mixer.strips.iter().position(|s| s.lane == lane).context("No strip")?;
    a.mixer_select(at)?;
    a.mixer.spot = spot;
    seen(a);
    if spot == mixer::Spot::Output {
        keys(a, "Enter")?;
        ensure!(a.desk.choices.is_some(), "No list: {}", a.status);
    }
    Ok(())
}
/// The page for the stretch mode of a zone or of a pad.
fn stretched(a: &mut Studio, zone: bool) -> Result<()> {
    use crate::audio::instruments::{pad_place, Kind, Patch, Way, Zone};
    let kind = if zone { Kind::Sampler } else { Kind::Drums };
    let mut patch = Patch::new(kind);
    let style = Some(Style {
        mode: Mode::Cycle,
        ..Style::fresh()
    });
    if zone {
        let mut z = Zone::new("A long name of a recording".into(), 0, 48_000, 60);
        (z.way, z.stretch, z.beats) = (Way::Stretched, style, 4.);
        patch.zones.push(z);
    } else {
        // The sound that plays a recording.
        let last = patch.kind.layout().param(pad_place(0, 0)).max;
        patch.put(pad_place(0, 0), last);
        let pad = patch.pad_mut(0);
        pad.play(&[0], false);
        (pad.stretch, pad.beats) = (style, 4.);
    }
    let mut seq = session::Sequence::new(120, 2);
    seq.play_with(patch);
    let bank = vec![session::bank::keep(&vec![0.; 96_000])?];
    a.now.session.tracks[0] =
        session::sequence::instrument_track("Notes".into(), seq, 0, bank)?;
    a.now.track = 0;
    a.open_instrument()?;
    for _ in 0..12 {
        seen(a);
        if a.panel.tools.iter().any(|t| t.group == "Clip stretch") {
            return Ok(());
        }
        a.midi_tool(0, 1)?;
    }
    anyhow::bail!("No page for it: {}", a.status)
}
/// The page of an instrument with two zones, or of a kit, that shows such a
/// part of a picture.
fn zones(a: &mut Studio, part: fn(sampler::Part) -> bool) -> Result<()> {
    use crate::audio::instruments::{Kind, Patch, Zone};
    let kind = match part(sampler::Part::Strip(0, sampler::Fader::Level)) {
        true => Kind::Drums,
        false => Kind::Sampler,
    };
    let mut patch = Patch::new(kind);
    if kind == Kind::Sampler {
        for (i, (low, high)) in [(36, 47), (48, 72)].into_iter().enumerate() {
            let name = format!("A long name of recording {}", i + 1);
            let mut z = Zone::new(name, 0, 48_000, 48);
            (z.low, z.high, z.soft, z.loud) = (low, high, 1, 100);
            z.marks = vec![12_000, 24_000];
            patch.zones.push(z);
        }
    }
    let mut seq = session::Sequence::new(120, 2);
    seq.play_with(patch);
    let hits: Vec<f32> = (0..96_000).map(|i| (i % 24_000 < 600) as u8 as f32 * 0.5).collect();
    let bank = vec![session::bank::keep(&hits)?];
    a.now.session.tracks[0] =
        session::sequence::instrument_track("Notes".into(), seq, 0, bank)?;
    a.now.track = 0;
    a.open_instrument()?;
    for _ in 0..12 {
        seen(a);
        if a.hits.iter().any(|h| matches!(h.action, Action::Sampler(p) if part(p))) {
            return Ok(());
        }
        a.midi_tool(0, 1)?;
    }
    anyhow::bail!("No page for it: {}", a.status)
}
/// The second of two events moves the volume of its track.
fn carrying(a: &mut Studio) -> Result<()> {
    use crate::audio::automation::{Owner, Param};
    a.now.track = 0;
    a.now.clip = 0;
    run(a, "go.notes")?;
    a.arrange.focus = false;
    run(a, "audio.events")?;
    seen(a);
    a.events.picks = vec![0];
    a.carried_new(Owner::Track(0), Param::Volume)?;
    seen(a);
    if !a.carried_shown() {
        run(a, "events.curves")?;
    }
    seen(a);
    ensure!(a.carried_shown(), "No curves: {}", a.status);
    Ok(())
}
/// With a project and a template to show, once they have been read.
fn homely(a: &mut Studio, open: fn(&mut Studio, &Path) -> Result<()>) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    std::fs::create_dir_all(root.join("Templates"))?;
    a.now.session.save(&root.join("Harbour.tcs"), false)?;
    a.now.session.save(&root.join("Templates/Quartet.tcs"), false)?;
    a.shelf.root = Some(root.clone());
    open(a, &root)?;
    let limit = Instant::now() + std::time::Duration::from_secs(60);
    while a.start_active() || a.stock_active() || a.browser.inside_reads() {
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
        seen(a);
    }
    Ok(())
}
fn steps(a: &mut Studio, kind: session::notefx::Kind) -> Result<()> {
    let seq = session::Sequence::new(120, 2);
    let t = session::sequence_track("Notes".into(), seq, session::Voice::Saw, 0, &[])?;
    a.now.session.tracks[0] = t;
    a.now.track = 0;
    a.midi_effects_for_test([kind])?;
    run(a, "rows.open")
}
/// A drum machine with a sound on every pad, and its last bank chosen.
fn kit(a: &mut Studio) -> Result<()> {
    use crate::audio::instruments::{self, PADS};
    let mut p = instruments::Patch::new(instruments::Kind::Drums);
    (0..PADS).for_each(|i| p.dress(i, 1 + i % 20));
    let mut seq = session::Sequence::new(120, 2);
    seq.play_with(p);
    a.now.session.tracks[0] =
        session::sequence::instrument_track("Kit".into(), seq, 0, vec![])?;
    a.now.track = 0;
    a.midi.inst.pad = PADS - 1;
    a.tidy();
    Ok(())
}
/// A patch with modules, two texts and two frames.
fn written(a: &mut Studio) -> Result<()> {
    use crate::audio::modular::{Kind, Node, Patch, Region, Remark};
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for (i, kind) in [Kind::Saw, Kind::Vca, Kind::Output].into_iter().enumerate() {
        let mut n = Node::new(kind);
        n.at = Some([i as i16 * 20, 12]);
        p.add(n)?;
    }
    let text = |at, text: &str, large| Remark {
        at,
        text: text.into(),
        large,
    };
    p.remarks = vec![
        text([0, 0], "Strings", true),
        text([24, 0], "Open it slowly\nin the second half", false),
    ];
    let frame = |at, title: &str, colour| Region {
        at,
        size: [18, 20],
        colour,
        title: title.into(),
    };
    p.regions = vec![frame([-1, 8], "Source", 1), frame([19, 8], "", 4)];
    a.now.track = 0;
    a.now.session.tracks[0].lane.modular = p;
    run(a, "go.patch")?;
    seen(a);
    seen(a);
    Ok(())
}
/// So many commands on the bar.
fn pinned(a: &mut Studio, count: usize) -> Result<()> {
    let all = (0..commands::registry().list.len()).filter(|i| pins::fits(*i));
    all.step_by(23).take(count).try_for_each(|i| a.pins_toggle(i))
}
fn drawn_curve(a: &mut Studio) -> Result<()> {
    use crate::audio::modulation::{Home, Kind, Modulator};
    let l = &mut a.now.session.tracks[0].lane;
    l.modulation.add(Modulator::new(Kind::Drawn, Home::Track))?;
    a.tidy();
    a.now.track = 0;
    a.action(Tab(Tab::Tools(modulation::PAGE)))?;
    seen(a);
    run(a, "shape.edit")
}
/// The window for wavetables, over a modulator that reads one of its own.
fn wavetable(a: &mut Studio, face: tables::Face) -> Result<()> {
    use crate::audio::modulation::{Home, Kind, Modulator};
    let l = &mut a.now.session.tracks[0].lane;
    l.modulation.add(Modulator::new(Kind::Scan, Home::Track))?;
    a.tidy();
    a.now.track = 0;
    a.action(Tab(Tab::Tools(modulation::PAGE)))?;
    seen(a);
    run(a, "table.edit")?;
    seen(a);
    ensure!(a.milling(), "No window: {}", a.status);
    // A table of several cycles, with one of them marked.
    let goal = a.tables_here().context("No focus")?;
    let own = audio::wavetable::supply::own(40).context("No such table")?;
    tables::own_set(&mut a.now.session, goal, Some(own.clone()))?;
    a.tables_follow();
    run(a, "bench.mark")?;
    while a.desk.bench.as_ref().is_some_and(|b| b.face != face) {
        run(a, "bench.next")?;
    }
    Ok(())
}
/// The page of an instrument of this kind.
fn sounding(a: &mut Studio, kind: audio::instruments::Kind) -> Result<()> {
    a.now.track = 1;
    let notes = session::sequence::Sequence::new(120, 1);
    let seq = a.now.session.tracks[1].lane.sequence.get_or_insert(notes);
    seq.play_with(audio::instruments::Patch::new(kind));
    a.tidy();
    a.open_instrument()?;
    seen(a);
    Ok(())
}
#[test]
fn whatever_a_window_shows_has_sharp_edges_between_whole_scales() -> Result<()> {
    let mut wrong = vec![];
    // The main window, the lower panel of a further one, and under a finger.
    for (profile, w, pane) in [("", 0, 0), ("dual-edit", 1, 1), ("tablet", 0, 0)] {
        for (name, open) in SHOWN {
            let mut a = made(profile, theme::Theme::Dark)?;
            a.window_pane(w, pane);
            let above = [
                "curve", "pal", "proj", "help", "brow", "comm", "pic", "form", "ring", "wavetable",
                "expression", "question", "choices",
            ];
            let lies = if above.iter().any(|n| name.starts_with(n)) { OVER } else { " in " };
            let what = format!("{name}{lies}{profile:?}");
            open(&mut a).with_context(|| what.clone())?;
            a.windows_settle();
            seen(&mut a);
            wrong.extend(blurred(&mut a, &what, SIZES[1]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// Two windows on two displays, and then the other way round: each is laid out
/// for its own, has the same size in points, and what is pressed in it is what
/// is drawn there.
#[test]
fn windows_on_displays_of_different_scales_are_right_each_for_itself() -> Result<()> {
    for wayland in [true, false] {
        let mut a = with_windows(3)?;
        known(&mut a, wayland);
        let ids = a.window_ids();
        let mut layouts = vec![];
        for turn in 0..3 {
            let scales = [1., 1.5, 1.25];
            for (k, id) in ids.iter().enumerate() {
                let s = scales[(k + turn) % 3];
                let size = SIZES[1];
                let pixels = |n: u32| (n as f32 * s).round() as u32;
                let all = (pixels(size.0), pixels(size.1));
                // Wayland counts points, X11 pixels.
                let (window, unit) = if wayland { (size, 1.) } else { (all, s) };
                let least = a.window_least().unwrap_or(LEAST);
                let (v, spot, have) = Viewport::on(window, all, unit, None, least, 0.);
                assert!((have - s).abs() < 1e-3);
                a.window_scaled(*id, v.scale);
                a.window_drawn(*id, (k, have, spot.scale()));
                dense(&mut a, *id, size, s);
                let hits = a.window_hits(k);
                for hit in &hits {
                    let (x, y) = middle(*hit);
                    let (px, py) = (x * spot.scale(), y * spot.scale());
                    let (bx, by) = match wayland {
                        true => spot.at(px, py),
                        false => spot.at(px.round(), py.round()),
                    };
                    assert!((bx - x).abs() < 0.51 && (by - y).abs() < 0.51, "{hit:?}");
                }
                let places = |h: &Hit| (h.action, [h.x, h.y, h.w, h.h]);
                layouts.push((k, hits.iter().map(places).collect::<Vec<_>>()));
            }
            // The page tells the scale of each.
            let shown = a.prefs.display.known.windows.clone();
            for (k, id) in ids.iter().enumerate() {
                let want = scales[(k + turn) % 3];
                assert!((shown[id].dense - want).abs() < 1e-3, "{shown:?}");
            }
        }
        for (k, layout) in &layouts[3..] {
            // Words have whole pixels, so a button may be a little wider.
            let first = &layouts[*k].1;
            assert_eq!(layout.len(), first.len(), "window {k}");
            for (a, b) in layout.iter().zip(first) {
                let near = a.1.iter().zip(b.1).all(|(x, y)| (x - y).abs() < 6.);
                assert!(a.0 == b.0 && near, "window {k}: {a:?} {b:?}");
            }
        }
        // One that closes is forgotten.
        press(&mut a, 2, "Ctrl+Alt+Shift+0")?;
        a.windows_settle();
        a.window_drawn(ids[0], (0, 2., 1.));
        assert_eq!(a.prefs.display.known.windows.len(), 2);
    }
    Ok(())
}
