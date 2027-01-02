// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program remembers about staying with others: in a file of its own,
//! `sync.json`, beside its other settings. Nothing of it is part of a song.
use super::{
    code::{Rate, Stamp, Tape},
    follow::{Follow, DROPOUTS},
    meet::Leading,
    net::Reach,
    send::FAR,
    *,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// A file larger than this is not one of ours.
const LARGEST: u64 = 1 << 20;

/// How the clock of a MIDI port is sent and followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Ways {
    pub to: Way,
    pub from: Way,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Prefs {
    /// Take part in a shared session. Off until someone turns it on.
    pub session: bool,
    pub reach: Reach,
    /// Start and stop with the others.
    pub together: bool,
    pub leading: Leading,
    /// What is taken from the port that leads.
    pub follow: Follow,
    /// Time code of this rate, for all ports. The first bar of the song lies
    /// at `start`: hours, minutes, seconds and frames.
    pub rate: Rate,
    pub start: [u8; 4],
    /// Frames of time code that may be missing.
    pub dropout: u32,
    /// By the lasting names of the ports.
    pub ports: BTreeMap<String, Ways>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            session: false,
            reach: Reach::default(),
            together: false,
            leading: Leading::default(),
            follow: Follow::default(),
            rate: Rate::default(),
            start: [0; 4],
            dropout: 10,
            ports: BTreeMap::new(),
        }
    }
}
impl Prefs {
    pub fn stamp(&self) -> Stamp {
        let [hour, minute, second, frame] = self.start;
        let stamp = Stamp {
            hour,
            minute,
            second,
            frame,
        };
        stamp.near(self.rate)
    }
    /// How a port is sent the clock.
    pub fn way_to(&self, port: &str) -> Way {
        self.ports.get(port).map(|w| w.to).unwrap_or_default()
    }
    pub fn tape(&self) -> Tape {
        Tape {
            rate: self.rate,
            start: self.stamp().frame(self.rate).unwrap_or(0),
        }
    }
    /// Read a file, whatever of it can be read. A setting that makes no sense
    /// is as it was at first, and does not cost the others.
    fn read(data: &[u8]) -> Self {
        let mut good = match serde_json::to_value(Self::default()) {
            Ok(Value::Object(all)) => all,
            _ => return Self::default(),
        };
        let all: Map<String, Value> = serde_json::from_slice(data).unwrap_or_default();
        for (key, value) in all {
            let Some(old) = good.get(&key).cloned() else {
                continue;
            };
            good.insert(key.clone(), value);
            if serde_json::from_value::<Self>(Value::Object(good.clone())).is_err() {
                good.insert(key, old);
            }
        }
        let mut all: Self = serde_json::from_value(Value::Object(good)).unwrap_or_default();
        all.dropout = all.dropout.min(*DROPOUTS.end());
        for way in all
            .ports
            .values_mut()
            .flat_map(|p| [&mut p.to, &mut p.from])
        {
            way.offset = way.offset.clamp(-FAR, FAR);
        }
        all
    }
}

impl Studio {
    /// Only the program itself calls this, so tests never touch a real
    /// settings folder, nor a network.
    pub fn load_sync(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < LARGEST);
        if let Some(data) = small.then(|| std::fs::read(&path).ok()).flatten() {
            self.sync.prefs = Prefs::read(&data);
        }
        self.sync.path = Some(path);
        if self.sync.prefs.session {
            if let Err(e) = self.meet_open() {
                self.status = said!("No shared session   •   {e:#}", e);
            }
        }
    }
    pub(in crate::studio) fn sync_store(&mut self) {
        let Some(path) = self.sync.path.clone() else {
            return;
        };
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::swap_file(&path, |f| {
                Ok(serde_json::to_writer_pretty(f, &self.sync.prefs)?)
            })
        };
        if let Err(e) = write() {
            self.status = said!("Sync settings could not be saved   •   {e:#}", e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_off_until_it_is_turned_on() {
        let p = Prefs::default();
        assert!(!p.session && !p.together);
        assert_eq!(Prefs::read(b""), p);
        assert_eq!(Prefs::read(b"[1, 2]"), p);
        // One bad setting does not cost the others.
        let some =
            br#"{"session": 7, "together": true, "reach": "moon", "leading": "here", "x": {}}"#;
        let want = Prefs {
            together: true,
            leading: Leading::Here,
            ..Prefs::default()
        };
        assert_eq!(Prefs::read(some), want);
        let way = Way {
            code: true,
            offset: -12.5,
            ..Way::default()
        };
        let all = Prefs {
            session: true,
            reach: Reach::Computer,
            follow: Follow::Position,
            rate: Rate::Drop,
            start: [1, 0, 0, 0],
            dropout: 25,
            ports: [(
                "Box:0".into(),
                Ways {
                    to: way,
                    ..Ways::default()
                },
            )]
            .into(),
            ..want
        };
        assert_eq!(all.tape().start, 107_892);
        // Out of range is as far as there is, and a number that drop frame
        // time code leaves out is the next one.
        let far = br#"{"dropout": 9000, "ports": {"x": {"to": {"offset": 1e9}}},
            "rate": "29.97-drop", "start": [0, 1, 0, 0]}"#;
        let far = Prefs::read(far);
        assert_eq!((far.dropout, far.ports["x"].to.offset), (120, FAR));
        assert_eq!((far.stamp().frame, far.tape().start), (2, 1_800));
        assert_eq!(Prefs::read(&serde_json::to_vec(&all).unwrap()), all);
    }
}
