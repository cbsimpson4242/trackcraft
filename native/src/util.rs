// SPDX-License-Identifier: GPL-3.0-or-later
//! Small std-only helpers: errors, argument parsing, child process guards,
//! private temporary directories, signal flags and time parsing.

use crate::exact::Exact;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug)]
pub struct Error(pub String);

impl std::error::Error for Error {}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(format!("I/O error: {e}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error(format!("JSON error: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[macro_export]
macro_rules! bail {
    ($($arg:tt)*) => { return Err($crate::util::Error(format!($($arg)*))) };
}

pub fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error(msg.into()))
}

// ---------------------------------------------------------------- arguments

/// Minimal option parser: `--key value`, `--key=value`, `-o value`, flags and
/// positionals. Every option must be consumed or `finish` reports it.
pub struct Args {
    items: Vec<(String, Option<String>)>,
    positionals: Vec<String>,
}

impl Args {
    pub fn parse(raw: Vec<String>, value_opts: &[&str]) -> Result<Args> {
        let mut items = Vec::new();
        let mut positionals = Vec::new();
        let mut it = raw.into_iter();
        let mut only_positional = false;
        while let Some(a) = it.next() {
            if only_positional || a == "-" || !a.starts_with('-') {
                positionals.push(a);
                continue;
            }
            if a == "--" {
                only_positional = true;
                continue;
            }
            let (key, inline) = match a.split_once('=') {
                Some((k, v)) if k.starts_with("--") => (k.to_string(), Some(v.to_string())),
                _ => (a.clone(), None),
            };
            if value_opts.contains(&key.as_str()) {
                let v = match inline {
                    Some(v) => v,
                    None => match it.next() {
                        Some(v) => v,
                        None => bail!("option {key} needs a value"),
                    },
                };
                items.push((key, Some(v)));
            } else {
                if inline.is_some() {
                    bail!("option {key} does not take a value");
                }
                items.push((key, None));
            }
        }
        Ok(Args { items, positionals })
    }

    pub fn flag(&mut self, names: &[&str]) -> bool {
        let before = self.items.len();
        self.items.retain(|(k, v)| !(v.is_none() && names.contains(&k.as_str())));
        before != self.items.len()
    }

    pub fn value(&mut self, names: &[&str]) -> Option<String> {
        let mut found = None;
        self.items.retain(|(k, v)| {
            if v.is_some() && names.contains(&k.as_str()) {
                found = v.clone();
                false
            } else {
                true
            }
        });
        found
    }

    pub fn num<T: std::str::FromStr>(&mut self, names: &[&str]) -> Result<Option<T>> {
        match self.value(names) {
            None => Ok(None),
            Some(v) => match v.parse::<T>() {
                Ok(n) => Ok(Some(n)),
                Err(_) => err(format!("invalid number for {}: {v}", names[0])),
            },
        }
    }

    pub fn positionals(&mut self) -> Vec<String> {
        std::mem::take(&mut self.positionals)
    }

