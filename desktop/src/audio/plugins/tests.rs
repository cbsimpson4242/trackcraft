// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs synthetic gain and synthesizer plugins, compiled with the C compiler Rust links with.
use super::*;
use tempfile::{tempdir, TempDir};

mod carried;
mod modulated;
mod over;

/// Not a test of its own: `Link::spawn` starts the test binary with this filter.
#[test]
fn helper_entry() {
    if std::env::var_os("TRACKCRAFT_PLUGIN_HELPER").is_some() {
        helper::run();
    }
}

/// Compile one of the fixtures that need no options, or a single one.
pub(super) fn compile(dir: &Path, source: &str, name: &str) -> PathBuf {
    compile_with(dir, source, name, "-DPLAIN")
}
pub(crate) fn compile_with(dir: &Path, source: &str, name: &str, flag: &str) -> PathBuf {
    let path = dir.join(name);
    let output = if name.ends_with(".vst3") {
        let code = path.join(format!("Contents/{}-linux", std::env::consts::ARCH));
        fs::create_dir_all(&code).unwrap();
        code.join("Plugin.so")
    } else {
        path.clone()
    };
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/plugins")
        .join(source);
    let status = Command::new("cc")
        .args(["-std=c11", "-O1", "-shared", "-fPIC", "-fvisibility=hidden"])
        .args(["-D_DEFAULT_SOURCE", "-Wall", "-Werror"])
        .args(["-Wno-unused-const-variable", "-Wno-unused-variable", flag])
        .arg(source)
        .arg("-o")
        .arg(output)
        .arg("-lm")
        .status()
        .unwrap();
    assert!(status.success());
    fs::canonicalize(path).unwrap()
}
pub(super) fn build(dir: &Path, kind: &str, flags: &[&str]) -> PathBuf {
    let path = dir.join(format!("Gain.{kind}"));
    let output = if kind == "vst3" {
        let code = path.join(format!("Contents/{}-linux", std::env::consts::ARCH));
        fs::create_dir_all(&code).unwrap();
        code.join("Gain.so")
    } else {
        path.clone()
    };
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../tests/plugins/gain_{kind}.c"));
    let status = Command::new("cc")
        .args([
            "-std=c11",
            "-O1",
            "-shared",
            "-fPIC",
            "-fvisibility=hidden",
            "-Wall",
            "-Werror",
        ])
        .args(flags)
        .arg(source)
        .arg("-o")
        .arg(output)
        .status()
        .unwrap();
    assert!(status.success());
    fs::canonicalize(path).unwrap()
}
pub(crate) fn setup() -> TempDir {
    let dir = tempdir().unwrap();
    use_config(&dir.path().join("config"));
    dir
}
/// Plain gain 0 to 4 in CLAP, normalized in VST3.
fn gain(p: &Plugin, plain: f64) -> f64 {
    plain * p.params()[0].max / 4.
}
fn signal(frames: usize) -> Vec<f32> {
    (0..frames * 2)
        .map(|i| (i % 37) as f32 / 64. - 0.25)
        .collect()
}
fn scaled(pcm: &[f32], by: f32) -> Vec<f32> {
    pcm.iter().map(|x| x * by).collect()
}

#[test]
fn hosts_parameters_and_state_for_both_formats() -> Result<()> {
    fn assert_send<T: Send>() {}
    assert_send::<Host>();
    for (kind, flags) in [("clap", &[][..]), ("vst3", &[]), ("vst3", &["-DSINGLE"])] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), kind, flags))?;
        assert!(plugin.approved());
        assert_eq!(plugin.name(), "Test Gain");
        assert_eq!(plugin.params().len(), 1);
        assert_eq!(plugin.params()[0].name, "Gain");
        assert_eq!(plugin.params()[0].value, gain(&plugin, 1.));

        let mut host = Host::open(&plugin)?;
        assert_eq!(host.latency(), 17);
        for frames in [256, 1, 119] {
            let input = signal(frames);
            let mut pcm = input.clone();
            host.process(&mut pcm)?;
            assert_eq!(pcm, input);
        }
        host.set(7, gain(&plugin, 2.))?;
        let mut pcm = signal(256);
        host.process(&mut pcm)?;
        assert_eq!(pcm, scaled(&signal(256), 2.));
        host.locate(96000, 93.)?;
        let mut pcm = signal(5);
        host.process(&mut pcm)?;
        assert_eq!(pcm, scaled(&signal(5), 2.));
        // A caller's mistake is not the plugin's fault.
        assert!(host.process(&mut []).is_err());
        assert!(host.process(&mut [0.; 3]).is_err());
        assert!(host.process(&mut [0.; 514]).is_err());
        host.process(&mut [0.; 512])?;

        // Instances are independent; edits persist through a session document.
        let mut edited = plugin.clone();
        edited.set(7, gain(&plugin, 0.5))?;
        assert!(edited.set(8, 0.).is_err() && edited.set(7, f64::NAN).is_err());
        let text = serde_json::to_string(&edited)?;
        let edited: Plugin = serde_json::from_str(&text)?;
        let mut pcm = signal(64);
        Host::open(&edited)?.process(&mut pcm)?;
        assert_eq!(pcm, scaled(&signal(64), 0.5));

        // Folding the edit into the state gives the same sound.
        let folded = edited.refresh()?;
        assert_eq!(folded.params()[0].base, gain(&plugin, 0.5));
        assert_ne!(folded.state, plugin.state);
        let mut pcm = signal(64);
        Host::open(&folded)?.process(&mut pcm)?;
        assert_eq!(pcm, scaled(&signal(64), 0.5));

        let mut damaged = folded.clone();
        damaged.state = State::new(&[1, 2, 3]);
        assert!(Host::open(&damaged).is_err());
    }
    Ok(())
}

