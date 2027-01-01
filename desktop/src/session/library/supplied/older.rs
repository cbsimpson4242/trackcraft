// SPDX-License-Identifier: GPL-3.0-or-later
//! Tags and a line for the sounds that the library had before the texts here.
//! Their settings stand with their devices; this finds only what is said about
//! them, by the address that they have in the library.
use super::{patch::canvas, text};
use crate::audio::modular;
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
/// What stands on the canvas of a patch that was there before, which the
/// library adds to it: how it works.
pub fn canvas_of(name: &str) -> Vec<modular::Remark> {
    let text = text("first-patches", include_str!("text/first-patches.txt"));
    let mut all = text.lines().filter_map(|l| l.split_once(" | "));
    all.find(|l| l.0 == name).map_or(vec![], |l| canvas(name, l.1))
}
