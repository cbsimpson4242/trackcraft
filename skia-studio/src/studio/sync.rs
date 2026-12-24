// SPDX-License-Identifier: GPL-3.0-or-later
//! Optional transport and pad feedback on the selected duplex MIDI port.
//! Message delivery is off the audio callback. The clock follows frames consumed.
use super::*;
use std::{fs::File, io::Write};
#[derive(Default)]
pub(super) struct Sync {
    port: Option<File>,
    position: Option<u64>,
    pulses: u64,
    lit: u16,
}
fn ticks(beat: f64) -> u64 {
    (beat * 24. + 1e-8).floor() as u64
}
fn send(mut out: impl Write, state: &mut Sync, beat: f64, frame: u64, lit: u16) -> Result<()> {
    let tick = ticks(beat);
    if state.position.is_none_or(|p| p > frame) || tick < state.pulses || tick - state.pulses > 12 {
        if state.position.is_some() {
            out.write_all(&[0xfc])?;
        }
        if frame == 0 {
            out.write_all(&[0xfa])?;
        } else {
            let pos = (tick / 6).min(16383);
            out.write_all(&[0xf2, (pos & 127) as u8, (pos >> 7) as u8, 0xfb])?;
        }
        state.pulses = tick;
    }
    for _ in state.pulses..tick {
        out.write_all(&[0xf8])?;
    }
    state.pulses = tick;
    state.position = Some(frame);
    for i in 0..16 {
        if (lit ^ state.lit) & (1 << i) != 0 {
            out.write_all(&[0xbf, 16 + i, if lit & (1 << i) != 0 { 127 } else { 0 }])?;
        }
    }
    state.lit = lit;
    Ok(())
}
impl Sync {
    pub fn enabled(&self) -> bool {
        self.port.is_some()
    }
    pub fn stop(&mut self) {
        if let Some(p) = self.port.as_mut() {
            if self.position.take().is_some() {
                let _ = p.write_all(&[0xfc]);
            }
            for i in 0..16 {
                if self.lit & (1 << i) != 0 {
                    let _ = p.write_all(&[0xbf, 16 + i, 0]);
                }
            }
        }
        self.lit = 0;
        self.pulses = 0;
    }
    pub fn disconnect(&mut self) {
        self.stop();
        self.port = None;
    }
}
impl Drop for Sync {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Studio {
    pub(super) fn sync_toggle(&mut self) -> Result<()> {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        if self.sync.enabled() {
            self.sync.disconnect();
            self.status = "MIDI clock and pad feedback off".into();
        } else {
            let path = self
                .midi
                .port
                .as_ref()
                .context("Choose a duplex MIDI port on F4 first")?;
            ensure!(
                path.metadata()?.file_type().is_char_device(),
                "MIDI port disconnected"
            );
            self.sync.port = Some(
                std::fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(0o4000)
                    .open(path)
                    .context("Port has no writable MIDI output")?,
            );
            self.status = "MIDI clock on • channel 16 CC 16–31 shows active scenes".into();
        }
        Ok(())
    }
    pub(super) fn sync_tick(&mut self) {
        let Some(mut port) = self.sync.port.take() else {
            return;
        };
        if let Some(p) = &self.play {
            let frame = p.position();
            let sec = self.now.session.section(frame);
            let beat =
                sec.beats + (frame - sec.frame) as f64 * sec.bpm as f64 / (RATE as f64 * 60.);
            let lit = self
                .live
                .heard
                .iter()
                .flatten()
                .filter(|&&i| i < 16)
                .fold(0u16, |mask, &i| mask | (1 << i));
            if let Err(e) = send(&mut port, &mut self.sync, beat, frame, lit) {
                self.sync = Default::default();
                self.status = format!("MIDI output stopped • {e}");
                return;
            }
        }
        self.sync.port = Some(port);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_count_resync_and_pad_feedback() -> Result<()> {
        let mut out = vec![];
        let mut s = Sync::default();
        send(&mut out, &mut s, 0., 0, 1)?;
        assert_eq!(out, [0xfa, 0xbf, 16, 127]);
        out.clear();
        for i in 1..=100 {
            send(&mut out, &mut s, i as f64 / 100., 240 * i, 1)?;
        }
        assert_eq!(out, [0xf8; 24]);
        out.clear();
        send(&mut out, &mut s, 0.5, 12000, 0)?;
        assert_eq!(out, [0xfc, 0xf2, 2, 0, 0xfb, 0xbf, 16, 0]);
        Ok(())
    }
}