    pub fn finish(self) -> Result<()> {
        if let Some((k, _)) = self.items.first() {
            bail!("unknown or misplaced option: {k} (see --help)");
        }
        if let Some(p) = self.positionals.first() {
            bail!("unexpected argument: {p}");
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- processes

/// Locate an executable in PATH without invoking a shell. An environment
/// override such as TRACKCRAFT_FFMPEG wins when it names an existing file.
pub fn which(name: &str) -> Option<PathBuf> {
    let env_key = format!("TRACKCRAFT_{}", name.to_ascii_uppercase().replace('-', "_"));
    if let Some(p) = std::env::var_os(&env_key) {
        let p = PathBuf::from(p);
        if is_executable(&p) {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

pub fn tool(name: &str) -> Result<PathBuf> {
    which(name).ok_or_else(|| Error(format!("required tool '{name}' was not found in PATH")))
}

/// A child process that is killed and reaped when dropped, so an aborted
/// render never leaves decoder or player processes behind.
pub struct Proc {
    pub child: Option<Child>,
    pub label: String,
    pub log: Option<PathBuf>,
}

impl Proc {
    pub fn spawn(program: &Path, args: &[OsString], stdin: Stdio, stdout: Stdio, log: Option<PathBuf>, label: &str) -> Result<Proc> {
        let stderr = match &log {
            Some(path) => Stdio::from(std::fs::File::create(path)?),
            None => Stdio::null(),
        };
        let child = Command::new(program)
            .args(args)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .map_err(|e| Error(format!("cannot start {}: {e}", program.display())))?;
        Ok(Proc { child: Some(child), label: label.to_string(), log })
    }

    pub fn log_tail(&self) -> String {
        match &self.log {
            Some(p) => {
                let text = std::fs::read_to_string(p).unwrap_or_default();
                let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                let start = lines.len().saturating_sub(6);
                lines[start..].join(" | ")
            }
            None => String::new(),
        }
    }

    /// Wait for a clean exit and turn a failure into an error with the log tail.
    pub fn wait_ok(mut self) -> Result<()> {
        let mut child = self.child.take().expect("process already waited");
        drop(child.stdin.take());
        let status = child.wait()?;
        if !status.success() {
            bail!("{} failed ({status}): {}", self.label, self.log_tail());
        }
        Ok(())
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub fn os(s: impl AsRef<OsStr>) -> OsString {
    s.as_ref().to_os_string()
}

/// FFmpeg path argument that can never be parsed as an option or a network
/// protocol: absolute path with an explicit `file:` protocol prefix.
pub fn ffmpeg_path(p: &Path) -> Result<OsString> {
    let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir()?.join(p) };
    let mut s = OsString::from("file:");
    s.push(abs.as_os_str());
    Ok(s)
}

// ---------------------------------------------------------------- temp dirs

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(base: Option<&Path>) -> Result<TempDir> {
        use std::os::unix::fs::DirBuilderExt;
        let base = base.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        for attempt in 0..100u32 {
            let path = base.join(format!("trackcraft-native-{}-{nanos}-{attempt}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(TempDir { path }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => bail!("cannot create temporary directory in {}: {e}", base.display()),
            }
        }
        err("cannot create a unique temporary directory")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Output written next to the destination and renamed into place only after a
/// successful finish. Dropped unfinished outputs are deleted.
pub struct PendingFile {
    pub tmp: PathBuf,
    pub dest: PathBuf,
    pub done: bool,
}

impl PendingFile {
    pub fn new(dest: &Path, overwrite: bool) -> Result<PendingFile> {
        if dest.exists() && !overwrite {
            bail!("{} already exists (use --overwrite)", dest.display());
        }
        if dest.is_dir() {
            bail!("{} is a directory", dest.display());
        }
        let name = dest.file_name().ok_or_else(|| Error(format!("invalid output path {}", dest.display())))?;
        let mut tmp_name = OsString::from(".");
        tmp_name.push(name);
        tmp_name.push(format!(".partial-{}", std::process::id()));
        let tmp = dest.with_file_name(tmp_name);
        Ok(PendingFile { tmp, dest: dest.to_path_buf(), done: false })
    }

    pub fn commit(&mut self) -> Result<()> {
        std::fs::rename(&self.tmp, &self.dest)?;
        self.done = true;
        Ok(())
    }
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

// ------------------------------------------------------------------ time

/// A calendar time, as the C library fills it in.
#[repr(C)]
struct Calendar {
    parts: [i32; 9],
    offset: std::ffi::c_long,
    zone: *const std::ffi::c_char,
}
extern "C" {
    fn localtime_r(time: *const i64, out: *mut Calendar) -> *mut Calendar;
}
/// How far clocks here are ahead of UTC at a time, both in seconds. Zero where
/// nobody knows.
pub fn ahead_of_utc(time: i64) -> i64 {
    let mut out = Calendar {
        parts: [0; 9],
        offset: 0,
        zone: std::ptr::null(),
    };
    // The structure is as long as that of the library, which only writes to it.
    let done = unsafe { localtime_r(&time, &mut out) };
    match done.is_null() {
        true => 0,
        false => out.offset as i64,
    }
}

// ---------------------------------------------------------------- signals

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

extern "C" {
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}

/// Ctrl-C and SIGTERM request a clean stop so temporary files are removed.
pub fn install_signal_handlers() {
    unsafe {
        signal(2, on_signal);
        signal(15, on_signal);
    }
}

pub fn stop_requested() -> bool {
    STOP.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------- time

#[derive(Clone, Copy, Debug)]
pub enum TimeSpec {
    Seconds(f64),
    Beats(f64),
}

/// Parse `90`, `90.5s`, `1:30`, `01:02:03.25` or `16b` (beats).
pub fn parse_time(s: &str) -> Result<TimeSpec> {
    let t = s.trim();
    let bad = || Error(format!("invalid time '{s}' (use seconds, h:mm:ss or NNb for beats)"));
    if let Some(b) = t.strip_suffix('b') {
        let v: f64 = b.parse().map_err(|_| bad())?;
        if !v.is_finite() || v < 0.0 {
            return Err(bad());
        }
        return Ok(TimeSpec::Beats(v));
    }
    let t = t.strip_suffix('s').unwrap_or(t);
    let mut total = 0.0;
    for part in t.split(':') {
        let v: f64 = part.parse().map_err(|_| bad())?;
        if !v.is_finite() || v < 0.0 {
            return Err(bad());
        }
        total = total * 60.0 + v;
    }
    Ok(TimeSpec::Seconds(total))
}

pub fn fmt_time(sec: f64) -> String {
    let s = sec.max(0.0);
    let h = (s / 3600.0).floor();
    let m = ((s - h * 3600.0) / 60.0).floor();
    let r = s - h * 3600.0 - m * 60.0;
    format!("{:02}:{:02}:{:06.3}", h as u64, m as u64, r)
}

pub fn db_to_gain(db: f64) -> f64 {
    10f64.xpowf(db / 20.0)
}

pub fn gain_to_db(g: f64) -> f64 {
    if g <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * g.xlog10()
    }
}

/// JSON number helper that keeps -inf/NaN out of reports.
pub fn jnum(v: f64) -> serde_json::Value {
    if v.is_finite() {
        serde_json::json!((v * 1000.0).round() / 1000.0)
    } else {
        serde_json::Value::Null
    }
}
