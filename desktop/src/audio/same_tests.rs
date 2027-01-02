// SPDX-License-Identifier: GPL-3.0-or-later
//! The same bits on every machine: all sounds that are kept, the projects of
//! all stages and songs made up at random, played once more where the maths
//! library of the system rounds differently.
//!
//! `another_maths_library_changes_no_sound` does that for some of them in every
//! run of the tests, and for all of them, which takes minutes, with
//!
//! ```text
//! SAME_ALL=1 cargo test --release another_maths_library -- --nocapture
//! ```
//!
//! To try another machine, or a maths library that is really another one, keep
//! the sums of all sounds on the first machine, take the file to the second and
//! run the same there. It fails and names the sounds where one bit is another.
//! On one machine, `LD_PRELOAD=/path/to/other/libm.so.6` in front of the second
//! run puts the other library to use, if it goes with the C library:
//!
//! ```text
//! SAME_SUMS=/path/to/sums cargo test --release write_the_sums_of -- --ignored --nocapture
//! ```
//!
//! To see how far a change of the arithmetic moves the sounds, run this before
//! and after it. The first run keeps every sample, the second compares:
//!
//! ```text
//! SAME_SOUNDS=/path/to/folder cargo test --release write_the_sums_of -- --ignored --nocapture
//! ```
//!
//! And to see how long the kept sounds take, before and after a change:
//!
//! ```text
//! SAME_SPEED=/path/to/times cargo test --release write_how_long -- --ignored --nocapture
//! ```
//!
//! To keep the stored sounds again, which is allowed only where nothing but the
//! rounding moved them, and only together with the change that moved them:
//!
//! ```text
//! AGAIN=/path/to/folder cargo test --release sounds_again -- --ignored --nocapture
//! ```
use super::{graph_tests, instruments, sound, stage_tests, *};
use std::{collections::BTreeMap, ffi::OsStr, fmt::Write as _, process::Command, time::Instant};

