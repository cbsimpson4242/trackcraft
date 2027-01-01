// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that stands between the program and a sound card, with a card that
//! is a plug-in of the system's sound library: `tests/cards/card.c`. That
//! library reads its settings once, so each of these tests runs its part in a
//! program of its own that has another home.
use super::*;
use crate::session::Track;
use std::{path::PathBuf, process::Command, time::Instant};

const PART: &str = "TRACKCRAFT_TEST_CARD";

/// A home in which the card that is usually taken is the one that is not there.
/// Returns its folder, or says that the card cannot be built here.
pub fn card(home: &Path) -> Option<PathBuf> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/cards/card.c");
    let (dir, lib) = (home.join("card"), home.join("card.so"));
    std::fs::create_dir_all(&dir).unwrap();
    let built = Command::new("cc")
        .args(["-O2", "-shared", "-fPIC", "-DPIC", "-o"])
        .args([&lib, &source])
        .args(["-lasound", "-lm"])
        .status();
    if built.is_err() {
        eprintln!("NOT RUN: there is no C compiler, so there is no card to play on");
        return None;
    }
    assert!(built.unwrap().success(), "card.c does not build");
    let text = format!(
        "pcm_type.card {{ lib \"{}\" }}\npcm.!default {{ type card dir \"{}\" }}\n",
        lib.display(),
        dir.display()
    );
    std::fs::write(home.join(".asoundrc"), text).unwrap();
    Some(dir)
}
/// Whether the computer was too busy for this card at some time.
pub fn late(dir: &Path) -> bool {
    let said = std::fs::read_to_string(dir.join("said")).unwrap_or_default();
    said.contains("under") || said.contains("over")
}
/// Run a part of this file with a card.
fn with_card(part: &str) {
    let home = tempfile::tempdir().unwrap();
    if card(home.path()).is_none() {
        return;
    }
    let here = module_path!().split_once("::").unwrap().1;
    let done = Command::new(std::env::current_exe().unwrap())
        .arg(format!("{here}::{part}"))
        .args(["--exact", "--nocapture"])
        .env(PART, home.path())
        .env("HOME", home.path())
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("ALSA_CONFIG_PATH")
        .status()
        .unwrap();
    assert!(done.success(), "{part} failed");
}
fn part() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os(PART)?).join("card"))
}

const LONG: u32 = 480_000;
fn noise(i: u32) -> f32 {
    let x = i.wrapping_mul(0x9E37_79B9);
    ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 8) as f32 / (1 << 24) as f32 - 0.5
}
fn guide() -> Session {
    let track: Result<Track> = session::create("Guide".into(), |w| {
        (0..LONG).try_for_each(|i| {
            w.write_sample(noise(i))?;
            Ok(w.write_sample(-noise(i) / 2.)?)
        })
    });
    let mut track = track.unwrap();
    track.lane.volume = 1.;
    Session {
        tracks: vec![track],
        master: 1.,
        ..Session::default()
    }
}
/// Plays the guide on the card and records what the card hears of it.
struct Room {
    rig: Rig,
    play: Playback,
    line: takes::Line,
    watch: takes::Watch,
}
impl Room {
    fn new() -> Result<Self> {
        let config = AudioConfig {
            // As long as a busy computer may leave it alone.
            buffer: 4096,
            ..Default::default()
        };
        let rig = Rig::new(Kind::Direct.make(), config);
        let line = takes::Line::through(&rig, 2, Rate::FILE)?;
        let play = Playback::on(&rig, &guide(), 0, false, None, Default::default())?;
        Ok(Self {
            rig,
            play,
            line,
            watch: Default::default(),
        })
    }
    /// What the editor does all the time, until something has happened.
    fn until(&mut self, mut done: impl FnMut(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < limit, "the card does not go on");
            let _ = self.rig.tick();
            self.watch.look(&self.play.clock(), &self.line, Instant::now());
            self.watch.lag(&self.line, self.play.latency());
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn record(&mut self, dir: &Path) -> Result<takes::Reel> {
        let keep = takes::Keep {
            dir: dir.into(),
            depth: takes::Depth::Float,
            scratch: None,
        };
        let lane = takes::Lane {
            name: "Take".into(),
            picks: vec![0, 1],
        };
        self.line.record(&keep, &[lane])
    }
    /// How many frames from where it belongs the sound at `n` of a take lies.
    fn error(&self, reel: &takes::Reel, take: &[f32], n: usize) -> Option<i64> {
        let began = reel.began()?;
        let place = self
            .watch
            .place(&self.line, self.play.latency(), 0, began)?;
        let bit = &take[n..n + 64];
        let near = place + n as i64;
        let lies = |at: i64| {
            let want = |i: usize| noise((at + i as i64) as u32);
            (0..LONG as i64 - 64).contains(&at)
                && bit
                    .iter()
                    .enumerate()
                    .all(|(i, x)| (x - want(i)).abs() < 1e-3)
        };
        let most = 12_000;
        let mut all = (0..most).flat_map(|d| [d, -d]);
        all.find(|d| lies(near - d))
    }
}
fn left(reel: &takes::Reel) -> Result<Vec<f32>> {
    let mut file = reel.files[0].tape.file()?;
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut file, &mut bytes)?;
    let all = bytes.as_chunks::<8>().0.iter();
    Ok(all
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

/// Not a test by itself.
#[test]
fn the_delay() -> Result<()> {
    let Some(dir) = part() else { return Ok(()) };
    // The buffer is full when a block is asked for, but for that block.
    let (least, most) = (1_024, 4_096);
    for _ in 0..8 {
        let _ = std::fs::remove_file(dir.join("said"));
        let mut room = Room::new()?;
        room.until(|r| r.play.performed() > 12_000);
        let told = room.rig.report().late_out;
        let mut reel = room.record(&dir)?;
        room.until(|_| reel.received() > 48_000);
        room.line.finish();
        reel.stop()?;
        let error = room.error(&reel, &left(&reel)?, 24_000);
        if late(&dir) {
            continue;
        }
        assert!((least..=most).contains(&told), "the card tells {told}");
        let error = error.context("the guide is not in the take")?;
        assert!(error.abs() < 480, "a take lies {error} frames beside its place");
        return Ok(());
    }
    println!("NOT RUN: the computer was too busy to play on a card");
    Ok(())
}
#[test]
fn a_card_tells_its_delay_and_takes_make_up_for_it() {
    with_card("the_delay");
}

/// Not a test by itself.
#[test]
fn the_stumble() -> Result<()> {
    let Some(dir) = part() else { return Ok(()) };
    let mut room = Room::new()?;
    room.until(|r| r.play.performed() > 12_000);
    let mut reel = room.record(&dir)?;
    room.until(|_| reel.received() > 24_000);
    std::fs::write(dir.join("stumble"), "")?;
    room.until(|_| !dir.join("stumble").exists());
    let then = reel.received();
    room.until(|_| reel.received() > then + 96_000);
    room.line.finish();
    reel.stop()?;
    assert!(room.rig.report().dropouts > 0);
    // Whoever recorded is told of the silence in between.
    let (lost, gaps) = reel.lost();
    assert!(lost > 0 && gaps > 0, "{lost} frames in {gaps} gaps");
    let take = left(&reel)?;
    let error = room.error(&reel, &take, take.len() - 24_000);
    let error = error.context("nothing was heard after the input had stumbled")?;
    // Goes by the clock of the computer, so a block more or less.
    assert!(error.abs() < 2_400, "it went on {error} frames beside");
    Ok(())
}
#[test]
fn an_input_that_came_too_late_once_goes_on() {
    with_card("the_stumble");
}
