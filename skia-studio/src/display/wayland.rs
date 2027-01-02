// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Wayland compositor offers. SDL uses it but does not tell, so the
//! program asks once by itself, over a connection of its own that it closes
//! again. That takes a few messages of the wire protocol and no library.
use crate::lang::Context;
use anyhow::Result;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

/// A compositor that hangs must not keep the program from starting.
const PATIENCE: Duration = Duration::from_millis(1500);
/// No message of the ones asked for is larger.
const LARGEST: usize = 4096;

/// One display as the compositor describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub name: String,
    /// Where it is among the others and how large, in points.
    pub at: (i32, i32),
    pub points: (i32, i32),
    /// In pixels, turned as it stands.
    pub pixels: (i32, i32),
    /// Whole scale of the plain protocol.
    whole: i32,
    turned: bool,
}
impl Output {
    /// One that a test makes up.
    #[cfg(test)]
    pub fn simple(name: &str, at: (i32, i32), pixels: (i32, i32), scale: f32) -> Self {
        let points = |n: i32| (n as f32 / scale).round() as i32;
        Self {
            name: name.into(),
            at,
            points: (points(pixels.0), points(pixels.1)),
            pixels,
            ..Self::default()
        }
    }
    /// Pixels for one point. A fraction only shows in the two sizes.
    pub fn scale(&self) -> f32 {
        let (pixels, points) = (self.pixels.0 as f32, self.points.0 as f32);
        if self.pixels.0 > 0 && self.points.0 > 0 {
            super::density::tidy(pixels / points, self.points.0)
        } else {
            self.whole.max(1) as f32
        }
    }
}
/// The protocols that matter here, and the displays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub globals: Vec<String>,
    pub outputs: Vec<Output>,
}
impl Found {
    pub fn has(&self, name: &str) -> bool {
        self.globals.iter().any(|g| g == name)
    }
    /// The compositor draws title bars.
    pub fn draws_titles(&self) -> bool {
        self.has("zxdg_decoration_manager_v1")
    }
    pub fn fractions(&self) -> bool {
        self.has("wp_viewporter") && self.has("wp_fractional_scale_manager_v1")
    }
    /// The pointer can be held in place while a knob is turned.
    pub fn holds_pointer(&self) -> bool {
        self.has("zwp_relative_pointer_manager_v1") && self.has("zwp_pointer_constraints_v1")
    }
    pub fn input_method(&self) -> bool {
        self.has("zwp_text_input_manager_v3")
    }
    pub fn primary(&self) -> bool {
        self.has("zwp_primary_selection_device_manager_v1")
    }
    /// Files can be handed to other programs.
    pub fn hands_out(&self) -> bool {
        self.has("wl_data_device_manager")
    }
    pub fn gives_keys(&self) -> bool {
        self.has("zwp_keyboard_shortcuts_inhibit_manager_v1")
    }
    pub fn raises(&self) -> bool {
        self.has("xdg_activation_v1")
    }
}

/// Where the compositor listens.
fn socket(name: Option<&str>, folder: Option<&str>) -> Option<PathBuf> {
    let name = name.filter(|n| !n.is_empty()).unwrap_or("wayland-0");
    if name.starts_with('/') {
        return Some(name.into());
    }
    let folder = folder.filter(|f| f.starts_with('/'))?;
    Some(PathBuf::from(folder).join(name))
}
/// Ask the compositor of this session.
pub fn look() -> Result<Found> {
    let text = |name| std::env::var(name).ok();
    let (name, folder) = (text("WAYLAND_DISPLAY"), text("XDG_RUNTIME_DIR"));
    let path = socket(name.as_deref(), folder.as_deref()).context("No Wayland display")?;
    ask(UnixStream::connect(path)?)
}

