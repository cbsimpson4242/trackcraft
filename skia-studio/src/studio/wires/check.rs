// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of the audio page that looks at the computer: what sound needs from
//! it, whether that is there, and what to do where it is not. Nothing is changed
//! from here. A click on a line says all of it.
use super::*;
use std::borrow::Cow;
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
    group: &'static str,
    label: Cow<'static, str>,
    value: String,
    bad: bool,
    says: String,
}
fn line(
    group: &'static str,
    label: impl Into<Cow<'static, str>>,
    value: impl crate::lang::Show,
    bad: bool,
    says: impl crate::lang::Show,
) -> Line {
    Line {
        group,
        label: label.into(),
        value: value.show().into_owned(),
        bad,
        says: says.show().into_owned(),
    }
}
const UNKNOWN: &str = "Not told";
const SILENT: &str = "The system does not say";

fn bytes(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => told!("{what} GB", what = n >> 30),
        n if n >= 1 << 20 => told!("{what} MB", what = n >> 20),
        n => told!("{what} KB", what = n >> 10),
    }
}
/// A limit in words, and whether it is lower than what is wanted.
fn limit(l: Option<Limit>, least: u64, text: fn(u64) -> String) -> (String, bool) {
    match l {
        None => (say(UNKNOWN).into(), false),
        Some(None) => (say("None").into(), false),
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
            let says = told!(
                "The thread of the device plays your keys, their tracks and the buses behind them, \
                 and has to wait in line with everything else. {ASK}",
                ASK);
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
                true => say("Yes").into(),
                false => told!("Up to {most}", most),
            };
            let says = "This user may let audio threads go ahead of everything else";
            line(URGENT, "Your right to it", value, false, says)
        }
        (_, false) => {
            let says = told!("Audio threads wait in line with everything else. {ASK}", ASK);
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
            let says = told!("The system did not give it to them. {ASK}", ASK);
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
            let says = told!("{number} of {n} threads do not have it. {ASK}", number = n - ahead, n, ASK);
            let value = told!("{ahead} of {n} have it", ahead, n);
            line(URGENT, "Threads that mix", value, true, says)
        }
        (n, _) => {
            let says = "All threads that mix go ahead of everything else";
            line(URGENT, "Threads that mix", told!("All {n} have it", n), false, says)
        }
    };
    let device: Vec<u32> = s.threads.iter().filter(|t| calls(&t.0)).map(|t| t.1).collect();
    if !device.is_empty() {
        let kind = match device.iter().all(|p| *p > 0) {
            true => "has it as well",
            false => "is an ordinary one, as long as it only copies what is ready",
        };
        threads.says += &told!("   •   The thread that serves the device {kind}", kind);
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
            let says = told!("The mix may have to wait long for a plug-in. {ASK}", ASK);
            line(URGENT, "Plug-in processes", "Refused", true, says)
        }
    };
    let (value, bad) = limit(s.run, RUN, |n| told!("{what} ms", what = n as f64 / 1000.));
    let says = match (s.run, bad) {
        (None, _) => say(SILENT).into(),
        (_, true) => told!(
            "The system ends a program whose urgent thread runs longer than {value} without a \
             pause. Allow {what} ms or more in the limits of the system",
            value,
            what = RUN / 1000
        ),
        _ => say("A mix may take as long as it needs").into(),
    };
    [right, threads, live(s, hands), guests, line(URGENT, "Longest run", value, bad, says)]
}