#[test]
fn only_locally_approved_unchanged_binaries_open() -> Result<()> {
    for kind in ["clap", "vst3"] {
        let dir = setup();
        let path = build(dir.path(), kind, &[]);
        let received = Plugin::approve(&path)?;
        assert_eq!(Plugin::approve_all(&path)?, std::slice::from_ref(&received));

        // Another computer: same document, no approval.
        use_config(&dir.path().join("other"));
        assert!(!received.approved());
        let error = format!("{:#}", Host::open(&received).err().unwrap());
        assert!(error.contains("not approved"), "{error}");
        received.approve_existing()?;
        Host::open(&received)?;
        received.revoke()?;
        assert!(!received.approved());

        Plugin::approve(&path)?;
        assert!(received.approved());
        let mut other = received.clone();
        other.path = path.join("../").join(path.file_name().unwrap());
        assert!(!other.approved());
        build(dir.path(), kind, &["-DCRASH"]);
        assert!(!received.approved());
        assert!(Host::open(&received).is_err());
        fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path))?;
        assert!(!received.approved());
    }
    Ok(())
}

#[test]
fn crash_and_hang_are_contained() -> Result<()> {
    for kind in ["clap", "vst3"] {
        for (flag, message) in [("-DCRASH", "crashed"), ("-DHANG", "in time")] {
            let dir = setup();
            let plugin = Plugin::approve(&build(dir.path(), kind, &[flag]))?;
            let mut host = Host::open(&plugin)?;
            host.process(&mut signal(256))?;
            host.set(7, gain(&plugin, 4.))?;
            let mut pcm = signal(256);
            let start = Instant::now();
            let error = host.process(&mut pcm).unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
            assert!(start.elapsed() < BLOCK_TIMEOUT * 2);
            assert_eq!(pcm, signal(256));
            assert!(host.process(&mut pcm).is_err());
            // The project's description still works in a fresh child.
            Host::open(&plugin)?.process(&mut pcm)?;
        }
    }
    Ok(())
}

#[test]
fn instruments_play_sample_accurate_notes() -> Result<()> {
    // One key adds its velocity on the left, and that times key / 128 on the right.
    fn play(host: &mut Host, frames: usize, notes: &[(u16, u8, u8)]) -> Result<Vec<[f32; 2]>> {
        let mut pcm = vec![0.; frames * 2];
        host.process_notes(&mut pcm, notes)?;
        Ok(pcm.chunks_exact(2).map(|f| [f[0], f[1]]).collect())
    }
    fn all(block: &[[f32; 2]], value: [f32; 2]) -> bool {
        block.iter().all(|f| *f == value)
    }
    for (kind, flags) in [
        ("clap", &["-DSYNTH=0"][..]),
        ("clap", &["-DSYNTH=1"]),
        ("vst3", &["-DSYNTH=0"]),
        ("vst3", &["-DSYNTH=1"]),
        ("vst3", &["-DSYNTH=0", "-DSINGLE"]),
    ] {
        let dir = setup();
        let found = Plugin::approve_all(&build(dir.path(), kind, flags))?;
        let plugin = found.last().unwrap();
        assert_eq!(plugin.name(), "Test Gain");
        assert!(plugin.instrument());
        let text = serde_json::to_string(plugin)?;
        assert_eq!(&serde_json::from_str::<Plugin>(&text)?, plugin);

        let mut host = Host::open(plugin)?;
        assert_eq!(host.latency(), 17);
        assert!(all(&play(&mut host, 256, &[])?, [0.; 2]));
        // Out of order on purpose; the last frame of a block is reachable.
        let block = play(
            &mut host,
            256,
            &[(200, 32, 127), (3, 64, 127), (255, 64, 0)],
        )?;
        assert!(all(&block[..3], [0.; 2]));
        assert!(all(&block[3..200], [1., 0.5]));
        assert!(all(&block[200..255], [2., 0.75]));
        assert!(all(&block[255..], [1., 0.25]));
        // Held over blocks, with a parameter change at the start of the next.
        host.set(7, gain(plugin, 2.))?;
        assert!(all(&play(&mut host, 1, &[])?, [2., 0.5]));
        // Events at one offset keep their order.
        let block = play(
            &mut host,
            9,
            &[(4, 32, 0), (4, 32, 127), (8, 32, 127), (8, 32, 0)],
        )?;
        assert!(all(&block[..8], [2., 0.5]) && all(&block[8..], [0.; 2]));
        // The whole range of keys and velocities arrives.
        let block = play(&mut host, 2, &[(0, 0, 1), (1, 0, 0), (1, 127, 127)])?;
        assert_eq!(block, [[2. / 127., 0.], [2., 2. * 127. / 128.]]);

        // A caller's mistake is not the plugin's fault and changes nothing.
        for bad in [(2, 60, 1), (0, 128, 1), (0, 60, 128)] {
            assert!(play(&mut host, 2, &[bad]).is_err());
        }
        assert!(play(&mut host, 2, &[(0, 60, 1); MAX_NOTES + 1]).is_err());
        assert!(all(&play(&mut host, 2, &[])?, [2., 2. * 127. / 128.]));

        // A seek leaves no key hanging, and a new note at once is not cut off.
        host.locate(96000, 93.)?;
        assert!(all(&play(&mut host, 5, &[(0, 64, 127)])?, [2., 1.]));
        host.locate(0, 93.)?;
        let mut pcm = [0.5; 10];
        host.process(&mut pcm)?;
        assert_eq!(pcm, [0.; 10]);

        let mut edited = plugin.clone();
        edited.set(7, gain(plugin, 0.5))?;
        let folded = edited.refresh()?;
        assert!(folded.instrument());
        let block = play(&mut Host::open(&folded)?, 2, &[(1, 64, 127)])?;
        assert_eq!(block, [[0.; 2], [0.5, 0.25]]);

        // Mono instruments are heard on both sides.
        if kind == "clap" {
            assert_eq!(found[0].name(), "Test Mono");
            let block = play(&mut Host::open(&found[0])?, 2, &[(1, 64, 127)])?;
            assert_eq!(block, [[0.; 2], [1., 1.]]);
        } else {
            assert_eq!(found.len(), 1);
        }
    }
    Ok(())
}

