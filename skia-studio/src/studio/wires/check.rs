// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the audio page that looks at the computer: what sound needs from
//! it, whether that is there, and what to do where it is not. Nothing is changed
//! from here. A click on a line says all of it.
use super::*;
use std::time::Duration;
use audio::io::{
    checkup::{self, Limit, Look, Real as System, Seen},
    silent::{Quiet, Silent, SECONDS},
};

const CHECK: &str = "System check";
const URGENT: &str = "Real-time priority";
const LIMITS: &str = "Limits of the user";
const MACHINE: &str = "Processor and timer";
const DEVICE: &str = "The device as asked";
const PORTS: &str = "MIDI ports";
/// How often to look while the page is on show.
const AGAIN: Duration = Duration::from_secs(2);
/// Bytes that a sound server and its programs may want to keep in memory.
const LOCKED: u64 = 128 << 20;
/// Processes and threads that a large project with plug-ins may want.
const PROCESSES: u64 = 2_048;
/// Microseconds that a mix may take without a pause, by a wide margin.
const RUN: u64 = 100_000;
/// Nanoseconds. Timers are either far better than this or far worse.
const GRAIN: u64 = 1_000;

/// What the page knows, and where it has it from.
pub(super) struct Checked {
    from: Arc<dyn Look>,
    seen: Seen,
    at: Option<Instant>,
    /// The silent test, and how the last one went.
    test: Option<Silent>,
    told: Option<Result<Quiet, String>>,
}
impl Default for Checked {
    fn default() -> Self {
        Self {
            from: Arc::new(System::default()),
            seen: Seen::default(),
            at: None,
            test: None,
            told: None,
        }
    }
}
impl Checked {
    pub(super) fn testing(&self) -> bool {
        self.test.is_some()
    }
    /// Another device needs a test of its own.
    pub(super) fn stop(&mut self) {
        (self.test, self.told) = (None, None);
    }
}

/// One line: what it is about, what is found in a word or two, whether
/// something should be done, and all of it in a sentence with what to do.
#[derive(Debug, PartialEq)]
pub(super) struct Line {
    pub(super) group: &'static str,
    pub(super) label: String,
    pub(super) value: String,
    pub(super) bad: bool,
    pub(super) says: String,
}
fn line(
    group: &'static str,
    label: impl Into<String>,
    value: impl Into<String>,
    bad: bool,
    says: impl Into<String>,
) -> Line {
    Line {
        group,
        label: label.into(),
        value: value.into(),
        bad,
        says: says.into(),
    }
}
const UNKNOWN: &str = "Not told";
const SILENT: &str = "The system does not say";

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{} GB", n >> 30),
        n if n >= 1 << 20 => format!("{} MB", n >> 20),
        n => format!("{} KB", n >> 10),
    }
}
/// A limit in words, and whether it is lower than what is wanted.
fn limit(l: Option<Limit>, least: u64, text: fn(u64) -> String) -> (String, bool) {
    match l {
        None => (UNKNOWN.into(), false),
        Some(None) => ("None".into(), false),
        Some(Some(n)) => (text(n), n < least),
    }
}
/// The threads that mix, and those that the device calls.
fn mixes(name: &str) -> bool {
    name == "playback" || name.starts_with("mix ")
}
fn calls(name: &str) -> bool {
    name.starts_with("cpal_alsa_")
}

/// What was said when real-time priority was last asked for: for the threads
/// that mix, and for the processes of plug-ins.
pub(super) type Granted = (Option<bool>, Option<bool>);
/// What is played live now, and what was said when the thread of the device last
/// asked for the same.
pub(super) type Hands = (bool, Option<bool>);

