// SPDX-License-Identifier: GPL-3.0-or-later
//! The shortest walks through the program as somebody uses it: the whole of it,
//! in an empty home, with keys alone and a sound card that is not there.
use super::tests::{spot, APPROVED, PROGRAM};
use crate::{
    audio::{
        automation::{self as auto, Layer, Owner, Param},
        instruments::{self, Patch},
        io::card_tests::{card, late},
        size_tests::vast,
        plugins::{census::Census, use_config},
        sound::{Kind, Module},
    },
    display::outgoing::desk_tests::{Run, Sway, Xvfb},
    session::{
        create, interchange,
        sequence::{instrument_track, sequence_track, Note, Sequence},
        Instrument, Session, Track, Voice, RATE,
    },
    studio::shell_tests::render,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const MOST: Duration = Duration::from_secs(60);

/// The program in this home, with this project or with nothing to open.
fn program(home: &Path, open: Option<&Path>) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(open)
        .args(["--exact", "--nocapture", "carry::tests::the_program_itself"])
        .env(PROGRAM, "1")
        .env("HOME", home)
        .env("LIBGL_ALWAYS_SOFTWARE", "1");
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "SDL_VIDEODRIVER",
        "ALSA_CONFIG_PATH",
    ] {
        command.env_remove(name);
    }
    command
}
/// A steady tone that the input of the card hears.
fn room(dir: &Path) {
    let one = |i: u32| (i as f32 * std::f32::consts::TAU / 100.).sin() / 4.;
    let all = (0..RATE).flat_map(|i| [one(i), one(i)]);
    let bytes: Vec<u8> = all.flat_map(f32::to_le_bytes).collect();
    std::fs::write(dir.join("room"), bytes).unwrap();
}
/// Wait until so many bytes have been recorded since.
fn recorded(takes: &Path, before: u64) {
    let end = Instant::now() + MOST;
    while size(takes) < before + 400_000 {
        assert!(Instant::now() < end, "nothing is recorded");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn size(takes: &Path) -> u64 {
    let all = std::fs::read_dir(takes).into_iter().flatten().flatten();
    all.map(|f| f.metadata().map_or(0, |m| m.len())).sum()
}
/// What `press` takes: names of keys as the X11 tool has them.
fn a_first_song(home: &Path, start: impl Fn() -> Run, mut press: impl FnMut(&[&str])) {
    let takes = home.join("Music/TrackCraft/Takes");
    let song = home.join("Music/TrackCraft/Skia/song.tcs");
    let mut app = start();
    app.until("STATUS Type to search");
    // The first card is an empty project.
    press(&["Return"]);
    app.until("STATUS Empty");
    press(&["r"]);
    app.until("STATUS Recording");
    recorded(&takes, 0);
    press(&["r"]);
    app.until("STATUS 1 take kept");
    press(&["ctrl+s", "s", "o", "n", "g", "Return"]);
    app.until("STATUS Saved");
    let first = Session::open(&song).unwrap();
    assert_eq!(first.tracks.len(), 1);
    let before = size(&takes);
    press(&["r"]);
    app.until("STATUS Recording");
    recorded(&takes, before);
    app.kill();
    drop(app);

    let mut app = start();
    app.until("STATUS Type to search");
    press(&["Return"]);
    let said = app.until("STATUS Recovered");
    assert!(said.contains("1 recording"), "{said}");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    let both = Session::open(&song).unwrap();
    assert_eq!(both.tracks.len(), 2);
    for t in &both.tracks {
        // Heard, and as long as it was recorded for.
        let c = &t.lane.clips[0];
        assert!(c.len > RATE as u64 / 4, "{}", c.len);
        let sound = t.media.samples(c.offset, c.len).unwrap();
        let loudest = sound.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((loudest - 0.25).abs() < 0.01, "{loudest}");
    }
}
/// One track becomes a folder, the folder is pasted beside itself, and a curve
/// of the copy is made relative. What was saved then sounds like the export.
fn a_first_mix(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    press(&["grave"]);
    app.until("STATUS Keys go to the arrangement");
    press(&["ctrl+g"]);
    app.until("STEPS 1");
    press(&["ctrl+c", "ctrl+v"]);
    app.until("STATUS Paste 1 track");
    press(&["Up", "alt+2"]);
    app.until("STATUS Type to find a setting");
    press(&["v", "o", "l", "u", "m", "e", "Return", "n"]);
    app.until("STATUS Volume   •   Point 1 of 1");
    press(&["Down", "Down", "Down", "shift+f"]);
    app.until("STATUS Volume: a flat curve");
    // One undo takes all of it back.
    press(&["ctrl+z"]);
    app.until("STATUS Undo   •   Make relative");
    press(&["ctrl+shift+z"]);
    app.until("STATUS Redo   •   Make relative");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let folders: Vec<_> = s.folders.iter().map(|f| f.name.clone()).collect();
    let buses: Vec<_> = s.routing.buses.iter().map(|b| b.name.clone()).collect();
    assert_eq!(folders, names(&["Folder 1", "Folder 2"]));
    assert_eq!(buses, folders);
    let bus = Owner::Bus(s.folders[1].bus);
    let curve = |layer| auto::points(&s, bus, &Param::Volume.kind(layer)).unwrap_or_default();
    assert_eq!((curve(None).len(), curve(Some(Layer::Add)).len()), (1, 1));
    let heard = as_exported(home, &s);
    // Two of them, one a little lower.
    let loudest = heard.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!((0.1..0.25).contains(&loudest), "{loudest}");
}
/// What a project sounds like, which is what the program has exported.
fn as_exported(home: &Path, s: &Session) -> Vec<f32> {
    let heard = render(s).unwrap();
    let all = std::fs::read_dir(home.join("Music/TrackCraft/Skia")).unwrap();
    let wav = |p: &PathBuf| p.extension().is_some_and(|e| e == "wav");
    let file = all.flatten().map(|f| f.path()).find(wav).expect("an export");
    let file = hound::WavReader::open(file).unwrap();
    let most = 2f32.powi(file.spec().bits_per_sample as i32 - 1);
    let file = file.into_samples::<i32>().step_by(2);
    let file: Vec<f32> = file.map(|x| x.unwrap() as f32 / most).collect();
    assert_eq!(file.len(), heard.len());
    let off = file.iter().zip(&heard).map(|(a, b)| (a - b).abs());
    // Apart from the noise of 24 bits.
    assert!(off.fold(0., f32::max) < 1e-6);
    heard
}
/// A recording is cut at its attacks, and a hand that begins slowly pulls one
/// of the pieces to another place. `pull` gets where to begin and how far to go.
fn a_first_cut(
    home: &Path,
    mut app: Run,
    mut press: impl FnMut(&[&str]),
    mut pull: impl FnMut((i32, i32), i32),
) {
    let old = render(&Session::open(&home.join("mix.tcs")).unwrap()).unwrap();
    app.until("CLIP");
    press(&["grave"]);
    app.until("STATUS Keys go to the arrangement");
    press(&["3", "i", "c"]);
    app.until("STEPS 1");
    app.until("EVENT");
    // One of them alone, by a click. A sixteenth is some sixty pixels here.
    pull(spot(&mut app, "EVENT "), 0);
    // Longer than a second click may take to make it a double one.
    std::thread::sleep(Duration::from_millis(600));
    pull(spot(&mut app, "EVENT "), 64);
    app.until("STEPS 2");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let heard = as_exported(home, &s);
    let c = &s.tracks[0].lane.clips[0];
    let all = c.events().unwrap().iter().map(|e| e.start - c.offset);
    let (beat, later) = (RATE as usize / 2, RATE as usize / 8);
    let to = [0, beat + later, 2 * beat, 3 * beat];
    // An attack is found within a moment of the hit.
    for (at, to) in all.zip(to) {
        assert!(at.abs_diff(to as u64) < 480, "{at} {to}");
    }
    assert_eq!(c.events().unwrap().len(), 4);
    // Each of them has the sound that it was cut from.
    for (k, e) in c.events().unwrap().iter().enumerate() {
        let (from, to) = (e.offset as usize, (e.start - c.offset) as usize);
        let (was, is) = (&old[from..][..later], &heard[to..][..later]);
        let off = was.iter().zip(is).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0., f32::max) < 1e-4, "{k}");
        assert!(is.iter().fold(0f32, |m, x| m.max(x.abs())) > 0.1, "{k}");
    }
    let gone = &heard[beat..][..later - 480];
    assert!(gone.iter().all(|x| x.abs() < 1e-3));
}
/// A hit on each of four beats, silent well before the next one.
fn hits(home: &Path) -> PathBuf {
    let track = create("Hits".into(), |w| {
        for i in 0..2 * RATE {
            let (k, t) = (i / (RATE / 2), (i % (RATE / 2)) as f32 / RATE as f32);
            let hz = [180., 260., 220., 300.][k as usize];
            let x = (std::f32::consts::TAU * hz * t).sin() * (-40. * t).exp() * 0.6;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    });
    let s = Session {
        tracks: vec![track.unwrap()],
        ..Session::default()
    };
    let path = home.join("mix.tcs");
    s.save(&path, false).unwrap();
    path
}
/// A clip goes into the launcher, a copy of it is launched, and what was played
/// is printed into the arrangement.
fn a_first_launch(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    press(&["F10", "i"]);
    app.until("STEPS 1");
    press(&["ctrl+d"]);
    app.until("STATUS Slot duplicated");
    press(&["ctrl+k", "p", "e", "r", "f", "o", "r", "m", "a", "n", "c", "e", "Return"]);
    app.until("STATUS Print on stop");
    press(&["Return"]);
    app.until("STATUS Launching");
    app.until("HALF 1");
    app.until("HALF 0");
    press(&["space"]);
    app.until("STATUS Performance printed");
    app.until("STEPS 3");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let lane = &s.tracks[0].lane;
    let full = (0..4).filter(|j| lane.slot(*j).is_some());
    assert_eq!(full.collect::<Vec<_>>(), [0, 1]);
    // It went round, for longer than the clip is.
    assert!(lane.clips.len() > 1 && s.end() > RATE as u64, "{:?}", lane.clips);
    let heard = as_exported(home, &s);
    let second = &heard[RATE as usize..];
    let loudest = second.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!((0.05..0.2).contains(&loudest), "{loudest}");
}
/// A clip that is dropped in at once with Alt held, and that stops when the key
/// is let go, however short that was.
fn a_second_way(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    press(&["F10", "i"]);
    app.until("STEPS 1");
    let choose = ["ctrl+k", "l", "e", "t", "t", "i", "n", "g", "space", "s", "e", "c", "o", "n", "d", "Return"];
    press(&choose);
    app.until("STEPS 2");
    press(&choose);
    app.until("STEPS 3");
    press(&["ctrl+k", "p", "e", "r", "f", "o", "r", "m", "a", "n", "c", "e", "Return"]);
    app.until("STATUS Print on stop");
    press(&["alt+Return"]);
    app.until("STATUS Launching Tone 1 the second way");
    std::thread::sleep(Duration::from_millis(1_500));
    press(&["space"]);
    app.until("STATUS Performance printed");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let lane = &s.tracks[0].lane;
    let cue = lane.slot(0).unwrap().cue();
    assert_eq!(cue.other.release, Some(crate::session::launcher::Release::Stop));
    assert_eq!(cue.release, None);
    // It came at once, was heard for the least time at least, and was over long
    // before the transport stopped. Keys of a person take longer than that.
    let least = crate::session::launcher::manner::LEAST;
    let (c, rest) = (&lane.clips[0], &lane.clips[1..]);
    assert_eq!(c.start, 0);
    assert!((least..RATE as u64).contains(&c.len), "{}", c.len);
    // Nothing plays until the transport stops. What the arrangement has behind
    // that was not performed and is still there.
    assert!(rest.iter().all(|c| c.start > RATE as u64), "{rest:?}");
}
/// A device with another one around it: kept in the library, moved by a
/// modulator, put in again from the library, and the whole given away.
fn a_first_device(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    press(&["ctrl+shift+1", "Insert", "s", "a", "t", "u", "r", "Return"]);
    app.until("STATUS Add Saturator");
    press(&["ctrl+g", "c", "h", "a", "i", "n", "Return"]);
    app.until("STATUS Wrap in Chain");
    press(&["Right", "Return", "ctrl+shift+k", "ctrl+a", "h", "o", "t", "Return"]);
    app.until("STATUS hot saved");
    press(&["shift+u"]);
    app.until("STATUS LFO 1 added");
    press(&["u", "Tab", "Up", "Up", "Escape"]);
    app.until("STATUS Done assigning");
    press(&["ctrl+shift+j", "b", "r", "o", "k", "e", "n", "Return"]);
    app.until("STATUS Broken on");
    app.until("STEPS 6");
    press(&["ctrl+shift+l", "Return"]);
    app.until("STATUS Collected and checked");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let chain = &s.tracks[0].lane.sound.modules;
    assert_eq!((chain.len(), chain[0].kind), (1, Kind::Chain));
    let inside = &chain[0].chains[0];
    assert_eq!((inside.len(), inside[0].kind), (1, Kind::Saturator));
    // The preset came with its settings, and the LFO still moves the device.
    let drive = Kind::Saturator.specs().iter().position(|x| x.name == "Drive");
    assert_eq!(inside[0].params[drive.unwrap()], 36.);
    let moved = &s.tracks[0].lane.modulation.list[0].routes;
    assert_eq!(moved.len(), 1, "{moved:?}");
    let files = home.join("Music/TrackCraft/Skia");
    let given = Session::open(&files.join("mix collected.tcs")).unwrap();
    assert!(given.tracks[0].lane == s.tracks[0].lane);
    as_exported(home, &s);
}

/// Plug-ins are looked for, one that is late and one that crashes go on a
/// track, and the second comes back. All of it is in the project and the file.
fn a_first_plugin(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    let list = ["ctrl+k", "l", "i", "s", "t", "space", "o", "f", "space", "p", "l", "u", "g", "Return"];
    let look = ["ctrl+k", "l", "o", "o", "k", "space", "f", "o", "r", "space", "p", "l", "u", "g", "Return"];
    press(&look);
    app.until("STATUS Each plug-in is run once");
    press(&look);
    app.until_end("plug-ins here");
    press(&list);
    press(&["l", "a", "t", "e", "Return"]);
    app.until("STATUS Inserted Late");
    press(&list);
    press(&["b", "r", "e", "a", "k", "Return"]);
    app.until("STATUS Inserted Break");
    // The second page has its one setting.
    press(&["ctrl+alt+x", "Tab", "Return", "Tab", "Tab", "Tab", "Tab", "Return"]);
    app.until("STATUS Break stopped");
    press(&["shift+Return", "ctrl+alt+shift+w"]);
    app.until("STATUS Loading it again");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    use_config(&home.join(APPROVED));
    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let names: Vec<_> = s.seats().iter().map(|x| x.2.name()).collect();
    assert_eq!(names, ["Late", "Break"]);
    // The delay is made up for: the tone begins at once.
    let heard = as_exported(home, &s);
    let loudest = heard.iter().fold(0f32, |m, x| m.max(x.abs()));
    let first = heard.iter().position(|x| x.abs() > loudest / 2.);
    assert!(loudest > 0.01 && first.unwrap() < 50, "{loudest} {first:?}");
}
/// A song with notes and sound leaves the program in three ways. The files of
/// other programs, opened again, are the song that was exported.
fn a_first_exchange(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    // Typed while the program is busy, so that all keys wait for it at once.
    app.hold(true);
    press(&["ctrl+k", "d", "a", "w", "p", "r", "o", "j", "e", "c", "t", "Return"]);
    app.hold(false);
    let said = app.until("STATUS Exported");
    assert!(said.contains(".dawproject"), "{said}");
    press(&["ctrl+k", "a", "l", "l", "space", "m", "i", "d", "i", "Return"]);
    let said = app.until("STATUS Exported");
    assert!(said.contains(".mid"), "{said}");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let all = std::fs::read_dir(home.join("Music/TrackCraft/Skia")).unwrap();
    let all: Vec<_> = all.flatten().map(|f| f.path()).collect();
    let file = |end: &str| {
        let fits = |p: &&PathBuf| p.extension().is_some_and(|e| e == end);
        all.iter().find(fits).expect("an export")
    };
    let progress = Default::default();
    let back = interchange::open(file("dawproject"), &progress).unwrap();
    let heard = as_exported(home, &back.session);
    assert!(heard.iter().any(|x| x.abs() > 0.05));
    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let music = interchange::read_midi(file("mid"), &s, false, Default::default(), &progress).unwrap();
    let notes = |t: &Track| t.lane.sequence.as_ref().unwrap().notes.clone();
    assert_eq!(music.tracks.len(), 1);
    assert_eq!(notes(&music.tracks[0]), notes(&s.tracks[1]));
}
/// A command goes on the bar and another key is given to it. Both are still
/// there in the next run, and do what the command does.
fn a_first_habit(home: &Path, start: impl Fn() -> Run, mut press: impl FnMut(&[&str])) {
    let double = ["d", "u", "p", "l", "i", "c", "a", "t", "e", "space", "t", "r", "a", "c", "k", "Return"];
    let key = ["ctrl+alt+shift+d"];
    let mut app = start();
    app.until("STATUS ");
    press(&["ctrl+k", "p", "i", "n", "space", "a", "space", "c", "o", "m", "m", "a", "n", "d", "Return"]);
    press(&double);
    app.until("STATUS Duplicate track is on the bar");
    press(&["ctrl+F8"]);
    press(&double);
    press(&key);
    press(&["Escape"]);
    press(&key);
    app.until("STATUS Duplicate 1 track");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    drop(app);

    let mut app = start();
    app.until("STATUS ");
    press(&key);
    app.until("STEPS 1");
    press(&["ctrl+k", "g", "o", "space", "t", "o", "space", "p", "i", "n", "Return", "Return"]);
    app.until("STEPS 2");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    drop(app);
    let s = Session::open(&home.join("mix.tcs")).unwrap();
    assert_eq!(s.tracks.len(), 4);
}

/// Letters play the track while the song stands and while it plays, and it is
/// heard as its strip has it, which is on the left alone.
fn a_first_note(dir: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    press(&["ctrl+alt+p"]);
    app.until("STATUS Letters play notes");
    let out = dir.join("out.f32");
    let mut from = 0;
    let mut heard = |press: &mut dyn FnMut(&[&str])| {
        let end = Instant::now() + MOST;
        loop {
            // One may come before the device is open.
            press(&["a"]);
            let all = std::fs::read(&out).unwrap_or_default();
            let new = all.get(from..).unwrap_or_default();
            let (new, _) = new.as_chunks::<4>();
            let new: Vec<f32> = new.iter().map(|x| f32::from_le_bytes(*x)).collect();
            let side = |c| new.iter().skip(c).step_by(2).fold(0f32, |m, x| m.max(x.abs()));
            assert!(side(1) < 1e-6, "{} on the right", side(1));
            if side(0) > 0.01 {
                from = all.len() / 8 * 8;
                return;
            }
            assert!(Instant::now() < end, "nothing is heard");
        }
    };
    heard(&mut press);
    press(&["space"]);
    app.until("HALF ");
    heard(&mut press);
}
/// A project with a track that only hands play, panned to the left.
fn keys(home: &Path) -> PathBuf {
    let mut seq = Sequence::new(120, 2);
    seq.instrument = Instrument::Patch;
    seq.patch = Some(Patch::new(instruments::Kind::Polysynth).into());
    let mut t = instrument_track("Keys".into(), seq, 0, Default::default()).unwrap();
    t.lane.pan = -1.;
    let s = Session {
        tracks: vec![t],
        master: 1.,
        ..Session::default()
    };
    let path = home.join("keys.tcs");
    s.save(&path, false).unwrap();
    path
}

/// Notes get louder and letters write two more by step input. What is saved,
/// drawn and exported is the same.
fn a_first_melody(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("CLIP");
    press(&["grave"]);
    app.until("STATUS Keys go to the arrangement");
    press(&["Down", "3", "ctrl+a", "alt+Up"]);
    app.until("STEPS 1");
    // To the fourth beat, and then the letters of the computer keyboard.
    press(&["Right"; 12]);
    press(&["d", "shift+d"]);
    app.until("STATUS Step input");
    press(&["ctrl+alt+p", "a", "h"]);
    app.until("STEPS 3");
    press(&["Escape", "Escape"]);
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let mut s = Session::open(&home.join("mix.tcs")).unwrap();
    as_exported(home, &s);
    let notes = s.tracks[1].lane.sequence.as_ref().unwrap().notes.clone();
    let all: Vec<_> = notes.iter().map(|n| (n.tick, n.key)).collect();
    assert_eq!(all, [(0, 60), (480, 64), (960, 67), (1440, 60), (1560, 69)]);
    assert!(notes[..3].iter().all(|n| n.velocity == 98));
    // Every note begins where it is drawn, and it is silent ahead of it.
    s.tracks.remove(0);
    let heard = render(&s).unwrap();
    for n in &notes[..4] {
        let at = n.tick as usize * 50;
        let loud = |x: &[f32]| x.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(loud(&heard[at..at + 2400]) > 0.02, "{}", n.tick);
        assert!(at == 0 || loud(&heard[at - 480..at]) < 0.01, "{}", n.tick);
    }
}
/// Audio is moved onto a track with notes, and both become one clip. The song
/// sounds as before all the time.
fn a_first_join(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    let path = home.join("mix.tcs");
    let before = render(&Session::open(&path).unwrap()).unwrap();
    app.until("CLIP");
    press(&["grave"]);
    app.until("STATUS Keys go to the arrangement");
    press(&["ctrl+x"]);
    app.until("STATUS Cut 1 clip");
    press(&["Down", "ctrl+v"]);
    app.until("STATUS Paste 1 clip");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    let both = Session::open(&path).unwrap();
    assert_eq!(both.tracks[1].lane.clips.len(), 2);
    press(&["ctrl+a", "ctrl+alt+shift+j"]);
    app.until("STATUS Consolidated into one clip   •   The notes were bounced for it");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let one = Session::open(&path).unwrap();
    assert_eq!(one.tracks[1].lane.clips.len(), 1);
    let after = as_exported(home, &one);
    for heard in [render(&both).unwrap(), after] {
        assert_eq!(heard.len(), before.len());
        let off = before.iter().zip(&heard).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0., f32::max) < 1e-6);
    }
}
/// A device comes behind a room while the song plays, goes and comes again. The
/// card gets the one song or the other, with no more than a block between them,
/// and the track beside it and the place in the song know nothing of it.
fn a_first_change(home: &Path, dir: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    let path = home.join("mix.tcs");
    let both = crate::audio::tests::render;
    let old = both(&Session::open(&path).unwrap()).unwrap();
    app.until("CLIP");
    press(&["grave"]);
    app.until("STATUS Keys go to the arrangement");
    press(&["Down", "ctrl+shift+1", "space"]);
    app.until("STATUS Playing");
    let out = dir.join("out.f32");
    let size = || out.metadata().map_or(0, |m| m.len());
    let goes_on = || {
        let (from, end) = (size(), Instant::now() + MOST);
        while size() < from + 200_000 {
            assert!(Instant::now() < end, "nothing is played");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    goes_on();
    press(&["Insert", "d", "r", "i", "v", "e", "Return"]);
    app.until("STATUS Add Drive");
    goes_on();
    press(&["ctrl+z"]);
    app.until("STATUS Undo");
    goes_on();
    press(&["ctrl+shift+z"]);
    app.until("STATUS Redo");
    goes_on();
    press(&["space"]);
    app.until("STATUS Paused");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    drop(app);

    let s = Session::open(&path).unwrap();
    let kinds: Vec<_> = s.tracks[1].lane.sound.modules.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [Kind::Reverb, Kind::Drive]);
    let new = both(&s).unwrap();
    let all = std::fs::read(&out).unwrap();
    let all: Vec<f32> = all.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect();
    let all: Vec<_> = all.chunks_exact(2).map(|x| (x[0], x[1])).collect();
    // The noise on the left is never silent.
    let sounds = |x: &(f32, f32)| x.0 != 0.;
    let from = all.iter().position(sounds).expect("the song is heard");
    let to = all.iter().rposition(sounds).unwrap() + 1;
    let near = |a: f32, b: f32| (a - b).abs() < 2e-6;
    // Which of both songs is heard: the old one, the new one or neither.
    let mut runs: Vec<(Option<bool>, usize)> = Vec::new();
    let (mut i, mut all) = (0, &all[from..to]);
    while let Some((x, rest)) = all.split_first() {
        if !near(x.0, old[2 * i]) {
            // Only a computer that is too busy for its card leaves a hole.
            assert!(x.0 == 0. || late(dir), "the track beside it at {i}");
            let fits = |k: &usize| all.iter().take(8).zip(k + i..).all(|(x, i)| near(x.0, old[2 * i]));
            match (0..RATE as usize).find(fits) {
                Some(k) => i += k,
                None => {
                    all = rest;
                    continue;
                }
            }
        }
        all = rest;
        let is = match (near(x.1, old[2 * i + 1]), near(x.1, new[2 * i + 1])) {
            (true, true) => runs.last().map_or(Some(false), |r| r.0),
            (true, false) => Some(false),
            (false, true) => Some(true),
            (false, false) => None,
        };
        match runs.last_mut().filter(|r| r.0 == is) {
            Some(r) => r.1 += 1,
            None => runs.push((is, 1)),
        }
        i += 1;
    }
    let between: usize = runs.iter().filter(|r| r.0.is_none()).map(|r| r.1).sum();
    assert!(between <= 3 * 256, "{between} frames are neither: {runs:?}");
    let long = runs.iter().filter(|r| r.1 > 4_800).map(|r| r.0);
    assert_eq!(long.collect::<Vec<_>>(), [false, true, false, true].map(Some));
}
/// The first start: somebody does what the cards of the tour say, asks for
/// something in words of their own, and has a song with all of it. The tour does
/// not come by itself again.
fn a_first_start(home: &Path, start: impl Fn() -> Run, mut press: impl FnMut(&[&str])) {
    let on = ["ctrl+alt+space"];
    let mut app = start();
    let steps: [(&str, &[&str]); 13] = [
        ("welcome", &on),
        ("transport", &["space"]),
        ("arranger", &["grave"]),
        ("track", &["Return"]),
        ("piano", &["Return"]),
        ("device", &["Return"]),
        ("browser", &["e", "c", "h", "o", "Down", "Return"]),
        ("launcher", &on),
        ("mixer", &["Up"]),
        ("recording", &on),
        ("saving", &["ctrl+s", "f", "i", "r", "s", "t", "Return"]),
        ("palette", &["ctrl+k", "l", "o", "u", "d", "e", "r", "Return"]),
        ("help", &["shift+F1", "ctrl+shift+q"]),
    ];
    for (step, keys) in steps {
        app.until(&format!("TOUR tour.{step}"));
        press(keys);
        if step == "transport" {
            app.until("STATUS Playing");
            press(&["space"]);
        }
    }
    app.until("TOUR is over");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    drop(app);
    let s = Session::open(&home.join("Music/TrackCraft/Skia/first.tcs")).unwrap();
    // The song that comes with the program has six tracks.
    assert_eq!(s.tracks.len(), 7);
    let t = &s.tracks[6].lane;
    let q = t.sequence.as_ref().unwrap();
    assert_eq!((q.notes.len(), t.sound.len()), (1, 1));
    // The second result for an echo is one for notes.
    assert_eq!(q.fx.all().len(), 1);
    assert!((t.volume - 10f64.powf(-1.5 / 20.)).abs() < 1e-3, "{}", t.volume);

    let mut app = start();
    app.until("STATUS Type to search");
    press(&["Return"]);
    app.until("STATUS ");
    assert!(app.heard.iter().all(|line| !line.starts_with("TOUR")));
}
/// A project with a thousand tracks is played, changed while it plays, mixed
/// and saved. How long each answer took is printed and not judged, since the
/// machine may have other things to do.
fn a_first_crowd(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    let mut from = Instant::now();
    let mut took = |what: &str| {
        println!("{what}: {} ms", from.elapsed().as_millis());
        from = Instant::now();
    };
    app.until("STATUS ");
    took("opened");
    press(&["grave", "Down", "Down"]);
    app.until("STATUS Track 3 selected");
    took("three tracks down");
    press(&["space"]);
    app.until("STATUS Playing");
    took("playing");
    press(&["ctrl+d"]);
    // The message may be gone at once where the card was not fed in time.
    app.until("STEPS 1");
    took("a copy of the track");
    press(&["space"]);
    app.until("STATUS Paused");
    press(&["ctrl+2", "Right", "Up"]);
    app.until("STATUS Track 4");
    took("mixed");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    took("saved");
    drop(app);

    let old = crowd();
    let new = Session::open(&home.join("mix.tcs")).unwrap();
    let clips = |s: &Session| s.tracks.iter().map(|t| t.lane.clips.len()).collect::<Vec<_>>();
    let levels = |s: &Session| s.tracks.iter().map(|t| t.lane.volume).collect::<Vec<_>>();
    let (mut more, mut louder) = (clips(&old), levels(&old));
    // The copy lies below the third track, and the next one down was mixed.
    more.insert(3, more[2]);
    louder.insert(3, louder[2]);
    assert_eq!(clips(&new), more);
    assert!(new.tracks[4].lane.volume > louder[4]);
    louder[4] = new.tracks[4].lane.volume;
    assert_eq!(levels(&new), louder);
}
/// A thousand tracks of some length that feed two hundred buses.
fn crowd() -> Session {
    let mut s = vast(1_000, 200, 8).unwrap();
    for t in &mut s.tracks {
        let first = t.lane.clips[0].clone();
        let later = |k: u64| {
            let mut c = first.clone();
            c.start += k * RATE as u64 / 2;
            c
        };
        t.lane.clips.extend((1..40).map(later));
    }
    s
}
fn crowded(home: &Path) -> PathBuf {
    let path = home.join("mix.tcs");
    crowd().save(&path, false).unwrap();
    path
}
/// Noise on the left, and on the right a tone in a room.
fn busy(home: &Path) -> PathBuf {
    let noise = |i: u32| {
        let x = i.wrapping_mul(0x9E37_79B9);
        ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 9) as f32 / (1 << 24) as f32 + 0.01
    };
    let one = |i: u32| (i as f32 * std::f32::consts::TAU / 150.).sin() / 4.;
    let tracks = [("Noise", -1.), ("Tone", 1.)].map(|(name, pan)| {
        let all = |i: u32| if pan < 0. { noise(i / 2) } else { one(i / 2) };
        let t = create(name.into(), |w| {
            (0..60 * RATE).try_for_each(|i| Ok(w.write_sample(all(i))?))
        });
        let mut t = t.unwrap();
        t.lane.pan = pan;
        t
    });
    let mut s = Session {
        tracks: tracks.into(),
        ..Session::default()
    };
    s.tracks[1].lane.sound.modules = vec![Module::new(Kind::Reverb)];
    s.tracks[1].lane.sound.enabled = true;
    let path = home.join("mix.tcs");
    s.save(&path, false).unwrap();
    path
}
/// A project with one second of a tone on one track.
fn tone(home: &Path) -> PathBuf {
    let track = create("Tone".into(), |w| {
        let one = |i: u32| (i as f32 * std::f32::consts::TAU / 100.).sin() / 8.;
        (0..2 * RATE).try_for_each(|i| Ok(w.write_sample(one(i / 2))?))
    });
    let s = Session {
        tracks: vec![track.unwrap()],
        ..Session::default()
    };
    let path = home.join("mix.tcs");
    s.save(&path, false).unwrap();
    path
}
/// The tone, and a track with a few notes.
fn song(home: &Path) -> PathBuf {
    let path = tone(home);
    let mut s = Session::open(&path).unwrap();
    let mut q = Sequence::new(120, 1);
    q.notes = [(0, 60), (480, 64), (960, 67)]
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 400,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        })
        .into();
    let t = sequence_track("Lead".into(), q, Voice::Saw, 0, &[]).unwrap();
    s.tracks.push(t);
    s.save(&path, true).unwrap();
    path
}
fn home() -> Option<(tempfile::TempDir, PathBuf)> {
    let home = tempfile::tempdir().unwrap();
    let dir = card(home.path())?;
    room(&dir);
    Some((home, dir))
}

