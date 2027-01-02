// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages of the sampler and the pad mixer, by keys and by pointer.
use super::*;
use crate::{audio::instruments::pad_place, bridge::Hit};
use std::f64::consts::TAU;

fn patch(a: &Studio) -> &Patch {
    let t = &a.now.session.tracks[a.now.track];
    t.lane.sequence.as_ref().unwrap().patch.as_ref().unwrap()
}
fn studio(kind: Kind) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_tool(0, 1)?;
    while a.now.session.tracks[a.now.track]
        .sequence()?
        .patch
        .is_none_or(|p| p.kind != kind)
    {
        a.inst_next(1)?;
    }
    a.midi.roll.audition = false;
    a.open_instrument()?;
    Ok(a)
}
fn open(a: &mut Studio, page: Page) {
    let all = Page::all(patch(a).kind);
    a.midi.inst.page = all.iter().position(|p| *p == page).unwrap();
}
fn finish(a: &mut Studio) -> Result<()> {
    while a.midi.inst.loading() {
        a.inst_tick()?;
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
fn control(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let tools = a.midi_tools();
    let i = tools.iter().position(|t| t.label == label);
    a.midi_tool(i.unwrap_or_else(|| panic!("no {label}")), d)
}
fn value(a: &Studio, label: &str) -> String {
    let tools = a.midi_tools();
    let t = tools.into_iter().find(|t| t.label == label);
    t.unwrap_or_else(|| panic!("no {label}")).value
}
fn file(dir: &Path, name: &str, frames: &[f32]) -> Result<PathBuf> {
    let path = dir.join(name);
    std::fs::copy(&bank::keep(frames)?.path, &path)?;
    Ok(path)
}
fn tone(key: f64, frames: usize) -> Vec<f32> {
    let f = analysis::hertz(key);
    let at = |i: usize| (TAU * f * i as f64 / RATE as f64).sin() as f32 * 0.4;
    (0..frames).flat_map(|i| [at(i); 2]).collect()
}
/// Hits at every half second, two seconds in all.
fn loop_of_hits() -> Vec<f32> {
    let mut n = crate::audio::instruments::dsp::Noise::new(3);
    (0..96_000)
        .flat_map(|i| [n.white() * 0.6 * (-((i % 24_000) as f32) / 1_500.).exp(); 2])
        .collect()
}
/// A picture of this part, a hundred wide for each octave or tenth.
fn place(a: &mut Studio, part: Part, x: f32, y: f32, w: f32, h: f32) {
    let action = Action::Sampler(part);
    a.hits.push(Hit { action, x, y, w, h });
}

#[test]
fn samples_that_are_dropped_together_are_laid_out_by_what_is_heard() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    let files = [(50.1, "one.wav"), (57., "two.wav"), (62.8, "three.wav")]
        .map(|(key, name)| file(dir.path(), name, &tone(key, 24_000)));
    let undo = a.undo.len();
    for f in files {
        a.offer(&f?)?;
    }
    finish(&mut a)?;
    assert_eq!(a.undo.len(), undo + 1, "one drop is one step");
    let mut zones: Vec<_> = patch(&a).zones.iter().map(|z| (z.root, z.cents)).collect();
    zones.sort_unstable();
    let roots: Vec<u8> = zones.iter().map(|z| z.0).collect();
    assert_eq!(roots, [50, 57, 63]);
    for ((_, cents), want) in zones.iter().zip([-10, 0, 20]) {
        assert!((cents - want).abs() <= 2, "{cents} is not {want}");
    }
    // Every key plays the nearest one.
    let z = &patch(&a).zones;
    assert!((0..128).all(|k| z.iter().filter(|z| z.holds(k, 64)).count() == 1));
    assert!(a.status.contains("Pitch found in 3"), "{}", a.status);
    a.action(Undo)?;
    assert!(patch(&a).zones.is_empty());
    // One alone says what it is, and how sure that is.
    a.offer(&file(dir.path(), "bell.wav", &tone(69., 24_000))?)?;
    finish(&mut a)?;
    assert!(a.status.contains("Pitch A4"), "{}", a.status);
    assert_eq!((patch(&a).zones[0].low, patch(&a).zones[0].high), (0, 127));
    // Names count more than what is heard, but for the cents.
    a.action(Undo)?;
    a.offer(&file(dir.path(), "bell C3.wav", &tone(60.2, 24_000))?)?;
    finish(&mut a)?;
    let z = &patch(&a).zones[0];
    assert!(
        z.root == 48 && (z.cents + 20).abs() <= 2,
        "{} {}",
        z.root,
        z.cents
    );
    // Files for pads fill one after the other.
    let mut a = studio(Kind::Drums)?;
    for name in ["one.wav", "two.wav", "three.wav"] {
        a.offer(&dir.path().join(name))?;
    }
    finish(&mut a)?;
    let names: Vec<_> = (0..3).map(|i| patch(&a).pad_name(i).unwrap()).collect();
    assert_eq!(names, ["one", "two", "three"]);
    Ok(())
}

#[test]
fn the_zone_map_moves_and_stretches_by_keys_and_by_pointer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    for key in [48., 60.] {
        let name = format!("{key}.wav");
        a.offer(&file(dir.path(), &name, &tone(key, 24_000))?)?;
    }
    finish(&mut a)?;
    open(&mut a, Page::Map);
    a.inst_pick(0);
    let z = |a: &Studio, i: usize| patch(a).zones[i].clone();
    let first = z(&a, 0);
    assert_eq!((first.low, first.high, first.root), (0, 54, 48));
    let undo = a.undo.len();
    for k in [
        Key::Edge(Side::Low, 24),
        Key::Edge(Side::High, -4),
        Key::Shift(3),
        Key::Edge(Side::Loud, -27),
        Key::Lift(-10),
        Key::Lift(5),
        Key::Edge(Side::Soft, 9),
    ] {
        a.more_key(k)?;
    }
    let now = z(&a, 0);
    assert_eq!((now.low, now.high, now.root), (27, 53, 51));
    assert_eq!((now.soft, now.loud), (15, 105));
    assert_eq!(a.undo.len(), undo + 1, "moves in a row are one step");
    a.more_key(Key::Root(-2))?;
    assert_eq!(z(&a, 0).root, 49);
    // The pointer: a map of ten units for each key, and one for each velocity.
    a.hits.clear();
    place(&mut a, Part::Map, 0., 0., 1_280., 127.);
    place(&mut a, Part::Zone(1), 550., 0., 730., 127.);
    place(&mut a, Part::Edge(1, Side::Low), 545., 10., 10., 100.);
    place(&mut a, Part::Edge(1, Side::Loud), 700., 0., 100., 8.);
    let was = z(&a, 1);
    assert_eq!((was.low, was.high), (55, 127));
    let undo = a.undo.len();
    a.press(551., 50.)?;
    a.motion(605., 50.);
    assert_eq!(a.inst().unwrap().patch.zones[1].low, 60, "seen at once");
    assert_eq!(z(&a, 1).low, 55, "but the project waits");
    a.release()?;
    assert_eq!((z(&a, 1).low, a.undo.len()), (60, undo + 1));
    a.press(750., 2.)?;
    a.motion(750., 30.);
    a.release()?;
    assert_eq!(z(&a, 1).loud, 99);
    a.press(900., 60.)?;
    a.motion(700., 80.);
    a.release()?;
    // At the upper end it can only move down, and it keeps its size.
    let now = z(&a, 1);
    assert_eq!((now.low, now.high, now.root), (40, 107, 40));
    assert_eq!((now.soft, now.loud), (1, 99));
    a.action(Undo)?;
    assert_eq!(z(&a, 1).low, 60);
    a.more_key(Key::Fill)?;
    assert_eq!((z(&a, 0).low, z(&a, 0).high, z(&a, 1).low), (0, 56, 57));
    a.more_key(Key::Copy)?;
    assert_eq!((patch(&a).zones.len(), a.midi.inst.zone), (3, 2));
    a.more_key(Key::Remove)?;
    assert_eq!(patch(&a).zones.len(), 2);
    let before = (z(&a, 0), z(&a, 1));
    a.more_key(Key::Tuned)?;
    finish(&mut a)?;
    assert_eq!((z(&a, 0), z(&a, 1)), before, "nothing moves unasked");
    a.more_key(Key::Tuned)?;
    assert_eq!((z(&a, 0).root, z(&a, 1).root, z(&a, 0).high), (48, 60, 54));
    // Its keys work while the map is on show, and nowhere else.
    use super::super::super::keymap::Chord;
    a.refresh_tools(740.);
    let press = |a: &mut Studio, k: &str| a.key(Chord::parse(k).unwrap(), false);
    press(&mut a, "Ctrl+Right")?;
    press(&mut a, "Shift+Up")?;
    press(&mut a, "Page Up")?;
    assert_eq!(a.midi.inst.zone, 0);
    open(&mut a, Page::Zones);
    a.refresh_tools(740.);
    let before = patch(&a).clone();
    press(&mut a, "Ctrl+Right")?;
    assert_eq!(patch(&a), &before);
    Ok(())
}

