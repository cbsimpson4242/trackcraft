// SPDX-License-Identifier: GPL-3.0-or-later
//! What plug-ins offer besides their sound, on the pages about them: ports,
//! programs, menus and messages. And what they are told about the place where
//! they are.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner},
        plugins::{
            live::{self, Instance, Job, Status},
            long,
            offers::{Channel, Curve, Deed, Item, Mark, Programs, Tell, Track, What},
            Plugin,
        },
    },
    bridge::Tool,
    session::hosted::Seat,
    studio::{
        hosted::{address, own_id},
        lists::Scope,
        palette::{Entry, Pick},
    },
};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering::Relaxed, Arc},
};

const SILENT: &str = "This plug-in does not run now";
/// How bad something that a plug-in says has to be for the status line.
const LOUD: i32 = 2;

/// What the lists and pages about plug-ins hold on to.
#[derive(Default)]
pub(super) struct Guests {
    /// The menu that is open or was last: whose, for which parameter, and what
    /// is in it.
    menu: Option<(u64, Option<u32>, Vec<Item>)>,
    /// Which list of programs is on show.
    part: usize,
    /// Its presets are to be listed once they are known.
    pub(super) listing: Option<u64>,
    /// The layouts that instances were last told to use.
    layouts: HashMap<u64, u32>,
    /// The last exclusive message that was sent by hand.
    sent: Option<usize>,
}

/// One of the program's own entries, ahead of those of the plug-in.
fn own(deed: Deed) -> Item {
    Item {
        text: deed.name().into(),
        on: true,
        checked: false,
        depth: 0,
        what: What::Entry(deed as u32),
    }
}
/// The bytes of a message in hexadecimal, with or without its first and last.
pub(super) fn message_of(text: &str) -> Result<Vec<u8>> {
    let digits: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ',')
        .collect();
    let hex = digits.is_ascii() && digits.chars().all(|c| c.is_ascii_hexdigit());
    ensure!(
        hex && digits.len().is_multiple_of(2) && !digits.is_empty(),
        "Type pairs of the digits 0 to 9 and A to F, like F0 7E 7F 06 01 F7"
    );
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16);
    let mut out = (0..digits.len())
        .step_by(2)
        .map(byte)
        .collect::<Result<Vec<u8>, _>>()?;
    if out[0] != 0xf0 {
        out.insert(0, 0xf0);
    }
    if out.last() != Some(&0xf7) {
        out.push(0xf7);
    }
    let inside = &out[1..out.len() - 1];
    ensure!(
        inside.iter().all(|b| *b < 0x80),
        "Only the first and the last byte of a message can be above 7F"
    );
    ensure!(!inside.is_empty(), "There is nothing in this message");
    ensure!(
        out.len() <= long::LONGEST,
        "A message can have {} bytes at most",
        long::LONGEST
    );
    Ok(out)
}
/// What a key of this track is called by the plug-in that plays it.
pub fn key_called(t: &session::Track, key: u8) -> Option<String> {
    let i = live::find(t.lane.instrument()?.uid())?;
    i.offered(|o| o.key(0, key).map(String::from))
}
fn running(uid: u64) -> Option<Arc<Instance>> {
    live::find(uid).filter(|i| i.status() == Status::Running)
}
fn ports(all: &[crate::audio::plugins::offers::Port]) -> String {
    match all {
        [] => "None".into(),
        [p] => format!("{}, {} channels", p.name, p.channels),
        all => format!(
            "{}, {} in use",
            all.len(),
            all.iter().filter(|p| p.on).count()
        ),
    }
}

impl Studio {
    // -------------------------------------------------------------- the pages