/// The ways a plugin can be told what single notes do.
const FEELING: [(&str, &[&str]); 6] = [
    ("clap", &["-DSYNTH=0"]),
    ("clap", &["-DSYNTH=1"]),
    ("vst3", &["-DSYNTH=0", "-DFEEL=1"]),
    ("vst3", &["-DSYNTH=0", "-DFEEL=2"]),
    ("vst3", &["-DSYNTH=0", "-DFEEL=1", "-DSINGLE"]),
    ("vst3", &["-DSYNTH=0"]),
];
fn touch(at: u16, key: u8, lane: Lane, value: f32) -> Touch {
    Touch {
        at,
        key,
        lane,
        value,
    }
}
#[test]
fn single_notes_move_in_every_kind_of_instrument() -> Result<()> {
    for (kind, flags) in FEELING {
        let dir = setup();
        let found = Plugin::approve_all(&build(dir.path(), kind, flags))?;
        let mut host = Host::open(found.last().unwrap())?;
        let mut play = |frames: usize, notes: &[(u16, u8, u8)], touches: &[Touch]| {
            let mut pcm = vec![0.; frames * 2];
            host.process_touched(&mut pcm, notes, touches).unwrap();
            pcm.chunks_exact(2)
                .map(|f| [f[0], f[1]])
                .collect::<Vec<_>>()
        };
        let name = format!("{kind} {flags:?}");
        let near = |x: [f32; 2], y: [f32; 2]| {
            let apart = (x[0] - y[0]).abs().max((x[1] - y[1]).abs());
            assert!(apart < 1e-3, "{name}: {x:?}, not {y:?}");
        };
        // Which of them the plugin has a use for at all.
        let midi = flags.contains(&"-DSYNTH=1") || flags.contains(&"-DFEEL=2");
        let plain = kind == "vst3" && flags.len() == 1;
        let key = |k: f32| k / 128.;
        // A key held before anything moves.
        near(play(64, &[(0, 32, 127)], &[])[60], [1., key(32.)]);
        let block = play(
            256,
            &[(10, 64, 127)],
            &[
                // What the note starts with comes with its attack.
                touch(10, 64, Lane::Pitch, 12.),
                touch(100, 64, Lane::Pitch, -24.),
                touch(100, 32, Lane::Pressure, 0.5),
                touch(200, 64, Lane::Pressure, 1.),
            ],
        );
        let tuned = |by: f32| if plain { 64. } else { 64. + by };
        near(block[9], [1., key(32.)]);
        near(block[10], [2., key(32. + tuned(12.))]);
        near(block[99], [2., key(32. + tuned(12.))]);
        // The other key was struck before the channels were spread, and has
        // none of its own in a plugin that needs one.
        let press = if midi { 1. } else { 1.5 };
        near(block[100], [1. + press, key(32. * press + tuned(-24.))]);
        near(
            block[255],
            [2. + press, key(32. * press + 2. * tuned(-24.))],
        );
        // Let go and struck again: at rest, on whatever channel.
        let block = play(64, &[(0, 32, 0), (0, 64, 0), (0, 65, 127)], &[]);
        near(block[0], [1., key(65.)]);
        if !midi && !plain {
            let block = play(
                64,
                &[],
                &[
                    touch(0, 65, Lane::Gain, 0.5),
                    touch(16, 65, Lane::Pan, 1.),
                    touch(32, 65, Lane::Pan, -1.),
                    touch(48, 65, Lane::Pan, 0.),
                ],
            );
            near(block[15], [0.5, key(32.5)]);
            near(block[31], [0., key(32.5)]);
            near(block[47], [0.5, 0.]);
            near(block[48], [0.5, key(32.5)]);
            play(8, &[], &[touch(0, 65, Lane::Gain, 1.)]);
        }
        if !plain {
            let block = play(8, &[], &[touch(4, 65, Lane::Timbre, 1.)]);
            near(block[7], [2., key(65.) + 1.]);
        }
        // Several notes at once stay apart, and a seek lets go of them all.
        let notes = [(0, 65, 0), (0, 40, 127), (0, 50, 127), (0, 60, 127)];
        let block = play(
            16,
            &notes,
            &[
                touch(0, 40, Lane::Pitch, 1.),
                touch(0, 50, Lane::Pitch, 2.),
                touch(8, 60, Lane::Pitch, 4.),
            ],
        );
        let by = if plain { 0. } else { 3. };
        near(block[0], [3., key(150. + by)]);
        near(block[8], [3., key(150. + if plain { 0. } else { 7. })]);
        host.locate(0, 120.)?;
        let mut pcm = [0.; 8];
        host.process_notes(&mut pcm, &[])?;
        assert_eq!(pcm, [0.; 8], "{name}");
    }
    Ok(())
}