#[test]
fn the_waveform_takes_markers_from_keys_and_from_the_pointer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    // One period is 480 frames, so that crossings are easy to count.
    let x: Vec<f32> = (0..48_000)
        .flat_map(|i| [((i as f64 + 0.5) * TAU / 480.).sin() as f32 * 0.4; 2])
        .collect();
    a.offer(&file(dir.path(), "a.wav", &x)?)?;
    finish(&mut a)?;
    open(&mut a, Page::Wave);
    a.more_tick();
    let z = |a: &Studio| patch(a).zones[0].clone();
    assert!(a.inst().unwrap().sight.columns.iter().any(|c| c.1 > 0.3));
    let go = |a: &mut Studio, n: i32| -> Result<()> { a.more_key(Key::Go(n)) };
    go(&mut a, 10)?;
    a.more_key(Key::Put(Mark::Start))?;
    assert_eq!(z(&a).start, 4_800);
    go(&mut a, 71)?;
    a.more_key(Key::Put(Mark::End))?;
    assert_eq!(z(&a).end % 480, 0, "{}", z(&a).end);
    go(&mut a, -21)?;
    a.more_key(Key::Put(Mark::LoopStart))?;
    let (from, to) = z(&a).repeat.unwrap();
    assert!(from % 480 == 0 && to == z(&a).end);
    a.more_key(Key::Put(Mark::Fade))?;
    a.more_key(Key::Pick(-1))?;
    assert_eq!(a.midi.inst.more.mark, Mark::LoopEnd);
    a.more_key(Key::CarryStep(-7))?;
    assert_eq!(z(&a).repeat.unwrap().1, to - 7);
    a.more_key(Key::Turns)?;
    assert!(z(&a).bounce && z(&a).valid());
    a.more_key(Key::Turns)?;
    assert_eq!(z(&a).repeat, None);
    // Cuts are kept in order, wherever the next one goes.
    for at in [30_000, 12_000, 20_000] {
        a.midi.inst.more.cursor = at;
        a.more_key(Key::Slice)?;
    }
    let marks = z(&a).marks;
    assert!(marks.len() == 3 && marks.windows(2).all(|w| w[0] < w[1]));
    assert!(marks.iter().all(|m| m % 480 == 0));
    assert_eq!(a.midi.inst.more.mark, Mark::Slice(1));
    a.more_key(Key::Unslice)?;
    assert_eq!(z(&a).marks, [marks[0], marks[2]]);
    // Zooming keeps the cursor in view.
    for _ in 0..6 {
        a.more_key(Key::Zoom(1))?;
    }
    let (from, len) = a.inst().unwrap().sight.view;
    assert!(len < 5_000 && (from..from + len).contains(&a.midi.inst.more.cursor));
    a.more_tick();
    // The pointer, over a picture that is as wide as a hundred frames each.
    a.more_key(Key::Fit)?;
    a.more_key(Key::Snap)?;
    a.hits.clear();
    place(&mut a, Part::Wave, 0., 0., 480., 100.);
    place(&mut a, Part::Mark(Mark::Start), 46., 0., 4., 100.);
    place(&mut a, Part::Mark(Mark::Slice(0)), 119., 0., 4., 100.);
    a.press(48., 50.)?;
    a.motion(60., 50.);
    a.release()?;
    assert_eq!(z(&a).start, 6_000);
    a.secondary(120., 50.)?;
    assert_eq!(z(&a).marks, [marks[2]]);
    a.press(300., 50.)?;
    a.release()?;
    assert_eq!(a.midi.inst.more.cursor, 30_000);
    assert!(a.more_wheel(300., 50., 0., 2.));
    let (from, len) = a.inst().unwrap().sight.view;
    assert!(len < 48_000 && from > 0);
    // Marks never pass each other or leave the sample.
    for k in [Key::Carry(-500), Key::Carry(500)] {
        for _ in 0..12 {
            a.more_key(k)?;
            a.more_key(Key::Pick(1))?;
            assert!(z(&a).valid());
        }
    }
    Ok(())
}

/// The row of modulators lies under these pages. Both have all of their keys.
#[test]
fn pictures_and_their_modulators_are_used_by_keys_together() -> Result<()> {
    use crate::{audio::modulation::Kind as Mover, studio::keymap::Chord};
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    a.offer(&file(dir.path(), "a.wav", &tone(57., 48_000))?)?;
    finish(&mut a)?;
    let press = |a: &mut Studio, key: &str| -> Result<()> {
        a.key(Chord::parse(key).unwrap(), false)?;
        a.refresh_tools(740.);
        a.tick()
    };
    for page in [Page::Map, Page::Wave] {
        open(&mut a, page);
        a.refresh_tools(740.);
        a.tick()?;
        assert!(a.sway_strip() && a.more_shown() == Some(page));
        press(&mut a, "Shift+U")?;
        press(&mut a, "Shift+U")?;
        press(&mut a, "D")?;
        let row = a.sway_chips();
        let ids: Vec<_> = row.iter().map(|c| c.id).collect();
        assert_eq!(a.sway_name(), Kind::Sampler.name());
        let n = ids.len();
        assert!(row[n - 1].chosen && !row[n - 1].title.contains("LFO"));
        press(&mut a, "[")?;
        assert!(a.sway_chips()[n - 2].chosen);
        press(&mut a, "]")?;
        assert!(a.sway_chips()[n - 1].chosen);
        press(&mut a, "Shift+]")?;
        assert_ne!(a.sway_name(), Kind::Sampler.name());
        press(&mut a, "Shift+[")?;
        press(&mut a, "Alt+Shift+U")?;
        assert_eq!(a.sway_chips().len(), n - 1);
    }
    // The loop has the same letters as the zone itself, with Shift.
    let z = |a: &Studio| patch(a).zones[0].clone();
    a.midi.inst.more.snap = false;
    for (key, at) in [
        ("Shift+S", 12_000),
        ("Shift+E", 40_000),
        ("S", 3_000),
        ("E", 44_000),
    ] {
        a.midi.inst.more.cursor = at;
        press(&mut a, key)?;
    }
    let z = z(&a);
    assert_eq!((z.start, z.end), (3_000, 44_000));
    assert_eq!(z.repeat, Some((12_000, 40_000)));
    // Assigned from here to where the playhead is, by keys alone.
    a.sway_add(Mover::Drawn)?;
    press(&mut a, "U")?;
    assert!(a.sway.assign);
    press(&mut a, "Esc")?;
    assert!(!a.sway.assign && a.more_shown() == Some(Page::Wave));
    Ok(())
}

