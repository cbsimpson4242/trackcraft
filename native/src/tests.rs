// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests for DSP building blocks and file formats.

use crate::dsp::{pan_matrix, Effect, Meter, Resampler};
use crate::media::FrameSource;
use crate::project::Device;
use crate::sinks::{SampleFormat, WavWriter};
use crate::util::{parse_time, Args, TimeSpec};
use std::f64::consts::PI;

fn sine(rate: u32, freq: f64, amp: f64, secs: f64, ch: usize) -> Vec<f32> {
    let n = (rate as f64 * secs) as usize;
    let mut v = Vec::with_capacity(n * ch);
    for i in 0..n {
        let s = (amp * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32;
        for _ in 0..ch {
            v.push(s);
        }
    }
    v
}

#[test]
fn ebu_r128_reference_levels() {
    // EBU Tech 3341: 1 kHz stereo sine at -23 dBFS reads -23 LUFS.
    for rate in [44100, 48000, 96000] {
        let mut m = Meter::new(rate, 2, true);
        m.push(&sine(rate, 1000.0, 10f64.powf(-23.0 / 20.0), 20.0, 2));
        let l = m.result();
        assert!((l.integrated + 23.0).abs() < 0.05, "rate {rate}: {}", l.integrated);
        assert!(l.range < 0.1);
        assert!((l.peak_db + 23.0).abs() < 0.01);
        assert!((l.true_peak_db.unwrap() + 23.0).abs() < 0.1);
    }
    // Mono full-scale 1 kHz is about -3.01 LUFS.
    let mut m = Meter::new(48000, 1, false);
    m.push(&sine(48000, 1000.0, 1.0, 10.0, 1));
    assert!((m.result().integrated + 3.01).abs() < 0.06);
}

#[test]
fn gating_ignores_silence() {
    let mut m = Meter::new(48000, 2, false);
    m.push(&sine(48000, 1000.0, 0.1, 10.0, 2));
    m.push(&vec![0.0; 48000 * 2 * 30]);
    let l = m.result();
    assert!((l.integrated - (-20.0)).abs() < 0.1, "{}", l.integrated);
}

#[test]
fn true_peak_exceeds_sample_peak_for_intersample_overs() {
    // fs/4 sine with 45 degree phase: samples at 0.707, true peak at 1.0.
    let rate = 48000;
    let v: Vec<f32> = (0..48000).map(|i| ((PI / 2.0) * i as f64 + PI / 4.0).sin() as f32).collect();
    let mut m = Meter::new(rate, 1, true);
    m.push(&v);
    let l = m.result();
    assert!((l.peak_db + 3.01).abs() < 0.05);
    assert!(l.true_peak_db.unwrap() > -0.5, "{:?}", l.true_peak_db);
}

struct VecSource {
    data: Vec<f32>,
    ch: usize,
    pos: usize,
}

impl FrameSource for VecSource {
    fn channels(&self) -> usize {
        self.ch
    }
    fn read(&mut self, out: &mut [f32]) -> crate::util::Result<usize> {
        let n = (out.len().min(self.data.len() - self.pos)) / self.ch;
        out[..n * self.ch].copy_from_slice(&self.data[self.pos..self.pos + n * self.ch]);
        self.pos += n * self.ch;
        Ok(n)
    }
}

fn zero_crossings(v: &[f32]) -> usize {
    v.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
}

#[test]
fn resampler_ratio_and_level() {
    let src = sine(44100, 441.0, 0.5, 2.0, 1);
    // 44.1k -> 48k at unity speed: same frequency and level.
    let mut r = Resampler::new(VecSource { data: src.clone(), ch: 1, pos: 0 }, 44100.0 / 48000.0, 0.0);
    let mut out = vec![0f32; 96000];
    let n = crate::render::read_full(&mut r, &mut out).unwrap();
    assert!(n >= 95990, "{n}");
    let mid = &out[4800..91200];
    let peak = mid.iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!((peak - 0.5).abs() < 0.01, "{peak}");
    let zc = zero_crossings(mid) as f64 / (mid.len() as f64 / 48000.0);
    assert!((zc - 441.0).abs() < 2.0, "{zc}");
    // Half speed: frequency halves, duration doubles.
    let mut r = Resampler::new(VecSource { data: src, ch: 1, pos: 0 }, 44100.0 * 0.5 / 48000.0, 0.0);
    let mut out = vec![0f32; 200000];
    let n = crate::render::read_full(&mut r, &mut out).unwrap();
    assert!((n as i64 - 192000).abs() < 80, "{n}");
    let zc = zero_crossings(&out[9600..182400]) as f64 / ((182400 - 9600) as f64 / 48000.0);
    assert!((zc - 220.5).abs() < 2.0, "{zc}");
}

#[test]
fn web_audio_panner_laws() {
    let m = pan_matrix(0.0, 1);
    assert!((m[0] - 0.5f64.sqrt()).abs() < 1e-12 && (m[2] - 0.5f64.sqrt()).abs() < 1e-12);
    let m = pan_matrix(-1.0, 1);
    assert!((m[0] - 1.0).abs() < 1e-12 && m[2].abs() < 1e-12);
    // Stereo input at centre is passed through unchanged.
    let m = pan_matrix(0.0, 2);
    assert!((m[0] - 1.0).abs() < 1e-12 && m[1].abs() < 1e-12 && m[2].abs() < 1e-12 && (m[3] - 1.0).abs() < 1e-12);
    // Hard right folds the left channel into the right.
    let m = pan_matrix(1.0, 2);
    assert!(m[0].abs() < 1e-12 && (m[2] - 1.0).abs() < 1e-12 && (m[3] - 1.0).abs() < 1e-12);
}

fn device(kind: &str, params: serde_json::Value) -> Device {
    Device { kind: kind.into(), enabled: true, params: params.as_object().unwrap().clone() }
}

#[test]
fn filter_drive_delay_behave_like_the_browser_graph() {
    let rate = 48000;
    let mut f = Effect::new(&device("filter", serde_json::json!({"cutoff": 500, "resonance": 0})), rate, 120.0, 1);
    let mut hi = sine(rate, 8000.0, 1.0, 1.0, 1);
    f.process(&mut hi, 1);
    let peak = hi[24000..].iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!(peak < 0.01, "8 kHz through a 500 Hz lowpass: {peak}");
    let mut lo = sine(rate, 50.0, 1.0, 1.0, 1);
    f = Effect::new(&device("filter", serde_json::json!({"cutoff": 500, "resonance": 0})), rate, 120.0, 1);
    f.process(&mut lo, 1);
    let peak = lo[24000..].iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!((peak - 1.0).abs() < 0.02, "{peak}");

    let mut d = Effect::new(&device("drive", serde_json::json!({"drive": 0, "output": 0})), rate, 120.0, 1);
    let mut x = vec![2.0f32, -2.0, 0.5];
    d.process(&mut x, 1);
    assert!((x[0] as f64 - 1f64.tanh()).abs() < 1e-6 && (x[1] as f64 + 1f64.tanh()).abs() < 1e-6);
    assert!((x[2] as f64 - 0.5f64.tanh()).abs() < 1e-4);
    assert!(d.approximation().is_some());

    // Delay of 0.5 beat at 120 bpm = 0.25 s, mix 50 %, feedback 50 %.
    let mut d = Effect::new(&device("delay", serde_json::json!({"time": 0.5, "feedback": 50, "mix": 50})), rate, 120.0, 1);
    let mut x = vec![0f32; rate as usize];
    x[0] = 1.0;
    d.process(&mut x, 1);
    assert!((x[0] - 0.5).abs() < 1e-6);
    assert!((x[12000] - 0.5).abs() < 1e-6, "{}", x[12000]);
    assert!((x[24000] - 0.25).abs() < 1e-6, "{}", x[24000]);
    assert!(x[1..12000].iter().all(|v| v.abs() < 1e-9));
}

#[test]
fn wav_writer_headers() {
    for (fmt, bits, code) in [(SampleFormat::S16, 16, 1), (SampleFormat::S24, 24, 1), (SampleFormat::F32, 32, 3)] {
        let cur = std::io::Cursor::new(Vec::new());
        let mut w = WavWriter::new(cur, 44100, 2, fmt).unwrap();
        w.write(&[0.5, -0.5, 0.25, -0.25]).unwrap();
        let bytes = w.finish().unwrap().into_inner();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        assert_eq!(&bytes[48..52], b"fmt ");
        assert_eq!(u16::from_le_bytes([bytes[56], bytes[57]]), code);
        assert_eq!(u16::from_le_bytes([bytes[70], bytes[71]]), bits);
        assert_eq!(&bytes[72..76], b"data");
        assert_eq!(u32::from_le_bytes(bytes[76..80].try_into().unwrap()) as usize, 4 * bits as usize / 8);
    }
}

#[test]
fn time_and_argument_parsing() {
    assert!(matches!(parse_time("1:02:03.5").unwrap(), TimeSpec::Seconds(s) if (s - 3723.5).abs() < 1e-9));
    assert!(matches!(parse_time("16b").unwrap(), TimeSpec::Beats(b) if b == 16.0));
    assert!(matches!(parse_time("90s").unwrap(), TimeSpec::Seconds(s) if s == 90.0));
    assert!(parse_time("-3").is_err() && parse_time("abc").is_err());
    let mut a = Args::parse(vec!["x.json".into(), "--rate=44100".into(), "-o".into(), "-".into(), "--quiet".into()], &["--rate", "-o"]).unwrap();
    assert_eq!(a.num::<u32>(&["--rate"]).unwrap(), Some(44100));
    assert_eq!(a.value(&["-o"]).as_deref(), Some("-"));
    assert!(a.flag(&["--quiet"]));
    assert_eq!(a.positionals(), vec!["x.json".to_string()]);
    a.finish().unwrap();
    let a = Args::parse(vec!["--bogus".into()], &[]).unwrap();
    assert!(a.finish().is_err());
}

#[test]
fn a_missing_client_library_is_told_and_nothing_else_happens() {
    let e = crate::jack::first_of(&["libnobody-has-this.so.0\0"]).unwrap_err();
    assert!(e.to_string().contains("not installed"), "{e}");
    // With the library there may still be no server. Neither is a crash.
    if let Ok(calls) = crate::server::Calls::load() {
        drop(crate::server::Visit::new(calls, "trackcraft-test"));
    }
}
