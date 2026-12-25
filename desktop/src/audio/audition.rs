// SPDX-License-Identifier: GPL-3.0-or-later
//! Low latency MIDI monitor. This separate cue never enters a take or export.
use super::*;
use session::LiveMidi::{self, *};
#[derive(Default, Clone, Copy)]
struct Voice {
    ch: u8,
    key: u8,
    velocity: f32,
    pressure: f32,
    phase: f32,
    gain: f32,
    inc: f32,
    held: bool,
    released: bool,
}
impl Voice {
    fn tune(&mut self, bend: i16, rate: f32) {
        self.inc = 440. / rate * 2f32.powf((self.key as f32 - 69. + bend as f32 / 4096.) / 12.);
    }
}
/// Synthesized at the device's own rate, so a key is heard without the delay
/// that converting it would add.
struct Bank {
    rate: f32,
    /// Smoothing per device frame while a key rises and after its release.
    rise: f32,
    fall: f32,
    voices: [Voice; 32],
    count: usize,
    pedal: [bool; 16],
    bend: [i16; 16],
}
impl Bank {
    fn new(rate: u32) -> Self {
        // Tuned per timeline frame. Keep the same time at any rate.
        let pole = |x: f32| {
            if rate == RATE {
                x
            } else {
                -(f32::ln_1p(-x) * RATE as f32 / rate as f32).exp_m1()
            }
        };
        Self {
            rate: rate as f32,
            rise: pole(0.012),
            fall: pole(0.004),
            voices: Default::default(),
            count: 0,
            pedal: [false; 16],
            bend: [0; 16],
        }
    }
    fn event(&mut self, msg: LiveMidi) {
        match msg {
            On {
                channel,
                key,
                velocity: 0,
            }
            | Off { channel, key } => {
                if let Some(v) = self.voices[..self.count]
                    .iter_mut()
                    .find(|v| v.ch == channel && v.key == key && v.held)
                {
                    v.held = false;
                    v.released = !self.pedal[channel as usize];
                }
            }
            On {
                channel,
                key,
                velocity,
            } => {
                if self.count == self.voices.len() {
                    self.voices.rotate_left(1);
                    self.count -= 1;
                }
                let mut v = Voice {
                    ch: channel,
                    key,
                    velocity: velocity as f32 / 127.,
                    held: true,
                    ..Voice::default()
                };
                v.tune(self.bend[channel as usize], self.rate);
                self.voices[self.count] = v;
                self.count += 1;
            }
            _ => {
                if let Bend { channel, value } = msg {
                    self.bend[channel as usize] = value;
                }
                if let Control {
                    channel,
                    control: 64,
                    value,
                } = msg
                {
                    self.pedal[channel as usize] = value >= 64;
                }
                for v in &mut self.voices[..self.count] {
                    match msg {
                        Bend { channel, value } if v.ch == channel => v.tune(value, self.rate),
                        Pressure {
                            channel,
                            key,
                            value,
                        } if v.ch == channel && key.is_none_or(|k| v.key == k) => {
                            v.pressure = value as f32 / 127.
                        }
                        Control {
                            channel,
                            control: 64,
                            value,
                        } if v.ch == channel && value < 64 && !v.held => v.released = true,
                        Control {
                            channel,
                            control: 120 | 123,
                            ..
                        } if v.ch == channel => {
                            v.released = true;
                            v.held = false;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    fn sample(&mut self) -> f32 {
        let mut sum = 0.;
        let mut i = 0;
        while i < self.count {
            let v = &mut self.voices[i];
            let target = if v.released {
                0.
            } else {
                v.velocity * (1. + v.pressure)
            };
            v.gain += (target - v.gain) * if v.released { self.fall } else { self.rise };
            sum += (v.phase * std::f32::consts::TAU).sin() * v.gain;
            v.phase = (v.phase + v.inc).fract();
            if v.released && v.gain < 1e-5 {
                self.count -= 1;
                self.voices[i..=self.count].rotate_left(1);
            } else {
                i += 1;
            }
        }
        (sum * 0.085).clamp(-0.5, 0.5)
    }
}
pub struct Cue {
    tx: Producer<LiveMidi>,
    reset: Arc<AtomicBool>,
    stream: Option<Stream>,
    failed: Arc<AtomicBool>,
}
pub(super) struct Reader {
    rx: Consumer<LiveMidi>,
    reset: Arc<AtomicBool>,
    bank: Bank,
}
impl Reader {
    pub(super) fn drain(&mut self) {
        let n = self.rx.slots();
        if self.reset.swap(false, Relaxed) {
            for _ in 0..n {
                let _ = self.rx.pop();
            }
            self.bank = Bank::new(self.bank.rate as u32);
            return;
        }
        for _ in 0..n {
            if let Ok(msg) = self.rx.pop() {
                self.bank.event(msg);
            }
        }
    }
    pub(super) fn sample(&mut self) -> f32 {
        self.bank.sample()
    }
}
impl Cue {
    /// `rate` is the output device's.
    pub(super) fn pair(rate: u32) -> (Self, Reader) {
        let (tx, rx) = RingBuffer::new(512);
        let reset = Arc::new(AtomicBool::new(false));
        (
            Self {
                tx,
                reset: reset.clone(),
                stream: None,
                failed: Default::default(),
            },
            Reader {
                rx,
                reset,
                bank: Bank::new(rate),
            },
        )
    }
    pub fn send(&mut self, event: LiveMidi) -> Result<()> {
        if self.tx.push(event).is_err() {
            self.silence();
            bail!("Monitor overloaded. Keys reset");
        }
        Ok(())
    }
    pub fn silence(&self) {
        self.reset.store(true, Relaxed);
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Relaxed)
    }
    pub fn open(config: &AudioConfig) -> Result<Self> {
        let (d, c, fmt) = device(false, config)?;
        let (mut cue, keys) = Self::pair(c.sample_rate.0);
        fn build<T: SizedSample + FromSample<f32>>(
            d: &Device,
            c: &StreamConfig,
            mut keys: Reader,
            failed: Arc<AtomicBool>,
        ) -> Result<Stream> {
            Ok(d.build_output_stream(
                c,
                move |data: &mut [T], _| {
                    keys.drain();
                    for frame in data.chunks_exact_mut(2) {
                        frame.fill(T::from_sample(keys.sample()));
                    }
                },
                move |_| failed.store(true, Relaxed),
                None,
            )?)
        }
        let fail = cue.failed.clone();
        let stream = match fmt {
            SampleFormat::F32 => build::<f32>(&d, &c, keys, fail),
            SampleFormat::I16 => build::<i16>(&d, &c, keys, fail),
            _ => build::<i32>(&d, &c, keys, fail),
        }?;
        stream.play()?;
        cue.stream = Some(stream);
        Ok(cue)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedal_pitch_release_and_overflow() -> Result<()> {
        let (mut cue, mut r) = Cue::pair(RATE);
        let event = On {
            channel: 4,
            key: 69,
            velocity: 100,
        };
        cue.send(event)?;
        cue.send(Control {
            channel: 4,
            control: 64,
            value: 127,
        })?;
        cue.send(Off {
            channel: 4,
            key: 69,
        })?;
        cue.send(Bend {
            channel: 4,
            value: 4096,
        })?;
        r.drain();
        assert!(r.bank.voices[0].inc > 440. / RATE as f32);
        assert!((0..4000).any(|_| r.sample().abs() > 0.03));
        cue.send(Control {
            channel: 4,
            control: 64,
            value: 0,
        })?;
        r.drain();
        for _ in 0..4000 {
            r.sample();
        }
        assert_eq!(r.bank.count, 0);
        for _ in 0..512 {
            cue.send(event)?;
        }
        assert!(cue.send(event).is_err());
        r.drain();
        assert_eq!(r.sample(), 0.);
        Ok(())
    }
}