/// What is played live is worked out by the thread that serves the device.
fn live(s: &Seen, (now, granted): Hands) -> Line {
    const LABEL: &str = "Live playing";
    let device: Vec<u32> = s.threads.iter().filter(|t| calls(&t.0)).map(|t| t.1).collect();
    let first = !device.is_empty() && device.iter().any(|p| *p > 0);
    match (now, granted) {
        (false, None) => {
            let says = "Nothing is played live. Choose a track with an instrument, turn on MIDI \
                        cue or the piano, and look again";
            line(URGENT, LABEL, "Not now", false, says)
        }
        (_, Some(false)) if !first => {
            let says = format!(
                "The thread of the device plays your keys, their tracks and the buses behind them, \
                 and has to wait in line with everything else. {ASK}"
            );
            line(URGENT, LABEL, "Refused", true, says)
        }
        (false, _) => {
            let says = "The thread of the device had real-time priority when you last played";
            line(URGENT, LABEL, "Had it", false, says)
        }
        (true, None) => {
            let says = "Your keys, their tracks and the buses behind them are played by a thread of \
                        the sound server, as urgent as it has made it";
            line(URGENT, LABEL, "By the server", false, says)
        }
        (true, _) => {
            let says = "The thread of the device plays your keys, their tracks and the buses behind \
                        them, one block after they come, and goes ahead of everything else";
            line(URGENT, LABEL, "At the device", false, says)
        }
    }
}
const ASK: &str = "Add your user to the group for audio that most systems have, or allow the user a \
                   real-time priority of 95 in the limits of the system, then log in again";
fn priority(s: &Seen, (mix, guests): Granted, hands: Hands) -> [Line; 5] {
    let most = s.priority.unwrap_or(0);
    let may = s.privileged || most > 0;
    let right = match (s.priority, may) {
        (None, false) => line(URGENT, "Your right to it", UNKNOWN, false, SILENT),
        (_, true) => {
            let value = match s.privileged {
                true => "Yes".into(),
                false => format!("Up to {most}"),
            };
            let says = "This user may let audio threads go ahead of everything else";
            line(URGENT, "Your right to it", value, false, says)
        }
        (_, false) => {
            let says = format!("Audio threads wait in line with everything else. {ASK}");
            line(URGENT, "Your right to it", "No", true, says)
        }
    };
    let all: Vec<u32> = s.threads.iter().filter(|t| mixes(&t.0)).map(|t| t.1).collect();
    let ahead = all.iter().filter(|p| **p > 0).count();
    let mut threads = match (all.len(), mix) {
        (0, None) => line(
            URGENT,
            "Threads that mix",
            "None yet",
            false,
            "Nothing has played since the start. Play the song and look again",
        ),
        (0, Some(true)) => {
            let says = "They had real-time priority when something last played";
            line(URGENT, "Threads that mix", "Had it", false, says)
        }
        (0, Some(false)) => {
            let says = format!("The system did not give it to them. {ASK}");
            line(URGENT, "Threads that mix", "Refused", true, says)
        }
        (1, _) if ahead == 0 => line(
            URGENT,
            "Threads that mix",
            "One, ordinary",
            false,
            "A mix on one core works far ahead of the speakers and needs no real-time priority",
        ),
        (n, _) if ahead < n => {
            let says = format!("{} of {n} threads do not have it. {ASK}", n - ahead);
            let value = format!("{ahead} of {n} have it");
            line(URGENT, "Threads that mix", value, true, says)
        }
        (n, _) => {
            let says = "All threads that mix go ahead of everything else";
            line(URGENT, "Threads that mix", format!("All {n} have it"), false, says)
        }
    };
    let device: Vec<u32> = s.threads.iter().filter(|t| calls(&t.0)).map(|t| t.1).collect();
    if !device.is_empty() {
        let kind = match device.iter().all(|p| *p > 0) {
            true => "has it as well",
            false => "is an ordinary one, as long as it only copies what is ready",
        };
        threads.says += &format!("   •   The thread that serves the device {kind}");
    }
    let guests = match guests {
        None => line(
            URGENT,
            "Plug-in processes",
            "None yet",
            false,
            "No plug-in has played for a mix with real-time priority since the start",
        ),
        Some(true) => {
            let says = "Plug-ins are as urgent as the mix that waits for them, less one step";
            line(URGENT, "Plug-in processes", "Have it", false, says)
        }
        Some(false) => {
            let says = format!("The mix may have to wait long for a plug-in. {ASK}");
            line(URGENT, "Plug-in processes", "Refused", true, says)
        }
    };
    let (value, bad) = limit(s.run, RUN, |n| format!("{} ms", n as f64 / 1000.));
    let says = match (s.run, bad) {
        (None, _) => SILENT.into(),
        (_, true) => format!(
            "The system ends a program whose urgent thread runs longer than {value} without a \
             pause. Allow {} ms or more in the limits of the system",
            RUN / 1000
        ),
        _ => "A mix may take as long as it needs".into(),
    };
    [right, threads, live(s, hands), guests, line(URGENT, "Longest run", value, bad, says)]
}