#[test]
fn a_track_sends_the_curves_of_its_notes_to_its_plugin() -> Result<()> {
    use crate::{
        audio::Graph,
        session::{self, expression::LIFE, Session},
    };
    for (kind, flags) in FEELING.into_iter().take(4) {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), kind, flags))?;
        let plugin = match kind {
            "clap" => Plugin::approve_all(plugin.path())?.pop().unwrap(),
            _ => plugin,
        };
        let mut q = session::Sequence::new(120, 1);
        q.notes = vec![session::Note {
            tick: 0,
            key: 64,
            len: session::BAR,
            velocity: 127,
            expression: Default::default(),
            ops: Default::default(),
        }];
        // Up an octave over the first half, and down two over the second.
        let bend = vec![(0, 0), (LIFE / 2, 1200), (LIFE, -1200)];
        q.notes[0].expression.draw(Lane::Pitch, bend);
        // An older end point stays out, as it always did.
        q.notes[0].expression.pressure = -80;
        for live in [false, true] {
            let mut q = q.clone();
            if live {
                q.fx = session::notefx::Chain(vec![session::notefx::Device::new(
                    session::notefx::Kind::Transpose,
                )]);
            }
            let v = session::Voice::Sine;
            let mut t = session::sequence_track("Key".into(), q, v, 0, &[])?;
            (t.lane.volume, t.lane.plugin) = (1., Some(plugin.clone()));
            let s = Session {
                master: 1.,
                tracks: vec![t],
                ..Session::default()
            };
            for start in [0u64, 30_000, 70_011] {
                let mut graph = Graph::new(&s, start, false)?;
                let mut buf = [[0.; 2]; super::super::BLOCK];
                let mut at = start;
                while at < start + 20_000 {
                    let n = graph.block(&mut buf)?;
                    for (i, y) in buf[..n].iter().enumerate().step_by(37) {
                        // The fixture says that it is 17 frames late.
                        let t = (at + i as u64 + 17) as f32 / 96_000.;
                        let want = if t < 0.5 {
                            t * 24.
                        } else {
                            12. - (t - 0.5) * 48.
                        };
                        let got = y[1] / y[0] * 128. - 64.;
                        let apart = (got - want).abs();
                        assert!(apart < 0.06, "{kind} {flags:?}: {got}, not {want} at {t}");
                        assert!((y[0] - 1.).abs() < 1e-6);
                    }
                    at += n as u64;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn effects_refuse_notes_and_keep_their_document() -> Result<()> {
    for kind in ["clap", "vst3"] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), kind, &[]))?;
        assert!(!plugin.instrument());
        assert!(!serde_json::to_string(&plugin)?.contains("instrument"));
        let mut host = Host::open(&plugin)?;
        let mut pcm = signal(4);
        assert!(host.process_notes(&mut pcm, &[(0, 60, 100)]).is_err());
        host.process_notes(&mut pcm, &[])?;
        assert_eq!(pcm, signal(4));
        // A document cannot turn an effect into an instrument.
        let mut forged = plugin.clone();
        forged.instrument = true;
        let error = Host::open(&forged).err().unwrap().to_string();
        assert!(error.contains("not an instrument"), "{error}");
    }
    Ok(())
}

#[test]
fn instrument_crash_and_hang_are_contained() -> Result<()> {
    for kind in ["clap", "vst3"] {
        for (flag, message) in [("-DCRASH", "crashed"), ("-DHANG", "in time")] {
            let dir = setup();
            let plugin = Plugin::approve(&build(dir.path(), kind, &["-DSYNTH=0", flag]))?;
            let mut host = Host::open(&plugin)?;
            host.set(7, gain(&plugin, 4.))?;
            let mut pcm = [0.25; 8];
            let error = host.process_notes(&mut pcm, &[(1, 60, 100)]).unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(pcm, [0.25; 8]);
            assert!(host.process_notes(&mut pcm, &[]).is_err());
            Host::open(&plugin)?.process_notes(&mut pcm, &[(1, 60, 100)])?;
        }
    }
    Ok(())
}

#[test]
fn helper_rejects_malformed_blocks() -> Result<()> {
    fn message(count: u32, notes: &[[u8; 4]], frames: usize) -> Vec<u8> {
        let mut data = count.to_ne_bytes().to_vec();
        data.extend(notes.concat());
        data.extend(vec![0; frames * 8]);
        data
    }
    let note = |at: u16, key, velocity| {
        let [a, b] = at.to_ne_bytes();
        [a, b, key, velocity]
    };
    let dir = setup();
    let synth = Plugin::approve(&build(dir.path(), "clap", &["-DSYNTH=0"]))?;
    let other = dir.path().join("effect");
    fs::create_dir(&other)?;
    let effect = Plugin::approve(&build(&other, "clap", &[]))?;
    let good = message(1, &[note(1, 60, 1)], 2);
    let mut host = Host::open(&synth)?;
    assert_eq!(
        host.link()
            .request(helper::PROCESS, &good, BLOCK_TIMEOUT)?
            .len(),
        16
    );
    for (plugin, bad) in [
        (&effect, good),
        (&synth, vec![]),
        (&synth, message(u32::MAX, &[], 2)),
        (&synth, message(2, &[], 0)),
        (&synth, message(1, &[note(2, 60, 1)], 2)),
        (&synth, message(1, &[note(0, 128, 1)], 2)),
        (&synth, message(1, &[note(0, 60, 128)], 2)),
        (&synth, message(2, &[note(1, 60, 1), note(0, 60, 0)], 2)),
        (&synth, message(0, &[], MAX_FRAMES + 1)),
    ] {
        let mut host = Host::open(plugin)?;
        let error = host
            .link()
            .request(helper::PROCESS, &bad, BLOCK_TIMEOUT)
            .unwrap_err();
        assert!(error.to_string().contains("Invalid"), "{error}");
    }
    // Changes come first, each with its frame, parameter and value.
    let changed = |count: u32, list: &[(u16, f64)], frames: usize| {
        let mut data = count.to_ne_bytes().to_vec();
        for (at, value) in list {
            data.extend(at.to_ne_bytes());
            data.extend(7u32.to_ne_bytes());
            data.extend(value.to_ne_bytes());
        }
        data.extend(message(0, &[], frames));
        data
    };
    let good = changed(2, &[(0, 1.), (1, 2.)], 2);
    let reply = host
        .link()
        .request(helper::AUTOMATE, &good, BLOCK_TIMEOUT)?;
    assert_eq!(reply.len(), 16);
    for bad in [
        vec![],
        changed(u32::MAX, &[], 2),
        changed(1, &[], 0),
        changed(1, &[(2, 1.)], 2),
        changed(1, &[(0, f64::NAN)], 2),
        changed(2, &[(1, 1.), (0, 1.)], 2),
    ] {
        let mut host = Host::open(&effect)?;
        let error = host
            .link()
            .request(helper::AUTOMATE, &bad, BLOCK_TIMEOUT)
            .unwrap_err();
        assert!(error.to_string().contains("Invalid"), "{error}");
    }
    Ok(())
}

