// SPDX-License-Identifier: GPL-3.0-or-later
//! Master export settings and loudness analysis, rendered off the UI thread.
use super::*;
use crate::{
    audio::mastering::{render, Options, Report},
    bridge::Tool,
};

const BITS: [u16; 3] = [16, 24, 32];
/// Name, LUFS target and true peak ceiling.
const PRESETS: [(&str, i32, i32); 4] = [
    ("Streaming", -14, -1),
    ("Podcast", -16, -1),
    ("Broadcast", -23, -1),
    ("Loud", -9, -1),
];

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    bits: u16,
    tail: u32,
    normalize: bool,
    target: i32,
    ceiling: i32,
    /// Unset ends follow the arrangement as it grows or shrinks.
    start: Option<u64>,
    end: Option<u64>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            bits: 24,
            tail: 0,
            normalize: false,
            target: -14,
            ceiling: -1,
            start: None,
            end: None,
        }
    }
}
impl Settings {
    fn preset(&self) -> Option<usize> {
        PRESETS
            .iter()
            .position(|p| self.normalize && (p.1, p.2) == (self.target, self.ceiling))
    }
    /// The requested part of an arrangement of `len` frames.
    fn range(&self, len: u64) -> Result<(u64, u64)> {
        ensure!(len > 0, "Add audio before mastering");
        let start = self.start.unwrap_or(0);
        let end = self.end.unwrap_or(len).min(len);
        ensure!(
            start < end,
            "The range is outside the song. Choose Whole song"
        );
        Ok((start, end))
    }
    /// A tail only makes sense where the song itself stops.
    fn rings_out(&self, len: u64) -> bool {
        self.end.is_none_or(|end| end >= len)
    }
    fn options(&self, len: u64) -> Result<Options> {
        let range = self.range(len)?;
        Ok(Options {
            bits: self.bits,
            tail: if self.rings_out(len) { self.tail } else { 0 },
            target: self.normalize.then_some(self.target),
            ceiling: self.ceiling,
            range: (range != (0, len)).then_some(range),
        })
    }
}

struct Worker {
    handle: JoinHandle<Result<Report>>,
    /// None while only analyzing.
    path: Option<PathBuf>,
    id: u64,
    settings: Settings,
}
struct Measured {
    report: Report,
    id: u64,
    settings: Settings,
}
#[derive(Default)]
pub(super) struct Editor {
    pub(super) active: bool,
    settings: Settings,
    worker: Option<Worker>,
    last: Option<Measured>,
}

fn clock(frame: u64) -> String {
    let tenths = frame * 10 / RATE as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}
/// Silence has no finite loudness or peak.
fn level(v: f64, unit: &str) -> String {
    if v.is_finite() {
        format!("{v:.1} {unit}")
    } else {
        "Silent".into()
    }
}
fn summary(r: &Report) -> String {
    format!(
        "{} • {} • {:.1} LU range • {:+.1} dB gain • {} clipped • {}",
        level(r.integrated, "LUFS"),
        level(r.peak, "dBTP"),
        r.range,
        r.gain,
        r.clipped,
        clock(r.frames)
    )
}