/// The name of a sound, and how to play it.
pub(super) type Later = (String, Box<dyn FnOnce() -> Vec<f32>>);
/// How many threads share the work.
const HANDS: usize = 4;
/// One of so many parts of everything there is to hear.
fn share(part: usize, of: usize, hear: &mut dyn FnMut(&str, &[f32])) -> Result<()> {
    let mut turn = 0;
    let mut mine = || {
        turn += 1;
        turn % of == part
    };
    let kept = sound::checks::kept::all();
    let kept = kept.chain(sound::checks::spaces::all());
    let kept = kept.chain(instruments::before_tests::all());
    let kept = kept.chain(modular::tests::compat::all());
    for (name, play) in kept.chain(instruments::kept_tests::all()) {
        if mine() {
            hear(&name, &play());
        }
    }
    for (name, play) in super::wavetable::made_tests::all() {
        if mine() {
            hear(&name, &play());
        }
    }
    for (name, play) in crate::session::read_tests::all() {
        if mine() {
            hear(&name, &play());
        }
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.tcs");
    for (name, bytes) in stage_tests::files()? {
        if mine() {
            std::fs::write(&path, bytes)?;
            let y = tests::render(&Session::open(&path)?)?;
            hear(&format!("project {name}"), &y);
        }
    }
    let mut song = |name: String, s: Result<Session>, seed: u64| -> Result<()> {
        let s = s?;
        if mine() {
            let [mix, rest] = graph_tests::played_once(&s, seed, 24_000)?;
            hear(&name, &mix);
            hear(&format!("{name}, beside the mix"), &rest);
        }
        Ok(())
    };
    for seed in 1..=24 {
        song(format!("song {seed}"), graph_tests::song(seed), seed)?;
    }
    for seed in 300..324 {
        song(format!("song {seed}"), graph_tests::newer(seed), seed)?;
    }
    let mut turn = 0;
    for seed in 500..524 {
        let s = graph_tests::deepened(seed, &mut turn);
        song(format!("song {seed}"), s, seed)?;
    }
    for n in 0..graph_tests::chosen::SONGS {
        let s = graph_tests::chosen::song_of(n);
        song(format!("parts {n}"), s, n as u64 * 5)?;
    }
    for n in 0..graph_tests::union::SONGS {
        let s = graph_tests::union::whole(n);
        song(format!("whole {n}"), s, n as u64 * 3)?;
    }
    for (name, play) in crate::session::library::supplied::kept::all_pieces() {
        if mine() {
            hear(&name, &play());
        }
    }
    Ok(())
}

/// Keeps the sounds of a stored reference again, for a change of the arithmetic
/// that moves the last bits and nothing else. What the sounds are set to stays,
/// as that is what older projects hold. It says how far each one moved, and
/// refuses what moved by more than -100 dBFS, unless `MOVED` names it: that is
/// for sounds that make much of the least difference, once it is known why.
pub struct Again {
    folder: PathBuf,
    moved: Vec<(f32, String)>,
    files: Vec<(String, String)>,
}
impl Again {
    /// None unless `AGAIN` names a folder to write to.
    pub fn new() -> Option<Self> {
        let folder = std::env::var_os("AGAIN").map(PathBuf::from)?;
        Some(Self {
            folder,
            moved: vec![],
            files: vec![],
        })
    }
    pub fn take(&mut self, name: &str, kept: &mut [f32], now: impl IntoIterator<Item = f32>) {
        let mut now = now.into_iter();
        let mut most = 0f32;
        for kept in kept {
            let now = now.next().expect("less than was kept");
            most = most.max((now - *kept).abs());
            *kept = now;
        }
        assert!(now.next().is_none(), "more than was kept");
        self.moved.push((most, name.into()));
    }
    /// The new text of a file, which is written unless something is refused.
    pub fn keep(&mut self, file: &str, text: &str) {
        self.files.push((file.into(), text.into()));
    }
    pub fn write(mut self, file: &str, text: &str) {
        self.keep(file, text);
        self.tell(file);
    }
    pub fn tell(mut self, what: &str) {
        self.moved.sort_by(|a, b| b.0.total_cmp(&a.0));
        let named = std::env::var("MOVED").unwrap_or_default();
        let named: Vec<&str> = named.split(',').collect();
        let mut refused = vec![];
        for (most, name) in self.moved.iter().filter(|m| m.0 > 1e-6) {
            println!("{:7.1} dB, {name}", 20. * most.log10());
            if *most > 1e-5 && !named.contains(&name.as_str()) {
                refused.push(name);
            }
        }
        let moved = self.moved.iter().filter(|m| m.0 > 0.).count();
        println!("{moved} of {} moved, in {what}", self.moved.len());
        assert!(refused.is_empty(), "too far: {refused:?}");
        for (file, text) in self.files {
            std::fs::write(self.folder.join(file), text).unwrap();
        }
    }
}
fn sum(y: &[f32]) -> u64 {
    y.iter().fold(0xcbf2_9ce4_8422_2325, |h, x| {
        (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
    })
}
type Sums = BTreeMap<String, u64>;
/// The loudest difference between two takes, of full scale, and the peak.
fn difference(a: &[f32], b: &[f32]) -> (f32, f32) {
    assert_eq!(a.len(), b.len());
    let pairs = a.iter().zip(b).filter(|(a, b)| a.to_bits() != b.to_bits());
    let apart = pairs.fold(0f32, |m, (a, b)| match (a - b).abs() {
        d if d.is_finite() => m.max(d),
        _ => f32::INFINITY,
    });
    (apart, a.iter().fold(0f32, |m, x| m.max(x.abs())))
}
/// Keeps the samples in the folder, or compares them with what is there.
fn compared(folder: &Path, name: &str, y: &[f32]) -> Result<Option<(f32, f32)>> {
    let path = folder.join(format!("{}.f32", name.replace([' ', '/'], "-")));
    if !path.exists() {
        let bytes: Vec<u8> = y.iter().flat_map(|x| x.to_le_bytes()).collect();
        std::fs::write(path, bytes)?;
        return Ok(None);
    }
    let bytes = std::fs::read(path)?;
    let words = bytes.as_chunks::<4>().0.iter();
    let before: Vec<f32> = words.map(|b| f32::from_le_bytes(*b)).collect();
    Ok(Some(difference(&before, y)))
}
/// The sums of sounds, and how far they are from those in the folder.
type Found = (Sums, Vec<(f32, f32, String)>);
/// Of one part of all sounds.
fn some(part: usize, of: usize, folder: Option<&Path>) -> Result<Found> {
    let _dir = plugins::tests::setup();
    let (mut all, mut moved, mut failed) = (Sums::new(), vec![], Ok(()));
    share(part, of, &mut |name, y| {
        all.insert(name.into(), sum(y));
        match folder.map(|d| compared(d, name, y)) {
            Some(Ok(Some((apart, peak)))) => moved.push((apart, peak, name.into())),
            Some(Err(e)) => failed = Err(e),
            _ => {}
        }
    })?;
    failed?;
    Ok((all, moved))
}
/// Of all of them, with a few threads.
fn sums(folder: Option<&Path>) -> Result<Found> {
    let shares: Vec<_> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..HANDS)
            .map(|i| s.spawn(move || some(i, HANDS, folder)))
            .collect();
        hands.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut all, mut moved) = Found::default();
    for one in shares {
        let (a, b) = one?;
        all.extend(a);
        moved.extend(b);
    }
    moved.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok((all, moved))
}
fn write(path: &Path, all: &Sums) -> Result<()> {
    let mut text = String::new();
    for (name, sum) in all {
        writeln!(text, "{sum:016x} {name}")?;
    }
    Ok(std::fs::write(path, text)?)
}
fn read(path: &Path) -> Result<Sums> {
    let text = std::fs::read_to_string(path)?;
    let line = |l: &str| -> Result<_> {
        let (sum, name) = l.split_once(' ').context("no sum")?;
        Ok((name.into(), u64::from_str_radix(sum, 16)?))
    };
    text.lines().map(line).collect()
}
/// What is not in both, or not the same.
fn apart(a: &Sums, b: &Sums) -> Vec<String> {
    let names = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)));
    names.filter(|k| a.get(*k) != b.get(*k)).cloned().collect()
}

