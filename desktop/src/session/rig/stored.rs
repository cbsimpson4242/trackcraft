// SPDX-License-Identifier: GPL-3.0-or-later
//! How a container is written to files. Settings that a kind got after its first
//! build stand at the end of its list, and are left out as long as nothing was
//! done with them, as those of sound devices are.
use super::*;

/// How many settings the kind had from the start, which all files have.
fn first(kind: Kind) -> usize {
    let specs = engine::specs(kind);
    specs.iter().position(|s| s.later).unwrap_or(specs.len())
}

#[derive(Serialize)]
struct Written<'a> {
    kind: Kind,
    #[serde(skip_serializing_if = "is_on")]
    on: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    off: bool,
    #[serde(skip_serializing_if = "str::is_empty")]
    name: &'a str,
    params: &'a [f32],
    cells: &'a [Cell],
    last: u16,
    #[serde(skip_serializing_if = "Book::is_empty")]
    remotes: &'a Book,
    /// Some chain stands for a pad that earlier builds did not have. They
    /// would leave it silent, and refuse this word instead.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    every_note: bool,
}
impl Serialize for Rig {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let specs = engine::specs(self.kind);
        let mut count = self.params.len();
        while count > first(self.kind)
            && specs.get(count - 1).map(|s| s.default) == Some(self.params[count - 1])
        {
            count -= 1;
        }
        Written {
            kind: self.kind,
            on: self.on,
            off: self.off,
            name: &self.name,
            params: &self.params[..count],
            cells: &self.cells,
            last: self.last,
            remotes: &self.remotes,
            every_note: (self.cells.iter().filter_map(|c| c.pad)).any(|p| usize::from(p) >= KNOWN),
        }
        .serialize(s)
    }
}

/// What is read. Whoever takes it checks the container as before.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    kind: Kind,
    #[serde(default = "yes")]
    on: bool,
    #[serde(default)]
    off: bool,
    #[serde(default)]
    name: String,
    params: Vec<f32>,
    cells: Vec<Cell>,
    last: u16,
    #[serde(default)]
    remotes: Book,
    #[serde(default, rename = "every_note")]
    _every_note: bool,
}
impl From<Read> for Rig {
    fn from(r: Read) -> Self {
        let specs = engine::specs(r.kind);
        let mut params = r.params;
        // Fewer than there were from the start are an error, and stay one.
        if (first(r.kind)..specs.len()).contains(&params.len()) {
            params.extend(specs[params.len()..].iter().map(|x| x.default));
        }
        Self {
            kind: r.kind,
            on: r.on,
            off: r.off,
            name: r.name,
            params,
            cells: r.cells,
            last: r.last,
            remotes: r.remotes,
        }
    }
}
