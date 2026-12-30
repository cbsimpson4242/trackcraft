// SPDX-License-Identifier: GPL-3.0-or-later
//! A short message that a script or a client of the network shows on the
//! screen. It lies over every window for a moment and is only to be looked at:
//! it has no keys, and a click goes to what lies below it.
use super::*;

/// How long one stays, and for how long at least before another takes over.
pub const STAYS: Duration = Duration::from_millis(3500);
pub const LEAST: Duration = Duration::from_millis(1000);
const LONGEST: usize = 120;

#[derive(Default)]
pub struct Notice {
    now: Option<(String, Instant)>,
    /// The newest of those that came too soon.
    next: Option<String>,
}
impl Notice {
    /// Show a text, at once or when the one before has been up long enough. An
    /// empty one takes that away, once it has been.
    pub fn show(&mut self, text: &str, at: Instant) {
        let words: Vec<&str> = text.split_whitespace().collect();
        let text: String = words.join(" ").chars().take(LONGEST).collect();
        if text.is_empty() {
            self.next = None;
            let up = |n: &(String, Instant)| at.saturating_duration_since(n.1);
            self.now = self.now.take().filter(|n| up(n) < LEAST);
            return;
        }
        match &mut self.now {
            Some((now, since)) if *now == text => {
                // The same again goes on, and nothing older comes after it.
                self.next = None;
                if at.saturating_duration_since(*since) >= LEAST {
                    *since = at;
                }
            }
            Some((_, since)) if at.saturating_duration_since(*since) < LEAST => {
                self.next = Some(text);
            }
            _ => {
                self.next = None;
                self.now = Some((text, at));
            }
        }
    }
    /// What time does to it. True if the picture changes.
    pub fn pass(&mut self, at: Instant) -> bool {
        let Some((_, since)) = &self.now else {
            return false;
        };
        let up = at.saturating_duration_since(*since);
        if up >= LEAST {
            if let Some(text) = self.next.take() {
                self.now = Some((text, at));
                return true;
            }
        }
        if up >= STAYS {
            self.now = None;
            return true;
        }
        false
    }
    pub fn text(&self) -> Option<&str> {
        self.now.as_ref().map(|n| n.0.as_str())
    }
}
impl Studio {
    /// The message that lies over the windows now.
    pub fn notice(&self) -> Option<&str> {
        self.control.notice.text()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_message_stays_for_a_moment_and_only_the_newest_waits() {
        let t = Instant::now();
        let after = |ms| t + Duration::from_millis(ms);
        let mut n = Notice::default();
        assert!(!n.pass(t) && n.text().is_none());
        n.show("  One\n two ", t);
        assert_eq!(n.text(), Some("One two"));
        // A flood changes the picture once a second at most.
        let mut changes = 0;
        for ms in 1..=3000 {
            let was = n.text().map(str::to_string);
            n.show(&format!("No {ms}"), after(ms));
            n.pass(after(ms));
            changes += usize::from(n.text() != was.as_deref());
        }
        assert_eq!(changes, 3);
        assert!(n.text().unwrap().starts_with("No "));
        while n.pass(after(4200)) {}
        assert_eq!(n.text(), Some("No 3000"));
        // The same again only stays longer.
        n.show("No 3000", after(6000));
        assert!(!n.pass(after(8000)));
        assert!(n.pass(after(9600)) && n.text().is_none());
        n.show(&"x".repeat(999), after(9700));
        assert_eq!(n.text().unwrap().len(), LONGEST);
    }
}
