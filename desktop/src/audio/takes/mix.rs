// SPDX-License-Identifier: GPL-3.0-or-later
//! What leaves the master while the transport runs, as a file.
//!
//! It is recorded like a take: the render thread only fills a queue, and a
//! writer keeps a WAV file that can be opened even if the program dies. Clicks
//! and whatever is only listened to in advance come behind that point. Once the
//! transport stops, the file is cut to what was heard and written in the format
//! that was chosen.
use super::*;
use crate::audio::mastering::{self, Progress, Spec};
use std::fs;

pub struct Mix {
    reel: Reel,
    title: String,
    /// Leave out the silence ahead of the first sound. The tape keeps it.
    pub from_sound: bool,
}
/// Quieter than this is no sound yet. It is 100 dB below full scale.
const FAINT: f32 = 1e-5;
/// A finished file.
pub struct Done {
    pub path: PathBuf,
    /// The first performance frame in it, and how many there are.
    pub start: u64,
    pub frames: u64,
    /// Silence at the start that the file does not have.
    pub skipped: u64,
    /// The same sound for the project, which holds up to 24 hours.
    pub tape: session::takes::Tape,
    /// Where silence stands in for what the disk was too slow for, counted
    /// from the start.
    pub holes: Vec<(u64, u64)>,
    pub report: mastering::Report,
}
impl Mix {
    /// Get ready to record what the master of a playback gives to a file in
    /// `dir`, with scratch space in another folder.
    pub fn new(s: &Session, dir: &Path, scratch: &Path, title: &str) -> Result<(Tap, Self)> {
        let keep = Keep {
            dir: dir.into(),
            depth: Depth::Float,
            scratch: Some(scratch.into()),
        };
        let (tap, reel) = Tap::new(s, Input::Master, &keep, "Master")?;
        let title = title.into();
        let from_sound = false;
        let mix = Self {
            reel,
            title,
            from_sound,
        };
        Ok((tap, mix))
    }
    /// The file that is written meanwhile.
    pub fn path(&self) -> &Path {
        &self.reel.files[0].original
    }
    pub fn began(&self) -> Option<u64> {
        self.reel.began()
    }
    pub fn written(&self) -> u64 {
        self.reel.written()
    }
    /// Frames that were lost so far, and how often that happened.
    pub fn lost(&self) -> (u64, u64) {
        self.reel.lost()
    }
    /// The file has reached the size that its format allows.
    pub fn full(&self) -> bool {
        self.reel.full()
    }
    pub fn failed(&self) -> bool {
        self.reel.failed()
    }
    /// Close the file and give it its form. `end` is the performance frame
    /// where the transport stopped: what was rendered ahead of that was never
    /// heard. None if nothing was, or only silence where the file is to begin
    /// with a sound. The file as it was recorded stays there if
    /// this fails or is cancelled.
    pub fn finish(mut self, end: u64, spec: Spec, progress: &Progress) -> Result<Option<Done>> {
        let kept = self.path().to_owned();
        self.reel
            .stop()
            .with_context(|| format!("Check {}", kept.display()))?;
        let start = self.reel.began().unwrap_or(end);
        let heard = end.saturating_sub(start).min(self.reel.received());
        let skipped = match self.from_sound {
            true => silence(&kept, heard)?,
            false => 0,
        };
        if heard == skipped {
            fs::remove_file(&kept)?;
            return Ok(None);
        }
        let dir = kept.parent().unwrap_or(Path::new("."));
        let path = unused(dir, &self.title, spec.format.extension())?;
        let report = mastering::write(&path, spec, heard - skipped, progress, |out| {
            let mut file = session::decode::open(&kept)?.context("The recording is unreadable")?;
            let mut left = heard as usize * 2;
            let mut skip = skipped as usize * 2;
            let mut pcm = vec![];
            while left > 0 {
                pcm.clear();
                ensure!(file.read(&mut pcm)? > 0, "The recording ends too early");
                let n = pcm.len().min(left);
                let from = skip.min(n);
                if from < n {
                    out(&pcm[from..n])?;
                }
                skip -= from;
                left -= n;
            }
            Ok(())
        })
        .with_context(|| format!("The recording is in {}", kept.display()))?;
        fs::remove_file(&kept)?;
        let holes = self.reel.holes().into_iter();
        let holes = holes.filter(|h| h.0 < heard);
        Ok(Some(Done {
            path,
            start,
            frames: heard,
            skipped,
            tape: self.reel.files[0].tape.clone(),
            holes: holes.map(|(a, n)| (a, n.min(heard - a))).collect(),
            report,
        }))
    }
}
/// Frames ahead of the first sound, or all of them.
fn silence(path: &Path, frames: u64) -> Result<u64> {
    let mut file = session::decode::open(path)?.context("The recording is unreadable")?;
    let (mut at, mut pcm) = (0, vec![]);
    while at < frames {
        pcm.clear();
        ensure!(file.read(&mut pcm)? > 0, "The recording ends too early");
        let loud = |f: &[f32]| f.iter().any(|x| x.abs() > FAINT);
        if let Some(n) = pcm.chunks(2).position(loud) {
            return Ok(frames.min(at + n as u64));
        }
        at += pcm.len() as u64 / 2;
    }
    Ok(frames)
}
/// A name in this folder that no file has yet.
pub fn unused(dir: &Path, title: &str, ext: &str) -> Result<PathBuf> {
    let good = |c: char| if c == '/' || c.is_control() { '-' } else { c };
    let title: String = title.chars().take(80).map(good).collect();
    let title = match title.trim().trim_start_matches('.') {
        "" => "Recording",
        title => title,
    };
    for n in 1..10_000 {
        let path = dir.join(format!("{title} {n}.{ext}"));
        if !path.try_exists()? {
            return Ok(path);
        }
    }
    bail!("Choose another folder for recordings")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{graph_tests::song, tests::render, Playback};

    fn heard(path: &Path) -> Result<Vec<f32>> {
        let mut file = session::decode::open(path)?.context("not audio")?;
        let mut pcm = vec![];
        while file.read(&mut pcm)? > 0 {}
        Ok(pcm)
    }
    fn roll(s: &Session, dir: &Path) -> Result<(Roll, Mix)> {
        let (tap, mix) = Mix::new(s, dir, &std::env::temp_dir(), "My song")?;
        let roll = Roll {
            mix: Some(tap),
            ..Roll::default()
        };
        Ok((roll, mix))
    }
    /// Play a song on a device that is not there, recording its master.
    fn record(s: &Session, dir: &Path, frames: usize, spec: Spec) -> Result<(Done, Vec<f32>)> {
        let (roll, mix) = roll(s, dir)?;
        let (mut p, mut out) = Playback::prime(s, 0, false, RATE, 0, None, roll)?;
        p.cue.voice(None, 1.)?;
        p.cue.play(session::LiveMidi::On {
            channel: 0,
            key: 60,
            velocity: 127,
        })?;
        let mut all = vec![];
        while all.len() < frames * 2 {
            while out.rx.slots() < 256 && !out.rx.is_abandoned() {
                thread::yield_now();
            }
            let mut block = [0f32; 512];
            out.fill(&mut block);
            all.extend(block);
        }
        let end = p.performed();
        drop(out);
        p.stop()?;
        drop(p);
        let done = mix.finish(end, spec, &Progress::default())?;
        Ok((done.context("Nothing was recorded")?, all))
    }

    #[test]
    fn it_is_the_export_of_the_same_passage_without_what_is_only_cued() -> Result<()> {
        let dir = tempfile::tempdir()?;
        // One that is loud from its beginning on.
        let mut s = song(10)?;
        s.tracks.iter_mut().for_each(|t| t.lane.midi.output = None);
        let (done, out) = record(&s, dir.path(), 9_000, Spec::default())?;
        let want = render(&s)?;
        let got = heard(&done.path)?;
        assert_eq!((done.start, done.frames), (0, got.len() as u64 / 2));
        assert!(done.frames >= 8_000, "{}", done.frames);
        assert!(got.iter().any(|x| x.abs() > 1e-3));
        assert!(got[..] == want[..got.len()]);
        // The cue was there, or this would not say anything.
        assert!(out[..got.len()] != got[..]);
        assert!(done.path.ends_with("My song 1.wav"));
        assert!(done.holes.is_empty());
        // Nothing else is left beside it.
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        // Another format says the same.
        let spec = Spec {
            format: mastering::Format::Aifc,
            ..Spec::default()
        };
        let (other, _) = record(&s, dir.path(), 9_000, spec)?;
        assert!(heard(&other.path)? == got);
        Ok(())
    }

    /// Cued tracks and buses, at every blend and on outputs of their own, are
    /// heard and never reach a recording of the master or a bounce.
    #[test]
    fn cues_stay_out_of_recordings_and_bounces() -> Result<()> {
        use crate::audio::bounce::{self, Cut, Point, Share, Spot};
        let noise = crate::audio::graph_tests::noise;
        let mut s = Session {
            tracks: vec![noise(30_000, 1)?, noise(30_000, 2)?],
            master: 0.8,
            ..Session::default()
        };
        let bus = s.routing.add("Group")?;
        s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
        s.tracks[0].lane.mute = true;
        let want = render(&s)?;
        let cut = Cut {
            from: 0,
            to: 30_000,
            limit: 30_000,
            quiet: false,
            all: None,
        };
        let taps = [Spot::Track(0), Spot::Track(1), Spot::Bus(bus)].map(|spot| bounce::Tap {
            spot,
            point: Point::Strip,
            returns: false,
            alone: false,
            cuts: vec![cut],
        });
        let bounced = |s: &Session| -> Result<Vec<f32>> {
            let dir = tempfile::tempdir()?;
            let share = Share { done: 0, total: 1 };
            let all = bounce::take(s, &taps, dir.path(), share, &Progress::default())?;
            let mut out = vec![];
            for p in &all {
                p.each(&p.prints[0], |pcm| {
                    out.extend_from_slice(pcm);
                    Ok(())
                })?;
            }
            Ok(out)
        };
        let plain = bounced(&s)?;
        s.tracks.iter_mut().for_each(|t| t.lane.routing.cue = true);
        s.routing.buses.iter_mut().for_each(|b| b.cue = true);
        assert!(render(&s)? == want && bounced(&s)? == plain);
        for (blend, apart) in [(0., false), (0.5, false), (1., false), (0.5, true)] {
            (s.routing.master.blend, s.routing.master.cue) = (blend, 1.);
            let dir = tempfile::tempdir()?;
            let (roll, mix) = roll(&s, dir.path())?;
            let (mut p, mut out) = match apart {
                true => Playback::simulated_apart(&s, 0, false, roll)?,
                false => Playback::simulated_roll(&s, 0, false, RATE, None, roll)?,
            };
            let mut played = vec![];
            while !p.done() {
                played.extend(out.play(512, Instant::now()));
            }
            let end = p.performed();
            p.stop()?;
            let done = mix.finish(end, Spec::default(), &Progress::default())?;
            let got = heard(&done.context("Nothing was recorded")?.path)?;
            assert!(got == want, "at {blend}, {apart}");
            // Where it shares the output, it is there.
            let mut left = played.iter().zip(want.iter().step_by(2));
            let same = left.all(|(a, b)| a == b);
            assert_eq!(same, blend == 0. || apart, "at {blend}, {apart}");
        }
        Ok(())
    }
    #[test]
    fn a_file_can_begin_with_the_first_sound() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let quiet = 7_001;
        let mut s = Session {
            tracks: vec![crate::audio::graph_tests::noise(20_000, 5)?],
            ..Session::default()
        };
        s.tracks[0].lane.clips[0].start = quiet;
        let take = |s: &Session, from_sound| -> Result<Option<Done>> {
            let (roll, mut mix) = roll(s, dir.path())?;
            mix.from_sound = from_sound;
            let (mut p, mut out) = Playback::simulated_roll(s, 0, false, RATE, None, roll)?;
            while !p.done() {
                out.play(512, Instant::now());
            }
            let end = p.performed();
            p.stop()?;
            mix.finish(end, Spec::default(), &Progress::default())
        };
        let all = take(&s, false)?.context("Nothing was recorded")?;
        let cut = take(&s, true)?.context("Nothing was recorded")?;
        assert_eq!((all.skipped, all.frames), (0, cut.frames));
        // Noise may begin with a frame or two that nobody hears.
        assert!((quiet..quiet + 4).contains(&cut.skipped), "{}", cut.skipped);
        let (whole, short) = (heard(&all.path)?, heard(&cut.path)?);
        let at = cut.skipped as usize * 2;
        assert!(whole[..at].iter().all(|x| x.abs() <= FAINT) && whole[at..] == short[..]);
        // The tape for the project is whole, so its place is still right.
        assert_eq!(cut.tape.frames()?, all.tape.frames()?);
        // Silence alone makes no file.
        s.tracks[0].lane.mute = true;
        let before = fs::read_dir(dir.path())?.count();
        assert!(take(&s, true)?.is_none());
        assert_eq!(fs::read_dir(dir.path())?.count(), before);
        assert!(take(&s, false)?.is_some());
        Ok(())
    }
    #[test]
    fn a_disk_that_hangs_leaves_a_gap_and_playback_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        // Eleven seconds of a rising line, so that every frame can be told.
        let mut t = session::create("Line".into(), |w| {
            for k in 0..RATE * 11 {
                let x = k as f32 / 1e6;
                w.write_sample(x)?;
                w.write_sample(-x)?;
            }
            Ok(())
        })?;
        t.lane.volume = 1.;
        let s = Session {
            tracks: vec![t],
            master: 1.,
            ..Session::default()
        };
        let (roll, mix) = roll(&s, dir.path())?;
        let health = mix.reel.health.clone();
        health.stuck.store(true, Relaxed);
        let (mut p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
        let mut heard = vec![];
        let mut worst = Duration::ZERO;
        while !p.done() {
            // Six seconds without the disk, and then it goes on.
            if heard.len() >= RATE as usize * 6 && health.stuck.swap(false, Relaxed) {
                while mix.written() < RATE as u64 * ROOM as u64 {
                    thread::sleep(Duration::from_millis(5));
                }
            }
            let began = Instant::now();
            heard.extend(out.play(512, Instant::now()));
            worst = worst.max(began.elapsed());
        }
        let underruns = p.meter().1;
        let end = p.performed();
        p.stop()?;
        let done = mix.finish(end, Spec::default(), &Progress::default())?;
        let done = done.context("Nothing was recorded")?;
        // Nothing that was played suffered from it.
        assert_eq!(underruns, 0, "{worst:?}");
        let line = |k: usize| k as f32 / 1e6;
        let last = RATE as usize * 11;
        assert!(heard[..last].iter().enumerate().all(|(k, x)| *x == line(k)));
        // The gap is known, silent, and nothing behind it has moved.
        let pcm = self::heard(&done.path)?;
        assert_eq!((done.frames, pcm.len()), (last as u64, last * 2));
        let [(from, len)] = done.holes[..] else {
            panic!("{:?}", done.holes)
        };
        assert_eq!(from, (RATE as usize * ROOM / BLOCK * BLOCK) as u64);
        assert!(len >= RATE as u64);
        for (k, f) in pcm.chunks_exact(2).enumerate() {
            let missing = (from..from + len).contains(&(k as u64));
            assert_eq!(f[0], if missing { 0. } else { line(k) }, "frame {k}");
        }
        Ok(())
    }
    #[test]
    fn what_a_crash_leaves_can_be_opened_and_names_never_clash() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = Session {
            tracks: vec![crate::audio::graph_tests::noise(40_000, 3)?],
            ..Session::default()
        };
        let (roll, mix) = roll(&s, dir.path())?;
        let (mut p, mut out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
        while !p.done() {
            out.play(512, Instant::now());
        }
        p.stop()?;
        while mix.written() < 40_000 {
            thread::sleep(Duration::from_millis(2));
        }
        // As if the program had died now: the header knows nothing yet.
        let copy = dir.path().join("left.wav");
        thread::sleep(Duration::from_millis(50));
        fs::copy(mix.path(), &copy)?;
        let entry = journal::Entry {
            name: "Master".into(),
            file: copy,
            place: 0,
        };
        assert_eq!(journal::read(&entry)?.media.frames, 40_000);
        for want in ["A-b 1.wav", "A-b 2.wav"] {
            let path = unused(dir.path(), "A/b", "wav")?;
            assert!(path.ends_with(want));
            fs::write(path, b"x")?;
        }
        // Cancelled, the recording itself is still there.
        let stop = Progress::default();
        stop.cancel();
        let kept = mix.path().to_owned();
        assert!(mix.finish(40_000, Spec::default(), &stop).is_err());
        assert_eq!(session::import(&kept)?.media.frames, 40_000);
        Ok(())
    }
    #[test]
    fn it_goes_into_a_project_silent_and_with_its_gaps_marked() -> Result<()> {
        let mut s = song(3)?;
        let dir = tempfile::tempdir()?;
        let frames = s.end() as usize;
        let want = render(&s)?;
        let (done, _) = record(&s, dir.path(), frames, Spec::default())?;
        let place = (500, done.frames);
        let i = s.add_recording("Song 1", &done.tape, place, &[(9_000, 200)])?;
        let l = &s.tracks[i].lane;
        assert_eq!((l.mute, l.clips.len()), (true, 1));
        assert_eq!((l.clips[0].start, l.clips[0].len), (500, done.frames));
        assert!(s.cues.iter().any(|f| f.frame == 9_500));
        // Alone it is the song.
        let mut one = Session {
            tracks: vec![s.tracks.swap_remove(i)],
            master: 1.,
            ..Session::default()
        };
        let l = &mut one.tracks[0].lane;
        (l.mute, l.volume, l.pan, l.clips[0].start) = (false, 1., 0., 0);
        let again = render(&one)?;
        assert_eq!(again.len() as u64, done.frames * 2);
        assert!(again.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6));
        Ok(())
    }
}