#[test]
fn unusable_files_are_never_approved() -> Result<()> {
    let dir = setup();
    for name in ["Broken.clap", "Broken.vst3", "Broken.so"] {
        let path = dir.path().join(name);
        fs::write(&path, b"not a plugin")?;
        assert!(Plugin::approve(&path).is_err());
    }
    assert!(Plugin::approve(&dir.path().join("Missing.clap")).is_err());
    assert!(approvals()?.is_empty());
    Ok(())
}

#[test]
fn candidates_are_sorted_unique_and_not_loaded() -> Result<()> {
    let dir = tempdir()?;
    let root = fs::canonicalize(dir.path())?;
    let vendor = root.join("vendor");
    let bundle = root.join("B.vst3");
    let code = bundle.join(format!("Contents/{}-linux", std::env::consts::ARCH));
    fs::create_dir_all(&vendor)?;
    fs::create_dir_all(&code)?;
    fs::create_dir_all(root.join("Windows.vst3/Contents/x86_64-win"))?;
    fs::write(code.join("Other.so"), b"")?;
    fs::write(vendor.join("A.clap"), b"")?;
    fs::write(root.join("Z.clap"), b"")?;
    fs::write(root.join("notes.txt"), b"")?;
    std::os::unix::fs::symlink(vendor.join("A.clap"), root.join("Link.clap"))?;
    std::os::unix::fs::symlink(&root, vendor.join("loop"))?;
    let expected = [bundle, root.join("Z.clap"), vendor.join("A.clap")];
    assert_eq!(find(&[root.clone(), vendor, root.join("none")]), expected);
    let all = candidates()?;
    assert!(all.windows(2).all(|w| w[0] < w[1]));
    Ok(())
}

#[test]
fn state_text_round_trips() {
    use state::{decode, encode};
    for n in 0..70 {
        let data: Vec<u8> = (0..n).map(|i: u8| i.wrapping_mul(151)).collect();
        assert_eq!(decode(&encode(&data)).unwrap(), data);
    }
    assert_eq!(encode(b"gain"), "Z2Fpbg==");
    assert!(decode("abc").is_err() && decode("ab*=").is_err());
}

#[test]
fn compensation_aligns_seeks_and_loop_wraps() -> Result<()> {
    use crate::{
        audio::{Graph, BLOCK},
        session::Session,
    };
    let dir = setup();
    let mut s = Session::demo()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.clips[0].len = 1033;
    let mut dry = Graph::new(&s, 872, true)?;
    let plug = Plugin::approve(&build(dir.path(), "clap", &["-DACTUAL_DELAY"]))?;
    s.tracks[0].lane.plugin = Some(plug);
    let path = dir.path().join("insert.tcs");
    s.save(&path, false)?;
    let loaded = Session::open(&path)?;
    let mut wet = Graph::new(&loaded, 872, true)?;
    let mut a = [[0.; 2]; BLOCK];
    let mut b = a;
    for _ in 0..9 {
        assert_eq!(dry.block(&mut a)?, wet.block(&mut b)?);
        assert!(a.iter().flatten().any(|&x| x != 0.));
        assert_eq!(a, b);
    }
    Ok(())
}

#[test]
fn arranged_instruments_follow_mute_seek_and_pan() -> Result<()> {
    use crate::{
        audio::{Graph, BLOCK},
        session::Session,
    };
    for format in ["clap", "vst3"] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), format, &["-DSYNTH=0"]))?;
        let mut s = Session::default();
        let mut t = crate::session::pattern(120, vec![(0, 64, 127)])?;
        t.lane.plugin = Some(plugin);
        t.lane.pan_curve = vec![(0, 1.)];
        s.tracks.push(t);
        let mut out = [[0.; 2]; BLOCK];
        let mut g = Graph::new(&s, 200, false)?;
        g.block(&mut out)?;
        assert!(
            out.iter().all(|f| f[0].abs() < 1e-7 && f[1] > 0.),
            "{format} {:?} {:?} {:?}",
            out[0],
            out[31],
            out[255]
        );
        s.tracks[0].lane.clips[0].silent = true;
        Graph::new(&s, 200, false)?.block(&mut out)?;
        assert!(out.iter().flatten().all(|&x| x == 0.));
    }
    Ok(())
}

