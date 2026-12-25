// SPDX-License-Identifier: GPL-3.0-or-later
//! Lays a folder of samples over the keyboard from their file names.
use super::sampler::{key_of, Zone};

/// What a file name says.
#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub struct Label {
    /// From a note name.
    pub note: Option<u8>,
    /// From the last plain number that can be a key.
    pub number: Option<u8>,
    /// Velocity, or a place among layers from soft to loud.
    pub velocity: Option<u8>,
    pub turn: Option<u8>,
}
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = vec![String::new()];
    for (i, &c) in chars.iter().enumerate() {
        let word = out.last_mut().unwrap();
        // A minus belongs to a note such as A-1, but joins other words.
        let bare = matches!(word.len(), 1 | 2) && key_of(&format!("{word}1")).is_some();
        let bare = bare && !word.starts_with(|c: char| c.is_ascii_digit());
        let minus = c == '-' && bare && chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || c == '#' || minus {
            word.push(c);
        } else if !word.is_empty() {
            out.push(String::new());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}
/// Number after one of these beginnings.
fn after(word: &str, starts: &[&str]) -> Option<u8> {
    let rest = starts.iter().find_map(|s| word.strip_prefix(s))?;
    rest.parse().ok()
}
pub fn label(name: &str) -> Label {
    const LAYERS: [&str; 8] = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"];
    let mut out = Label::default();
    let words = words(name);
    let mut before = String::new();
    for word in &words {
        let low = word.to_lowercase();
        let number = low.parse::<u8>().ok();
        let layer = LAYERS.iter().position(|l| *l == low);
        if let Some(n) = after(&low, &["rr", "round", "robin"])
            .or(number.filter(|_| matches!(before.as_str(), "rr" | "round" | "robin")))
        {
            out.turn = Some(n);
        } else if let Some(n) = after(&low, &["velocity", "vel", "v", "layer"])
            .or(number.filter(|_| matches!(before.as_str(), "velocity" | "vel" | "layer")))
        {
            out.velocity = Some(n.min(127));
        } else if let Some(i) = layer.filter(|_| words.len() > 1) {
            out.velocity = Some((i as u8 + 1) * 16 - 1);
        } else if let Some(n) = number.filter(|n| *n < 128) {
            out.number = Some(n);
        } else if let Some(key) = key_of(word) {
            out.note = Some(key);
        }
        before = low;
    }
    out
}

/// Zones for samples of these names and lengths, in the order given.
///
/// Roots come from note names, or else from numbers. Keys between two roots
/// go to the nearer one. Samples of one root become velocity layers if their
/// names say so, and take turns otherwise. Without any roots each sample gets
/// a key of its own from C2 up.
pub fn map(files: &[(String, u64)]) -> Vec<Zone> {
    let labels: Vec<_> = files.iter().map(|f| label(&f.0)).collect();
    let named = labels.iter().any(|l| l.note.is_some());
    let root = |l: &Label| if named { l.note } else { l.number };
    // The same number everywhere is part of a title.
    let mut roots: Vec<u8> = labels.iter().filter_map(root).collect();
    roots.sort_unstable();
    roots.dedup();
    let usable = !roots.is_empty() && (named || roots.len() > 1 || files.len() == 1);
    let mut zones: Vec<Zone> = vec![];
    let mut spare = 36;
    for (i, ((name, frames), l)) in files.iter().zip(&labels).enumerate() {
        let name: String = name.chars().take(80).collect();
        let key = root(l).filter(|_| usable);
        let mut z = Zone::new(name, i as u16, *frames, key.unwrap_or(spare));
        match key {
            Some(key) => {
                let at = roots.binary_search(&key).unwrap_or(0);
                let middle = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
                z.low = if at == 0 {
                    0
                } else {
                    middle(roots[at - 1], key) + 1
                };
                z.high = roots.get(at + 1).map_or(127, |&next| middle(key, next));
            }
            None => {
                (z.low, z.high) = (spare, spare);
                spare = (spare + 1).min(127);
            }
        }
        zones.push(z);
    }
    // Layers and turns, one stretch of keys at a time.
    for key in 0..128u8 {
        let mine: Vec<usize> = (0..zones.len())
            .filter(|&i| zones[i].root == key && root(&labels[i]).is_some() == usable)
            .collect();
        if mine.len() < 2 {
            continue;
        }
        let mut layers: Vec<u8> = mine.iter().filter_map(|&i| labels[i].velocity).collect();
        layers.sort_unstable();
        layers.dedup();
        // Small numbers count layers. Large ones are velocities.
        let counted = layers
            .last()
            .is_some_and(|&v| v as usize <= 2 * layers.len());
        let top = |at: usize| match at + 1 {
            n if n == layers.len() => 127,
            n if counted => (127 * n / layers.len()) as u8,
            _ => layers[at].max(1),
        };
        for (at, layer) in layers.iter().enumerate() {
            for &i in mine.iter().filter(|&&i| labels[i].velocity == Some(*layer)) {
                zones[i].soft = if at == 0 {
                    1
                } else {
                    (top(at - 1) + 1).min(127)
                };
                zones[i].loud = top(at).max(zones[i].soft);
            }
        }
        for &i in &mine {
            let same = |j: &&usize| zones[**j].soft == zones[i].soft;
            let mut peers: Vec<usize> = mine.iter().filter(same).copied().collect();
            if peers.len() < 2 {
                continue;
            }
            peers.sort_by_key(|&j| (labels[j].turn, j));
            let turn = peers.iter().position(|&j| j == i).unwrap_or(0);
            zones[i].turn = (turn % 16) as u8 + 1;
        }
    }
    zones
}
