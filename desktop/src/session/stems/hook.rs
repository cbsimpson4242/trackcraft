// SPDX-License-Identifier: GPL-3.0-or-later
//! A program of the user's own that takes a recording apart.
//!
//! It is run as `program SOURCE FOLDER drums bass voice rest`: a WAV file with
//! the sound, an empty folder, and the parts that are wanted. For each of these
//! it has to leave a WAV file in the folder, called `drums.wav` and so on, with
//! as many frames as the source and at the same rate. It runs in a process of
//! its own with a limit of time, and nothing it leaves is taken unchecked.
use super::{job::Out, Ways};
use crate::session::{stretch::Progress, Media, RATE};
use crate::lang::{own, Context};
use anyhow::Result;
use std::{
    fs,
    io::BufWriter,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Hook {
    pub program: PathBuf,
    /// How long it may take for a second of audio, and in any case.
    pub per_second: Duration,
    pub least: Duration,
}
impl Hook {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            per_second: Duration::from_secs(30),
            least: Duration::from_secs(120),
        }
    }
    fn limit(&self, frames: u64) -> Duration {
        self.least + self.per_second.mul_f64(frames as f64 / f64::from(RATE))
    }
}

/// Ends with everything that it started, also if this thread gives up early.
struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // What it started may outlive it. Unreaped, so the id still belongs to
        // our child and its group.
        unsafe { kill(-(self.0.id() as i32), 9) };
        let _ = self.0.wait();
    }
}

/// Whether a file can be run at all.
pub fn check(program: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    ensure!(
        program.is_absolute(),
        "Give the whole path of the program that splits sound"
    );
    let meta = fs::metadata(program)
        .with_context(|| told!("There is no program at {program}", program = program.display()))?;
    ensure!(
        meta.is_file() && meta.permissions().mode() & 0o111 != 0,
        "{program} is not a program that can be run",
        program = program.display()
    );
    Ok(())
}