#[test]
fn curves_reach_plugins_on_their_frame() -> Result<()> {
    use crate::{
        audio::{
            automation::{self, Owner, Param, Point, Shape},
            tests::render,
        },
        session::{self, Session},
    };
    let left =
        |s: &Session| -> Result<Vec<f32>> { Ok(render(s)?.iter().step_by(2).copied().collect()) };
    let track = Owner::Track(0);
    const LEN: u64 = 5000;
    // Gain 1, then down to a half in a line, held, up at once, and a bend.
    let curve = [
        (0, 0.25, Shape::Hold),
        (700, 0.25, Shape::Linear),
        (1900, 0.125, Shape::Hold),
        (2700, 0.5, Shape::Hold),
        (3001, 0.75, Shape::Curve(0.5)),
        (4001, 0.25, Shape::Linear),
    ]
    .map(|(at, v, shape)| Point::new(at, v, shape));
    for (format, flags) in [
        ("clap", &["-DACTUAL_DELAY"][..]),
        ("vst3", &[]),
        ("vst3", &["-DSINGLE"]),
        ("clap", &["-DSYNTH=0"]),
        ("vst3", &["-DSYNTH=0"]),
    ] {
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), format, flags))?;
        let synth = plugin.instrument();
        let mut s = Session {
            master: 1.,
            ..Session::default()
        };
        if synth {
            // One key held from the start: its velocity is the signal.
            let mut q = session::Sequence::new(120, 1);
            q.notes = vec![session::Note {
                tick: 0,
                key: 64,
                len: session::BAR,
                velocity: 127,
                expression: Default::default(),
                ops: Default::default(),
            }];
            let v = session::Voice::Sine;
            s.tracks
                .push(session::sequence_track("Key".into(), q, v, 0, &[])?);
        } else {
            s.tracks.push(session::create("Level".into(), |w| {
                for _ in 0..LEN * 2 {
                    w.write_sample(0.5f32)?;
                }
                Ok(())
            })?);
        }
        let l = &mut s.tracks[0].lane;
        l.volume = 1.;
        l.clips[0].len = LEN;
        l.plugin = Some(plugin.clone());
        let level = if synth { 1. } else { 0.5 };
        let param = Param::Plugin {
            plugin: plugin.id().into(),
            id: 7,
        };
        assert!(automation::list(&s, track).contains(&param));
        automation::store(&mut s, track, &param, curve.to_vec())?;
        // The effect says that it delays by 17 frames, but only one does. The
        // others are therefore heard that much early, gain and all.
        let early = if flags.contains(&"-DACTUAL_DELAY") {
            0
        } else {
            17
        };
        let gain = |f: u64| automation::value(&curve, f + early).unwrap() * 4.;
        let whole = left(&s)?;
        assert_eq!(whole.len() as u64, LEN);
        for (f, x) in whole[..LEN as usize - 17].iter().enumerate() {
            let f = f as u64;
            // CLAP takes steps at most sixteen frames wide, VST3 draws the
            // line between them. Holds and corners are exact in both.
            let slope = (f.saturating_sub(16)..=f)
                .map(|g| (gain(g) - gain(f)).abs())
                .fold(0f32, f32::max);
            let at = f + early;
            let held = at <= 700 || (1900..3001).contains(&at) || at >= 4001;
            let room = match format {
                _ if held => 1e-6,
                "clap" => slope,
                _ => slope * 0.15,
            };
            let want = gain(f) * level;
            assert!(
                (x - want).abs() <= room * level + 1e-6,
                "{format} {flags:?} frame {f}: {x} for {want}"
            );
        }
        // From the middle of a line, a hold and a bend.
        // Blocks fall elsewhere, and with them a step of the CLAP or so.
        let near = if format == "clap" { 0.06 } else { 0.005 };
        for from in [1000, 2500, 2690, 3500] {
            let mut graph = crate::audio::Graph::new(&s, from, true)?;
            let mut out = [[0.; 2]; crate::audio::BLOCK];
            for block in 0..2 {
                graph.block(&mut out)?;
                for (i, f) in out.iter().enumerate() {
                    let at = from as usize + block * out.len() + i;
                    let d = (f[0] - whole[at]).abs();
                    assert!(d < near, "{format} from {from}, frame {at}: {d}");
                }
            }
        }
        // Around the loop, with every value there again from its first frame.
        let mut graph = crate::audio::Graph::new(&s, LEN - 100, true)?;
        let mut out = [[0.; 2]; crate::audio::BLOCK];
        graph.block(&mut out)?;
        for (i, f) in out[100..].iter().enumerate() {
            assert!((f[0] - whole[i]).abs() < 1e-6, "{format} loop frame {i}");
        }
        // Another plugin with a parameter of the same number is not meant.
        let mut other = s.clone();
        let p = other.tracks[0].lane.plugin.as_mut().unwrap();
        p.id = "something.else".into();
        assert!(automation::info(&other, track, &param).is_none());
        // No plugin at all leaves the curve without effect.
        other.tracks[0].lane.plugin = None;
        assert!(left(&other)?.iter().any(|x| *x != 0.));
        assert_eq!(automation::curves(&other, track).len(), 1);
    }
    Ok(())
}

/// A private X server, so that no window reaches the user's desktop.
pub(crate) struct Screen(Child);
impl Screen {
    /// `None`, with a note, on computers without Xvfb. The editor tests that need
    /// no window run everywhere.
    pub(crate) fn open() -> Option<Self> {
        let server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "1024x768x24"])
            // Without this it starts over when its last window closes, and
            // drops an editor that connects at that moment.
            .args(["-nolisten", "tcp", "-noreset"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        let mut server = match server {
            Ok(server) => Self(server),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                eprintln!("SKIPPED: Xvfb is not installed");
                return None;
            }
            Err(e) => panic!("{e}"),
        };
        let mut number = String::new();
        let mut byte = [0];
        let out = server.0.stdout.as_mut().unwrap();
        while out.read(&mut byte).unwrap() == 1 && byte != *b"\n" {
            number.push(byte[0] as char);
        }
        assert!(!number.is_empty(), "Xvfb did not start");
        DISPLAY.with(|d| *d.borrow_mut() = Some(format!(":{number}")));
        Some(server)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        // Asked politely, it removes its socket and lock file.
        let group = format!("-{}", self.0.id());
        let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
        let _ = self.0.wait();
    }
}

const FORMATS: [(&str, &[&str]); 3] = [("clap", &[]), ("vst3", &[]), ("vst3", &["-DSINGLE"])];
pub(super) fn editable(dir: &TempDir, kind: &str, mode: u8, flags: &[&str]) -> Result<Plugin> {
    let mode = format!("-DEDITOR={mode}");
    let flags = [&[mode.as_str()], flags].concat();
    Plugin::approve(&build(dir.path(), kind, &flags))
}

#[test]
fn editors_return_the_edited_settings() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    // The fixture checks sizes, timers, descriptors and teardown on its own.
    for (kind, flags) in FORMATS {
        for (mode, more) in [(1, &[][..]), (7, &[]), (1, &["-DSYNTH=0"])] {
            let dir = setup();
            let flags = [flags, more].concat();
            let plugin = editable(&dir, kind, mode, &flags)?;
            let mut playing = Host::open(&plugin)?;
            let edited = plugin.edit()?;
            assert_eq!(edited.params()[0].value, gain(&plugin, 2.));
            assert_eq!(edited.params()[0].base, gain(&plugin, 2.));
            assert_ne!(edited.state, plugin.state);
            assert_eq!(edited.name(), plugin.name());
            assert_eq!(edited.instrument(), plugin.instrument());
            assert!(edited.approved());
            // The instance that plays keeps its settings until it is replaced.
            if !plugin.instrument() {
                let mut pcm = signal(64);
                playing.process(&mut pcm)?;
                assert_eq!(pcm, signal(64));
                Host::open(&edited)?.process(&mut pcm)?;
                assert_eq!(pcm, scaled(&signal(64), 2.));
            }
        }
    }
    Ok(())
}