/// Words of a message as it is written, with its length filled in.
struct Message(Vec<u8>);
impl Message {
    fn new(object: u32, code: u16) -> Self {
        let mut m = Self(vec![]);
        m.word(object);
        m.word(code.into());
        m
    }
    fn word(&mut self, n: u32) {
        self.0.extend(n.to_ne_bytes());
    }
    #[cfg(test)]
    fn words(&mut self, all: &[i32]) {
        all.iter().for_each(|n| self.word(*n as u32));
    }
    fn text(&mut self, s: &str) {
        self.word(s.len() as u32 + 1);
        self.0.extend(s.as_bytes());
        self.0.push(0);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }
    fn done(mut self) -> Vec<u8> {
        let code = u32::from_ne_bytes([self.0[4], self.0[5], self.0[6], self.0[7]]);
        let second = (self.0.len() as u32) << 16 | code;
        self.0[4..8].copy_from_slice(&second.to_ne_bytes());
        self.0
    }
}
/// The same as it is read.
struct Words<'a>(&'a [u8]);
impl Words<'_> {
    fn word(&mut self) -> Result<u32> {
        let (a, rest) = self.0.split_first_chunk().context("A short message")?;
        self.0 = rest;
        Ok(u32::from_ne_bytes(*a))
    }
    fn int(&mut self) -> Result<i32> {
        Ok(self.word()? as i32)
    }
    fn text(&mut self) -> Result<String> {
        let len = self.word()? as usize;
        let all = len.next_multiple_of(4);
        ensure!(all <= self.0.len(), "A short message");
        let text = &self.0[..len.saturating_sub(1)];
        self.0 = &self.0[all..];
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;

fn ask(mut socket: UnixStream) -> Result<Found> {
    socket.set_read_timeout(Some(PATIENCE))?;
    socket.set_write_timeout(Some(PATIENCE))?;
    let mut next = REGISTRY;
    let mut fresh = || {
        next += 1;
        next
    };
    // The registry, and a mark behind everything it says at once.
    let mut m = Message::new(DISPLAY, 1);
    m.word(REGISTRY);
    socket.write_all(&m.done())?;
    let mark = fresh();
    sync(&mut socket, mark)?;
    let mut globals: Vec<(u32, String, u32)> = vec![];
    listen(&mut socket, mark, |object, code, w| {
        if (object, code) == (REGISTRY, 0) {
            globals.push((w.word()?, w.text()?, w.word()?));
        }
        Ok(())
    })?;
    let mut bind = |socket: &mut UnixStream, (name, kind, version): (u32, &str, u32)| {
        let id = fresh();
        let mut m = Message::new(REGISTRY, 0);
        m.word(name);
        m.text(kind);
        m.word(version);
        m.word(id);
        socket.write_all(&m.done()).map(|_| id)
    };
    let mut outputs: Vec<Output> = vec![];
    let mut owner: HashMap<u32, (usize, bool)> = HashMap::new();
    let mut ids = vec![];
    for (name, kind, version) in &globals {
        if kind == "wl_output" {
            let id = bind(&mut socket, (*name, kind, (*version).min(4)))?;
            owner.insert(id, (outputs.len(), false));
            ids.push(id);
            outputs.push(Output {
                whole: 1,
                ..Output::default()
            });
        }
    }
    let logical = globals.iter().find(|g| g.1 == "zxdg_output_manager_v1");
    let manager = match logical {
        Some((name, kind, version)) => Some(bind(&mut socket, (*name, kind, (*version).min(3)))?),
        None => None,
    };
    // Ids go up by one each time.
    let mut last = ids.last().copied().max(manager).unwrap_or(mark);
    for (k, output) in ids.iter().enumerate() {
        let Some(manager) = manager else { break };
        last += 1;
        let mut m = Message::new(manager, 1);
        m.word(last);
        m.word(*output);
        socket.write_all(&m.done())?;
        owner.insert(last, (k, true));
    }
    let mark = last + 1;
    sync(&mut socket, mark)?;
    listen(&mut socket, mark, |object, code, w| {
        let Some(&(k, logical)) = owner.get(&object) else {
            return Ok(());
        };
        let o = &mut outputs[k];
        match (logical, code) {
            (true, 0) => o.at = (w.int()?, w.int()?),
            (true, 1) => o.points = (w.int()?, w.int()?),
            (false, 0) => {
                let at = (w.int()?, w.int()?);
                let _millimetres = (w.word()?, w.word()?);
                let _subpixels = w.word()?;
                let (_make, model) = (w.text()?, w.text()?);
                o.turned = w.word()? % 2 == 1;
                if o.points == (0, 0) {
                    o.at = at;
                }
                if o.name.is_empty() {
                    o.name = model;
                }
            }
            // Only the mode that is on.
            (false, 1) if w.word()? & 1 != 0 => o.pixels = (w.int()?, w.int()?),
            (false, 3) => o.whole = w.int()?,
            (false, 4) => o.name = w.text()?,
            _ => {}
        }
        Ok(())
    })?;
    for o in &mut outputs {
        if o.turned {
            o.pixels = (o.pixels.1, o.pixels.0);
        }
        if o.points.0 <= 0 {
            let s = o.whole.max(1);
            o.points = (o.pixels.0 / s, o.pixels.1 / s);
        }
    }
    let globals = globals.into_iter().map(|g| g.1).collect();
    Ok(Found { globals, outputs })
}
fn sync(socket: &mut UnixStream, id: u32) -> Result<()> {
    let mut m = Message::new(DISPLAY, 0);
    m.word(id);
    Ok(socket.write_all(&m.done())?)
}
/// Hear everything up to the mark.
fn listen(
    socket: &mut UnixStream,
    mark: u32,
    mut each: impl FnMut(u32, u16, &mut Words<'_>) -> Result<()>,
) -> Result<()> {
    loop {
        let mut head = [0; 8];
        socket.read_exact(&mut head)?;
        let mut words = Words(&head);
        let (object, second) = (words.word()?, words.word()?);
        let (len, code) = ((second >> 16) as usize, second as u16);
        ensure!((8..=LARGEST).contains(&len), "A message of {len} bytes", len);
        let mut body = vec![0; len - 8];
        socket.read_exact(&mut body)?;
        let mut words = Words(&body);
        match (object, code) {
            (DISPLAY, 0) => {
                let _which = (words.word()?, words.word()?);
                bail!("The compositor refused: {words}", words = words.text()?);
            }
            (DISPLAY, _) => {}
            (o, 0) if o == mark => return Ok(()),
            _ => each(object, code, &mut words)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays the part of a compositor with these displays.
    fn compositor(kinds: &[&str], displays: &[Output]) -> Result<UnixStream> {
        let (ours, mut theirs) = UnixStream::pair()?;
        let kinds: Vec<String> = kinds.iter().map(|k| k.to_string()).collect();
        let displays = displays.to_vec();
        std::thread::spawn(move || -> Result<()> {
            // What each id was made for: an output, or the manager.
            let (mut outputs, mut manager) = (HashMap::new(), 0);
            loop {
                let mut head = [0; 8];
                theirs.read_exact(&mut head)?;
                let mut w = Words(&head);
                let (object, second) = (w.word()?, w.word()?);
                let mut body = vec![0; (second >> 16) as usize - 8];
                theirs.read_exact(&mut body)?;
                let mut w = Words(&body);
                let mut say = |object, code, fill: &dyn Fn(&mut Message)| {
                    let mut m = Message::new(object, code);
                    fill(&mut m);
                    theirs.write_all(&m.done())
                };
                match (object, second as u16) {
                    (DISPLAY, 0) => {
                        let id = w.word()?;
                        say(id, 0, &|m| m.word(1))?;
                        say(DISPLAY, 1, &|m| m.word(id))?;
                    }
                    (DISPLAY, 1) => {
                        for (k, kind) in kinds.iter().enumerate() {
                            say(w.word().unwrap_or(REGISTRY), 0, &|m| {
                                m.word(k as u32 + 40);
                                m.text(kind);
                                m.word(4);
                            })?;
                        }
                    }
                    (REGISTRY, 0) => {
                        let (_, kind, _, id) = (w.word()?, w.text()?, w.word()?, w.word()?);
                        if kind != "wl_output" {
                            manager = id;
                            continue;
                        }
                        let d = displays[outputs.len()].clone();
                        outputs.insert(id, outputs.len());
                        say(id, 0, &|m| {
                            m.words(&[0, 0, 600, 340, 0]);
                            m.text("Maker");
                            m.text("Model");
                            m.word(u32::from(d.turned));
                        })?;
                        // One that it could show, and the one that it shows.
                        for (on, (a, b)) in [(0, (640, 480)), (1, d.pixels)] {
                            say(id, 1, &|m| m.words(&[on, a, b, 60000]))?;
                        }
                        say(id, 3, &|m| m.word(d.whole as u32))?;
                        say(id, 4, &|m| m.text(&d.name))?;
                    }
                    (o, 1) if o == manager => {
                        let (id, output) = (w.word()?, w.word()?);
                        let d = displays[outputs[&output]].clone();
                        say(id, 0, &|m| m.words(&[d.at.0, d.at.1]))?;
                        say(id, 1, &|m| m.words(&[d.points.0, d.points.1]))?;
                    }
                    _ => {}
                }
            }
        });
        Ok(ours)
    }
    fn display(name: &str, at: i32, points: (i32, i32), pixels: (i32, i32), whole: i32) -> Output {
        Output {
            name: name.into(),
            at: (at, 0),
            points,
            pixels,
            whole,
            turned: false,
        }
    }

    #[test]
    fn protocols_and_displays_are_read_from_the_wire() -> Result<()> {
        let mut third = display("C", 4096, (1080, 1920), (1920, 1080), 1);
        third.turned = true;
        let all = [
            display("A", 0, (1536, 864), (1920, 1080), 2),
            display("B", 1536, (2560, 1440), (3840, 2160), 2),
            third,
        ];
        let kinds = [
            "wl_compositor",
            "wl_output",
            "wp_viewporter",
            "wl_output",
            "wl_output",
            "wp_fractional_scale_manager_v1",
            "zxdg_output_manager_v1",
        ];
        let found = ask(compositor(&kinds, &all)?)?;
        assert_eq!(found.globals, kinds);
        assert!(found.fractions() && !found.draws_titles() && !found.holds_pointer());
        let seen: Vec<_> = found
            .outputs
            .iter()
            .map(|o| (&*o.name, o.scale()))
            .collect();
        assert_eq!(seen, [("A", 1.25), ("B", 1.5), ("C", 1.)]);
        assert_eq!(found.outputs[1].at, (1536, 0));
        assert_eq!(found.outputs[2].pixels, (1080, 1920));
        // Without the sizes in points, the whole scale is all there is.
        let plain = ask(compositor(&["wl_output"], &all[1..2])?)?;
        assert_eq!(plain.outputs[0].scale(), 2.);
        assert_eq!(plain.outputs[0].points, (1920, 1080));
        Ok(())
    }

    #[test]
    fn a_compositor_that_talks_nonsense_or_not_at_all_is_an_error() -> Result<()> {
        let (ours, mut theirs) = UnixStream::pair()?;
        theirs.write_all(&[1; 64])?;
        assert!(ask(ours).is_err());
        let (ours, theirs) = UnixStream::pair()?;
        drop(theirs);
        assert!(ask(ours).is_err());
        let (ours, mut theirs) = UnixStream::pair()?;
        let mut m = Message::new(DISPLAY, 0);
        m.words(&[REGISTRY as i32, 3]);
        m.text("no more room");
        theirs.write_all(&m.done())?;
        let e = ask(ours).unwrap_err();
        assert!(format!("{e}").contains("no more room"));
        Ok(())
    }

    #[test]
    fn the_socket_is_found_as_other_programs_find_it() {
        let at = |a, b| socket(a, b).map(|p| p.display().to_string());
        assert_eq!(at(Some("way-3"), Some("/run/me")).unwrap(), "/run/me/way-3");
        assert_eq!(at(None, Some("/run/me")).unwrap(), "/run/me/wayland-0");
        assert_eq!(at(Some("/else/where"), None).unwrap(), "/else/where");
        assert_eq!(at(Some("way-3"), None), None);
    }
}
