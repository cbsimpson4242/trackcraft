// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sound card is known by, however the system numbers or names it.
//!
//! The name that a device is opened with has the short name of its card, and that
//! gets another number when two alike are there or one is connected first. The
//! system also tells what is on the other end: maker, model and serial number on
//! a cable, or the slot inside of the computer. Settings are kept under that.
//! Only the files where the system tells it are read, never a device.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where the system tells about its sound cards.
const CARDS: &str = "/sys/class/sound";

/// A name such as `hw:CARD=Desk,DEV=0`, taken apart.
#[derive(Debug, PartialEq)]
struct Name<'a> {
    kind: &'a str,
    card: &'a str,
    /// The stream of the card, zero if it is not said.
    stream: &'a str,
}
fn parse(name: &str) -> Option<Name<'_>> {
    let (kind, rest) = name.split_once(':')?;
    let mut parts = rest.split(',');
    let first = parts.next()?;
    let card = first.strip_prefix("CARD=").unwrap_or(first);
    let stream = parts.next().unwrap_or("0");
    let stream = stream.strip_prefix("DEV=").unwrap_or(stream);
    (!card.is_empty() && !card.contains('=')).then_some(Name { kind, card, stream })
}
fn read(path: PathBuf) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text: String = text.trim().chars().filter(|c| !c.is_control()).collect();
    (!text.is_empty()).then(|| text.chars().take(80).collect())
}

/// One card, by its folder, its short name and what it is.
struct Card {
    number: String,
    id: String,
    what: String,
    /// Where it is connected, to tell two alike from each other.
    place: String,
}
fn card(dir: &Path) -> Option<Card> {
    let number = dir.file_name()?.to_str()?.strip_prefix("card")?.to_string();
    number.parse::<u16>().ok()?;
    let id = read(dir.join("id"))?;
    let device = dir.join("device").canonicalize().ok()?;
    let last = |p: &Path| Some(p.file_name()?.to_str()?.to_string());
    let usb = device.ancestors().find(|p| p.join("idVendor").is_file());
    let (what, place) = match usb {
        Some(p) => {
            let one = |n: &str| read(p.join(n)).unwrap_or_default();
            let serial = one("serial");
            let what = format!("usb:{}:{}", one("idVendor"), one("idProduct"));
            let what = match serial.is_empty() {
                true => what,
                false => format!("{what}:{serial}"),
            };
            (what, last(p)?)
        }
        None => {
            let place = last(&device)?;
            (format!("slot:{place}"), place)
        }
    };
    Some(Card {
        number,
        id,
        what,
        place,
    })
}
fn cards(root: &Path) -> Vec<Card> {
    let Ok(all) = fs::read_dir(root) else {
        return vec![];
    };
    let all = all.flatten().filter_map(|e| card(&e.path()));
    let mut all: Vec<Card> = all.take(256).collect();
    all.sort_by_key(|c| c.number.parse::<u16>().unwrap_or(u16::MAX));
    all
}
/// What a card is known by. Two that say the same of themselves are told apart
/// by where they are connected, all but the first.
fn known(all: &[Card], at: usize) -> String {
    let c = &all[at];
    let mut like: Vec<&Card> = all.iter().filter(|o| o.what == c.what).collect();
    like.sort_by(|a, b| a.place.cmp(&b.place));
    match like.first().is_some_and(|f| f.number == c.number) {
        true => c.what.clone(),
        false => format!("{}@{}", c.what, c.place),
    }
}
/// The same channels in the same order, whichever way a card is opened.
fn way(n: &Name) -> String {
    let mut text = match n.kind {
        "hw" | "plughw" | "front" | "sysdefault" | "default" | "dmix" | "dsnoop" => String::new(),
        kind => format!("/{kind}"),
    };
    if n.stream != "0" {
        text += &format!("#{}", n.stream);
    }
    text
}

fn identity_in(root: &Path, name: &str) -> Option<String> {
    let n = parse(name)?;
    let all = cards(root);
    let at = all.iter().position(|c| c.id == n.card || c.number == n.card)?;
    Some(known(&all, at) + &way(&n))
}
fn renamed_in(root: &Path, name: &str, identity: &str) -> Option<String> {
    let n = parse(name)?;
    let own = identity.strip_suffix(way(&n).as_str())?;
    let all = cards(root);
    let at = (0..all.len()).find(|i| known(&all, *i) == own)?;
    // Only the card is another one. What stands around it stays.
    let (kind, rest) = name.split_once(':')?;
    let (first, tail) = match rest.split_once(',') {
        Some((first, tail)) => (first, format!(",{tail}")),
        None => (rest, String::new()),
    };
    let word = if first.starts_with("CARD=") {
        "CARD="
    } else {
        ""
    };
    Some(format!("{kind}:{word}{}{tail}", all[at].id))
}
fn there_in(root: &Path, name: &str) -> Option<bool> {
    let n = parse(name)?;
    let all = cards(root);
    // A system that tells nothing may have it all the same.
    (!all.is_empty()).then(|| all.iter().any(|c| c.id == n.card || c.number == n.card))
}