#[test]
fn editing_starts_from_unsaved_parameters() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    for (kind, flags) in FORMATS {
        let dir = setup();
        let mut plugin = editable(&dir, kind, 5, flags)?;
        plugin.set(7, gain(&plugin, 0.5))?;
        let mut host = Host::launch(&plugin, true)?;
        host.show("Two\nlines and \u{e9}")?;
        // A second window for one instance is refused.
        assert!(host.show("again").is_err());

        let mut host = Host::launch(&plugin, true)?;
        host.show("")?;
        host.link().request(helper::DETACH, &[], OPEN_TIMEOUT)?;
        host.process(&mut [0.; 2])?;
        let edited = host.snapshot(plugin.path.clone(), plugin.id.clone(), plugin.name())?;
        assert_eq!(edited.params()[0].base, gain(&plugin, 0.5));
    }
    Ok(())
}

#[test]
fn editing_has_no_time_limit() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    let dir = setup();
    let plugin = editable(&dir, "clap", 6, &[])?;
    let start = Instant::now();
    assert_eq!(plugin.edit()?.params()[0].value, gain(&plugin, 2.));
    assert!(start.elapsed() > OPEN_TIMEOUT);
    Ok(())
}

fn stuck_editor(mode: u8) -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    for kind in ["clap", "vst3"] {
        let dir = setup();
        let plugin = editable(&dir, kind, mode, &[])?;
        let start = Instant::now();
        let error = format!("{:#}", plugin.edit().unwrap_err());
        assert!(error.contains("in time"), "{error}");
        assert!(start.elapsed() < OPEN_TIMEOUT * 2);
        Host::open(&plugin)?.process(&mut signal(4))?;
    }
    Ok(())
}
#[test]
fn an_editor_stuck_while_opening_is_ended() -> Result<()> {
    stuck_editor(3)
}
#[test]
fn an_editor_stuck_while_closing_is_ended() -> Result<()> {
    stuck_editor(4)
}

#[test]
fn failing_editors_are_contained() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    for kind in ["clap", "vst3"] {
        for (mode, message) in [(2, "crashed"), (8, "cannot show its editor")] {
            let dir = setup();
            let plugin = editable(&dir, kind, mode, &[])?;
            let error = format!("{:#}", plugin.edit().unwrap_err());
            assert!(error.contains(message), "{error}");
            Host::open(&plugin)?.process(&mut signal(4))?;
        }
        let dir = setup();
        let plugin = Plugin::approve(&build(dir.path(), kind, &[]))?;
        let error = format!("{:#}", plugin.edit().unwrap_err());
        assert!(error.contains("has no editor"), "{error}");
    }
    Ok(())
}

#[test]
fn an_open_editor_ends_with_its_connection() -> Result<()> {
    let Some(_screen) = Screen::open() else {
        return Ok(());
    };
    for kind in ["clap", "vst3"] {
        let dir = setup();
        let plugin = editable(&dir, kind, 5, &[])?;
        let mut host = Host::launch(&plugin, true)?;
        host.show("Gain")?;
        host.link()
            .write(&[helper::RUN, 0, 0, 0, 0], BLOCK_TIMEOUT)?;
        // It stays open by itself. Nothing is to come, so there is nothing to
        // wait for.
        thread::sleep(Duration::from_millis(200));
        assert!(host.link().process.status().is_none());
        // Checks for an orderly exit, which includes the editor's teardown.
        drop(host);
    }
    Ok(())
}

#[test]
fn editors_need_approval_a_display_and_an_editing_process() -> Result<()> {
    for kind in ["clap", "vst3"] {
        let dir = setup();
        let plugin = editable(&dir, kind, 1, &[])?;
        let error = format!("{:#}", plugin.edit().unwrap_err());
        // Which one depends on the computer.
        assert!(
            error.contains("X11 display") || error.contains("libX11"),
            "{error}"
        );
        for op in [helper::EDIT, helper::RUN] {
            let mut host = Host::open(&plugin)?;
            let error = host.link().request(op, &[], BLOCK_TIMEOUT).unwrap_err();
            assert!(error.to_string().contains("editing"), "{error}");
        }
        plugin.revoke()?;
        let error = format!("{:#}", plugin.edit().unwrap_err());
        assert!(error.contains("not approved"), "{error}");
    }
    Ok(())
}

