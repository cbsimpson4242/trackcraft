// SPDX-License-Identifier: GPL-3.0-or-later
//! Says something aloud without a screen reader, through the speech service of
//! the desktop where there is one. It takes plain lines on a local socket. All
//! of it is done on a thread that ends with the words, so nothing waits.
use crate::lang::{own, Context};
use anyhow::Result;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{channel, Receiver},
    time::Duration,
};

/// The program that is the service, which starts when somebody needs it.
const SERVICE: &str = "speech-dispatcher";
const WAIT: Duration = Duration::from_secs(3);

/// Where the service takes its orders.
pub fn place() -> Option<PathBuf> {
    let run = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(Path::new(&run).join(SERVICE).join("speechd.sock"))
}
/// Say it, and stop what was said before. How it went comes back once.
/// `wake` is called then.
pub fn say(
    place: PathBuf,
    start: bool,
    text: String,
    wake: impl Fn() + Send + 'static,
) -> Receiver<Result<()>> {
    let (tx, rx) = channel();
    // The voice has to know which language it reads.
    let code = crate::lang::now().map(|t| t.code.clone()).filter(|c| c != "und");
    let work = move || {
        let _ = tx.send(speak(&place, start, &text, code.as_deref()));
        wake();
    };
    let thread = std::thread::Builder::new().name("speech".into());
    // Without a thread the other end hears that nobody is there.
    let _ = thread.spawn(work);
    rx
}
fn speak(place: &Path, start: bool, text: &str, code: Option<&str>) -> Result<()> {
    const NONE: &str = "There is no speech service on this computer";
    let line = match UnixStream::connect(place) {
        Ok(line) => line,
        Err(_) => {
            ensure!(start, NONE);
            // It goes on by itself in the background once it is ready.
            let mut c = Command::new(SERVICE);
            c.arg("--spawn").stdin(Stdio::null());
            c.stdout(Stdio::null()).stderr(Stdio::null());
            c.status().context(NONE)?;
            let mut tries = 20;
            loop {
                match UnixStream::connect(place) {
                    Ok(line) => break line,
                    Err(e) if tries == 0 => return Err(e).context(NONE),
                    Err(_) => std::thread::sleep(WAIT / 40),
                }
                tries -= 1;
            }
        }
    };
    line.set_read_timeout(Some(WAIT))?;
    line.set_write_timeout(Some(WAIT))?;
    let mut ear = BufReader::new(line.try_clone()?);
    let mut line = line;
    let mut order = |order: &str| -> Result<()> {
        line.write_all(order.as_bytes())?;
        // An answer ends with a line that has a space behind its number.
        for _ in 0..100 {
            let mut said = String::new();
            let n = ear.read_line(&mut said)?;
            ensure!(n > 0, "The speech service went away");
            if said.as_bytes().get(3) == Some(&b' ') {
                ensure!(
                    said.starts_with('2'),
                    "The speech service says: {said}",
                    said = own(said.trim())
                );
                return Ok(());
            }
        }
        bail!("The speech service says too much")
    };
    order("SET SELF CLIENT_NAME user:trackcraft:main\r\n")?;
    // New words of this kind stop older ones, and leave a reader alone.
    order("SET SELF PRIORITY TEXT\r\n")?;
    if let Some(code) = code {
        // Without a voice for it, the usual one reads.
        let _ = order(&format!("SET SELF LANGUAGE {code}\r\n"));
    }
    order("SPEAK\r\n")?;
    order(&message(text))?;
    let _ = order("QUIT\r\n");
    Ok(())
}
/// A line with only a dot ends the text, so other dots at the start of a line
/// are doubled.
fn message(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.starts_with('.') {
            out.push('.');
        }
        out += line;
        out += "\r\n";
    }
    out + ".\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// A service that writes down what it is told, and refuses `no`.
    fn service(at: &Path, no: &'static str) -> std::thread::JoinHandle<Vec<String>> {
        let door = UnixListener::bind(at).unwrap();
        std::thread::spawn(move || {
            let (mut line, _) = door.accept().unwrap();
            let mut ear = BufReader::new(line.try_clone().unwrap());
            let (mut all, mut text) = (vec![], false);
            loop {
                let mut one = String::new();
                if ear.read_line(&mut one).unwrap_or(0) == 0 {
                    return all;
                }
                let one = one.trim_end().to_string();
                all.push(one.clone());
                if text && one != "." {
                    continue;
                }
                text = one == "SPEAK";
                let answer = match one.as_str() {
                    x if !no.is_empty() && x.starts_with(no) => "300 ERR NO\r\n",
                    "." => "225-17\r\n225 OK MESSAGE QUEUED\r\n",
                    _ => "208 OK\r\n",
                };
                let _ = line.write_all(answer.as_bytes());
            }
        })
    }
    #[test]
    fn words_go_to_the_service_as_it_wants_them() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("speech");
        let heard = service(&at, "");
        let done = say(
            at,
            false,
            "Cutoff, 1.2 kilohertz.\n.5 is a half".into(),
            || (),
        );
        done.recv().unwrap().unwrap();
        let heard = heard.join().unwrap();
        let from = heard.iter().position(|l| l == "SPEAK").unwrap();
        assert_eq!(
            heard[from + 1..],
            ["Cutoff, 1.2 kilohertz.", "..5 is a half", ".", "QUIT"]
        );
    }
    #[test]
    fn the_voice_is_told_the_language() {
        let built = crate::studio::languages::BUILT.iter().find(|b| b.code == "de").unwrap();
        let german = crate::studio::languages::known(built.file).unwrap();
        for no in ["", "SET SELF LANGUAGE"] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join("speech");
            let heard = service(&at, no);
            let done = crate::lang::holding(Some(german), || say(at, false, "Wiedergabe".into(), || ()));
            done.recv().unwrap().unwrap();
            let heard = heard.join().unwrap();
            assert!(heard.iter().any(|l| l == "SET SELF LANGUAGE de"), "{heard:?}");
            assert!(heard.iter().any(|l| l == "Wiedergabe"), "{heard:?}");
        }
    }
    #[test]
    fn a_missing_or_angry_service_is_told_and_nothing_hangs() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("speech");
        let e = say(at.clone(), false, "x".into(), || ()).recv().unwrap();
        assert!(e.unwrap_err().to_string().contains("no speech service"));
        let heard = service(&at, "SPEAK");
        let e = say(at, false, "x".into(), || ())
            .recv()
            .unwrap()
            .unwrap_err();
        assert!(e.to_string().contains("300 ERR NO"), "{e}");
        heard.join().unwrap();
    }
}
