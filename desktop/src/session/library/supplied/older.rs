// SPDX-License-Identifier: GPL-3.0-or-later
//! Tags and a line for the sounds that the library had before the texts here.
//! Their settings stand with their devices; this finds only what is said about
//! them, by the address that they have in the library.
use super::text;
use std::{collections::HashMap, sync::OnceLock};

/// What is said about a sound.
#[derive(Debug)]
pub struct Said {
    pub tags: Vec<&'static str>,
    pub about: &'static str,
}
pub fn all() -> &'static HashMap<String, Said> {
    static ALL: OnceLock<HashMap<String, Said>> = OnceLock::new();
    ALL.get_or_init(|| {
        let text = text("older", include_str!("text/older.txt"));
        let mut place = "";
        let mut out = HashMap::new();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            if let Some(head) = line.strip_prefix("== ") {
                place = head.trim();
                continue;
            }
            let mut parts = line.splitn(3, '|').map(str::trim);
            let (Some(name), Some(tags), Some(about)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let tags = tags.split_whitespace().collect();
            out.insert(format!("factory:{place}:{name}"), Said { tags, about });
        }
        out
    })
}