fn limits(s: &Seen) -> [Line; 4] {
    let (locked, low) = limit(s.locked, LOCKED, bytes);
    let memory = match (s.locked, low) {
        (None, _) => SILENT.into(),
        (_, true) => format!(
            "Sound servers keep their memory from being moved to the disk, and may refuse to \
             start or have gaps with {locked}. Allow {} or no limit for locked memory in the \
             limits of the system. Straight to the sound card it is not needed",
            bytes(LOCKED)
        ),
        _ => "There is enough memory that may be locked for a sound server".into(),
    };
    let full = matches!(s.files, Some(Some(n)) if n < 1_024 || s.open as u64 > n / 2);
    let files = match s.files {
        None => UNKNOWN.into(),
        Some(None) => format!("{}, no limit", s.open),
        Some(Some(n)) => format!("{} of {n}", s.open),
    };
    let open = match (s.files, full) {
        (None, _) => SILENT,
        (_, true) => {
            "Large projects with many plug-ins may fail to open. Allow more open files in the \
             limits of the system"
        }
        _ => "There is room for many more files and plug-ins",
    };
    let (count, few) = limit(s.processes, PROCESSES, |n| n.to_string());
    let crowd = match (s.processes, few) {
        (None, _) => SILENT.into(),
        (_, true) => format!(
            "Every plug-in is a process with threads of its own, and some may not start. Allow \
             {PROCESSES} or more in the limits of the system"
        ),
        _ => "There is room for the processes of many plug-ins".into(),
    };
    let nodes = match (s.nodes, s.shut) {
        (0, _) => line(
            LIMITS,
            "Sound cards",
            "None",
            true,
            "The system knows no sound card. Connect it, or look whether its driver is there",
        ),
        (_, 0) => {
            let says = "This user may open all sound cards and their MIDI ports";
            line(LIMITS, "Sound cards", "Can be opened", false, says)
        }
        (all, shut) => line(
            LIMITS,
            "Sound cards",
            format!("{shut} of {all} closed"),
            true,
            "This user may not open them. Add it to the group for audio that most systems have, \
             then log in again",
        ),
    };
    [
        line(LIMITS, "Locked memory", locked, low, memory),
        line(LIMITS, "Open files", files, full, open),
        line(LIMITS, "Processes", count, few, crowd),
        nodes,
    ]
}