/// Whatever comes behind a plug-in or a device with a latency follows its
/// curves with the sound that is there, and so does a plug-in behind such a
/// device.
#[test]
fn curves_around_latencies_act_when_their_sound_is_heard() -> Result<()> {
    use crate::{
        audio::{
            automation::{self, Owner, Param, Point, Shape},
            sound,
            tests::render,
        },
        session::{self, Session},
    };
    const LEN: u64 = 9_000;
    let track = Owner::Track(0);
    let steps = |list: &[(u64, f32)]| -> Vec<Point> {
        let point = |&(at, v): &(u64, f32)| Point::new(at, v, Shape::Hold);
        list.iter().map(point).collect()
    };
    let patch = |kinds: &[sound::Kind]| -> Result<sound::Patch> {
        let mut p = sound::Patch {
            enabled: true,
            ..Default::default()
        };
        for kind in kinds {
            let mut m = sound::Module::new(*kind);
            if *kind == sound::Kind::PitchPlus {
                let at = kind.specs().iter().position(|s| s.name == "Pitch");
                m.params[at.context("no pitch")?] = 0.;
            }
            p.insert(p.len().checked_sub(1), m)?;
        }
        Ok(p)
    };
    let gain_of = |module| Param::Module {
        module,
        kind: sound::Kind::Gain,
        param: 0,
    };

    // An instrument that says it is 17 frames late. This one is not, so its
    // sound comes that much early, and the steps behind it do not.
    let dir = setup();
    let plugin = Plugin::approve(&build(dir.path(), "clap", &["-DSYNTH=0"]))?;
    let mut q = session::Sequence::new(120, 1);
    q.notes = vec![session::Note {
        tick: 0,
        key: 64,
        len: session::BAR,
        velocity: 127,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let key = session::sequence_track("Key".into(), q, session::Voice::Sine, 0, &[])?;
    s.tracks.push(key);
    let l = &mut s.tracks[0].lane;
    l.volume = 1.;
    l.clips[0].len = LEN;
    l.plugin = Some(plugin);
    l.sound = patch(&[sound::Kind::Gain])?;
    let curve = steps(&[(0, 0.5), (1003, 0.25), (2200, 0.5)]);
    automation::store(&mut s, track, &Param::Gain, curve)?;
    let mix = render(&s)?;
    let heard = |f: usize| mix[f * 2];
    assert_eq!([heard(500), heard(1002)], [1., 1.]);
    assert_eq!([heard(1003), heard(2199), heard(2200)], [0.5, 0.5, 1.]);
    automation::remove(&mut s, track, &Param::Gain);
    let db = |v: f32| sound::Kind::Gain.specs()[0].norm(v);
    let curve = steps(&[(0, db(0.)), (3200, db(-60.))]);
    automation::store(&mut s, track, &gain_of(0), curve)?;
    let mix = render(&s)?;
    // The rack looks at its settings every 16 frames of what comes in.
    assert!((mix[3183 * 2] - 1.).abs() < 1e-4, "{}", mix[3183 * 2]);
    assert!(mix[3216 * 2] < 0.9 && mix[3300 * 2] < 2e-3);

    // An effect that delays, alone and behind a device that delays more.
    let plugin = Plugin::approve(&build(dir.path(), "clap", &["-DACTUAL_DELAY"]))?;
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks.push(session::create("Level".into(), |w| {
        for n in 0..LEN {
            let x = (n * 7919 % 601) as f32 / 1200.;
            w.write_sample(x)?;
            w.write_sample(-x)?;
        }
        Ok(())
    })?);
    let param = Param::Plugin {
        plugin: plugin.id().into(),
        id: 7,
    };
    let l = &mut s.tracks[0].lane;
    l.volume = 1.;
    l.plugin = Some(plugin);
    let curve = vec![
        Point::new(0, 0.25, Shape::Linear),
        Point::new(3007, 0.5, Shape::Hold),
        Point::new(5005, 0.125, Shape::Linear),
    ];
    automation::store(&mut s, track, &param, curve)?;
    let curve = steps(&[(0, 0.5), (1003, 0.25), (7200, 0.5)]);
    automation::store(&mut s, track, &Param::Gain, curve)?;
    s.timing(session::Marker {
        frame: 4_001,
        bpm: 97.into(),
        meter: 4,
    })?;
    let plain = render(&s)?;
    s.tracks[0].lane.sound = patch(&[sound::Kind::PitchPlus])?;
    assert_eq!(s.tracks[0].lane.sound.latency(), 2048);
    let late = render(&s)?;
    assert_eq!(plain.len(), late.len());
    for (i, (a, b)) in plain.iter().zip(&late).enumerate() {
        assert!((a - b).abs() < 2e-3, "frame {}: {a} {b}", i / 2);
    }
    Ok(())
}

/// Every instance is reached by one thread at a time, whichever it is, and
/// plays the same for any number of them.
#[test]
fn hosted_plugins_sound_the_same_on_any_number_of_threads() -> Result<()> {
    use crate::{
        audio::{automation, graph_tests::assert_same, routing::Output},
        session::{self, Session},
    };
    let dir = setup();
    let gains = [
        build(dir.path(), "clap", &["-DACTUAL_DELAY"]),
        build(dir.path(), "vst3", &[]),
    ];
    let gains = gains.map(|p| Plugin::approve(&p).unwrap());
    let others = [tempdir()?, tempdir()?];
    let synths = [("clap", &others[0]), ("vst3", &others[1])]
        .map(|(kind, dir)| Plugin::approve(&build(dir.path(), kind, &["-DSYNTH=0"])).unwrap());
    let mut s = Session::demo()?;
    let bus = s.routing.add("Group")?;
    for (i, plugin) in gains.iter().cycle().take(6).enumerate() {
        let mut t = s.tracks[i % s.tracks.len()].clone();
        let mut plugin = plugin.clone();
        plugin.set(plugin.params()[0].id, gain(&plugin, 0.5 + i as f64 * 0.2))?;
        t.lane.plugin = Some(plugin);
        t.lane.clips.iter_mut().for_each(|c| c.start += i as u64);
        s.tracks.push(t);
    }
    for (i, plugin) in synths.iter().cycle().take(4).enumerate() {
        let mut t = session::pattern(120, vec![(i as u8, 60 + i as u8, 100), (8, 72, 90)])?;
        t.lane.plugin = Some(plugin.clone());
        t.lane.routing.output = Output::Bus(bus);
        s.tracks.push(t);
    }
    let owner = automation::Owner::Track(s.tracks.len() - 6);
    let all = automation::list(&s, owner);
    let moving = all
        .into_iter()
        .find(|p| matches!(p, automation::Param::Plugin { .. }));
    if let Some(param) = moving {
        let automation::Owner::Track(i) = owner else {
            unreachable!()
        };
        s.tracks[i].lane.curves.push(automation::Curve {
            param,
            label: String::new(),
            points: vec![
                automation::Point::new(0, 0.1, automation::Shape::Linear),
                automation::Point::new(9_000, 0.8, automation::Shape::Linear),
            ],
        });
    }
    for seed in 0..4 {
        assert!(assert_same(&s, seed, 12_000, 1)?);
    }
    Ok(())
}