fn limits(s: &Seen) -> [Line; 4] {
    let (locked, low) = limit(s.locked, LOCKED, bytes);
    let memory = match (s.locked, low) {
        (None, _) => say(SILENT).into(),
        (_, true) => told!(
            "Sound servers keep their memory from being moved to the disk, and may refuse to \
             start or have gaps with {locked}. Allow {bytes} or no limit for locked memory in the \
             limits of the system. Straight to the sound card it is not needed",
            locked,
            bytes = bytes(LOCKED)
        ),
        _ => say("There is enough memory that may be locked for a sound server").into(),
    };
    let full = matches!(s.files, Some(Some(n)) if n < 1_024 || s.open as u64 > n / 2);
    let files = match s.files {
        None => say(UNKNOWN).into(),
        Some(None) => told!("{open}, no limit", open = s.open),
        Some(Some(n)) => told!("{open} of {n}", open = s.open, n),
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
        (None, _) => say(SILENT).into(),
        (_, true) => told!(
            "Every plug-in is a process with threads of its own, and some may not start. Allow \
             {PROCESSES} or more in the limits of the system",
            PROCESSES),
        _ => say("There is room for the processes of many plug-ins").into(),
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
            told!("{shut} of {all} closed", shut, all),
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
            told!(
                "The processor slows down when it has little to do, and is late to speed up \
                 ({names}). If there are gaps with small buffers, choose performance in the \
                 power settings of the desktop",
                names),
        ),
        (_, false) => {
            let says = told!("The processor is fast at once ({names})", names);
            line(MACHINE, "Power saving", "Off", false, says)
        }
    };
    let clock = match s.clock.as_deref() {
        None => line(MACHINE, "Clock of the system", UNKNOWN, false, SILENT),
        Some(c @ ("hpet" | "acpi_pm" | "jiffies" | "refined-jiffies")) => line(
            MACHINE,
            "Clock of the system",
            own(c),
            true,
            told!(
                "Reading {c} is slow, and every mix reads the time often. The processor has a \
                 faster one: look in the messages of the system's start why it is not used",
                c = own(c)),
        ),
        Some(c) => {
            let says = told!("{c} is quick to read", c = own(c));
            line(MACHINE, "Clock of the system", own(c), false, says)
        }
    };
    let timer = match s.grain {
        None => line(MACHINE, "Timer", UNKNOWN, false, SILENT),
        Some(n) if n > GRAIN => line(
            MACHINE,
            "Timer",
            told!("{what:.1} ms", what = n as f64 * 1e-6),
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
                    told!("{real}, not {what}", real, what = audio::khz(n)),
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
                    told!("{block}, not {n}", block = o.block, n),
                    true,
                    "A quarter of the buffer is taken at a time, and this device takes something \
                     else, so the latency is another one. Choose a buffer size that it has",
                ),
                None => line(
                    DEVICE,
                    "Block size",
                    told!("{block} samples", block = o.block),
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
        .map(|h| told!("{program} has {card}", program = h.program, card = h.card))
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
                true => told!("{all}. End what holds the device that you want, or play through it if it is a sound server", all),
                false => told!("{all}. The device of this program is open all the same", all),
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
            told!("{own}, converted", own),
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
                let says = told!("{name} is used for something, but it is not connected", name);
                return gone.then(|| line(PORTS, name.clone(), "Not there", false, says));
            };
            let says = told!("{name}: {why}. Another program may have it, or this user may not open it", name = known(name), why = known(why));
            Some(line(PORTS, name.clone(), "Not open", true, says))
        });
        let mut lines: Vec<Line> = bad.take(LIST).collect();
        if lines.is_empty() {
            let used = all.iter().filter(|p| used(&p.0)).count();
            let value = match (all.len(), used) {
                (0, _) => say("None there").to_string(),
                (n, used) => told!("{used} of {n} in use", used, n),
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
                let value = told!("{done:.0} of {SECONDS} s", done = t.done() * SECONDS as f32, SECONDS);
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
                line(CHECK, "Gaps in the test", "No result", true, told!("No result: {e}", e))
            }
            (None, Some(Ok(q))) => {
                let late = told!("A thread was woken {late:.1} ms too late at most", late = q.late);
                let (value, says) = match q.gaps {
                    0 => (say("None").into(), told!("No gap in {SECONDS} seconds. {late}", SECONDS, late)),
                    n => (
                        n.to_string(),
                        told!(
                            "The device ran dry in {SECONDS} seconds. {late}. Choose a larger \
                             buffer, and look at the lines that are marked here",
                            SECONDS,
                            late),
                    ),
                };
                line(CHECK, "Gaps in the test", value, q.gaps > 0, says)
            }
        };
        let mut all = vec![gaps];
        all.extend(priority(&c.seen, granted, hands));
        all.extend(limits(&c.seen));
        all.extend(machine(&c.seen));
        all.extend(device(&c.seen, &self.device(), r));
        all.extend(self.check_ports());
        all
    }
    fn check_now(&self) -> Vec<Line> {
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
            0 => say("All is well").to_string(),
            1 => say("1 to look at").into(),
            n => told!("{n} to look at", n),
        };
        all.push(tool(CHECK, "Look again", found, bad > 0));
        let runs = self.wires.check.testing();
        let test = if runs { "Stop" } else { "Start" };
        all.push(tool(CHECK, "Silent test", test, runs));
        for l in lines {
            all.push(tool(l.group, l.label, l.value, l.bad));
        }
    }
    fn check_look(&mut self) {
        self.wires.check.seen = self.wires.check.from.look();
        self.wires.check.at = Some(Instant::now());
    }
    pub(super) fn check_tick(&mut self) {
        if self.wires_shown().iter().any(|s| s.0 == Face::Check) {
            let lately = |t: Instant| t.elapsed() < AGAIN;
            if !self.wires.check.at.is_some_and(lately) {
                self.check_look();
            }
        }
        let Some(told) = self.wires.check.test.as_mut().and_then(Silent::poll) else {
            return;
        };
        // What it says about priority is read while its thread is still there.
        self.check_look();
        self.wires.check.test = None;
        self.wires.check.told = Some(told.map_err(|e| told!("{e:#}", e)));
        self.status = self.check_says(CHECK, "Gaps in the test").unwrap_or_default().into();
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
                let bad: Vec<Cow<str>> = all.iter().filter(|l| l.bad).map(|l| l.label.show()).collect();
                self.status = match bad.is_empty() {
                    true => say("Nothing here is in the way of sound").into(),
                    false => said!(
                        "Worth a look: {bad}   •   Click a line to read what to do",
                        bad = bad.join(", ")
                    ),
                };
            }
            (CHECK, "Silent test") => {
                if self.wires.check.test.take().is_some() {
                    self.status = say("The silent test is stopped").into();
                    return Ok(());
                }
                ensure!(!self.capturing(), commands::TAKING);
                ensure!(self.play.is_none(), "Stop playback before the test");
                self.wires.check.told = None;
                self.wires.check.test = Some(Silent::start(&self.rig())?);
                self.status = said!("Testing for {SECONDS} seconds   •   Nothing is heard", SECONDS);
            }
            _ => {
                let says = self.check_says(group, label).context("Control changed")?;
                self.status = said!("{label}   •   {says}", label = known(label), says = says);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