fn machine(s: &Seen) -> [Line; 3] {
    let saves = |g: &str| ["powersave", "conservative", "ondemand"].contains(&g);
    let slow = s.governors.iter().any(|g| saves(g));
    let names = s.governors.join(", ");
    let power = match (s.governors.is_empty(), slow) {
        (true, _) => line(
            MACHINE,
            "Power saving",
            UNKNOWN,
            false,
            "The system does not say how the processor chooses its speed. That is usual in a \
             virtual machine",
        ),
        (_, true) => line(
            MACHINE,
            "Power saving",
            "On",
            true,
            format!(
                "The processor slows down when it has little to do, and is late to speed up \
                 ({names}). If there are gaps with small buffers, choose performance in the \
                 power settings of the desktop"
            ),
        ),
        (_, false) => {
            let says = format!("The processor is fast at once ({names})");
            line(MACHINE, "Power saving", "Off", false, says)
        }
    };
    let clock = match s.clock.as_deref() {
        None => line(MACHINE, "Clock of the system", UNKNOWN, false, SILENT),
        Some(c @ ("hpet" | "acpi_pm" | "jiffies" | "refined-jiffies")) => line(
            MACHINE,
            "Clock of the system",
            c,
            true,
            format!(
                "Reading {c} is slow, and every mix reads the time often. The processor has a \
                 faster one: look in the messages of the system's start why it is not used"
            ),
        ),
        Some(c) => {
            let says = format!("{c} is quick to read");
            line(MACHINE, "Clock of the system", c, false, says)
        }
    };
    let timer = match s.grain {
        None => line(MACHINE, "Timer", UNKNOWN, false, SILENT),
        Some(n) if n > GRAIN => line(
            MACHINE,
            "Timer",
            format!("{:.1} ms", n as f64 * 1e-6),
            true,
            "Threads wake up late by as much as this. The system was built or started without \
             timers of high resolution. Use one that has them",
        ),
        Some(_) => {
            let says = "Threads can be woken at any moment, not only at certain ticks";
            line(MACHINE, "Timer", "Exact", false, says)
        }
    };
    [power, clock, timer]
}

fn device(s: &Seen, io: &AudioConfig, r: &Report) -> [Line; 4] {
    let server = io.system == Kind::Jack;
    let closed = |label| {
        let says = "The device is not open. Look at the device part of this page";
        line(DEVICE, label, "Not open", r.lost.is_some(), says)
    };
    let (rate, block) = match r.output {
        None => (closed("Sample rate"), closed("Block size")),
        Some(o) => {
            let real = audio::khz(o.rate);
            let rate = match Some(io.rate).filter(|n| *n != 0 && *n != o.rate && !server) {
                Some(n) => line(
                    DEVICE,
                    "Sample rate",
                    format!("{real}, not {}", audio::khz(n)),
                    true,
                    "The device does not run at the rate that you asked for, so it is resampled. \
                     Choose another rate, or end the program that has set this one",
                ),
                None => line(
                    DEVICE,
                    "Sample rate",
                    real,
                    false,
                    "The device runs at the rate that was asked for",
                ),
            };
            // Devices round it to what they can, and come late now and then.
            let near = |n: &u32| (n.div_ceil(2)..=n * 2).contains(&o.block);
            let want = Some(checkup::block(io, o.rate));
            let block = match want.filter(|n| !near(n) && !server) {
                _ if o.block == 0 => line(
                    DEVICE,
                    "Block size",
                    UNKNOWN,
                    false,
                    "The device has not asked for sound yet. Look again in a moment",
                ),
                Some(n) => line(
                    DEVICE,
                    "Block size",
                    format!("{}, not {n}", o.block),
                    true,
                    "A quarter of the buffer is taken at a time, and this device takes something \
                     else, so the latency is another one. Choose a buffer size that it has",
                ),
                None => line(
                    DEVICE,
                    "Block size",
                    format!("{} samples", o.block),
                    false,
                    "The device takes blocks of the size that was asked for",
                ),
            };
            (rate, block)
        }
    };
    let names: Vec<String> = s
        .holders
        .iter()
        .take(4)
        .map(|h| format!("{} has {}", h.program, h.card))
        .collect();
    let all = names.join(", ");
    let shut = r.output.is_none();
    let others = match s.holders.first() {
        None => line(
            DEVICE,
            "Other programs",
            "None",
            false,
            "No other program has a sound card open",
        ),
        Some(h) => line(
            DEVICE,
            "Other programs",
            h.program.clone(),
            shut,
            match shut {
                true => format!("{all}. End what holds the device that you want, or play through it if it is a sound server"),
                false => format!("{all}. The device of this program is open all the same"),
            },
        ),
    };
    let own = audio::khz(io.near.hz());
    let project = match r.output.filter(|o| o.rate != io.near.hz()) {
        None => line(
            DEVICE,
            "Project rate",
            own,
            false,
            "Everything is worked out at this rate, and nothing is resampled for the device",
        ),
        Some(_) => line(
            DEVICE,
            "Project rate",
            format!("{own}, converted"),
            // It sounds right all the same, and costs little.
            false,
            match io.rate {
                0 => "The device does not run at the rate of the project, so what it plays and \
                      records is resampled. Files are exported without that",
                _ => "The device is set to another rate than the project has, so what it plays \
                      and records is resampled. With its sample rate on Auto it follows the \
                      project if it can",
            },
        ),
    };
    [project, rate, block, others]
}