#[test]
fn a_loop_is_cut_laid_on_keys_and_written_as_notes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    a.offer(&file(dir.path(), "beat.wav", &loop_of_hits())?)?;
    finish(&mut a)?;
    open(&mut a, Page::Slices);
    // Its beats were heard when it was loaded: four in two seconds.
    assert_eq!(patch(&a).zones[0].beats, 4., "{}", value(&a, "Beats"));
    assert_eq!(value(&a, "Find tempo"), "120.0");
    control(&mut a, "Find slices", 1)?;
    assert_eq!(value(&a, "Find slices"), "3 cuts");
    control(&mut a, "Clear slices", 1)?;
    control(&mut a, "Cut at", 1)?;
    control(&mut a, "Slice length", -1)?;
    assert_eq!(value(&a, "Slice length"), "1/8");
    control(&mut a, "Find slices", 1)?;
    assert_eq!(patch(&a).zones[0].marks.len(), 7);
    let undo = a.undo.len();
    control(&mut a, "Lay on keys", 1)?;
    assert_eq!((patch(&a).zones.len(), a.undo.len()), (8, undo + 1));
    let zones = &patch(&a).zones;
    assert!(zones.iter().enumerate().all(|(i, z)| z.low == 36 + i as u8));
    assert_eq!(a.now.session.tracks[a.now.track].bank.len(), 1);
    // Every slice can be changed on its own, or all of them at once.
    control(&mut a, "Each key", -1)?;
    assert_eq!(value(&a, "Each key"), "Loop slice");
    let zones = &patch(&a).zones;
    assert!(zones.iter().all(|z| z.repeat == Some((z.start, z.end))));
    control(&mut a, "Each key", -1)?;
    assert!(patch(&a).zones.iter().all(|z| z.end == 96_000));
    control(&mut a, "Each key", -1)?;
    control(&mut a, "Each key", -1)?;
    control(&mut a, "Write notes", 1)?;
    let seq = a.now.session.tracks[a.now.track].sequence()?;
    let notes: Vec<_> = seq.notes.iter().map(|n| (n.tick, n.key)).collect();
    let want: Vec<_> = (0..8).map(|i| (i * 240, 36 + i as u8)).collect();
    assert_eq!(notes, want);
    // Together they are the loop again.
    let t = &a.now.session.tracks[a.now.track];
    let x = t.excerpt_frames(0, 90_000)?;
    let y: Vec<f32> = loop_of_hits().into_iter().step_by(2).collect();
    let gain = 10f32.powf(patch(&a).get("play.level").unwrap() / 20.);
    let level = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
    for hit in 0..4 {
        let part = hit * 24_000 + 100..hit * 24_000 + 2_000;
        let (a, b) = (level(&x[part.clone()]), level(&y[part]) * gain);
        assert!((a / b - 1.).abs() < 0.1, "hit {hit}: {a} against {b}");
    }
    Ok(())
}

#[test]
fn one_zone_is_set_up_with_undo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    let held: Vec<f32> = tone(57.3, 96_000).iter().map(|x| x * 0.5).collect();
    a.offer(&file(dir.path(), "held.wav", &held)?)?;
    finish(&mut a)?;
    open(&mut a, Page::Setup);
    let z = |a: &Studio| patch(a).zones[0].clone();
    a.zone_change(0, "", |z| {
        (z.root, z.cents) = (20, 0);
        Ok(())
    })?;
    let (before, undo) = (z(&a), a.undo.len());
    control(&mut a, "Find pitch", 1)?;
    finish(&mut a)?;
    assert!(a.status.contains("% sure"), "{}", a.status);
    let offer = value(&a, "Find pitch");
    assert!(offer.starts_with("Set A3 -"), "{offer}");
    control(&mut a, "Find pitch", -1)?;
    assert_eq!(value(&a, "Find pitch"), "G#0", "forgotten");
    control(&mut a, "Find pitch", 1)?;
    finish(&mut a)?;
    assert_eq!((z(&a), a.undo.len()), (before, undo), "it only offers");
    control(&mut a, "Find pitch", 1)?;
    assert_eq!((z(&a).root, (z(&a).cents + 30).abs() <= 2), (57, true));
    assert_eq!(
        (value(&a, "Find pitch"), a.undo.len()),
        ("A3".into(), undo + 1)
    );
    a.action(Undo)?;
    assert_eq!(z(&a).root, 20);
    a.action(Redo)?;
    control(&mut a, "Normalize", 1)?;
    assert!((z(&a).gain - 13.9).abs() < 0.11, "{}", z(&a).gain);
    control(&mut a, "Find loop", 1)?;
    assert!(z(&a).repeat.is_some_and(|(a, b)| b - a > 2_400));
    for (label, d) in [
        ("Plays as", 1i32),
        ("Backwards", 1),
        ("Loop after key", 1),
        ("Starts", 1),
        ("Low keys", 3),
        ("High keys", 2),
        ("Soft", 1),
        ("Loud", 2),
        ("Chance", 2),
        ("Group", 1),
        ("Cut off by", -1),
        ("Own envelope", 1),
        ("Attack", 2),
        ("Hold", 3),
        ("Decay", -1),
        ("Sustain", -4),
        ("Release", 1),
    ] {
        for _ in 0..d.unsigned_abs() {
            control(&mut a, label, d.signum())?;
        }
        assert!(z(&a).valid(), "{label}");
    }
    let now = z(&a);
    assert!(now.way == Way::Cycle && now.turned && now.leave && now.late);
    assert_eq!((now.fades, now.chance), ([3, 2, 4, 8], Some((0.5, 1.))));
    assert_eq!((now.choke, now.choked_by), (1, UNCHOKED));
    let own = now.own.unwrap();
    assert_eq!((own.attack, own.hold, own.sustain), (2., 3., 80.));
    assert_eq!(value(&a, "Chance"), "2 of 2");
    Ok(())
}

#[test]
fn files_with_several_samples_come_and_go() -> Result<()> {
    let dir = tempfile::tempdir()?;
    file(dir.path(), "low.wav", &tone(48., 9_600))?;
    file(dir.path(), "high.wav", &tone(72., 9_600))?;
    let sfz = dir.path().join("Two tones.sfz");
    std::fs::write(
        &sfz,
        "<region>sample=low.wav hikey=59 pitch_keycenter=48\n\
         <region>sample=high.wav lokey=60 pitch_keycenter=72 lfo01_freq=3 fileg_depth=9",
    )?;
    let mut a = studio(Kind::Sampler)?;
    let undo = a.undo.len();
    a.offer(&sfz)?;
    finish(&mut a)?;
    let p = patch(&a);
    assert_eq!((p.name.as_str(), p.zones.len()), ("Two tones", 2));
    assert_eq!((a.undo.len(), a.midi.inst.zone), (undo + 1, 0));
    assert!(a.status.contains("2 dropped"), "{}", a.status);
    // Our own file holds the samples as well.
    let out = dir.path().join("out");
    a.sampler_save_in(out.clone())?;
    finish(&mut a)?;
    a.sampler_save_in(out.clone())?;
    finish(&mut a)?;
    let want = patch(&a).clone();
    std::fs::remove_file(dir.path().join("low.wav"))?;
    let mut b = studio(Kind::Sampler)?;
    b.offer(&out.join("Two tones 2.tcsampler"))?;
    finish(&mut b)?;
    assert_eq!(patch(&b), &want);
    // Without a sampler on show it comes on a track of its own.
    let mut c = Studio::new(None)?;
    let count = c.now.session.tracks.len();
    c.offer(&out.join("Two tones.tcsampler"))?;
    finish(&mut c)?;
    assert_eq!(c.now.session.tracks.len(), count + 1);
    assert_eq!(patch(&c), &want);
    // What cannot be read says so, and leaves everything as it was.
    let bad = dir.path().join("bad.sf2");
    std::fs::write(&bad, b"RIFF....sfbk")?;
    b.offer(&bad)?;
    assert!(finish(&mut b).is_err() && !b.midi.inst.loading());
    assert_eq!(patch(&b), &want);
    open(&mut b, Page::Presets);
    assert!(control(&mut b, "Program", 1).is_err());
    Ok(())
}