#[test]
#[ignore = "writes the sums of everything, or compares them"]
fn write_the_sums_of_all_sounds() -> Result<()> {
    let named = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (path, folder) = (named("SAME_SUMS"), named("SAME_SOUNDS"));
    if path.is_none() && folder.is_none() {
        return Ok(());
    }
    let (all, moved) = sums(folder.as_deref())?;
    for (apart, peak, name) in moved.iter().filter(|m| m.0 > 0.) {
        println!("{:7.1} dB, peak {peak:.2}, {name}", 20. * apart.log10());
    }
    if folder.is_some() {
        let same = moved.iter().filter(|m| m.0 == 0.).count();
        println!("{same} of {} did not move", moved.len());
    }
    let Some(path) = path else {
        return Ok(());
    };
    if path.exists() {
        let apart = apart(&all, &read(&path)?);
        println!("{} of {} are different", apart.len(), all.len());
        assert!(apart.is_empty(), "{apart:#?}");
        return Ok(());
    }
    write(&path, &all)
}

/// A number that is another one where the library of the system rounds one of
/// these results differently.
fn library() -> u64 {
    let mut all = vec![];
    for i in 1..4_000 {
        let x = std::hint::black_box(i as f32 * 0.013);
        let y = x as f64;
        all.extend([x.sin(), x.exp(), x.ln(), x.tanh(), x.powf(0.7), x.exp2()]);
        let double = [y.sin(), y.exp(), y.ln(), y.tan(), y.powf(0.7), y.cos()];
        all.extend(double.map(|v| f32::from_bits(v.to_bits() as u32)));
    }
    sum(&all)
}
/// The name of that number beside the sounds.
const LIBRARY: &str = "the library of the system";
/// Of so many sounds the usual run plays one.
const PARTS: usize = 8;
/// What this program is asked to do when it runs itself.
const PART: &str = "SAME_PART";
/// Plays one part of all sounds for the test below, in a process of its own.
#[test]
#[ignore = "another test runs this one"]
fn a_part_of_all_sounds() -> Result<()> {
    let (Some(path), Ok(part)) = (std::env::var_os("SAME_SUMS"), std::env::var(PART)) else {
        return Ok(());
    };
    let (part, of) = part.split_once('/').context("no part")?;
    let (mut all, _) = some(part.parse()?, of.parse()?, None)?;
    all.insert(LIBRARY.into(), library());
    write(Path::new(&path), &all)
}
/// The point of the exact functions. First the library of the system works as on
/// a processor that cannot multiply and add in one step. That rounds many of its
/// results differently, but few of them far enough to reach a sample. Then
/// another library is loaded before it, which moves every result by one unit in
/// the last place. Neither may change a bit of any sound.
///
/// Plays all of them, instead of some, where `SAME_ALL=1` is set.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn another_maths_library_changes_no_sound() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/maths/other_rounding.c");
    let other = dir.path().join("other_rounding.so");
    let made = Command::new("cc")
        .args([
            "-O1",
            "-fno-builtin",
            "-Wall",
            "-Werror",
            "-shared",
            "-fPIC",
            "-o",
        ])
        .args([&other, &source])
        .arg("-ldl")
        .status()?;
    assert!(made.success());
    // The tests keep what they build beside the program, so this one has a
    // folder of its own.
    let own = dir.path().join("sounds");
    let this = std::env::current_exe()?;
    tests::write_program(&own, File::open(&this)?)?;
    std::fs::set_permissions(&own, std::fs::metadata(&this)?.permissions())?;
    let parts = match std::env::var_os("SAME_ALL") {
        Some(_) => 0..PARTS,
        None => 0..1,
    };
    let mut played = 0;
    for part in parts {
        let run = |name: &str, change: Option<(&str, &OsStr)>| -> Result<Sums> {
            let path = dir.path().join(format!("{name}-{part}"));
            let done = Command::new(&own)
                .args([
                    "--exact",
                    "audio::same_tests::a_part_of_all_sounds",
                    "--ignored",
                ])
                .env("SAME_SUMS", &path)
                .env(PART, format!("{part}/{PARTS}"))
                .env_remove("GLIBC_TUNABLES")
                .envs(change)
                .output()?;
            assert!(
                done.status.success(),
                "{}",
                String::from_utf8_lossy(&done.stdout)
            );
            read(&path)
        };
        let mut plain = run("plain", None)?;
        let rounds = plain.remove(LIBRARY);
        let slow = OsStr::new("glibc.cpu.hwcaps=-FMA,-FMA4,-AVX2");
        let same = |name: &str, change: (&str, &OsStr)| -> Result<bool> {
            let mut now = run(name, Some(change))?;
            let moved = now.remove(LIBRARY) != rounds;
            let apart = apart(&plain, &now);
            assert!(
                apart.is_empty(),
                "{name}: {} moved: {apart:#?}",
                apart.len()
            );
            Ok(moved)
        };
        // Some processors have no other way to begin with.
        if !same("slow", ("GLIBC_TUNABLES", slow))? {
            println!("this library does not care for the processor");
        }
        let moved = same("other", ("LD_PRELOAD", other.as_os_str()))?;
        assert!(moved, "the other library was not put to use");
        played += plain.len();
    }
    println!("{played} sounds are the same three times");
    assert!(played > 100);
    Ok(())
}
/// A fixed stretch of whole-number work, in microseconds, which is the same in
/// every version of the program. It tells how fast the processor runs just now.
fn pace() -> f64 {
    let begun = Instant::now();
    let mut x = 1u64;
    for n in 0..32_768u64 {
        x = std::hint::black_box(x.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(n));
    }
    std::hint::black_box(x);
    begun.elapsed().as_secs_f64() * 1e6
}
/// The middle of a few runs of each kept sound, on one thread, in microseconds
/// of a processor that takes 50 of them for `pace`. A processor that changes
/// its clock while this runs would otherwise be measured instead of the sound.
#[test]
#[ignore = "measures the machine"]
fn write_how_long_all_sounds_take() -> Result<()> {
    const RUNS: usize = 9;
    let Some(path) = std::env::var_os("SAME_SPEED").map(PathBuf::from) else {
        return Ok(());
    };
    let mut times: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for _ in 0..RUNS {
        let kept = sound::checks::kept::all();
        let kept = kept.chain(sound::checks::spaces::all());
        let kept = kept.chain(crate::session::read_tests::all());
        let kept = kept.chain(instruments::before_tests::all());
        for (name, play) in kept.chain(instruments::kept_tests::all()) {
            let before = pace();
            let begun = Instant::now();
            std::hint::black_box(play());
            let took = begun.elapsed().as_secs_f64() * 1e6;
            let took = took * 50. / (0.5 * (before + pace()));
            times.entry(name).or_default().push(took);
        }
    }
    let mut text = String::new();
    for (name, mut runs) in times {
        runs.sort_by(f64::total_cmp);
        writeln!(text, "{:.1} {name}", runs[RUNS / 2])?;
    }
    std::fs::write(path, text)?;
    Ok(())
}