/// A home with the synthetic plug-ins in the place where they are looked for.
fn plugins() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".clap");
    std::fs::create_dir(&dir).unwrap();
    crate::audio::plugins::tests::compile_with(&dir, "studio_clap.c", "Studio.clap", "-DPLAIN");
    // The program of a test looks nowhere else.
    use_config(&home.path().join(APPROVED));
    Census::change(|c| {
        c.folders.push(dir);
        Ok(())
    })
    .unwrap();
    home
}

/// Press keys in the window of the program, by the names of the X11 tool.
fn by_x(x: &Xvfb, keys: &[&str]) {
    for key in keys {
        x.tool(&format!("key {key} sleep 0.2"));
    }
}
/// The same on Wayland, by the numbers that a keyboard sends.
fn by_hand(hand: &mut Run, keys: &[&str]) {
    const ROWS: [(u32, &str); 3] = [(16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")];
    const HELD: [(&str, u32, u32); 3] = [("ctrl", 29, 4), ("alt", 56, 8), ("shift", 42, 1)];
    for key in keys {
        let (held, key) = key.rsplit_once('+').unwrap_or(("", key));
        let code = match key {
            "grave" => 41,
            "Return" => 28,
            "Up" => 103,
            "Down" => 108,
            "1" => 2,
            "2" => 3,
            "3" => 4,
            "Escape" => 1,
            "Tab" => 15,
            "Right" => 106,
            "Insert" => 110,
            "space" => 57,
            "F1" => 59,
            "F8" => 66,
            "F10" => 68,
            _ => {
                let row = ROWS.iter().find_map(|(at, row)| Some(at + row.find(key)? as u32));
                row.unwrap_or_else(|| panic!("no key {key}"))
            }
        };
        let held = HELD.iter().filter(|h| held.split('+').any(|k| k == h.0));
        let mut mods = 0;
        for (_, code, bit) in held.clone() {
            hand.says(&format!("press {code}"));
            mods |= bit;
        }
        hand.says(&format!("mods {mods}"));
        // A finger stays down for a moment, and a note lasts as long as that.
        hand.says(&format!("press {code}"));
        std::thread::sleep(Duration::from_millis(30));
        hand.says(&format!("release {code}"));
        for (_, code, _) in held {
            hand.says(&format!("release {code}"));
        }
        hand.says("mods 0");
        std::thread::sleep(Duration::from_millis(200));
    }
}
fn on_x(x: &Xvfb, home: &Path, open: Option<&Path>) -> Run {
    let mut command = program(home, open);
    command
        .env("DISPLAY", &x.name)
        .env("TRACKCRAFT_DISPLAY", "x11");
    let app = Run::start(&mut command).unwrap();
    x.tool("search --sync --onlyvisible --name TrackCraft windowfocus");
    app
}
fn on_wayland(w: &Sway, home: &Path, open: Option<&Path>) -> Run {
    let mut command = program(home, open);
    command
        .env("TRACKCRAFT_DISPLAY", "wayland")
        .env_remove("DISPLAY");
    w.run(&mut command)
}
fn hand(w: &mut Sway) -> Run {
    let other = Run::start(&mut Command::new("true")).unwrap();
    std::mem::replace(&mut w.hand, other)
}

#[test]
fn a_first_song_is_recorded_saved_and_recovered_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let home = home.path();
    a_first_song(home, || on_x(&x, home, None), |keys| by_x(&x, keys));
}
#[test]
fn a_first_song_is_recorded_saved_and_recovered_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let (home, mut hand) = (home.path(), hand(&mut w));
    let press = |keys: &[&str]| by_hand(&mut hand, keys);
    a_first_song(home, || on_wayland(&w, home, None), press);
}
#[test]
fn letters_play_the_track_on_x11() {
    let (Some(x), Some((home, dir))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let app = on_x(&x, home.path(), Some(&keys(home.path())));
    a_first_note(&dir, app, |keys| by_x(&x, keys));
}
#[test]
fn letters_play_the_track_on_wayland() {
    let (Some(mut w), Some((home, dir))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&keys(home.path())));
    a_first_note(&dir, app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_folder_is_copied_and_automated_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&tone(home.path())));
    a_first_mix(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_folder_is_copied_and_automated_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&tone(home.path())));
    a_first_mix(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_slot_is_launched_and_printed_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let home = home.path();
    let app = on_x(&x, home, Some(&tone(home)));
    a_first_launch(home, app, |keys| by_x(&x, keys));
}
#[test]
fn a_slot_is_launched_and_printed_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let (home, mut hand) = (home.path(), hand(&mut w));
    let app = on_wayland(&w, home, Some(&tone(home)));
    a_first_launch(home, app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_slot_is_launched_the_second_way_and_let_go_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let home = home.path();
    let app = on_x(&x, home, Some(&tone(home)));
    a_second_way(home, app, |keys| by_x(&x, keys));
}
#[test]
fn a_slot_is_launched_the_second_way_and_let_go_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let (home, mut hand) = (home.path(), hand(&mut w));
    let app = on_wayland(&w, home, Some(&tone(home)));
    a_second_way(home, app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_recording_is_cut_and_a_piece_is_pulled_slowly_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let home = home.path();
    let app = on_x(&x, home, Some(&hits(home)));
    a_first_cut(home, app, |keys| by_x(&x, keys), |(from, y), by| {
        x.tool(&format!("mousemove {from} {y} sleep 0.1 mousedown 1 sleep 0.1"));
        let step = "mousemove_relative 1 0 sleep 0.01 ";
        if by > 0 {
            x.tool(step.repeat(by as usize).trim_end());
        }
        x.tool("mouseup 1");
    });
}
#[test]
fn a_recording_is_cut_and_a_piece_is_pulled_slowly_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let home = home.path();
    let hand = std::cell::RefCell::new(hand(&mut w));
    let app = on_wayland(&w, home, Some(&hits(home)));
    a_first_cut(home, app, |keys| by_hand(&mut hand.borrow_mut(), keys), |(from, y), by| {
        let mut hand = hand.borrow_mut();
        let mut says = |line: &str| {
            hand.says(line);
            std::thread::sleep(Duration::from_millis(10));
        };
        says(&format!("move {from} {y}"));
        says("down");
        (1..=by).for_each(|n| says(&format!("move {} {y}", from + n)));
        says("up");
    });
}
#[test]
fn a_device_is_kept_moved_and_replaced_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&tone(home.path())));
    a_first_device(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_device_is_kept_moved_and_replaced_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&tone(home.path())));
    a_first_device(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_plugin_crashes_and_comes_back_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = plugins();
    let app = on_x(&x, home.path(), Some(&tone(home.path())));
    a_first_plugin(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_plugin_crashes_and_comes_back_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = plugins();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&tone(home.path())));
    a_first_plugin(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_song_goes_out_and_comes_back_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&song(home.path())));
    a_first_exchange(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_song_goes_out_and_comes_back_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&song(home.path())));
    a_first_exchange(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_melody_is_changed_and_written_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&song(home.path())));
    a_first_melody(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_melody_is_changed_and_written_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&song(home.path())));
    a_first_melody(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_key_and_a_button_are_kept_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let (home, song) = (home.path(), tone(home.path()));
    a_first_habit(home, || on_x(&x, home, Some(&song)), |keys| by_x(&x, keys));
}
#[test]
fn a_key_and_a_button_are_kept_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let (home, song) = (home.path(), tone(home.path()));
    let mut hand = hand(&mut w);
    let press = |keys: &[&str]| by_hand(&mut hand, keys);
    a_first_habit(home, || on_wayland(&w, home, Some(&song)), press);
}
#[test]
fn notes_and_audio_become_one_clip_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&song(home.path())));
    a_first_join(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn notes_and_audio_become_one_clip_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&song(home.path())));
    a_first_join(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_device_comes_and_goes_while_the_song_plays_on_x11() {
    let (Some(x), Some((home, dir))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let app = on_x(&x, home.path(), Some(&busy(home.path())));
    a_first_change(home.path(), &dir, app, |keys| by_x(&x, keys));
}
#[test]
fn a_device_comes_and_goes_while_the_song_plays_on_wayland() {
    let (Some(mut w), Some((home, dir))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&busy(home.path())));
    a_first_change(home.path(), &dir, app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn a_thousand_tracks_are_played_changed_and_saved_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let app = on_x(&x, home.path(), Some(&crowded(home.path())));
    a_first_crowd(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_thousand_tracks_are_played_changed_and_saved_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&crowded(home.path())));
    a_first_crowd(home.path(), app, |keys| by_hand(&mut hand, keys));
}
#[test]
fn the_tour_is_followed_to_its_end_on_x11() {
    let (Some(x), Some((home, _))) = (Xvfb::open("1500x950x24"), home()) else {
        return;
    };
    let home = home.path();
    a_first_start(home, || on_x(&x, home, None), |keys| by_x(&x, keys));
}
#[test]
fn the_tour_is_followed_to_its_end_on_wayland() {
    let (Some(mut w), Some((home, _))) = (Sway::sized(1500, 950), home()) else {
        return;
    };
    let (home, mut hand) = (home.path(), hand(&mut w));
    let press = |keys: &[&str]| by_hand(&mut hand, keys);
    a_first_start(home, || on_wayland(&w, home, None), press);
}