/// The stems of a range of some media as that program makes them. They are what
/// it says they are, and need not add up to the source.
pub fn separate(
    hook: &Hook,
    media: &Media,
    (from, to): (u64, u64),
    ways: Ways,
    dir: &Path,
    progress: &Progress,
    out: Out,
) -> Result<()> {
    check(&hook.program)?;
    let frames = to - from;
    let room = tempfile::Builder::new().prefix(".split-").tempdir_in(dir)?;
    let source = room.path().join("source.wav");
    let folder = room.path().join("stems");
    let words = room.path().join("words");
    fs::create_dir(&folder)?;
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::new(BufWriter::new(fs::File::create(&source)?), spec)?;
    let mut reader = media.reader()?;
    let mut block = vec![0f32; 1 << 15];
    for at in (from..to).step_by(block.len() / 2) {
        let n = (to - at).min(block.len() as u64 / 2) as usize * 2;
        reader.read(at, &mut block[..n])?;
        block[..n].iter().try_for_each(|x| wav.write_sample(*x))?;
        progress.step(0)?;
    }
    wav.finalize()?;
    let names: Vec<String> = ways
        .stems()
        .iter()
        .map(|s| s.name().to_lowercase())
        .collect();
    let child = Command::new(&hook.program)
        .arg(&source)
        .arg(&folder)
        .args(&names)
        .current_dir(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&words)?)
        .process_group(0)
        .spawn()
        .context("The program that splits sound does not start")?;
    let mut child = Running(child);
    let (began, limit) = (Instant::now(), hook.limit(frames));
    // Without waiting for its end, which would let go of its process number.
    let status = loop {
        if let Some(status) = ended(&mut child)? {
            break status;
        }
        progress.step(0)?;
        ensure!(
            began.elapsed() < limit,
            "The program that splits sound was not done after {as_secs} s, and was stopped",
            as_secs = limit.as_secs()
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    if status != 0 {
        let said = fs::read(&words).unwrap_or_default();
        let said = String::from_utf8_lossy(&said[said.len().saturating_sub(4096)..]).into_owned();
        let last = said.lines().rev().find(|l| !l.trim().is_empty());
        let last: String = last
            .unwrap_or("It did not say why")
            .chars()
            .take(200)
            .collect();
        bail!("The program that splits sound failed. {last}", last);
    }
    drop(child);
    let mut files = vec![];
    for name in &names {
        files.push(open(&folder.join(format!("{name}.wav")), name, frames)?);
    }
    for (i, wav) in files.into_iter().enumerate() {
        copy(wav, i, progress, out)?;
    }
    Ok(())
}

/// How it ended, if it did: zero if all went well. It stays unreaped.
fn ended(child: &mut Running) -> Result<Option<i32>> {
    /// As the C library lays it out: only its size and three fields matter.
    #[repr(C, align(8))]
    struct Info {
        signal: i32,
        error: i32,
        code: i32,
        _pad: i32,
        pid: i32,
        user: u32,
        status: i32,
        _rest: [i32; 25],
    }
    extern "C" {
        fn waitid(kind: i32, id: u32, info: *mut Info, options: i32) -> i32;
    }
    const PID: i32 = 1;
    const EXITED: i32 = 4;
    const NO_HANG: i32 = 1;
    const LEAVE: i32 = 0x0100_0000;
    // SAFETY: all zeros is a value of this type, and the call only writes to it.
    let mut info: Info = unsafe { std::mem::zeroed() };
    let done = unsafe { waitid(PID, child.0.id(), &mut info, EXITED | NO_HANG | LEAVE) };
    ensure!(done == 0, "The program that splits sound is gone");
    // An exit, or the signal that ended it.
    Ok((info.pid != 0).then_some(match info.code {
        1 => info.status,
        _ => -1,
    }))
}

type Wav = hound::WavReader<std::io::BufReader<fs::File>>;
fn open(path: &Path, name: &str, frames: u64) -> Result<Wav> {
    let meta = fs::symlink_metadata(path).ok().filter(|m| m.is_file());
    ensure!(
        meta.is_some(),
        "The program that splits sound left no file {name}.wav",
        name = own(name));
    let wav = hound::WavReader::open(path)
        .with_context(|| told!("{name}.wav of the program that splits sound cannot be read", name = own(name)))?;
    let spec = wav.spec();
    ensure!(
        spec.sample_rate == RATE,
        "{name}.wav of the program that splits sound has {sample_rate} Hz instead of {RATE} Hz",
        name = own(name),
        sample_rate = spec.sample_rate,
        RATE
    );
    ensure!(
        matches!(spec.channels, 1 | 2),
        "{name}.wav of the program that splits sound has {channels} channels instead of one or two",
        name = own(name),
        channels = spec.channels
    );
    ensure!(
        u64::from(wav.duration()) == frames,
        "{name}.wav of the program that splits sound has {duration} frames instead of {frames}",
        name = own(name),
        duration = wav.duration(),
        frames
    );
    Ok(wav)
}
fn copy(mut wav: Wav, stem: usize, progress: &Progress, out: Out) -> Result<()> {
    let spec = wav.spec();
    let scale = 1. / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
    let mut all: Box<dyn Iterator<Item = hound::Result<f32>>> = match spec.sample_format {
        hound::SampleFormat::Float => Box::new(wav.samples::<f32>()),
        hound::SampleFormat::Int => Box::new(
            wav.samples::<i32>()
                .map(move |x| x.map(|x| x as f32 * scale)),
        ),
    };
    let mut block = Vec::with_capacity(1 << 15);
    let mut at = 0;
    loop {
        block.clear();
        while block.len() < 1 << 15 {
            let Some(x) = all.next() else { break };
            let x = x.context("The program that splits sound left a broken file")?;
            ensure!(
                x.is_finite(),
                "The program that splits sound left samples that are no numbers"
            );
            block.push(x);
            if spec.channels == 1 {
                block.push(x);
            }
        }
        if block.is_empty() {
            return Ok(());
        }
        out(stem, at, &block)?;
        at += block.len() as u64 / 2;
        progress.step(0)?;
    }
}