impl Studio {
    #[cfg(test)]
    pub(super) fn check_use(&mut self, from: Arc<dyn Look>) {
        self.wires.check.from = from;
        self.wires.check.at = None;
    }
    /// MIDI ports that something is wrong with, by name.
    fn check_ports(&self) -> Vec<Line> {
        let ports = &self.control.ports;
        let all = ports.all();
        let used = |id: &str| ports.setup(id).roles.any();
        let bad = all.iter().filter_map(|(id, name, _)| {
            let Some(why) = ports.trouble(id) else {
                let gone = !ports.present(id) && used(id);
                let says = format!("{name} is used for something, but it is not connected");
                return gone.then(|| line(PORTS, name.clone(), "Not there", false, says));
            };
            let says = format!("{name}: {why}. Another program may have it, or this user may not open it");
            Some(line(PORTS, name.clone(), "Not open", true, says))
        });
        let mut lines: Vec<Line> = bad.take(LIST).collect();
        if lines.is_empty() {
            let used = all.iter().filter(|p| used(&p.0)).count();
            let value = match (all.len(), used) {
                (0, _) => "None there".to_string(),
                (n, used) => format!("{used} of {n} in use"),
            };
            let says = "Every MIDI port that is used for something is open";
            lines.push(line(PORTS, "All of them", value, false, says));
        }
        lines
    }
    fn check_lines(&self, granted: Granted, hands: Hands) -> Vec<Line> {
        let (c, r) = (&self.wires.check, &self.wires.report);
        let gaps = match (&c.test, &c.told) {
            (Some(t), _) => {
                let value = format!("{:.0} of {SECONDS} s", t.done() * SECONDS as f32);
                line(CHECK, "Gaps in the test", value, false, "The test is under way")
            }
            (None, None) => line(
                CHECK,
                "Gaps in the test",
                "Not tested",
                false,
                "Start the silent test to find out whether the device runs without gaps",
            ),
            (None, Some(Err(e))) => {
                line(CHECK, "Gaps in the test", "No result", true, format!("No result: {e}"))
            }
            (None, Some(Ok(q))) => {
                let late = format!("A thread was woken {:.1} ms too late at most", q.late);
                let (value, says) = match q.gaps {
                    0 => ("None".into(), format!("No gap in {SECONDS} seconds. {late}")),
                    n => (
                        n.to_string(),
                        format!(
                            "The device ran dry in {SECONDS} seconds. {late}. Choose a larger \
                             buffer, and look at the lines that are marked here"
                        ),
                    ),
                };
                line(CHECK, "Gaps in the test", value, q.gaps > 0, says)
            }
        };
        let mut all = vec![gaps, self.check_heard()];
        all.extend(priority(&c.seen, granted, hands));
        all.extend(limits(&c.seen));
        all.extend(machine(&c.seen));
        all.extend(device(&c.seen, &self.device(), r));
        all.extend(self.check_ports());
        all
    }
    /// Whether the test tone was heard the last time, on the output of now.
    fn check_heard(&self) -> Line {
        const LABEL: &str = "Tone was heard";
        let now = self.tone_place();
        match &self.wires.way.heard {
            None => line(CHECK, LABEL, "Not tried", false, "Start the test tone to find out whether you hear the program"),
            Some(h) if h.on != now => {
                let word = if h.yes { "was heard" } else { "was not heard" };
                let says = format!("The tone {word} on {}. Start it again for {now}", h.on);
                line(CHECK, LABEL, "On another output", false, says)
            }
            Some(h) if h.yes => line(CHECK, LABEL, "Yes", false, format!("You heard the tone on {now}")),
            Some(_) => {
                let says = format!("You did not hear the tone on {now}. Choose another output, or start the tone again and go through the reasons");
                line(CHECK, LABEL, "No", true, says)
            }
        }
    }
    pub(super) fn check_now(&self) -> Vec<Line> {
        let lives = self.sounding().is_some_and(Playback::lives);
        self.check_lines(
            (audio::pool::granted(), audio::plugins::rank::granted()),
            (lives, audio::device_granted()),
        )
    }
    pub(super) fn check_rows(&self, all: &mut Vec<Tool>) {
        let lines = self.check_now();
        let bad = lines.iter().filter(|l| l.bad).count();
        let found = match bad {
            0 => "All is well".to_string(),
            1 => "1 to look at".into(),
            n => format!("{n} to look at"),
        };
        all.push(tool(CHECK, "Look again", found, bad > 0));
        let runs = self.wires.check.testing();
        let test = if runs { "Stop" } else { "Start" };
        all.push(tool(CHECK, "Silent test", test, runs));
        all.push(tool(CHECK, "Test tone", "Start", false));
        for l in lines {
            all.push(tool(l.group, &l.label, l.value, l.bad));
        }
    }
    pub(super) fn check_look(&mut self) {
        self.wires.check.seen = self.wires.check.from.look();
        self.wires.check.at = Some(Instant::now());
    }
    /// Look again if the last look is older than this.
    pub(super) fn check_lately(&mut self, after: Duration) {
        let lately = |t: Instant| t.elapsed() < after;
        if !self.wires.check.at.is_some_and(lately) {
            self.check_look();
        }
    }
    pub(super) fn check_tick(&mut self) {
        if self.wires_shown().iter().any(|s| s.0 == Face::Check) {
            self.check_lately(AGAIN);
        }
        let Some(told) = self.wires.check.test.as_mut().and_then(Silent::poll) else {
            return;
        };
        // What it says about priority is read while its thread is still there.
        self.check_look();
        self.wires.check.test = None;
        self.wires.check.told = Some(told.map_err(|e| format!("{e:#}")));
        self.status = self.check_says(CHECK, "Gaps in the test").unwrap_or_default();
    }
    fn check_says(&self, group: &str, label: &str) -> Option<String> {
        let mut all = self.check_now().into_iter();
        let l = all.find(|l| l.group == group && l.label == label)?;
        Some(l.says)
    }
    pub(super) fn check_tool(&mut self, group: &str, label: &str) -> Result<()> {
        match (group, label) {
            (CHECK, "Look again") => {
                self.check_look();
                let all = self.check_now();
                let bad: Vec<&str> = all.iter().filter(|l| l.bad).map(|l| &*l.label).collect();
                self.status = match bad.is_empty() {
                    true => "Nothing here is in the way of sound".into(),
                    false => format!(
                        "Worth a look: {}   •   Click a line to read what to do",
                        bad.join(", ")
                    ),
                };
            }
            (CHECK, "Test tone") => self.test_tone()?,
            (CHECK, "Silent test") => {
                if self.wires.check.test.take().is_some() {
                    self.status = "The silent test is stopped".into();
                    return Ok(());
                }
                ensure!(!self.capturing(), commands::TAKING);
                ensure!(self.play.is_none(), "Stop playback before the test");
                self.wires.check.told = None;
                self.wires.check.test = Some(Silent::start(&self.rig())?);
                self.status = format!("Testing for {SECONDS} seconds   •   Nothing is heard");
            }
            _ => {
                let says = self.check_says(group, label).context("Control changed")?;
                self.status = format!("{label}   •   {says}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
