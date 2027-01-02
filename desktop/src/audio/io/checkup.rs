// SPDX-License-Identifier: GPL-3.0-or-later
//! What the system tells about itself, as far as sound depends on it. All of it
//! is read, and nothing is changed or opened.
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

/// A limit of the user. None is no limit.
pub type Limit = Option<u64>;

/// A program that has a sound card open.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Holder {
    pub card: String,
    pub program: String,
}
/// Everything at one moment. What the system does not tell is None or empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The highest real-time priority that this user may give a thread.
    pub priority: Option<u64>,
    /// This program may do so whatever the limit is.
    pub privileged: bool,
    /// Threads of this program by name, with their real-time priority.
    pub threads: Vec<(String, u32)>,
    /// Bytes that may be kept in memory.
    pub locked: Option<Limit>,
    pub files: Option<Limit>,
    /// How many are open now.
    pub open: usize,
    pub processes: Option<Limit>,
    /// Microseconds that a real-time thread may run without a pause.
    pub run: Option<Limit>,
    /// How the cores choose their speed, each way once.
    pub governors: Vec<String>,
    /// What the system measures time with.
    pub clock: Option<String>,
    /// Nanoseconds that its timers are exact to.
    pub grain: Option<u64>,
    /// Devices for sound and MIDI that this user may not open, out of so many.
    pub shut: usize,
    pub nodes: usize,
    pub holders: Vec<Holder>,
}
/// Where all of that comes from.
pub trait Look: Send + Sync {
    fn look(&self) -> Seen;
}

/// Frames that a device should ask for at a time, at a rate. The buffer has four
/// of those blocks, see `direct`.
pub fn block(config: &super::AudioConfig, rate: u32) -> u32 {
    let buffer = if config.buffer == 0 { 512 } else { config.buffer };
    buffer * super::super::speed(rate) as u32 / 4
}

/// The system itself, or folders that look like it.
pub struct Real {
    pub proc: PathBuf,
    pub sys: PathBuf,
    pub dev: PathBuf,
}
impl Default for Real {
    fn default() -> Self {
        Self {
            proc: "/proc".into(),
            sys: "/sys".into(),
            dev: "/dev".into(),
        }
    }
}

fn read(path: impl AsRef<Path>) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}
/// The names in a folder that begin like this, in order.
fn named(folder: PathBuf, start: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all
        .filter(|e| e.file_name().as_bytes().starts_with(start.as_bytes()))
        .map(|e| e.path())
        .collect();
    all.sort();
    all
}
/// The line with this name in a list of limits: what holds now.
fn limit(text: &str, name: &str) -> Option<Limit> {
    let line = text.lines().find_map(|l| l.strip_prefix(name))?;
    match line.split_whitespace().next()? {
        "unlimited" => Some(None),
        n => n.parse().ok().map(Some),
    }
}
/// The real-time priority in the state of a thread, zero for an ordinary one.
fn urgency(stat: &str) -> Option<u32> {
    // The name comes in brackets and may hold anything. The third field is next.
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace().skip(40 - 3);
    let priority: u32 = fields.next()?.parse().ok()?;
    // In turn with others, or until it is done.
    let ahead = matches!(fields.next()?, "1" | "2");
    Some(if ahead { priority } else { 0 })
}
fn may_open(path: &Path) -> bool {
    extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    const READ_AND_WRITE: i32 = 4 | 2;
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: the text ends with a zero and lives until the call is over.
    unsafe { access(path.as_ptr(), READ_AND_WRITE) == 0 }
}

