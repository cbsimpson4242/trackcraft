// SPDX-License-Identifier: GPL-3.0-or-later
//! Measure the actual render, including plug-ins. Cache it only for exports
//! that need a second pass, so random sources are never rendered twice.
use super::*;
use std::io::{Read, Seek, Write};
use trackcraft_native::{
    dsp::Meter,
    sinks::{SampleFormat as Format, WavWriter as Writer},
};
#[derive(Clone, Copy)]
pub struct Options {
    pub bits: u16,
    pub target: Option<i32>,
    pub ceiling: i32,
    pub tail: u32,
    pub range: Option<(u64, u64)>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            bits: 32,
            target: None,
            ceiling: -1,
            tail: 0,
            range: None,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub integrated: f64,
    pub peak: f64,
    pub range: f64,
    pub gain: f64,
    pub clipped: u64,
    pub frames: u64,
}
fn measure(m: &mut Meter, frames: u64, gain: f64) -> Report {
    // Drain the intersample peak interpolator at the final sample.
    m.push(&[0.; 24]);
    let r = m.result();
    Report {
        integrated: r.integrated,
        peak: r.true_peak_db.unwrap_or(r.peak_db),
        range: r.range,
        gain,
        clipped: r.clipped,
        frames,
    }
}
fn stream(
    s: &Session,
    opts: Options,
    mut sink: impl FnMut(&[f32]) -> Result<()>,
) -> Result<Report> {
    let (from, to) = opts.range.unwrap_or((0, s.end()));
    ensure!(
        from < to && to <= s.end(),
        "Choose a range inside the arrangement"
    );
    ensure!(
        opts.tail <= 30 && (opts.tail == 0 || to == s.end()),
        "Use tails at the end of the arrangement only"
    );
    let end = to + RATE as u64 * opts.tail as u64;
    ensure!(end <= MAX_FRAMES, "Render exceeds the session length limit");
    let mut g = Graph::new(s, 0, false)?;
    g.cursor = Transport::new(0..end as i64).map_err(|_| anyhow!("Invalid export length"))?;
    let mut buf = [[0.; 2]; BLOCK];
    let mut meter = Meter::new(RATE, 2, true);
    let mut pos = 0;
    // Preroll preserves delay lines, sidechains and stateful plug-ins.
    while pos < end {
        let n = g.block(&mut buf)?;
        ensure!(n > 0, "Unexpected end of mix");
        let offset = from.saturating_sub(pos).min(n as u64) as usize;
        if offset < n {
            let samples = buf[offset..n].as_flattened();
            ensure!(samples.iter().all(|x| x.is_finite()), "Invalid mix sample");
            meter.push(samples);
            sink(samples)?;
        }
        pos += n as u64;
    }
    Ok(measure(&mut meter, end - from, 0.))
}
pub fn render(s: &Session, path: Option<&Path>, opts: Options) -> Result<Report> {
    let fmt = match opts.bits {
        16 => Format::S16,
        24 => Format::S24,
        32 => Format::F32,
        _ => bail!("Select 16, 24 or 32 bits"),
    };
    ensure!(
        (-12..=0).contains(&opts.ceiling) && opts.target.is_none_or(|t| (-36..=-6).contains(&t)),
        "Invalid normalization levels"
    );
    let Some(path) = path else {
        return stream(s, opts, |_| Ok(()));
    };
    ensure!(
        path.extension().is_some_and(|s| s == "wav"),
        "Choose a .wav file"
    );
    let mut result = None;
    session::atomic_file(path, false, |file| {
        let mut writer = Writer::new(BufWriter::new(file), RATE, 2, fmt)?;
        result = Some(if let Some(target) = opts.target {
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut temp = tempfile::tempfile_in(dir)?;
            let mut out = BufWriter::new(&mut temp);
            let first = stream(s, opts, |samples| {
                for x in samples {
                    out.write_all(&x.to_le_bytes())?;
                }
                Ok(())
            })?;
            out.flush()?;
            drop(out);
            ensure!(
                first.integrated.is_finite(),
                "Need at least 400 ms of measurable audio to normalize"
            );
            let db = (target as f64 - first.integrated).min(opts.ceiling as f64 - first.peak);
            let gain = 10f64.powf(db / 20.) as f32;
            temp.rewind()?;
            let mut input = BufReader::new(temp);
            let mut meter = Meter::new(RATE, 2, true);
            let mut pcm = [0f32; BLOCK * 2];
            let mut left = first.frames as usize;
            while left > 0 {
                let n = left.min(BLOCK);
                for x in &mut pcm[..n * 2] {
                    let mut b = [0; 4];
                    input.read_exact(&mut b)?;
                    *x = f32::from_le_bytes(b) * gain;
                }
                meter.push(&pcm[..n * 2]);
                writer.write(&pcm[..n * 2])?;
                left -= n;
            }
            measure(&mut meter, first.frames, db)
        } else {
            stream(s, opts, |pcm| writer.write(pcm).map_err(Into::into))?
        });
        writer.finish()?.flush()?;
        Ok(())
    })?;
    result.context("Missing render measurements")
}
/// Print the selected lane through its instruments and inserts, before
/// the fader, room send and bus graph. Preserve the other tracks as-is.
pub fn bounce(s: &Session, i: usize) -> Result<session::Track> {
    ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
    ensure!(
        s.end() <= session::MAX_MEDIA,
        "A bounce holds up to three hours"
    );
    let src = s.tracks.get(i).context("Select a track")?;
    let l = &src.lane;
    let mut track = src.clone();
    let mono = &mut track.lane;
    mono.mute = false;
    mono.solo = false;
    mono.bus = false;
    mono.duck = false;
    mono.send = 0.;
    mono.volume = 1.;
    mono.pan = 0.;
    mono.routing = Default::default();
    // Curves of the strip move on to the new track with its controls.
    let (before, strip) = automation::printed(&l.curves);
    mono.curves = before;
    let song = Session {
        tracks: vec![track],
        master: 1.,
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        ..Default::default()
    };
    let mut graph = Graph::new(&song, 0, false)?;
    // Let track effects ring all the way to the original song boundary.
    graph.cursor = Transport::new(0..s.end() as i64).map_err(|_| anyhow!("Empty arrangement"))?;
    let mut printed = session::create(format!("{} (audio)", l.name), |wav| {
        let mut block = [[0.; 2]; BLOCK];
        loop {
            let n = graph.block(&mut block)?;
            if n == 0 {
                break;
            }
            for &x in block[..n].as_flattened() {
                ensure!(x.is_finite(), "Invalid audio while bouncing");
                wav.write_sample(x)?;
            }
        }
        Ok(())
    })?;
    let dest = &mut printed.lane;
    dest.send = l.send;
    dest.volume = l.volume;
    dest.pan = l.pan;
    dest.solo = l.solo;
    dest.group = l.group;
    dest.bus = l.bus;
    dest.duck = l.duck;
    dest.routing = l.routing.clone();
    dest.curves = strip;
    Ok(printed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounce_reproduces_routed_track_without_doubling_processing() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut s = super::super::tests::fixture(d.path())?;
        let l = &mut s.tracks[0].lane;
        l.volume = 0.57;
        l.pan = 0.19;
        l.automation = vec![(0, 0.2), (600, 0.8)];
        l.fx = Fx::Filter;
        l.routing.output = routing::Output::Bus(s.routing.add("Group")?);
        let full = super::super::tests::render(&s)?;
        let printed = bounce(&s, 0)?;
        s.tracks[0].lane.mute = true;
        s.tracks.push(printed);
        let mix = super::super::tests::render(&s)?;
        assert_eq!(mix.len(), full.len());
        assert!(mix.iter().zip(full).all(|(x, y)| (x - y).abs() < 1e-6));
        Ok(())
    }
    #[test]
    fn range_matches_full_mix_and_refuses_overwrites() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let s = super::super::tests::fixture(dir.path())?;
        let full = super::super::tests::render(&s)?;
        let path = dir.path().join("extract.wav");
        let opts = Options {
            range: Some((155, 941)),
            ..Default::default()
        };
        let r = render(&s, Some(&path), opts)?;
        assert_eq!(r.frames, 786);
        assert!(render(&s, Some(&path), opts).is_err());
        let pcm = WavReader::open(path)?
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(pcm, &full[310..1882]);
        Ok(())
    }
    #[test]
    fn tails_formats_and_peak_ceiling() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut s = super::super::tests::fixture(dir.path())?;
        let c = s.tracks[0].lane.clips[0].clone();
        for i in 1..33 {
            s.tracks[0].lane.clips.push(session::Clip {
                start: c.start + c.len * i,
                ..c.clone()
            });
        }
        for bits in [16, 24, 32] {
            let path = dir.path().join(format!("out-{bits}.wav"));
            let opts = Options {
                bits,
                tail: 1,
                target: Some(-6),
                ceiling: -3,
                ..Default::default()
            };
            let r = render(&s, Some(&path), opts)?;
            assert_eq!(r.frames, s.end() + u64::from(RATE));
            assert!(r.peak <= -2.9999 && r.peak.is_finite() && r.integrated.is_finite());
            assert_eq!(r.clipped, 0);
            let wav = WavReader::open(path)?;
            assert_eq!(wav.duration() as u64, r.frames);
            assert_eq!(wav.spec().bits_per_sample, bits);
        }
        Ok(())
    }
}