#[test]
fn the_pad_mixer_sets_levels_places_mutes_and_solos() -> Result<()> {
    let mut a = studio(Kind::Drums)?;
    open(&mut a, Page::Mixer);
    let at = |a: &Studio, pad: usize, k: usize| patch(a).at(pad_place(pad, k));
    control(&mut a, "Strip", 1)?;
    assert_eq!((a.midi.inst.pad, value(&a, "Strip")), (1, "Pad 2".into()));
    let level = at(&a, 1, 7);
    control(&mut a, "Gain", 1)?;
    control(&mut a, "Mute", 1)?;
    control(&mut a, "Solo", 1)?;
    control(&mut a, "Accent", 1)?;
    control(&mut a, "Pan", -1)?;
    assert_eq!(at(&a, 1, 7), level + 1.);
    assert_eq!((at(&a, 1, MUTE), at(&a, 1, SOLO)), (1., 1.));
    a.hits.clear();
    place(&mut a, Part::Strip(4, Fader::Level), 0., 0., 20., 100.);
    place(&mut a, Part::Strip(4, Fader::Pan), 0., 100., 20., 10.);
    place(&mut a, Part::Strip(4, Fader::Mute), 0., 110., 20., 10.);
    let undo = a.undo.len();
    let was = at(&a, 4, 7);
    a.press(10., 50.)?;
    a.motion(10., 40.);
    a.motion(10., 70.);
    a.release()?;
    assert!(at(&a, 4, 7) < was - 10. && a.undo.len() == undo + 1);
    a.press(10., 105.)?;
    a.motion(15., 105.);
    a.release()?;
    assert!(at(&a, 4, 8) > 10.);
    a.press(10., 115.)?;
    a.release()?;
    assert_eq!((at(&a, 4, MUTE), a.midi.inst.pad), (1., 4));
    a.secondary(10., 50.)?;
    a.secondary(10., 105.)?;
    assert_eq!((at(&a, 4, 7), at(&a, 4, 8)), (0., 0.));
    Ok(())
}

/// While a modulator is being assigned, the strips take it by a drag, and are
/// themselves again afterwards.
#[test]
fn strips_of_pads_take_modulators() -> Result<()> {
    use crate::audio::{automation::Param, modulation::Kind as Mover};
    let mut a = studio(Kind::Drums)?;
    open(&mut a, Page::Mixer);
    a.refresh_tools(740.);
    a.tick()?;
    a.sway_add(Mover::Adsr)?;
    place(&mut a, Part::Strip(0, Fader::Level), 0., 0., 50., 100.);
    place(&mut a, Part::Strip(0, Fader::Pan), 60., 0., 50., 10.);
    let level = pad_place(0, 7);
    let before = patch(&a).at(level);
    a.sway.assign = true;
    for (x, id) in [(20., "pad01.gain"), (80., "pad01.pan")] {
        a.press(x, 5.)?;
        a.motion(x + 31., 5.);
        a.release()?;
        let m = a.sway_chosen().context("none")?;
        let r = m.routes.last().context("no route")?;
        let to = Param::Patch {
            kind: Kind::Drums,
            id: id.into(),
        };
        assert_eq!((&r.to, r.amount), (&to, 0.2));
    }
    assert_eq!(patch(&a).at(level), before);
    let mark = a.sway_mark(Action::Sampler(Part::Strip(0, Fader::Level)));
    assert_eq!(mark.context("no mark")?.ways.len(), 1);
    a.sway.assign = false;
    a.press(20., 50.)?;
    a.motion(20., 60.);
    a.release()?;
    assert!(patch(&a).at(level) < before);
    Ok(())
}

#[test]
fn pads_step_through_engines_and_drum_voices() -> Result<()> {
    let mut a = studio(Kind::Drums)?;
    open(&mut a, Page::Pads);
    a.midi.inst.pad = 20;
    let mut seen = vec![];
    for _ in 0..pad_sounds() {
        control(&mut a, "Sound", 1)?;
        let name = value(&a, "Sound");
        let p = patch(&a);
        assert_eq!(p.pad_name(20).unwrap_or("Empty".into()), name);
        for t in a.midi_tools() {
            assert!(t.label.chars().count() <= 16 && t.value.chars().count() <= 15);
        }
        // Every knob that has a name turns, and those without say so.
        if p.pad_model(20) > 0 {
            for (i, knob) in p.pad_knobs(20).into_iter().enumerate() {
                let before = patch(&a).at(pad_place(20, PAD_KNOBS[i]));
                let done = a
                    .midi_tool(14 + i, -1)
                    .and_then(|_| a.midi_tool(14 + i, -1));
                assert_eq!(done.is_err(), knob == "-", "{name} {knob}");
                let after = patch(&a).at(pad_place(20, PAD_KNOBS[i]));
                assert!(
                    knob == "-" || before == 0. || after < before,
                    "{name} {knob}"
                );
            }
            control(&mut a, "Gain", -1)?;
            assert!(patch(&a).at(pad_place(20, 7)) < 0.);
            control(&mut a, "Gain", 1)?;
        }
        seen.push(name);
    }
    assert_eq!(seen.last().unwrap(), "Empty");
    assert!(seen.contains(&"Bridge kick".into()) && seen.contains(&"Classic".into()));
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), pad_sounds());
    // The instrument for one drum brings the usual knobs as well.
    let mut a = studio(Kind::Drum)?;
    let first = patch(&a).clone();
    control(&mut a, "Sound", 1)?;
    assert_eq!(patch(&a).alone(), first.alone() + 1);
    let model = &percussion::MODELS[patch(&a).alone()];
    assert_eq!(patch(&a).get("hit.decay"), Some(model.decay));
    assert_eq!(patch(&a).get("knob.c"), Some(model.knobs[2].1));
    a.more_tick();
    assert!(a.inst().unwrap().sight.hit.iter().any(|x| *x > 0.3));
    Ok(())
}

#[test]
fn one_control_steps_through_all_drums_and_a_curve_finds_its_setting() -> Result<()> {
    use crate::audio::instruments::{LATER, LATEST, MODEL};
    let names = percussion::NAMES;
    let mut a = studio(Kind::Drum)?;
    let all = names.len() - 1;
    let place = |a: &Studio| {
        a.midi_tools()
            .iter()
            .position(|t| t.label == "Sound")
            .unwrap()
    };
    for back in [false, true] {
        for _ in 0..all {
            control(&mut a, "Sound", if back { -1 } else { 1 })?;
            let m = patch(&a).alone();
            assert_eq!(value(&a, "Sound"), names[m]);
            assert!(a.status.ends_with(names[m]), "{}", a.status);
            assert!(!a.midi_tools().iter().any(|t| ["Further sound", "Latest sound"].contains(&&*t.label)));
            for t in a.midi_tools() {
                assert!(t.label.chars().count() <= 16 && t.value.chars().count() <= 18);
            }
            let id = if m < percussion::EARLY {
                "hit.model"
            } else if m < percussion::heavy::FIRST {
                "hit.later"
            } else {
                "hit.latest"
            };
            let Some(Param::Patch { id: found, .. }) = a.inst_target(place(&a)) else {
                panic!("no setting for {}", names[m]);
            };
            assert_eq!(found, id);
        }
        assert_eq!(patch(&a).alone(), 1);
    }
    // The same on a pad, whose sound is one control as well.
    let mut a = studio(Kind::Drums)?;
    open(&mut a, Page::Pads);
    for (m, k) in [(5, MODEL), (40, LATER), (names.len() - 1, LATEST)] {
        a.patch_edit("", |p, _| {
            p.dress(0, m);
            p.pad_mut(0).name.clear();
            Ok(())
        })?;
        assert_eq!(value(&a, "Sound"), names[m]);
        let Some(Param::Patch { kind, id }) = a.inst_target(place(&a)) else {
            panic!("no setting");
        };
        assert_eq!(id, kind.layout().id(pad_place(0, k)));
    }
    Ok(())
}