impl Real {
    fn threads(&self) -> Vec<(String, u32)> {
        let one = |dir: &PathBuf| {
            let name = read(dir.join("comm"))?;
            Some((name, urgency(&read(dir.join("stat"))?)?))
        };
        let all = named(self.proc.join("self/task"), "");
        all.iter().filter_map(one).collect()
    }
    fn holders(&self) -> Vec<Holder> {
        let mut all = BTreeSet::new();
        for card in named(self.proc.join("asound"), "card") {
            // There are links by name beside the folders, and a list.
            let number = card.file_name().and_then(|n| n.to_str()?.strip_prefix("card"));
            if number.is_none_or(|n| n.parse::<u16>().is_err()) {
                continue;
            }
            let id = read(card.join("id")).unwrap_or_default();
            for stream in named(card.clone(), "pcm") {
                for sub in named(stream, "sub") {
                    let state = read(sub.join("status")).unwrap_or_default();
                    let owner = state.lines().find_map(|l| l.strip_prefix("owner_pid"));
                    let owner = owner.map(|l| l.trim_start_matches([' ', ':', '\t']));
                    let Some(program) = owner.and_then(|o| self.program(o)) else {
                        continue;
                    };
                    all.insert(Holder {
                        card: id.clone(),
                        program,
                    });
                }
            }
        }
        all.into_iter().collect()
    }
    /// The name of the program that a thread belongs to, if it is another one.
    fn program(&self, thread: &str) -> Option<String> {
        let thread: u32 = thread.trim().parse().ok()?;
        let own = self.proc.join("self/task").join(thread.to_string());
        if own.exists() {
            return None;
        }
        let state = read(self.proc.join(format!("{thread}/status")));
        let state = state.unwrap_or_default();
        let whole = state.lines().find_map(|l| l.strip_prefix("Tgid:"));
        let whole = whole.map_or(thread.to_string(), |t| t.trim().into());
        let name = read(self.proc.join(whole).join("comm"));
        // Programs of other users may be out of sight.
        Some(name.unwrap_or_else(|| told!("Program {thread}", thread)))
    }
}
impl Look for Real {
    fn look(&self) -> Seen {
        let limits = read(self.proc.join("self/limits")).unwrap_or_default();
        let limit = |name| limit(&limits, name);
        let state = read(self.proc.join("self/status")).unwrap_or_default();
        let rights = state.lines().find_map(|l| l.strip_prefix("CapEff:"));
        let rights = rights.and_then(|r| u64::from_str_radix(r.trim(), 16).ok());
        const NICE: u64 = 1 << 23;
        let mut governors: Vec<String> = named(self.sys.join("devices/system/cpu"), "cpu")
            .iter()
            .filter_map(|c| read(c.join("cpufreq/scaling_governor")))
            .collect();
        governors.sort();
        governors.dedup();
        let nodes = named(self.dev.join("snd"), "");
        let nodes: Vec<_> = nodes.iter().filter(|n| !n.is_dir()).collect();
        let clocks = self.sys.join("devices/system/clocksource/clocksource0");
        Seen {
            // No limit at all is as good as the highest there is.
            priority: limit("Max realtime priority").map(|l| l.unwrap_or(99)),
            privileged: rights.is_some_and(|r| r & NICE != 0),
            threads: self.threads(),
            locked: limit("Max locked memory"),
            files: limit("Max open files"),
            open: named(self.proc.join("self/fd"), "").len(),
            processes: limit("Max processes"),
            run: limit("Max realtime timeout"),
            governors,
            clock: read(clocks.join("current_clocksource")),
            grain: grain(),
            shut: nodes.iter().filter(|n| !may_open(n)).count(),
            nodes: nodes.len(),
            holders: self.holders(),
        }
    }
}
/// What the timers of the system are exact to.
fn grain() -> Option<u64> {
    #[repr(C)]
    struct Time {
        seconds: std::ffi::c_long,
        nanos: std::ffi::c_long,
    }
    extern "C" {
        fn clock_getres(clock: i32, time: *mut Time) -> i32;
    }
    const STEADY: i32 = 1;
    let mut time = Time {
        seconds: 0,
        nanos: 0,
    };
    // SAFETY: it writes one value of the C layout into one that is alive.
    let done = unsafe { clock_getres(STEADY, &mut time) } == 0;
    done.then(|| time.seconds as u64 * 1_000_000_000 + time.nanos as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn stat(name: &str, priority: u32, policy: u32) -> String {
        // Fields 3 to 39, then these two, and some more.
        let rest = "0 ".repeat(36);
        format!("7 ({name}) S {rest}{priority} {policy} 0 0")
    }

    #[test]
    fn everything_is_read_where_the_system_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let real = Real {
            proc: root.join("proc"),
            sys: root.join("sys"),
            dev: root.join("dev"),
        };
        // A system that says nothing is no reason to stop.
        let none = Seen {
            grain: grain(),
            ..Seen::default()
        };
        assert_eq!(real.look(), none);
        put(
            root,
            "proc/self/limits",
            "Limit                     Soft Limit           Hard Limit           Units\n\
             Max processes             4096                 5000                 processes\n\
             Max open files            1024                 524288               files\n\
             Max locked memory         unlimited            unlimited            bytes\n\
             Max realtime priority     95                   95\n\
             Max realtime timeout      200000               200000               us\n",
        );
        put(root, "proc/self/status", "Name:\tx\nCapEff:\t0000000000800000\n");
        put(root, "proc/self/task/7/comm", "mix 2\n");
        put(root, "proc/self/task/7/stat", &stat("mix ) 2", 10, 1));
        put(root, "proc/self/task/8/comm", "playback\n");
        put(root, "proc/self/task/8/stat", &stat("playback", 0, 0));
        put(root, "proc/self/fd/0", "");
        put(root, "proc/self/fd/1", "");
        for (cpu, governor) in [(0, "powersave"), (1, "performance"), (2, "powersave")] {
            let path = format!("sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_governor");
            put(root, &path, governor);
        }
        let clock = "sys/devices/system/clocksource/clocksource0/current_clocksource";
        put(root, clock, "hpet\n");
        put(root, "dev/snd/controlC0", "");
        // This program has one card, others have the second one, twice.
        put(root, "proc/asound/cards", "");
        put(root, "proc/asound/card0/id", "Board");
        put(root, "proc/asound/card0/pcm0p/sub0/status", "state: RUNNING\nowner_pid   : 7\n");
        put(root, "proc/asound/card0/pcm0c/sub0/status", "closed\n");
        put(root, "proc/asound/card1/id", "Desk");
        for way in ["pcm0p", "pcm0c"] {
            let path = format!("proc/asound/card1/{way}/sub0/status");
            put(root, &path, "state: RUNNING\nowner_pid   : 42\n");
        }
        put(root, "proc/42/status", "Name:\tworker\nTgid:\t40\n");
        put(root, "proc/40/comm", "player\n");
        let seen = real.look();
        assert_eq!((seen.priority, seen.privileged), (Some(95), true));
        assert_eq!(seen.threads, [("mix 2".into(), 10), ("playback".into(), 0)]);
        assert_eq!((seen.locked, seen.files), (Some(None), Some(Some(1024))));
        assert_eq!((seen.open, seen.processes), (2, Some(Some(4096))));
        assert_eq!(seen.run, Some(Some(200_000)));
        assert_eq!(seen.governors, ["performance", "powersave"]);
        assert_eq!(seen.clock.as_deref(), Some("hpet"));
        assert_eq!((seen.shut, seen.nodes), (0, 1));
        let holder = |card: &str, program: &str| Holder {
            card: card.into(),
            program: program.into(),
        };
        assert_eq!(seen.holders, [holder("Desk", "player")]);
        // One that is out of sight is still told.
        fs::remove_dir_all(root.join("proc/42")).unwrap();
        assert_eq!(real.look().holders, [holder("Desk", "Program 42")]);
    }

    #[test]
    fn the_real_system_can_be_read() {
        let seen = Real::default().look();
        assert!(!seen.threads.is_empty() && seen.open > 0);
        assert!(seen.files.is_some() && seen.grain.is_some_and(|g| g > 0));
    }
}
