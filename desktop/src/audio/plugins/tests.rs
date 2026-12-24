// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs synthetic gain plugins, compiled with the C compiler Rust links with.
use super::*;
use tempfile::{tempdir, TempDir};

/// Not a test of its own: `Link::spawn` starts the test binary with this filter.
#[test]
fn helper_entry() {
    if std::env::var_os("TRACKCRAFT_PLUGIN_HELPER").is_some() {
        helper::run();
    }
}

fn build(dir: &Path, kind: &str, flags: &[&str]) -> PathBuf {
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
fn setup() -> TempDir {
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
        damaged.state = encode(&[1, 2, 3]);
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
