// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices as busy machines and sound servers have them, on made-up time.
use super::*;

const HZ: f64 = RATE as f64;
/// What fits into the device, and what it takes out of that at once.
const ROOM: u64 = 4_096;
const PART: u64 = 1_024;

/// A sound server that takes parts out of a queue at its own steady rate, and
/// a program that is asked to fill what is free, often late.
struct Server {
    base: Instant,
    rate: f64,
    /// Seconds that it has not played for.
    stood: f64,
    /// Frames given to it so far, and those of the song.
    device: u64,
    frame: f64,
    pace: f64,
    dice: u64,
    rail: Option<Rail>,
}
impl Server {
    fn new(ppm: f64) -> Self {
        Self {
            base: Instant::now() + Duration::from_secs(100),
            rate: HZ * (1. + ppm * 1e-6),
            stood: 0.,
            // It begins with a full queue.
            device: ROOM,
            frame: ROOM as f64,
            pace: 1.,
            dice: 7,
            rail: None,
        }
    }
    fn roll(&mut self) -> f64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        (self.dice % 100_000) as f64 / 100_000.
    }
    /// When a frame of the device is heard, in seconds.
    fn heard(&self, device: u64) -> f64 {
        device as f64 / self.rate + self.stood
    }
    fn after(&self, t: f64) -> Instant {
        self.base + Duration::from_secs_f64(t)
    }
    /// From one moment to another. Gives how far off the rail was at worst,
    /// in milliseconds.
    fn run(&mut self, from: f64, to: f64) -> f64 {
        let part = PART as f64 / self.rate;
        let mut worst = 0f64;
        let mut k = ((from - self.stood) / part).ceil() as u64;
        while (k as f64) * part + self.stood < to {
            k += 1;
            // Now and then the program does not get its turn at all, or later.
            if self.roll() < 0.4 {
                continue;
            }
            let late = match self.roll() {
                x if x < 0.1 => self.roll() * 0.015,
                _ => self.roll() * 0.0004,
            };
            let t = k as f64 * part + self.stood + late;
            // Half of the time it is told only of what was free before.
            let taken = if self.roll() < 0.5 { k } else { k - 1 };
            let free = (ROOM + taken * PART).saturating_sub(self.device);
            if free < PART {
                continue;
            }
            let heard = Heard {
                frame: self.frame,
                device: self.device as f64,
                at: self.after(t + (ROOM - free.min(ROOM)) as f64 / HZ),
                pace: self.pace,
            };
            self.rail
                .get_or_insert_with(|| Rail::new(heard))
                .update(heard);
            let rail = self.rail.as_ref().unwrap();
            let is = self.heard(self.device);
            let place = (rail.frame_at(self.after(is)) - self.frame) / HZ;
            worst = worst.max(place.abs() * 1e3);
            // Both ways say the same.
            for ahead in [-9_000., 0., 20_000.] {
                let at = rail.when(self.frame + ahead);
                let back = rail.frame_at(at) - self.frame;
                assert!((back - ahead).abs() < 0.01, "{ahead} {back}");
            }
            self.device += free;
            self.frame += free as f64 * self.pace;
        }
        worst
    }
}

#[test]
fn a_busy_machine_does_not_move_the_clock() {
    for ppm in [0., 60., -180.] {
        let mut s = Server::new(ppm);
        s.run(0., 6.);
        let worst = s.run(6., 60.);
        println!("{ppm} ppm: off by {worst:.3} ms at worst");
        assert!(worst < 0.5, "{ppm}: {worst}");
    }
}

#[test]
fn a_correction_of_the_speed_does_not_disturb_what_it_is_measured_with() {
    let mut s = Server::new(60.);
    s.run(0., 6.);
    let mut worst = 0f64;
    for k in 0..40 {
        s.pace = 1. + [0.004, -0.004, 0.001, 0.][k % 4];
        worst = worst.max(s.run(6. + k as f64, 7. + k as f64));
    }
    println!("off by {worst:.3} ms at worst");
    assert!(worst < 0.5, "{worst}");
}

#[test]
fn after_a_gap_of_the_device_the_clock_is_right_again_soon() {
    for gap in [0.004, 0.0427, 0.5] {
        let mut s = Server::new(60.);
        s.run(0., 10.);
        s.stood += gap;
        s.run(10., 12.);
        let worst = s.run(12., 25.);
        println!("{gap} s: off by {worst:.3} ms at worst");
        assert!(worst < 0.7, "{gap}: {worst}");
    }
}