impl Studio {
    pub(super) fn mastering_busy(&self) -> bool {
        self.mastering.worker.is_some()
    }
    pub(super) fn mastering_tools(&self) -> Vec<Tool> {
        let m = &self.mastering;
        let s = &m.settings;
        let len = self.now.session.end();
        let running = m.worker.as_ref().map(|w| w.path.is_some());
        let fresh = m
            .last
            .as_ref()
            .is_some_and(|l| l.id == self.now.id && l.settings == *s);
        let results = if m.last.is_some() && !fresh {
            "Results (outdated)"
        } else {
            "Results"
        };
        let result = |label: &str, value: fn(&Report) -> String| {
            tool(
                results,
                label,
                m.last
                    .as_ref()
                    .map_or("Analyze".into(), |l| value(&l.report)),
                fresh,
            )
        };
        let whole = s.start.is_none() && s.end.is_none();
        vec![
            tool(
                "Export",
                "Export master",
                if running == Some(true) {
                    "Rendering…"
                } else {
                    "WAV"
                },
                running == Some(true),
            ),
            tool(
                "Export",
                "Analyze only",
                if running == Some(false) {
                    "Measuring…"
                } else {
                    "No file"
                },
                running == Some(false),
            ),
            tool(
                "Export",
                "Bit depth",
                if s.bits == 32 {
                    "32-bit float".into()
                } else {
                    format!("{}-bit", s.bits)
                },
                false,
            ),
            tool(
                "Export",
                "Effect tail",
                if s.rings_out(len) {
                    format!("{} s", s.tail)
                } else {
                    "Song end only".into()
                },
                s.tail > 0 && s.rings_out(len),
            ),
            tool(
                "Loudness",
                "Normalize",
                if s.normalize { "On" } else { "Off" },
                s.normalize,
            ),
            tool(
                "Loudness",
                "Preset",
                match s.preset() {
                    Some(i) => PRESETS[i].0,
                    None if s.normalize => "Custom",
                    None => "Off",
                },
                s.preset().is_some(),
            ),
            tool(
                "Loudness",
                "Target",
                format!("{} LUFS", s.target),
                s.normalize,
            ),
            tool(
                "Loudness",
                "Peak ceiling",
                format!("{} dBTP", s.ceiling),
                s.normalize,
            ),
            tool(
                "Range",
                "Start at cursor",
                clock(s.start.unwrap_or(0)),
                s.start.is_some(),
            ),
            tool(
                "Range",
                "End at cursor",
                clock(s.end.unwrap_or(len).min(len)),
                s.end.is_some(),
            ),
            tool("Range", "Selected clip", "Use", false),
            tool(
                "Range",
                "Whole song",
                if whole { "On" } else { "Reset" },
                whole,
            ),
            result("Integrated", |r| level(r.integrated, "LUFS")),
            result("True peak", |r| level(r.peak, "dBTP")),
            result("Loudness range", |r| format!("{:.1} LU", r.range)),
            result("Gain / clipped", |r| {
                format!("{:+.1} dB / {}", r.gain, r.clipped)
            }),
        ]
    }
    pub(super) fn mastering_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let len = self.now.session.end();
        let at = self.cursor;
        match k {
            0 | 1 => return self.mastering_start(k == 0),
            12..=15 => {
                let l = self
                    .mastering
                    .last
                    .as_ref()
                    .context("Choose Analyze only or Export master first")?;
                let old = l.id != self.now.id || l.settings != self.mastering.settings;
                self.status = format!(
                    "{}{}",
                    if old { "Outdated • " } else { "" },
                    summary(&l.report)
                );
                return Ok(());
            }
            _ => {}
        }
        // Edit a copy so a refused change leaves the settings alone.
        let mut s = self.mastering.settings;
        match k {
            2 => {
                let i = BITS.iter().position(|b| *b == s.bits).unwrap_or(1);
                s.bits = BITS[(i as i32 + d).rem_euclid(3) as usize];
            }
            3 => {
                ensure!(
                    s.rings_out(len),
                    "The tail needs a range that reaches the song end"
                );
                s.tail = (s.tail as i32 + d).clamp(0, 30) as u32;
            }
            4 => s.normalize = !s.normalize,
            5 => {
                let n = PRESETS.len() as i32;
                let i = match s.preset() {
                    Some(i) => (i as i32 + d).rem_euclid(n),
                    None if d < 0 => n - 1,
                    None => 0,
                };
                (_, s.target, s.ceiling) = PRESETS[i as usize];
                s.normalize = true;
            }
            6 | 7 => {
                ensure!(s.normalize, "Turn on Normalize first");
                if k == 6 {
                    s.target = (s.target + d).clamp(-36, -6);
                } else {
                    s.ceiling = (s.ceiling + d).clamp(-12, 0);
                }
            }
            8 => {
                ensure!(at < len, "Move the cursor before the song end");
                s.start = (at > 0).then_some(at);
                // Moving past the old end starts a new range.
                s.end = s.end.filter(|end| *end > at);
            }
            9 => {
                ensure!(
                    at > s.start.unwrap_or(0),
                    "Move the cursor after the range start"
                );
                s.end = (at < len).then_some(at);
            }
            10 => {
                let c = self
                    .now
                    .session
                    .tracks
                    .get(self.now.track)
                    .and_then(|t| t.lane.clips.get(self.now.clip))
                    .context("Select a clip")?;
                s.start = (c.start > 0).then_some(c.start);
                s.end = (c.end() < len).then_some(c.end());
            }
            11 => {
                s.start = None;
                s.end = None;
            }
            _ => anyhow::bail!("Unknown mastering control"),
        }
        if matches!(k, 8..=11) {
            let (start, end) = s.range(len)?;
            self.status = format!("Master range {} to {}", clock(start), clock(end));
        }
        self.mastering.settings = s;
        Ok(())
    }
    fn mastering_start(&mut self, export: bool) -> Result<()> {
        ensure!(
            !self.busy() && !self.mastering_busy(),
            "Wait for the current file to finish"
        );
        let settings = self.mastering.settings;
        let options = settings.options(self.now.session.end())?;
        let path = if export {
            Some(output_path("wav")?)
        } else {
            None
        };
        let session = self.now.session.clone();
        let out = path.clone();
        self.mastering.worker = Some(Worker {
            handle: std::thread::spawn(move || render(&session, out.as_deref(), options)),
            path,
            id: self.now.id,
            settings,
        });
        self.status = if export {
            "Rendering master…"
        } else {
            "Measuring loudness…"
        }
        .into();
        Ok(())
    }
    pub(super) fn mastering_tick(&mut self) -> Result<()> {
        let Some(w) = self.mastering.worker.take_if(|w| w.handle.is_finished()) else {
            return Ok(());
        };
        let report = w
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Mastering worker stopped")))
            .context(if w.path.is_some() {
                "Master export failed"
            } else {
                "Analysis failed"
            })?;
        self.status = match &w.path {
            Some(p) => format!(
                "Exported ~/Music/TrackCraft/Skia/{} • {}",
                p.file_name().unwrap_or_default().to_string_lossy(),
                summary(&report)
            ),
            None => format!("Analyzed • {}", summary(&report)),
        };
        self.mastering.last = Some(Measured {
            report,
            id: w.id,
            settings: w.settings,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_stay_in_range_and_follow_the_song() -> Result<()> {
        let mut a = Studio::new(None)?;
        let len = a.now.session.end();
        let tools = a.mastering_tools();
        assert_eq!(tools.len(), 16);
        for group in tools.chunks(4) {
            assert!(group.iter().all(|t| t.group == group[0].group));
        }
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.bits, o.tail, o.target, o.range), (24, 0, None, None));
        assert!(a.mastering_tool(6, 1).is_err() && a.mastering_tool(16, 1).is_err());

        a.mastering_tool(2, 1)?;
        a.mastering_tool(3, 99)?;
        a.mastering_tool(5, 1)?;
        a.mastering_tool(6, 99)?;
        a.mastering_tool(7, -99)?;
        let o = a.mastering.settings.options(len)?;
        assert_eq!(
            (o.bits, o.tail, o.target, o.ceiling),
            (32, 30, Some(-6), -12)
        );

        a.cursor = 48000;
        a.mastering_tool(8, 1)?;
        assert!(a.mastering_tool(9, 1).is_err());
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.tail, o.range), (30, Some((48000, len))));
        a.cursor = 96000;
        a.mastering_tool(9, 1)?;
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.tail, o.range), (0, Some((48000, 96000))));
        assert!(a.mastering_tool(3, 1).is_err());
        // The song shrank to the range end, then below its start.
        assert_eq!(a.mastering.settings.options(96000)?.tail, 30);
        assert!(a.mastering.settings.options(48000).is_err());
        a.mastering_tool(11, 1)?;
        assert!(a.mastering.settings.options(len)?.range.is_none());
        a.now.session.tracks.clear();
        assert!(a.mastering_tool(1, 1).is_err() && !a.mastering_busy());
        Ok(())
    }

    #[test]
    fn analysis_runs_in_background_and_goes_stale() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.cursor = 96000;
        a.mastering_tool(9, 1)?;
        assert!(a.mastering_tool(12, 1).is_err());
        a.mastering_tool(1, 1)?;
        assert!(a.mastering_busy() && a.mastering_tool(1, 1).is_err());
        let began = Instant::now();
        while a.mastering_busy() {
            assert!(began.elapsed().as_secs() < 60, "Analysis did not finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
            a.mastering_tick()?;
        }
        assert!(a.status.starts_with("Analyzed"));
        assert_eq!(a.mastering.last.as_ref().unwrap().report.frames, 96000);
        assert!(a.mastering_tools()[12].active);
        a.mastering_tool(4, 1)?;
        assert!(!a.mastering_tools()[12].active);
        a.mastering_tool(12, 1)?;
        assert!(a.status.starts_with("Outdated"));
        Ok(())
    }
}