/// The short name of the card that a device is on, if its name has one.
pub fn short(name: &str) -> Option<&str> {
    parse(name).map(|n| n.card)
}
/// What a device is known by. None for one that is no card, or that says
/// nothing about itself.
pub fn identity(name: &str) -> Option<String> {
    identity_in(Path::new(CARDS), name)
}
/// The name that the device with this identity has now, if it was `name` before.
pub fn renamed(name: &str, identity: &str) -> Option<String> {
    renamed_in(Path::new(CARDS), name, identity)
}
/// Whether the card of a device is connected. None if that cannot be told.
pub fn there(name: &str) -> Option<bool> {
    there_in(Path::new(CARDS), name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A folder as the system has it, with these cards: number, short name, and
    /// where it is connected with what it says there.
    struct System(tempfile::TempDir);
    impl System {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }
        fn root(&self) -> PathBuf {
            self.0.path().join("cards")
        }
        fn put(&self, number: usize, id: &str, place: &str, usb: Option<(&str, &str, &str)>) {
            let device = self.0.path().join("devices").join(place);
            let end = match usb {
                Some((vendor, product, serial)) => {
                    fs::create_dir_all(device.join("inner")).unwrap();
                    fs::write(device.join("idVendor"), format!("{vendor}\n")).unwrap();
                    fs::write(device.join("idProduct"), format!("{product}\n")).unwrap();
                    if !serial.is_empty() {
                        fs::write(device.join("serial"), format!("{serial}\n")).unwrap();
                    }
                    device.join("inner")
                }
                None => {
                    fs::create_dir_all(&device).unwrap();
                    device
                }
            };
            let card = self.root().join(format!("card{number}"));
            fs::create_dir_all(&card).unwrap();
            fs::write(card.join("id"), format!("{id}\n")).unwrap();
            symlink(end, card.join("device")).unwrap();
        }
        fn clear(&self) {
            fs::remove_dir_all(self.root()).unwrap();
        }
    }

    #[test]
    fn names_are_taken_apart() {
        let n = |kind, card, stream| Some(Name { kind, card, stream });
        assert_eq!(parse("hw:CARD=Desk,DEV=1"), n("hw", "Desk", "1"));
        assert_eq!(parse("plughw:2,0"), n("plughw", "2", "0"));
        assert_eq!(parse("sysdefault:CARD=Desk"), n("sysdefault", "Desk", "0"));
        for name in ["default", "pipewire", "hw:", "hw:DEV=1"] {
            assert_eq!(parse(name), None, "{name}");
        }
    }

    #[test]
    fn a_card_is_known_whatever_its_number_and_name() {
        let s = System::new();
        let root = s.root();
        s.put(0, "Board", "0000:00:1f.3", None);
        s.put(1, "Desk", "1-2", Some(("12ab", "0001", "S1")));
        s.put(2, "Desk_1", "1-3", Some(("12ab", "0001", "S2")));
        s.put(3, "Box", "1-4", Some(("12ab", "0002", "")));
        let who = |name: &str| identity_in(&root, name);
        assert_eq!(who("hw:CARD=Board,DEV=0").unwrap(), "slot:0000:00:1f.3");
        assert_eq!(who("hw:CARD=Desk,DEV=0").unwrap(), "usb:12ab:0001:S1");
        // Any way to the same channels is the same device. Others are not.
        for same in ["front:CARD=Desk,DEV=0", "sysdefault:CARD=Desk", "plughw:1,0"] {
            assert_eq!(who(same), who("hw:CARD=Desk,DEV=0"), "{same}");
        }
        assert_eq!(who("hw:CARD=Desk,DEV=1").unwrap(), "usb:12ab:0001:S1#1");
        let around = who("surround40:CARD=Desk,DEV=0").unwrap();
        assert_eq!(around, "usb:12ab:0001:S1/surround40");
        assert_eq!(who("hw:CARD=Box,DEV=0").unwrap(), "usb:12ab:0002");
        assert_eq!((who("default"), who("hw:CARD=Gone,DEV=0")), (None, None));
        assert_eq!(there_in(&root, "hw:CARD=Desk,DEV=0"), Some(true));
        assert_eq!(there_in(&root, "hw:CARD=Gone,DEV=0"), Some(false));
        assert_eq!(there_in(&root, "default"), None);
        // Connected the other way round, they swap their names.
        s.clear();
        s.put(0, "Desk", "1-3x", Some(("12ab", "0001", "S2")));
        s.put(1, "Desk_1", "1-2x", Some(("12ab", "0001", "S1")));
        let now = |name, id| renamed_in(&root, name, id);
        let first = now("hw:CARD=Desk,DEV=0", "usb:12ab:0001:S1");
        assert_eq!(first.unwrap(), "hw:CARD=Desk_1,DEV=0");
        let first = now("hw:CARD=Desk,DEV=1", "usb:12ab:0001:S1#1");
        assert_eq!(first.unwrap(), "hw:CARD=Desk_1,DEV=1");
        let plain = now("plughw:1,0", "usb:12ab:0001:S2");
        assert_eq!(plain.unwrap(), "plughw:Desk,0");
        assert_eq!(now("hw:CARD=Box,DEV=0", "usb:12ab:0002"), None);
        assert_eq!(now("default", "usb:12ab:0002"), None);
    }

    #[test]
    fn two_that_say_the_same_are_told_apart_by_their_place() {
        let s = System::new();
        let root = s.root();
        s.put(4, "Box", "1-9", Some(("12ab", "0002", "")));
        let one = identity_in(&root, "hw:CARD=Box,DEV=0").unwrap();
        s.put(5, "Box_1", "1-4", Some(("12ab", "0002", "")));
        let all = ["Box", "Box_1"].map(|c| identity_in(&root, &format!("hw:CARD={c},DEV=0")));
        assert_eq!(all[0].as_deref(), Some("usb:12ab:0002@1-9"));
        // One of them is what a single one would be.
        assert_eq!(all[1].as_ref(), Some(&one));
        // A system that tells nothing is no trouble.
        let empty = root.join("nowhere");
        assert_eq!(identity_in(&empty, "hw:CARD=Box,DEV=0"), None);
        assert_eq!(there_in(&empty, "hw:CARD=Box,DEV=0"), None);
    }
}