#[test]
fn every_factory_drum_can_be_loaded_from_its_page() -> Result<()> {
    let mut a = studio(Kind::Drum)?;
    open(&mut a, Page::Presets);
    let all = factory(Kind::Drum);
    assert_eq!(all.len(), 25);
    let mut seen = vec![];
    for shown in ["1 to 16", "17 to 25"] {
        assert_eq!(value(&a, "Sounds"), shown);
        for t in a.midi_tools() {
            let Some(f) = all.iter().find(|f| f.name == t.label) else {
                continue;
            };
            control(&mut a, &t.label, 1)?;
            assert_eq!(patch(&a), f);
            seen.push(t.label);
            open(&mut a, Page::Presets);
        }
        control(&mut a, "Sounds", 1)?;
    }
    assert!(seen.iter().eq(all.iter().map(|f| f.name.as_str())));
    // It comes round, goes back too, and leaves what lies behind it in place.
    assert_eq!(value(&a, "Sounds"), "1 to 16");
    control(&mut a, "Sounds", -1)?;
    assert_eq!(value(&a, "Sounds"), "17 to 25");
    control(&mut a, "Slot", 1)?;
    assert_eq!(value(&a, "Slot"), "2");
    Ok(())
}

#[test]
fn an_audio_clip_becomes_a_sampler_with_a_key_for_each_slice() -> Result<()> {
    let mut a = Studio::new(None)?;
    let hits = loop_of_hits();
    let t = session::create("Beat".into(), |w| {
        hits.iter().try_for_each(|x| Ok(w.write_sample(*x)?))
    })?;
    a.add_track(t)?;
    let count = a.now.session.tracks.len();
    a.action(Action::Tab(crate::bridge::Tab::Notes))?;
    for _ in 0..5_000 {
        a.tick()?;
        if a.wave.listened() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    a.slice_to_sampler(super::super::super::clip::Slices::Onsets)?;
    for _ in 0..5_000 {
        a.tick()?;
        if a.now.session.tracks.len() > count {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(a.now.session.tracks.len(), count + 1);
    let p = patch(&a);
    assert_eq!((p.kind, p.zones.len()), (Kind::Sampler, 4));
    assert_eq!(a.now.session.tracks[a.now.track].sequence()?.notes.len(), 4);
    assert!(a.now.session.tracks[a.now.track - 1].lane.mute);
    Ok(())
}

#[test]
fn note_effects_and_pads_are_deactivated_on_their_pages() -> Result<()> {
    use crate::audio::instruments::{Kind as Player, Patch};
    use session::notefx::Kind as Effect;
    use shell_tests::{keys, render, see};
    let mut a = Studio::new(None)?;
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![session::Note {
        tick: 0,
        key: 40,
        len: 200,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let mut kit = Patch::new(Player::Drums);
    kit.dress(4, 3);
    seq.play_with(kit);
    let t = session::sequence::instrument_track("Kit".into(), seq, 0, vec![])?;
    a.now.session.tracks = vec![t];
    a.now.track = 0;
    see(&mut a);
    a.action(Tab(Tab::Tools(3)))?;
    a.midi_effects_for_test([Effect::Echo])?;
    let (mix, lane) = (
        render(&a.now.session)?,
        a.now.session.phrased()?.tracks[0].lane.clone(),
    );
    assert!(mix.iter().any(|x| *x != 0.));
    a.midi.fx.page = Some(super::super::notefx::Page::Devices);
    a.refresh_tools(740.);
    keys(&mut a, "Alt+Shift+J")?;
    let fx = |a: &Studio| a.now.session.tracks[0].lane.sequence.as_ref().unwrap().fx.0[0].off;
    assert!(fx(&a), "{}", a.status);
    assert!(render(&a.now.session)? != mix);
    keys(&mut a, "Alt+Shift+J")?;
    assert!(!fx(&a) && a.now.session.tracks[0].lane == lane);
    assert!(render(&a.now.session)? == mix);
    // A pad of the kit, which has nothing but a voice of its own.
    a.midi.fx.page = None;
    a.midi.inst.open = true;
    open(&mut a, Page::Pads);
    a.midi.inst.pad = 4;
    a.refresh_tools(740.);
    keys(&mut a, "Alt+Shift+J")?;
    let patch = |a: &Studio| {
        let q = a.now.session.tracks[0].lane.sequence.clone().unwrap();
        *q.patch.unwrap()
    };
    assert!(patch(&a).pad_off(4), "{}", a.status);
    see(&mut a);
    assert!(render(&a.now.session)? != mix);
    keys(&mut a, "Alt+Shift+J")?;
    assert!(a.now.session.tracks[0].lane == lane);
    assert!(render(&a.now.session)? == mix);
    Ok(())
}

#[test]
fn ctrl_and_a_click_choose_zones_together() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    for (i, key) in [48., 60., 72.].into_iter().enumerate() {
        a.offer(&file(dir.path(), &format!("{i}.wav"), &tone(key, 24_000))?)?;
        finish(&mut a)?;
    }
    open(&mut a, Page::Map);
    a.modifiers(false, true, false);
    for zone in [0, 2] {
        place(&mut a, Part::Zone(zone), 0., 0., 100., 100.);
        a.press(50., 50.)?;
        a.release()?;
    }
    a.modifiers(false, false, false);
    assert_eq!(a.zones_chosen(), [0, 2]);
    // Without it a click on another zone means that one alone.
    place(&mut a, Part::Zone(1), 0., 0., 100., 100.);
    a.press(50., 50.)?;
    a.release()?;
    assert!(a.zones_chosen().is_empty() && a.midi.inst.zone == 1);
    Ok(())
}
#[test]
fn several_zones_are_tuned_and_grouped_together() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    for (i, key) in [50.2, 61.9, 70.].into_iter().enumerate() {
        a.offer(&file(dir.path(), &format!("{i}.wav"), &tone(key, 24_000))?)?;
        finish(&mut a)?;
    }
    let roots = |a: &Studio| -> Vec<(u8, i16)> {
        let zones = patch(a).zones.iter();
        zones.map(|z| (z.root, z.cents)).collect()
    };
    a.patch_edit("", |p, _| {
        p.zones.iter_mut().for_each(|z| (z.root, z.cents) = (10, 0));
        Ok(())
    })?;
    // Two of them by keys: this one, and the one before.
    open(&mut a, Page::Map);
    a.midi.inst.zone = 2;
    a.more_key(Key::Choose)?;
    a.more_key(Key::Next(-1))?;
    a.more_key(Key::Choose)?;
    assert_eq!(a.zones_chosen(), [1, 2]);
    assert_eq!(value(&a, "Zones"), "2 chosen");
    control(&mut a, "Find pitch", 1)?;
    finish(&mut a)?;
    assert_eq!(value(&a, "Find pitch"), "Set 2 of 2");
    assert_eq!(roots(&a), [(10, 0); 3]);
    control(&mut a, "Find pitch", 1)?;
    let now = roots(&a);
    assert_eq!((now[0], now[1].0, now[2]), ((10, 0), 62, (70, 0)));
    assert!((now[1].1 - 10).abs() <= 1, "{now:?}");
    a.action(Undo)?;
    assert_eq!(roots(&a), [(10, 0); 3]);
    // An offer is for the zones as they were heard.
    control(&mut a, "Find pitch", 1)?;
    finish(&mut a)?;
    a.zone_change(1, "", |z| {
        z.start = 2_000;
        Ok(())
    })?;
    assert_eq!(value(&a, "Find pitch"), "");
    control(&mut a, "Shared group", -1)?;
    let groups = |a: &Studio| -> Vec<u8> { patch(a).zones.iter().map(|z| z.group).collect() };
    assert_eq!(groups(&a), [0, 8, 8]);
    control(&mut a, "Zones", 1)?;
    assert_eq!(value(&a, "Zones"), "All 3");
    control(&mut a, "Shared group", 1)?;
    control(&mut a, "Shared group", 1)?;
    assert_eq!(groups(&a), [1, 1, 1]);
    control(&mut a, "Zones", 1)?;
    assert_eq!(value(&a, "Zones"), "This one");
    // Without a zone it had, a choice means nothing any more.
    a.more_key(Key::All)?;
    a.more_key(Key::Remove)?;
    assert!(a.zones_chosen().is_empty());
    // Noise has no pitch to offer.
    let mut noise = crate::audio::instruments::dsp::Noise::new(4);
    let hiss: Vec<f32> = (0..48_000).map(|_| noise.white() * 0.3).collect();
    a.offer(&file(dir.path(), "hiss.wav", &hiss)?)?;
    finish(&mut a)?;
    let before = patch(&a).clone();
    control(&mut a, "Find pitch", 1)?;
    assert!(finish(&mut a).is_err());
    assert_eq!((patch(&a), value(&a, "Find pitch").as_str()), (&before, ""));
    Ok(())
}

#[test]
fn a_line_is_cut_at_its_notes_and_plays_them_as_it_is_told() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    let line: Vec<f32> = [57.2, 64., 60.]
        .iter()
        .flat_map(|k| tone(*k, 18_000))
        .collect();
    a.offer(&file(dir.path(), "line.wav", &line)?)?;
    finish(&mut a)?;
    open(&mut a, Page::Slices);
    let z = |a: &Studio| patch(a).zones[0].clone();
    control(&mut a, "Cut at", -1)?;
    assert_eq!(value(&a, "Cut at"), "Pitch changes");
    let undo = a.undo.len();
    control(&mut a, "Find slices", 1)?;
    finish(&mut a)?;
    let marks = z(&a).marks;
    assert_eq!((marks.len(), a.undo.len()), (2, undo + 1));
    assert!(marks[0].abs_diff(18_000) < 720 && marks[1].abs_diff(36_000) < 720);
    assert_eq!(value(&a, "Find pitches"), "3 of 3");
    for want in ["By key", "By velocity", "By knob", "In turn", "At random"] {
        control(&mut a, "Plays", 1)?;
        assert_eq!(value(&a, "Plays"), want);
    }
    control(&mut a, "In tune", 1)?;
    assert!(z(&a).tuned && z(&a).valid());
    // Other cuts of the same line can be told their pitches as well.
    control(&mut a, "Clear slices", 1)?;
    assert_eq!(value(&a, "Find pitches"), "0 of 1");
    control(&mut a, "Cut at", -1)?;
    a.midi.inst.more.parts = 1;
    control(&mut a, "Find slices", 1)?;
    control(&mut a, "Find pitches", 1)?;
    finish(&mut a)?;
    let tones: Vec<_> = z(&a).tones.iter().map(|t| t.1).collect();
    assert!((tones[0] as i32 - 5_720).abs() <= 3, "{tones:?}");
    assert_eq!(tones[1..], [6_400, 6_000]);
    // What was heard of a zone that has changed since is not used.
    control(&mut a, "Find pitches", 1)?;
    a.zone_change(0, "", |z| {
        z.end -= 100;
        Ok(())
    })?;
    let before = z(&a);
    assert!(finish(&mut a).is_err());
    assert_eq!(z(&a), before);
    Ok(())
}

/// A clip that went to the sampler can be cut again there, at its notes, and
/// play the slice that is asked for.
#[test]
fn a_clip_bounced_to_the_sampler_is_cut_at_its_notes_and_chooses_slices() -> Result<()> {
    use super::super::super::clip::Slices;
    use shell_tests::render;
    let line: Vec<f32> = [57.2, 64., 60.]
        .iter()
        .flat_map(|k| tone(*k, 18_000))
        .collect();
    let mut a = Studio::new(None)?;
    let t = session::create("Line".into(), |w| {
        line.iter().try_for_each(|x| Ok(w.write_sample(*x)?))
    })?;
    a.add_track(t)?;
    let count = a.now.session.tracks.len();
    a.action(Action::Tab(crate::bridge::Tab::Notes))?;
    a.slice_to_sampler(Slices::Grid)?;
    for _ in 0..5_000 {
        a.tick()?;
        if a.now.session.tracks.len() > count {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(a.now.session.tracks.len(), count + 1, "{}", a.status);
    let first = patch(&a).zones[0].clone();
    assert!(patch(&a).zones.len() > 3);
    assert!(first.pick == crate::audio::instruments::Pick::Whole && !first.tuned);
    // One zone over all of it, as it would be without the cuts of the clip.
    a.patch_edit("", |p, _| {
        p.zones.truncate(1);
        let z = &mut p.zones[0];
        (z.start, z.end, z.beats) = (0, 54_000, 0.);
        (z.low, z.high) = (0, 127);
        Ok(())
    })?;
    a.open_instrument()?;
    open(&mut a, Page::Slices);
    control(&mut a, "Cut at", -1)?;
    assert_eq!(value(&a, "Cut at"), "Pitch changes");
    control(&mut a, "Find slices", 1)?;
    finish(&mut a)?;
    assert_eq!(patch(&a).zones[0].marks.len(), 2);
    let whole = render(&a.now.session)?;
    assert!(whole.iter().any(|x| x.abs() > 1e-3));
    let mut seen = vec![whole];
    for want in ["By key", "By velocity", "By knob", "In turn"] {
        control(&mut a, "Plays", 1)?;
        assert_eq!(value(&a, "Plays"), want);
        let now = render(&a.now.session)?;
        assert!(now.iter().any(|x| x.abs() > 1e-3), "{want}");
        seen.push(now);
    }
    // All of it, the slices one after the other, and always the same one.
    assert!(seen[0] != seen[1] && seen[0] != seen[4]);
    control(&mut a, "In tune", 1)?;
    assert!(render(&a.now.session)? != seen[4]);
    // On keys of their own again, each is as much in tune as it was chosen.
    control(&mut a, "Lay on keys", 1)?;
    let zones = &patch(&a).zones;
    assert_eq!(zones.len(), 3);
    assert!(
        (zones[0].cents - first.cents + 20).abs() <= 3,
        "{:?}",
        zones[0]
    );
    a.action(Undo)?;
    assert_eq!(patch(&a).zones.len(), 1);
    Ok(())
}

/// The keyboard teaches a chord on the page of effects, and none of it becomes
/// a step. In the piano roll it writes steps again.
#[test]
fn step_input_waits_while_a_chord_is_learned() -> Result<()> {
    use session::{
        notefx::{Chain, Device, Kind as Effect},
        LiveMidi,
    };
    let mut a = Studio::new(None)?;
    a.midi_effects_for_test([Effect::Chord])?;
    // The key is that of the piano roll. On the page of effects the same one
    // belongs to modulators.
    a.action(Action::Tab(crate::bridge::Tab::Notes))?;
    shell_tests::see(&mut a);
    shell_tests::keys(&mut a, "Shift+D")?;
    assert!(a.stepping(), "{}", a.status);
    a.open_note_effects()?;
    a.choose_notefx(0);
    a.refresh_tools(740.);
    assert!(!a.stepping(), "steps are written in the piano roll alone");
    let notes = |a: &Studio| -> usize {
        let t = &a.now.session.tracks[a.now.track];
        t.sequence().unwrap().notes.len()
    };
    let chord = |a: &Studio| -> Chain {
        let t = &a.now.session.tracks[a.now.track];
        t.lane.sequence.as_ref().unwrap().fx.clone()
    };
    let press = |a: &mut Studio, key: u8, down: bool| {
        let channel = 0;
        a.live_note(match down {
            true => LiveMidi::On {
                channel,
                key,
                velocity: 90,
            },
            false => LiveMidi::Off { channel, key },
        })
    };
    let (before, plain) = (notes(&a), Device::new(Effect::Chord));
    control(&mut a, "Learn chord", 1)?;
    for (key, down) in [(50, true), (55, true), (55, false), (50, false)] {
        press(&mut a, key, down)?;
    }
    assert_eq!(notes(&a), before, "{}", a.status);
    assert!(chord(&a).0[0].values != plain.values);
    // Back in the piano roll they are notes again.
    a.action(Action::Tab(crate::bridge::Tab::Notes))?;
    shell_tests::see(&mut a);
    assert!(a.stepping(), "{}", a.status);
    press(&mut a, 91, true)?;
    press(&mut a, 91, false)?;
    assert_eq!(notes(&a), before + 1, "{}", a.status);
    Ok(())
}

/// Slices get values from the page's controls, from the list and from the
/// waveform, one step each.
#[test]
fn slice_values_are_set_by_keys_and_by_dragging() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    a.offer(&file(dir.path(), "loop.wav", &loop_of_hits())?)?;
    finish(&mut a)?;
    a.zone_change(0, "", |z| {
        z.marks = vec![24_000, 48_000, 72_000];
        Ok(())
    })?;
    open(&mut a, Page::Slices);
    let worth = |a: &Studio, i: usize| patch(a).zones[0].worth(i);
    assert_eq!((value(&a, "Slice"), value(&a, "Value 1")), ("1 of 4".into(), "0%".into()));
    control(&mut a, "Slice", 1)?;
    let undo = a.undo.len();
    for _ in 0..3 {
        control(&mut a, "Value 2", 1)?;
    }
    assert_eq!((worth(&a, 1), a.undo.len()), ([0., 0.15, 0.], undo + 1));
    a.midi.roll.mods.ctrl = true;
    control(&mut a, "Value 2", -1)?;
    a.midi.roll.mods.ctrl = false;
    assert_eq!(value(&a, "Value 2"), "+14%");
    // On the waveform, half the picture up is half of all there is.
    control(&mut a, "On wave", -1)?;
    assert_eq!(value(&a, "On wave"), "Value 3");
    a.hits.clear();
    place(&mut a, Part::Cut(2), 200., 0., 100., 200.);
    let undo = a.undo.len();
    a.press(250., 100.)?;
    a.motion(250., 50.);
    a.release()?;
    assert_eq!((worth(&a, 2), a.undo.len()), ([0., 0., 0.5], undo + 1));
    assert_eq!(value(&a, "Slice"), "3 of 4");
    // In the list, across.
    place(&mut a, Part::Worth(3, 0), 0., 300., 100., 14.);
    a.press(50., 305.)?;
    a.motion(25., 305.);
    a.release()?;
    assert_eq!(worth(&a, 3), [-0.5, 0., 0.]);
    a.secondary(50., 305.)?;
    assert_eq!(worth(&a, 3), [0.; 3]);
    a.action(Undo)?;
    assert_eq!(worth(&a, 3), [-0.5, 0., 0.]);
    // A cut that is dragged takes the values along, and slices on keys keep
    // their own.
    let mark = Mark::Slice(1);
    a.wave_put(0, mark, 50_000, 96_000)?;
    assert_eq!(worth(&a, 2), [0., 0., 0.5]);
    control(&mut a, "Lay on keys", 1)?;
    let all: Vec<_> = patch(&a).zones.iter().map(|z| z.worth(0)).collect();
    assert_eq!(all, [[0.; 3], [0., 0.14, 0.], [0., 0., 0.5], [-0.5, 0., 0.]]);
    a.action(Undo)?;
    // Without cuts only the first slice is left.
    control(&mut a, "Clear slices", 1)?;
    assert!(patch(&a).zones[0].values.is_empty());
    assert_eq!(value(&a, "Slice"), "1 of 1");
    Ok(())
}
/// The wheel turns a long list, and the chosen slice stays on show.
#[test]
fn the_list_of_slices_scrolls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio(Kind::Sampler)?;
    a.offer(&file(dir.path(), "loop.wav", &loop_of_hits())?)?;
    finish(&mut a)?;
    a.zone_change(0, "", |z| {
        z.marks = (1..32).map(|i| i * 3_000).collect();
        Ok(())
    })?;
    open(&mut a, Page::Slices);
    for i in 0..8 {
        place(&mut a, Part::Worth(i, 0), 0., 14. * i as f32, 100., 14.);
    }
    assert!(a.more_wheel(10., 20., 0., -1.));
    let cut = a.midi.inst.more.cut;
    assert_eq!((cut.top, cut.slice), (3, 3));
    for _ in 0..20 {
        a.more_wheel(10., 20., 0., -1.);
    }
    a.hits.clear();
    let cut = a.midi.inst.more.cut;
    assert!(cut.top <= 24 && cut.slice >= cut.top, "{cut:?}");
    Ok(())
}
/// Files that are dropped together on a pad or a zone become its variants.
#[test]
fn files_that_are_dropped_together_become_variants() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let names = ["one.wav", "two.wav", "three.wav"];
    for (name, key) in names.iter().zip([57., 60., 63.]) {
        file(dir.path(), name, &tone(key, 24_000))?;
    }
    let drop = |a: &mut Studio| -> Result<()> {
        for name in names {
            a.offer(&dir.path().join(name))?;
        }
        finish(a)
    };
    let mut a = studio(Kind::Drums)?;
    open(&mut a, Page::Pads);
    control(&mut a, "Files together", 1)?;
    a.hover = Some(Action::Cell(5));
    let undo = a.undo.len();
    drop(&mut a)?;
    assert_eq!(a.undo.len(), undo + 1, "one drop is one step");
    let pad = patch(&a).pad(5);
    assert_eq!((pad.name.as_str(), pad.takes().count(), pad.random), ("one", 3, false));
    assert!(patch(&a).pad(6).sample.is_none() && a.midi.inst.pad == 5);
    assert_eq!(value(&a, "Chosen"), "In turn");
    control(&mut a, "Chosen", 1)?;
    assert!(patch(&a).pad(5).random);
    // One more by itself, and one less.
    a.midi.inst.waiting.push((
        dir.path().join("two.wav"),
        Target::Join(variants::Joins::PadMore(5)),
    ));
    finish(&mut a)?;
    let pad = patch(&a).pad(5);
    assert_eq!((pad.takes().count(), pad.random), (4, true));
    control(&mut a, "Add variant", -1)?;
    assert_eq!(value(&a, "Add variant"), "3 samples");
    // Dropped anew they take the place of what was there.
    drop(&mut a)?;
    let pad = patch(&a).pad(5);
    assert_eq!((pad.takes().count(), pad.random), (3, false));

    let mut a = studio(Kind::Sampler)?;
    a.offer(&dir.path().join("two.wav"))?;
    finish(&mut a)?;
    a.zone_change(0, "", |z| {
        (z.low, z.high, z.soft) = (50, 70, 20);
        Ok(())
    })?;
    open(&mut a, Page::Zones);
    a.midi.inst.several = 2;
    a.hover = Some(Action::Cell(0));
    let undo = a.undo.len();
    drop(&mut a)?;
    assert_eq!(a.undo.len(), undo + 1, "one drop is one step");
    let zones = &patch(&a).zones;
    assert_eq!(zones.len(), 4);
    for (i, z) in zones.iter().enumerate() {
        assert_eq!((z.low, z.high, z.soft, z.root), (50, 70, 20, 60));
        assert_eq!(z.sample as usize, i);
        let share = i as f32 / 4.;
        assert_eq!((z.turn, z.chance), (0, Some((share, share + 0.25))));
    }
    control(&mut a, "Chosen", 1)?;
    let turns: Vec<_> = patch(&a).zones.iter().map(|z| (z.turn, z.chance)).collect();
    assert_eq!(turns, [(1, None), (2, None), (3, None), (4, None)]);
    // They stay together when more come, in the way they have.
    a.hover = Some(Action::Cell(2));
    a.offer(&dir.path().join("one.wav"))?;
    finish(&mut a)?;
    let turns: Vec<_> = patch(&a).zones.iter().map(|z| z.turn).collect();
    assert_eq!((turns, a.midi.inst.zone), (vec![1, 2, 3, 4, 5], 4));
    // Beside the zones a file is a zone of its own, as ever.
    a.hover = None;
    a.offer(&dir.path().join("one.wav"))?;
    finish(&mut a)?;
    assert_eq!(patch(&a).zones.last().unwrap().turn, 0);
    Ok(())
}

/// Copies what the page is about as a file, and reads the left side of it.
fn taken_out(a: &mut Studio) -> Result<(String, Vec<f32>)> {
    use outgoing::{page::Row, Order};
    a.out_copy(a.row_freight(Row::Slice))?;
    loop {
        a.out_tick()?;
        if let Some(order) = a.out_order() {
            let Order::Copy(files) = order else {
                anyhow::bail!("{order:?}");
            };
            let name = files[0].file_stem().unwrap().to_string_lossy();
            let mut wav = hound::WavReader::open(&files[0])?;
            let all = wav.samples::<f32>().step_by(2).collect::<Result<_, _>>()?;
            return Ok((name.rsplit(" - ").next().unwrap().into(), all));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
fn a_slice_and_the_sample_of_a_pad_go_out_as_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let hits = loop_of_hits();
    let left: Vec<f32> = hits.iter().step_by(2).copied().collect();
    let path = file(dir.path(), "beat.wav", &hits)?;
    let mut a = studio(Kind::Sampler)?;
    a.load_outgoing(Some(dir.path().into()));
    assert!(a.slice_here().is_err(), "nothing is loaded");
    a.offer(&path)?;
    finish(&mut a)?;
    open(&mut a, Page::Slices);
    // Without cuts it is the whole of it.
    assert_eq!(taken_out(&mut a)?, ("beat".into(), left.clone()));
    control(&mut a, "Find slices", 1)?;
    let slices = patch(&a).zones[0].slices();
    assert_eq!(slices.len(), 4);
    for (k, (from, to)) in slices.into_iter().enumerate() {
        a.midi.inst.more.mark = match k {
            0 => Mark::Start,
            k => Mark::Slice(k as u16 - 1),
        };
        let (name, got) = taken_out(&mut a)?;
        assert_eq!(name, format!("beat {:02}", k + 1));
        assert!(got == left[from as usize..to as usize], "slice {k}");
    }
    let mut a = studio(Kind::Drums)?;
    a.load_outgoing(Some(dir.path().into()));
    assert!(a.slice_here().is_err());
    a.offer(&path)?;
    finish(&mut a)?;
    let (_, got) = taken_out(&mut a)?;
    assert!(got == left);
    Ok(())
}

#[test]
fn a_sampler_goes_to_other_programs_with_words_about_it() -> Result<()> {
    use browser::Key as Form;
    let dir = tempfile::tempdir()?;
    file(dir.path(), "Low C2.wav", &tone(36., 9_600))?;
    file(dir.path(), "High C4.wav", &tone(60., 9_600))?;
    let out = dir.path().join("out");
    // Only a sampler with samples can be written.
    let mut a = studio(Kind::Fm)?;
    assert!(a.sampler_export_in(out.clone()).is_err());
    let mut a = studio(Kind::Sampler)?;
    assert_eq!(a.sampler_export_refusal(), Some("Add a sample first"));
    open(&mut a, Page::Zones);
    for name in ["Low C2.wav", "High C4.wav"] {
        a.offer(&dir.path().join(name))?;
        finish(&mut a)?;
    }
    a.patch_edit("", |p, _| {
        p.set("filter.cutoff", 700.);
        p.zones[1].pan = 0.5;
        Ok(())
    })?;
    let (want, steps) = (patch(&a).clone(), a.undo.len());
    a.sampler_export_in(out.clone())?;
    let form = a.browser.form.as_ref().context("no form")?;
    let names: Vec<_> = form.fields.iter().map(|f| f.name).collect();
    assert_eq!(names, ["Name", "Category", "Tags", "Creator", "Comment"]);
    assert!(form.note.contains("do not fit"), "{}", form.note);
    // All of it by keys: each field is typed, and Enter writes the file.
    for (i, text) in ["Two tones", "Keys", "dark, slow", "Somebody", "A word"]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            crate::studio::shell_tests::key(&mut a, "Tab")?;
        }
        a.form_type(text);
    }
    crate::studio::shell_tests::key(&mut a, "Enter")?;
    assert!(a.browser.form.is_none(), "{}", a.status);
    finish(&mut a)?;
    let path = out.join("Two tones.multisample");
    assert!(path.is_file(), "{}", a.status);
    // Nothing of the project has changed, and what stays behind is listed.
    assert_eq!((patch(&a), a.undo.len()), (&want, steps));
    let (title, report) = a.exchange.last.as_ref().context("no list")?;
    assert_eq!(title, "Two tones.multisample");
    for what in ["Filter: Cutoff", "Pan of zones"] {
        assert!(report.0.iter().any(|l| l.1.contains(what)), "{report:?}");
    }
    // Back again, in one step, with the same samples on the same keys.
    let mut b = studio(Kind::Sampler)?;
    let steps = b.undo.len();
    b.offer(&path)?;
    finish(&mut b)?;
    assert_eq!(b.undo.len(), steps + 1);
    let got = patch(&b);
    let keys = |p: &Patch| -> Vec<_> {
        let all = p.zones.iter();
        all.map(|z| (z.low, z.high, z.root, z.cents, z.end)).collect()
    };
    assert_eq!((keys(got), &*got.name), (keys(&want), "Two tones"));
    let origin = got.origin.clone().context("no words")?;
    assert_eq!((&*origin.category, &*origin.maker), ("Keys", "Somebody"));
    assert_eq!(origin.tags, ["dark", "slow"]);
    // The next file, and a preset, begin with these words.
    b.sampler_export_in(out.clone())?;
    let form = b.browser.form.as_ref().context("no form")?;
    assert_eq!(
        ["Name", "Category", "Tags", "Creator", "Comment"].map(|n| form.field(n)),
        ["Two tones", "Keys", "dark, slow", "Somebody", "A word"]
    );
    b.form_key(Form::Close)?;
    assert!(b.browser.form.is_none() && !out.join("Two tones 2.multisample").exists());
    // Another finished sound keeps the samples and what is said about them.
    b.inst_load(audio::instruments::factory(Kind::Sampler)[0].clone())?;
    assert_eq!((patch(&b).origin.as_ref(), patch(&b).zones.len()), (Some(&origin), 2));
    Ok(())
}
#[test]
fn no_message_writes_a_sampler() {
    use crate::studio::control::net::host::allowed;
    assert!(!allowed("instrument.export"));
    assert!(commands::registry().find("instrument.export").is_some());
}