    pub(super) fn guest_tools(&self, page: usize, p: &Plugin, out: &mut Vec<Tool>) {
        let i = running(p.uid());
        let o = i.as_ref().map(|i| i.offers()).unwrap_or_default();
        let known = i.is_some();
        let or = |text: String| if known { text } else { "—".into() };
        let counted = |n: usize, what: &str| match n {
            0 => "None".into(),
            n => arrange::count(n, what),
        };
        match page {
            4 => {
                let layout = o.layouts.iter().find(|l| Some(l.id) == o.layout);
                let layout = match (o.layouts.len(), layout) {
                    (0, _) => "No choice".into(),
                    (n, Some(l)) => format!("{}, one of {n}", l.name),
                    (n, None) => format!("One of {n}"),
                };
                let voices = o
                    .voices
                    .map_or("Not told".into(), |v| match v.most > v.now {
                        true => format!("{} of {}", v.now, v.most),
                        false => v.now.to_string(),
                    });
                let tail = i.as_ref().map_or(p.has().tail, |i| i.has().tail);
                let tail = match tail {
                    u32::MAX => "Without end".into(),
                    t => format!("{:.1} s", t as f64 / RATE as f64),
                };
                out.extend([
                    tool("Ports", "Channels", or(layout), p.layout.is_some()),
                    tool("Ports", "Inputs", or(ports(&o.inputs)), false),
                    tool("Ports", "Outputs", or(ports(&o.outputs)), false),
                    tool(
                        "Ports",
                        "Numbers",
                        or(if o.doubles { "64 bits" } else { "32 bits" }.into()),
                        false,
                    ),
                    tool(
                        "Playing",
                        "Kinds of notes",
                        or(match o.speaks.is_empty() {
                            true => "None".into(),
                            false => o.speaks.join(", "),
                        }),
                        false,
                    ),
                    tool(
                        "Playing",
                        "Key names",
                        or(counted(o.keys.len(), "key")),
                        false,
                    ),
                    tool("Playing", "Voices", or(voices), false),
                    tool("Playing", "Rings on for", or(tail), false),
                    tool(
                        "Playing",
                        "Remote pages",
                        or(counted(o.pages.len(), "page")),
                        false,
                    ),
                ]);
            }
            5 => {
                let part = self.guest_part(&o.programs);
                let program = part.map_or("None".into(), |p| {
                    let now = p.now.and_then(|n| p.names.get(n));
                    now.cloned().unwrap_or("Not told".into())
                });
                let presets = self.hosted.presets.get(&p.uid()).map(Vec::len);
                out.extend([
                    tool(
                        "Programs",
                        "Part",
                        or(part.map_or("None".into(), |p| match p.part.is_empty() {
                            true => p.name.clone(),
                            false => p.part.clone(),
                        })),
                        false,
                    ),
                    tool("Programs", "Program", or(program), false),
                    tool(
                        "Programs",
                        "All programs",
                        or(part.map_or("None".into(), |p| p.names.len().to_string())),
                        false,
                    ),
                    tool(
                        "Programs",
                        "All presets",
                        presets.map_or("Look".into(), |n| n.to_string()),
                        false,
                    ),
                    tool(
                        "Menus",
                        "Plug-in menu",
                        or(if o.menu { "Open" } else { "None" }.into()),
                        false,
                    ),
                    tool("Menus", "Parameter menu", "Of the last touched", false),
                ]);
            }
            _ => {
                let said = i.as_ref().map(|i| i.sayings()).unwrap_or_default();
                let (all, lost) = i
                    .as_ref()
                    .map_or((0, 0), |i| (i.longs.load(Relaxed), i.dropped.load(Relaxed)));
                out.extend([
                    tool(
                        "Messages",
                        "Last said",
                        said.last().map_or("Nothing yet".into(), |s| s.1.clone()),
                        said.last().is_some_and(|s| s.0 >= LOUD),
                    ),
                    tool("Messages", "All said", said.len(), false),
                    tool("Exclusive", "Received", or(all.to_string()), false),
                    tool("Exclusive", "Lost", or(lost.to_string()), lost > 0),
                    tool(
                        "Exclusive",
                        "Send",
                        or(match (o.takes, self.hosted.guests.sent) {
                            (false, _) => "It takes none".into(),
                            (_, Some(n)) => format!("{n} bytes sent"),
                            _ => "Type".into(),
                        }),
                        false,
                    ),
                ]);
            }
        }
    }
    pub(super) fn guest_tool(
        &mut self,
        page: usize,
        seat: Seat,
        p: &Plugin,
        k: usize,
        d: i32,
    ) -> Result<()> {
        let (uid, name) = (p.uid(), p.name());
        let i = running(uid).context(SILENT)?;
        let o = i.offers();
        let listed = |what: &str, all: Vec<String>| match all.is_empty() {
            true => format!("{name} has no {what}"),
            false => format!("{name}   •   {}", all.join(", ")),
        };
        let ports = |all: &[crate::audio::plugins::offers::Port]| {
            let port = |p: &crate::audio::plugins::offers::Port| {
                let rest = if p.on { "" } else { ", not in use" };
                format!("{} ({}{rest})", p.name, p.channels)
            };
            all.iter().map(port).collect()
        };
        match (page, k) {
            (4, 2) => {
                ensure!(!o.layouts.is_empty(), "{name} has one set of channels only");
                let now = p.layout.or(o.layout);
                let at = o.layouts.iter().position(|l| Some(l.id) == now);
                let n = o.layouts.len();
                let step = || {
                    let from = at.map_or(-d.min(0), |at| at as i32);
                    Ok((from + d).rem_euclid(n as i32) as usize)
                };
                let row = |i: usize| choices::Row::new(&o.layouts[i].name).id(i as u64);
                let to = &o.layouts[choices::choose(at, n, row, step)?];
                let id = to.id;
                self.plugin_change(seat, "Channels", |p| {
                    p.layout = Some(id);
                    Ok(())
                })?;
                self.guest_layout(&i, Some(id));
                self.status = format!("{name}   •   {}", to.name);
            }
            (4, 3) => self.status = listed("inputs", ports(&o.inputs)),
            (4, 4) => self.status = listed("outputs", ports(&o.outputs)),
            (4, 5) => {
                self.status = match o.doubles {
                    true => format!("{name} works with 64 bits only, and is given those"),
                    false => format!("{name} works with 32 bits, as the mix does"),
                };
            }
            (4, 6) => self.status = listed("notes that it understands", o.speaks),
            (4, 7) => {
                let some = o.keys.iter().take(12).map(|k| k.name.clone());
                self.status = listed("names for keys", some.collect());
            }
            (4, 8) => {
                self.status = o.voices.map_or(format!("{name} does not tell"), |v| {
                    let same = if v.overlap { "can" } else { "cannot" };
                    format!(
                        "{} voices now, {} at most. One key {same} sound twice",
                        v.now, v.most
                    )
                });
            }
            (4, 9) => {
                self.status = format!(
                    "{name} rings on for so long behind its input. Longest tail on its first \
                     page limits what an export takes of it"
                );
            }
            (4, _) => {
                let pages = o.pages.iter().map(|p| p.name.clone());
                self.status = listed("pages of remote controls of its own", pages.collect());
            }
            (5, 2) => {
                ensure!(!o.programs.is_empty(), "{name} has no lists of programs");
                let n = o.programs.len();
                let at = self.hosted.guests.part.min(n - 1);
                let row = |i: usize| choices::Row::new(&o.programs[i].name).id(i as u64);
                self.hosted.guests.part = choices::pick(at, d, n, row)?;
            }
            (5, 3) => {
                let part = self.guest_part(&o.programs);
                let part = part.filter(|p| !p.names.is_empty());
                let part = part.context("This plug-in has no programs")?;
                let n = part.names.len();
                let step = || {
                    Ok(match part.now {
                        Some(at) => (at as i32 + d).rem_euclid(n as i32) as usize,
                        None if d > 0 => 0,
                        None => n - 1,
                    })
                };
                let now = part.now.map(|at| at as usize);
                let row = |i: usize| choices::Row::new(&part.names[i]).id(i as u64);
                let to = choices::choose(now, n, row, step)?;
                self.guest_program(&i, part, to)?;
            }
            (5, 4) => self.guest_programs()?,
            (5, 5) => self.guest_presets()?,
            (5, 6) => self.guest_menu(None)?,
            (5, _) => self.touched_menu()?,
            (_, 2) => {
                let last = i.sayings().pop();
                self.status = last.map_or(format!("{name} has said nothing"), |s| {
                    format!("{name}: {}", s.1)
                });
            }
            (_, 3) => {
                ensure!(!i.sayings().is_empty(), "{name} has said nothing");
                self.show_list(Scope::PluginWords)?;
            }
            (_, 4) => {
                let all = i.exclusive();
                self.status = match all.last() {
                    None => format!("{name} has sent none since the last look"),
                    Some(m) => {
                        let some = m.iter().take(24).map(|b| format!("{b:02X}"));
                        let some: Vec<_> = some.collect();
                        let more = if m.len() > 24 { " …" } else { "" };
                        format!("The last of {}: {}{more}", all.len(), some.join(" "))
                    }
                };
            }
            (_, 5) => {
                self.status = format!(
                    "Messages above {} bytes, or more of them than fit a block, are left out",
                    long::LONGEST
                );
            }
            _ => self.guest_message()?,
        }
        Ok(())
    }
    fn guest_part<'a>(&self, all: &'a [Programs]) -> Option<&'a Programs> {
        all.get(self.hosted.guests.part.min(all.len().checked_sub(1)?))
    }
    fn shown_guest(&self) -> Result<Arc<Instance>> {
        let (_, _, p) = self
            .hosted_seat()
            .context("Add a plug-in to this channel first")?;
        running(p.uid()).context(SILENT)
    }
    /// Why the lists and menus of the plug-in on show cannot be opened.
    pub(super) fn guest_refusal(&self) -> Option<&'static str> {
        self.hosted_refusal()
            .or_else(|| self.shown_guest().is_err().then_some(SILENT))
    }

    // --------------------------------------------------- programs and presets

    fn guest_program(&mut self, i: &Arc<Instance>, part: &Programs, to: usize) -> Result<()> {
        let name = part.names.get(to).context("This program is gone")?;
        self.hosted_begin();
        i.order(Job::Tell(Tell::Program(part.list, to)));
        self.hosted_touch(i.uid());
        self.status = format!("{} of {}   •   {name}", to + 1, part.names.len());
        Ok(())
    }
    pub(super) fn guest_programs(&mut self) -> Result<()> {
        let i = self.shown_guest()?;
        let any = i.offered(|o| o.programs.iter().any(|p| !p.names.is_empty()));
        ensure!(any, "{} has no lists of programs", i.label);
        self.show_list(Scope::PluginPrograms)
    }
    /// List what presets there are. The plug-in is asked for them the first
    /// time, without its editor.
    pub(super) fn guest_presets(&mut self) -> Result<()> {
        let i = self.shown_guest()?;
        let uid = i.uid();
        if self.hosted.presets.contains_key(&uid) {
            return self.guest_presets_listed(uid);
        }
        self.hosted.guests.listing = Some(uid);
        self.plugin_preset_now(1)
    }
    pub(super) fn guest_presets_listed(&mut self, uid: u64) -> Result<()> {
        let all = self.hosted.presets.get(&uid);
        ensure!(
            all.is_some_and(|l| !l.is_empty()),
            "This plug-in offers no presets"
        );
        self.show_list(Scope::PluginPresets)
    }

    // ----------------------------------------------------------------- menus

    /// The menu of the plug-in on show, or of one of its parameters. It opens
    /// once the plug-in has told what is in it.
    pub(super) fn guest_menu(&mut self, param: Option<u32>) -> Result<()> {
        let i = self.shown_guest()?;
        ensure!(
            param.is_some() || i.offered(|o| o.menu),
            "{} has no menu of its own",
            i.label
        );
        i.order(Job::Menu(param));
        Ok(())
    }
    /// The menu of the parameter with the focus, or else of the one that was
    /// touched last.
    pub(super) fn touched_menu(&mut self) -> Result<()> {
        let on = match self.hosted_open() && self.hosted.page == 1 {
            true => self.panel.focus.filter(|k| *k > 3),
            false => None,
        };
        let on = on.and_then(|k| self.hosted_param(k));
        let on = on.or_else(|| self.hosted_touched());
        let (owner, param) = on.context("Turn a knob of a plug-in first")?;
        let found = self
            .now
            .session
            .seats()
            .into_iter()
            .find_map(|(seat, _, p)| {
                let id = own_id(seat, &param).filter(|_| seat.owner == owner.host())?;
                Some((p.uid(), id))
            });
        let (uid, id) = found.context("This plug-in is gone")?;
        running(uid).context(SILENT)?.order(Job::Menu(Some(id)));
        Ok(())
    }
    /// A menu has come. What the program can do for a parameter is above it.
    pub(super) fn guest_menu_came(
        &mut self,
        uid: u64,
        param: Option<u32>,
        items: Vec<Item>,
    ) -> Result<()> {
        let all = match param {
            None => items,
            Some(_) => Deed::ALL.map(own).into_iter().chain(items).collect(),
        };
        ensure!(
            all.iter().any(|i| matches!(i.what, What::Entry(_))),
            "Its menu is empty"
        );
        self.hosted.guests.menu = Some((uid, param, all));
        self.show_list(Scope::PluginMenu)
    }
    fn guest_pick(&mut self, n: usize) -> Result<()> {
        const GONE: &str = "This is no longer available";
        let (uid, param, all) = self.hosted.guests.menu.clone().context(GONE)?;
        let What::Entry(id) = all.get(n).context(GONE)?.what else {
            anyhow::bail!("This is only the title of the entries below it");
        };
        if let Some(param) = param.filter(|_| n < Deed::ALL.len()) {
            return self.guest_deed(uid, param, Deed::ALL[n]);
        }
        let i = running(uid).context(SILENT)?;
        self.hosted_begin();
        i.order(Job::Tell(Tell::Pick(param, id)));
        self.hosted_touch(uid);
        self.status = format!("{}   •   {}", i.label, all[n].text);
        Ok(())
    }
    /// Something that the program does for a parameter, asked for in its own
    /// menu or in that of the plug-in.
    pub(super) fn guest_deed(&mut self, uid: u64, id: u32, deed: Deed) -> Result<()> {
        let seat = self.now.session.seat_of(uid);
        let seat = seat.context("This plug-in is gone")?;
        let p = self
            .now
            .session
            .plugin(seat)
            .context("This plug-in is gone")?;
        let param = address(seat, p, id);
        let info = auto::info(&self.now.session, seat.owner, &param);
        let info = info.context("This parameter is gone")?;
        match deed {
            Deed::ShowCurve => self.automate(seat.owner, param),
            Deed::ClearCurve => {
                let curve = auto::points(&self.now.session, seat.owner, &param);
                ensure!(
                    curve.is_some_and(|c| !c.is_empty()),
                    "{} has no curve",
                    info.label()
                );
                self.saying = Some(format!("Clear {}", info.name));
                let done = self.change(|s, _, _| auto::store(s, seat.owner, &param, vec![]));
                self.saying = None;
                done?;
                self.status = format!("The curve of {} is gone   •   Ctrl+Z to undo", info.label());
                Ok(())
            }
            Deed::Reset => {
                let x = p.params().iter().find(|x| x.id == id);
                let base = x.context("This parameter is gone")?.base;
                self.param_moved(seat.owner, param, info.scale.norm(base))
            }
            Deed::Learn => self.learn(seat.owner, param, 1),
            Deed::ShowLane => self.strand_show(seat.owner, param),
        }
    }
    /// Another page of its remote controls suits what is done in the plug-in.
    pub(super) fn guest_page(&mut self, seat: Seat, uid: u64, page: u32) {
        let Some(at) =
            live::find(uid).and_then(|i| i.offered(|o| o.pages.iter().position(|p| p.id == page)))
        else {
            return;
        };
        if seat.owner == Owner::Track(self.now.track) {
            self.remote_follow(uid, at);
        }
    }

    // ------------------------------------------------------- lists for all this

    pub(super) fn guest_entries(&self, scope: Scope, why: Option<&'static str>) -> Vec<Entry> {
        let entry = |n: usize, name: String, category: String, about: String| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why,
            pick: Pick::Listed(scope, n),
        };
        let shown = self.hosted_seat().map(|x| x.2.uid()).unwrap_or(0);
        let i = live::find(shown);
        match scope {
            Scope::PluginMenu => {
                let Some((uid, _, all)) = &self.hosted.guests.menu else {
                    return vec![];
                };
                let label = live::find(*uid).map_or(String::new(), |i| i.label.clone());
                let mut path: Vec<&str> = vec![];
                let mut out = vec![];
                for (n, x) in all.iter().enumerate() {
                    path.truncate(x.depth as usize);
                    match x.what {
                        What::Entry(_) => {
                            let own = n < Deed::ALL.len() && x.text == Deed::ALL[n].name();
                            let mut e = entry(
                                n,
                                x.text.clone(),
                                if own { "Program".into() } else { label.clone() },
                                match path.is_empty() {
                                    true => String::new(),
                                    false => format!("In {}", path.join(" / ")),
                                },
                            );
                            if x.checked {
                                e.about = format!("On   •   {}", e.about);
                                e.about.truncate(e.about.trim_end_matches([' ', '•']).len());
                            }
                            e.why = e.why.or((!x.on).then_some("It is not available now"));
                            out.push(e);
                        }
                        What::Menu | What::Title => path.push(&x.text),
                        What::Line => {}
                    }
                }
                out
            }
            Scope::PluginPrograms => {
                let all = i.map(|i| i.offers().programs).unwrap_or_default();
                let mut out = vec![];
                for p in all {
                    let of = if p.part.is_empty() { &p.name } else { &p.part };
                    for (n, name) in p.names.iter().enumerate() {
                        let now = if p.now == Some(n) { "It is on now" } else { "" };
                        out.push(entry(out.len(), name.clone(), of.clone(), now.into()));
                    }
                }
                out
            }
            Scope::PluginPresets => {
                let all = self.hosted.presets.get(&shown);
                let now = self.hosted.chosen.get(&shown);
                let line = |(n, p): (usize, &crate::audio::plugins::presets::Preset)| {
                    let on = if now == Some(&n) {
                        "It was loaded last"
                    } else {
                        ""
                    };
                    entry(n, p.name.clone(), "Preset".into(), on.into())
                };
                all.into_iter().flatten().enumerate().map(line).collect()
            }
            _ => {
                let all = i.map(|i| i.sayings()).unwrap_or_default();
                let line = |(n, (how, text)): (usize, (i32, String))| {
                    let how = match how {
                        ..=0 => "Detail",
                        1 => "Note",
                        2 => "Warning",
                        _ => "Error",
                    };
                    entry(n, text, how.into(), String::new())
                };
                // The last one is the one to read.
                all.into_iter().rev().enumerate().map(line).collect()
            }
        }
    }
    pub(super) fn guest_entry_run(&mut self, scope: Scope, n: usize, name: &str) -> Result<()> {
        const GONE: &str = "This is no longer available";
        match scope {
            Scope::PluginMenu => self.guest_pick(n),
            Scope::PluginPrograms => {
                let i = self.shown_guest()?;
                let mut left = n;
                for p in i.offers().programs {
                    if left < p.names.len() {
                        ensure!(p.names[left] == name, GONE);
                        return self.guest_program(&i, &p, left);
                    }
                    left -= p.names.len();
                }
                anyhow::bail!(GONE)
            }
            Scope::PluginPresets => {
                let uid = self.hosted_seat().context(GONE)?.2.uid();
                let list = self.hosted.presets.get(&uid).context(GONE)?;
                let preset = list
                    .get(n)
                    .filter(|p| p.name == name)
                    .context(GONE)?
                    .clone();
                let count = list.len();
                self.hosted.chosen.insert(uid, n);
                self.status = format!("{} of {count}   •   {name}", n + 1);
                self.plugin_preset_load(uid, preset)
            }
            _ => {
                self.status = name.into();
                Ok(())
            }
        }
    }

    // -------------------------------------------------------------- messages

    /// Type a message for the plug-in on show.
    pub(super) fn guest_message(&mut self) -> Result<()> {
        let i = self.shown_guest()?;
        ensure!(
            i.offered(|o| o.takes),
            "{} takes no exclusive messages",
            i.label
        );
        self.message_open()
    }
    pub(super) fn guest_send(&mut self, uid: u64, text: &str) -> Result<()> {
        let message = message_of(text)?;
        let i = running(uid).context(SILENT)?;
        self.hosted.guests.sent = Some(message.len());
        self.status = format!("{} bytes sent to {}", message.len(), i.label);
        self.hosted_begin();
        i.order(Job::Exclusive(message));
        self.hosted_touch(uid);
        Ok(())
    }
    pub(super) fn guest_message_goal(&self) -> Option<u64> {
        self.shown_guest().ok().map(|i| i.uid())
    }
    /// Exclusive messages of the ports that play notes go to the instrument of
    /// the selected track, as the notes do.
    pub(super) fn guest_played(&mut self, all: Vec<Vec<u8>>) {
        let track = self.now.session.tracks.get(self.now.track);
        let uid = track.and_then(|t| Some(t.lane.instrument()?.uid()));
        let i = uid.and_then(running).filter(|i| i.offered(|o| o.takes));
        let Some(i) = i.filter(|_| !all.is_empty()) else {
            return;
        };
        self.hosted_begin();
        for m in all {
            i.order(Job::Exclusive(m));
        }
        self.hosted_touch(i.uid());
    }

    // -------------------------------------------------- what plug-ins are told

    /// The layout of the project, unless the instance has it already.
    pub(super) fn guest_layout(&mut self, i: &Arc<Instance>, want: Option<u32>) {
        let Some(want) = want else {
            // Back to the first one, if it ever had another.
            if self.hosted.guests.layouts.remove(&i.uid()).is_some() {
                if let Some(first) = i.offered(|o| o.layouts.first().map(|l| l.id)) {
                    i.order(Job::Tell(Tell::Layout(first)));
                }
            }
            return;
        };
        let (some, now) = i.offered(|o| (!o.layouts.is_empty(), o.layout));
        let told = self.hosted.guests.layouts.get(&i.uid()) == Some(&want);
        if !some || told {
            return;
        }
        self.hosted.guests.layouts.insert(i.uid(), want);
        if now != Some(want) {
            i.order(Job::Tell(Tell::Layout(want)));
        }
    }
    /// Every plug-in hears what is around it, if it wants to know: the track it
    /// is on, and what moves its parameters.
    pub(super) fn guests_introduce(&mut self) {
        let mut layouts = vec![];
        let s = &self.now.session;
        for (seat, _, p) in s.seats() {
            let Some(i) = running(p.uid()) else { continue };
            let (marks, track) = i.offered(|o| (o.marks, o.track));
            if marks || track {
                let track = self.guest_track(seat.owner);
                let marks = match marks {
                    true => self.guest_marks(seat, p, track.color.unwrap_or([128; 3])),
                    false => vec![],
                };
                i.introduce(track, marks);
            }
            layouts.push((i, p.layout));
        }
        for (i, want) in layouts {
            self.guest_layout(&i, want);
        }
    }
    fn guest_track(&self, owner: Owner) -> Track {
        let s = &self.now.session;
        let bytes = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        match owner.host() {
            Owner::Track(i) | Owner::Clip(i, _) => {
                let l = s.tracks.get(i).map(|t| &t.lane);
                Track {
                    name: l.map_or(String::new(), |l| l.name.clone()),
                    color: l.map(|l| bytes(crate::workspace::tint(l.look.color, i))),
                    kind: Channel::Track,
                }
            }
            Owner::Bus(id) => {
                let bus = s.routing.bus(id);
                let sent = |sends: &[audio::routing::Send]| sends.iter().any(|x| x.bus == id);
                let returns = s
                    .tracks
                    .iter()
                    .any(|t| t.lane.lanes().iter().any(|l| sent(&l.routing.sends)));
                Track {
                    name: bus.map_or(String::new(), |b| b.name.clone()),
                    color: None,
                    kind: match () {
                        _ if id == s.routing.main => Channel::Master,
                        _ if returns => Channel::Return,
                        _ => Channel::Bus,
                    },
                }
            }
            Owner::Slot(..) => Track {
                name: String::new(),
                color: None,
                kind: Channel::Track,
            },
        }
    }
    fn guest_marks(&self, seat: Seat, p: &Plugin, color: [u8; 3]) -> Vec<Mark> {
        let s = &self.now.session;
        let mut out: Vec<Mark> = vec![];
        let playing = self.play.is_some();
        for c in auto::curves(s, seat.owner).iter() {
            let Some(id) = own_id(seat, &c.param).filter(|_| !c.points.is_empty()) else {
                continue;
            };
            let hand = self.hand_on(seat.owner, &c.param).is_some();
            let held = s.shelf(seat.owner).held.contains(&c.param);
            let curve = match (hand, held, playing) {
                (true, ..) => Curve::Recording,
                (_, true, _) => Curve::Overriding,
                // One that is switched off is there, but it moves nothing.
                (.., true) if s.reads(seat.owner, &c.param) => Curve::Playing,
                _ => Curve::Present,
            };
            out.push(Mark {
                id,
                curve,
                control: None,
                color,
            });
        }
        // What a pass writes has no curve before it has ended.
        for (uid, id) in &self.hosted.held {
            let writes = self.strand_writes(seat.owner);
            if *uid == p.uid() && writes && !out.iter().any(|m| m.id == *id) {
                out.push(Mark {
                    id: *id,
                    curve: Curve::Recording,
                    control: None,
                    color,
                });
            }
        }
        for param in self.controlled(seat.owner) {
            let Some(id) = own_id(seat, &param) else {
                continue;
            };
            let control = Some(self.learned(seat.owner, &param).0);
            match out.iter_mut().find(|m| m.id == id) {
                Some(m) => m.control = control,
                None => out.push(Mark {
                    id,
                    curve: Curve::None,
                    control,
                    color,
                }),
            }
        }
        out.sort_by_key(|m| m.id);
        out
    }
}

#[cfg(test)]
#[path = "guests_tests.rs"]
mod tests;
