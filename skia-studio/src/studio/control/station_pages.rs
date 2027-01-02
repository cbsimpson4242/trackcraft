// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of controllers with scripts and the page of network control: their
//! tools, and what the monitor beside them says.
use super::{
    net::host,
    script::{lang, Value as Word},
    stations::{Feed, Looks, Station, Way},
    *,
};
use crate::bridge::Tool;
use entry::What;

/// The headings. The first one names the page.
pub const TITLE: &str = "Controllers";
pub const NETWORK: &str = "Network control";
const OWN: [&str; 2] = ["Settings of the script", "More settings"];
/// Settings in one card.
const CARD: usize = 6;
/// Lines that one step of the monitor goes.
const STEP: usize = 8;

/// What a line of the monitor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Wrong,
    In,
    Out,
    Said,
    Plain,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub mark: Mark,
    pub tag: String,
    pub text: String,
}
/// Everything beside the tools: a heading and lines, the latest at the end.
pub struct Panel {
    pub title: String,
    /// These stay at the top.
    pub fixed: Vec<Row>,
    pub rows: Vec<Row>,
}

/// Which lines are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    In,
    Out,
    Said,
}
impl Which {
    const ALL: [Self; 4] = [Self::All, Self::In, Self::Out, Self::Said];
    fn name(self) -> &'static str {
        match self {
            Self::All => "Everything",
            Self::In => "Incoming",
            Self::Out => "Outgoing",
            Self::Said => "Log only",
        }
    }
    fn has(self, w: Way) -> bool {
        match self {
            Self::All => true,
            Self::In => w == Way::In,
            Self::Out => w == Way::Out,
            Self::Said => w == Way::Said,
        }
    }
}
/// What is chosen on the two pages.
#[derive(Clone, Copy, Debug, Default)]
pub struct Chosen {
    pub at: usize,
    pub which: Which,
    /// Lines scrolled back from the latest.
    pub back: usize,
}

fn turned(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
fn yes(on: bool) -> &'static str {
    if on {
        "On"
    } else {
        "Off"
    }
}
fn rows(feed: &Feed, which: Which) -> Vec<Row> {
    let now = Instant::now();
    let lines = feed.lines.iter().filter(|l| which.has(l.way));
    lines
        .map(|l| {
            let ago = now.saturating_duration_since(l.at).as_secs_f32();
            let (mark, way) = match l.way {
                Way::In => (Mark::In, "in"),
                Way::Out => (Mark::Out, "out"),
                Way::Said => (Mark::Said, "log"),
            };
            let ago = match ago {
                a if a < 10. => format!("{a:.1} s"),
                a if a < 600. => format!("{a:.0} s"),
                _ => "long ago".into(),
            };
            Row {
                mark,
                tag: format!("{ago}  {way}"),
                text: l.text.clone(),
            }
        })
        .collect()
}

impl Studio {
    fn station(&self) -> Option<(usize, &Station)> {
        let all = &self.control.stations.list;
        let at = self.control.page.station.at.min(all.len().checked_sub(1)?);
        Some((at, &all[at]))
    }
    /// The settings of the script on show.
    fn station_settings(&self) -> &[lang::Setting] {
        let Some((_, x)) = self.station() else {
            return &[];
        };
        let entry = self.control.stations.library.find(&x.setup.script);
        let program = entry.and_then(|e| e.program.as_ref().ok());
        program.map_or(&[], |p| &p.settings)
    }
    pub(super) fn station_tools(&self, all: &mut Vec<Tool>) {
        let g = TITLE;
        let s = &self.control.stations;
        let chosen = self.station();
        let name = |id: &Option<String>| {
            let id = id.as_ref();
            id.map_or("None".into(), |id| self.port_name(id))
        };
        let count = chosen.map_or("None yet".into(), |(i, _)| {
            format!("{}/{}", i + 1, s.list.len())
        });
        all.push(tool(g, "Controller", count, chosen.is_some()));
        let state = chosen.map(|(_, x)| self.station_state(x));
        let runs = state == Some(stations::State::Runs);
        all.push(tool(g, "State", state.map_or("-", |s| s.name()), runs));
        let on = chosen.is_some_and(|(_, x)| x.setup.on);
        all.push(tool(g, "Use it", yes(on), on));
        all.push(tool(g, "Add", "New", false));
        all.push(tool(g, "Remove", "This one", false));
        let or = |t: Option<String>| t.unwrap_or_else(|| "-".into());
        let script = chosen.map(|(_, x)| match s.library.find(&x.setup.script) {
            Some(e) => e.name().to_string(),
            None => format!("{} is gone", x.setup.script),
        });
        all.push(tool("Script", "Script", or(script), false));
        all.push(tool("Script", "Edit a copy", "Copy", false));
        let broken = s.library.all.iter().filter(|e| e.program.is_err()).count();
        let text = match broken {
            0 => "All".into(),
            1 => "1 error".into(),
            n => format!("{n} errors"),
        };
        all.push(tool("Script", "Reload", text, false));
        let c = "Connection";
        let input = chosen.map(|(_, x)| name(&x.setup.input));
        all.push(tool(c, "Listens to", or(input), false));
        let output = chosen.map(|(_, x)| name(&x.setup.output));
        all.push(tool(c, "Speaks to", or(output), false));
        let looks = chosen.map(|(_, x)| x.setup.looks.name().to_string());
        all.push(tool(c, "Looks at", or(looks), false));
        let a = "Access";
        all.push(tool(a, "Match ports", yes(s.automatic), s.automatic));
        let far = chosen.map(|(_, x)| match x.setup.allowed.as_slice() {
            [] => "None".into(),
            [one] => one.clone(),
            all => format!("{} addresses", all.len()),
        });
        all.push(tool(a, "Addresses", or(far), false));
        self.feed_tools(all, "Monitor", chosen.map(|(_, x)| &x.feed));
        for (i, set) in self.station_settings().iter().enumerate() {
            let v = chosen.map_or(Word::None, |(at, _)| self.station_value(at, set));
            let (text, on) = match &v {
                Word::Bool(on) => (yes(*on).to_string(), *on),
                Word::Text(t) if t.is_empty() => ("-".into(), false),
                v => (v.show(), false),
            };
            all.push(tool(OWN[i / CARD], &set.label, text, on));
        }
    }
    fn feed_tools(&self, all: &mut Vec<Tool>, m: &'static str, feed: Option<&Feed>) {
        let p = self.control.page.station;
        all.push(tool(m, "Lines", p.which.name(), false));
        let held = feed.is_some_and(|f| f.held);
        all.push(tool(m, "Hold", yes(held), held));
        let back = match p.back {
            0 => "Latest".into(),
            n => format!("{n} back"),
        };
        all.push(tool(m, "Scroll", back, p.back > 0));
        all.push(tool(m, "Clear", "Remove", false));
    }
    /// The four tools of the monitor, from zero.
    fn feed_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let network = self.control.page.open == Some(pages::Kind::Network);
        let at = self.station().map(|s| s.0);
        let c = &mut self.control;
        let feed = match at {
            _ if network => &mut c.net.feed,
            Some(i) => &mut c.stations.list[i].feed,
            None => return Ok(()),
        };
        let p = &mut c.page.station;
        match k {
            0 => {
                p.which = choices::turn(&Which::ALL, &p.which, d, |w| w.name())?;
                p.back = 0;
            }
            1 => feed.held ^= true,
            2 => {
                let n = feed.lines.iter().filter(|l| p.which.has(l.way)).count();
                let back = p.back as i64 + d as i64 * STEP as i64;
                p.back = back.clamp(0, n.saturating_sub(1) as i64) as usize;
                // It would run away under whoever reads it.
                feed.held = p.back > 0;
            }
            _ => {
                feed.lines.clear();
                p.back = 0;
                if let Some(i) = at.filter(|_| !network) {
                    c.stations.list[i].faults.clear();
                }
            }
        }
        Ok(())
    }
    pub(super) fn station_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let n = self.control.stations.list.len();
        let at = self.station().map(|s| s.0);
        let chosen = at.context("Add a controller first");
        match k {
            1 => {
                let list = &self.control.stations.list;
                let all = &self.control.stations.library.all;
                let name = |i: usize| {
                    let key = &list[i].setup.script;
                    let found = all.iter().find(|e| e.key == *key);
                    let name = found.map_or(key.as_str(), |e| e.name());
                    format!("{} {name}", i + 1)
                };
                self.control.page.station.at = choices::pick(chosen?, d, n, name)?;
                self.control.page.station.back = 0;
                self.station_told();
            }
            2 => {
                self.control.ports.refresh();
                self.control_connect()?;
                self.station_told();
            }
            3 => {
                self.station_change(chosen?, |s| s.on ^= true)?;
                self.station_told();
            }
            4 => {
                self.control.ports.refresh();
                self.station_new()?;
            }
            5 => {
                let i = chosen?;
                self.station_remove(i)?;
                self.control.page.station.at = i.min(n.saturating_sub(2));
                self.status = "Controller removed   •   Its script stays where it is".into();
            }
            6 => {
                let i = chosen?;
                let all = &self.control.stations.library.all;
                let keys: Vec<String> = all.iter().map(|e| e.key.clone()).collect();
                let now = &self.control.stations.list[i].setup.script;
                let now = keys.iter().position(|x| x == now);
                let step = || Ok(now.map_or(0, |at| turned(at, d, keys.len())));
                let to = choices::choose(now, keys.len(), |i| all[i].name(), step)?;
                let key = keys.get(to).context("There are no scripts")?.clone();
                self.station_change(i, |s| s.script = key)?;
                self.station_told();
            }
            7 => {
                let path = self.station_copy(chosen?)?;
                self.status = format!(
                    "{}   •   Change it with any text editor. It is read again when you save it",
                    path.display()
                );
            }
            8 => self.stations_reload()?,
            9 | 10 => {
                let i = chosen?;
                self.control.ports.refresh();
                let ports = &self.control.ports;
                let mut all: Vec<String> = ports.all().into_iter().map(|p| p.0).collect();
                let s = &self.control.stations.list[i].setup;
                for id in [&s.input, &s.output].into_iter().flatten() {
                    // One that is unplugged can be gone through as well.
                    if !all.contains(id) {
                        all.push(id.clone());
                    }
                }
                let s = &self.control.stations.list[i].setup;
                let now = if k == 9 { &s.input } else { &s.output };
                let next = choices::maybe(&all, now, d, "None", |p| self.port_name(p))?;
                self.station_change(i, |s| {
                    if k == 9 {
                        let both = s.input == s.output;
                        s.input = next;
                        if both {
                            s.output = s.input.clone();
                        }
                    } else {
                        s.output = next;
                    }
                })?;
                self.station_told();
            }
            11 => {
                let i = chosen?;
                let now = self.control.stations.list[i].setup.looks;
                let next = choices::turn(&Looks::ALL, &now, d, |l| l.name())?;
                self.station_change(i, |s| s.looks = next)?;
                let looks = self.station().map(|(_, x)| x.setup.looks);
                self.status = match looks.unwrap_or_default() {
                    Looks::Selection => "It follows the selected track and the device in focus",
                    Looks::Own => "It has a track and a device of its own",
                    Looks::Shared => "It shares its track with others that are set to Shared",
                }
                .into();
            }
            12 => {
                self.control.stations.automatic ^= true;
                self.stations_store();
                self.control_connect()?;
                self.status = match self.control.stations.automatic {
                    true => "A script that knows a new port is given to it",
                    false => "New ports wait until you choose a script",
                }
                .into();
            }
            13 => {
                let i = chosen?;
                let x = &self.control.stations.list[i];
                let (serial, text) = (x.serial, x.setup.allowed.join(", "));
                self.enter(
                    What::Allowed(serial),
                    "Addresses this script may send to and hear",
                    text,
                    "Such as 127.0.0.1:9001, with commas between several. Empty for none",
                );
            }
            14..=17 => self.feed_tool(k - 14, d)?,
            _ => {
                let i = chosen?;
                let set = self.station_settings().get(k - 18);
                let set = set.context("This setting is gone")?;
                let now = self.station_value(i, set);
                let name = set.name.clone();
                let v: Word = match (&set.range, &now) {
                    (lang::Range::Switch, v) => (!v.yes()).into(),
                    (lang::Range::Choice(all), v) => {
                        let is = |x: &String| *x == v.show();
                        let at = all.iter().position(is).unwrap_or(0);
                        Word::text(&all[choices::pick(at, d, all.len(), |i| all[i].as_str())?])
                    }
                    (lang::Range::Number(low, high), v) => {
                        let whole = low.fract() == 0. && high.fract() == 0. && high - low >= 1.;
                        let one = if whole { 1. } else { (high - low) / 20. };
                        let v = v.num().unwrap_or(*low) + d as f64 * one;
                        ((v * 1e6).round() / 1e6).clamp(*low, *high).into()
                    }
                    (lang::Range::Free, v) => {
                        let what = What::Station(self.control.stations.list[i].serial, k - 18);
                        let (title, text) = (set.label.clone(), v.show());
                        self.enter(what, &title, text, "A text for the script");
                        return Ok(());
                    }
                };
                self.station_set(i, &name, &v);
            }
        }
        Ok(())
    }
    /// A station for the first port that has none, with a script that knows it
    /// or the first one there is.
    fn station_new(&mut self) -> Result<()> {
        let s = &self.control.stations;
        let known = &self.control.ports.known;
        let used = |id: &str| s.list.iter().any(|x| x.setup.input.as_deref() == Some(id));
        let port = known.iter().find(|p| p.input && !used(&p.id));
        let port = port.map(|p| (p.id.clone(), p.output));
        let key = stations::SHIPPED[0].0;
        let both = port.as_ref().is_some_and(|p| p.1);
        self.station_add(key, port.map(|p| p.0), both)?;
        self.control.page.station.at = self.control.stations.list.len() - 1;
        self.stations_store();
        self.control_connect()?;
        self.station_told();
        Ok(())
    }
    /// Say how the station on show is doing.
    fn station_told(&mut self) {
        let Some((_, x)) = self.station() else {
            self.status = "Add a controller, then choose its script and its port".into();
            return;
        };
        let port = x.setup.input.as_ref().map(|id| self.port_name(id));
        let port = port.unwrap_or_else(|| "No port".into());
        let why = match self.station_state(x) {
            stations::State::Broken | stations::State::Before => {
                x.broken.as_ref().map(ToString::to_string)
            }
            stations::State::Busy => {
                let all = [&x.setup.input, &x.setup.output].into_iter().flatten();
                let mut all = all.filter_map(|id| self.control.ports.trouble(id));
                all.next().map(str::to_string)
            }
            s => Some(s.name().into()),
        };
        self.status = format!("{port}   •   {}", why.unwrap_or_default());
    }
    /// Text that was typed for one of these pages.
    pub(in crate::studio) fn station_typed(&mut self, what: &What, text: &str) -> Result<()> {
        let place = |a: &Self, serial: u64| {
            let mut all = a.control.stations.list.iter();
            all.position(|x| x.serial == serial).context("It is gone")
        };
        match what {
            What::Allowed(serial) => {
                let i = place(self, *serial)?;
                let mut all = vec![];
                for one in text.split([',', ' ', ';']).filter(|t| !t.is_empty()) {
                    let at = host::target(one)
                        .with_context(|| format!("{one} is no address such as 127.0.0.1:9001"))?;
                    all.push(at.to_string());
                }
                ensure!(
                    all.len() <= host::TARGETS,
                    "At most {} addresses",
                    host::TARGETS
                );
                let n = all.len();
                self.station_change(i, |s| s.allowed = all)?;
                self.status = format!("{n} network addresses for this script");
            }
            What::Station(serial, k) => {
                let i = place(self, *serial)?;
                let set = self.station_settings().get(*k);
                let name = set.context("This setting is gone")?.name.clone();
                self.station_set(i, &name, &Word::text(text));
            }
            _ => {
                let port = text.trim().parse::<u16>().ok().filter(|p| *p >= 1024);
                let port = port.context("A port goes from 1024 to 65535")?;
                ensure!(!host::clock(port), "The session clock uses this port");
                self.net_change(|s| s.port = port);
                self.net_told();
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------- network

    pub(super) fn network_tools(&self, all: &mut Vec<Tool>) {
        let g = NETWORK;
        let n = &self.control.net;
        all.push(tool(g, "Listen", yes(n.set.on), n.set.on));
        let state = match (n.set.on, n.listening().is_some()) {
            (false, _) => "Off",
            (_, true) => "Listening",
            _ => "Not possible",
        };
        all.push(tool(g, "State", state, n.listening().is_some()));
        all.push(tool(g, "Port", n.set.port, false));
        let reach = if n.set.everywhere {
            "Any computer"
        } else {
            "This computer"
        };
        all.push(tool(g, "Who may reach it", reach, n.set.everywhere));
        let c = "Traffic";
        let [taken, ignored, lost] = n.counts();
        all.push(tool(c, "Packets", taken, false));
        all.push(tool(c, "Ignored", ignored, ignored > 0));
        all.push(tool(c, "Left out", lost, lost > 0));
        all.push(tool(c, "Clients", n.clients.len(), !n.clients.is_empty()));
        let name = n
            .last
            .as_ref()
            .and_then(|(o, p)| auto::info(&self.now.session, *o, p));
        let name = name.map_or("-".into(), |i| i.name);
        all.push(tool("Address", "Last moved", name, false));
        self.feed_tools(all, "Messages", Some(&n.feed));
    }
    pub(super) fn network_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            1 => self.net_toggle()?,
            2 => {
                self.net_change(|_| {});
                self.net_told();
            }
            3 => {
                let port = self.control.net.set.port.to_string();
                let note = "A number from 1024 to 65535 that nothing else on this computer uses";
                self.enter(What::Listen, "Port for network control", port, note);
            }
            4 => {
                let now = self.control.net.set.everywhere;
                let all = choices::either(now, ["This computer", "Any computer"])?;
                self.net_change(|s| s.everywhere = all);
                self.status = match self.control.net.set.everywhere {
                    true => "Every computer on your network can now move this program",
                    false => "Only programs on this computer can reach it",
                }
                .into();
            }
            8 => {
                while !self.control.net.clients.is_empty() {
                    self.net_forget(0);
                }
                self.status = "All clients are forgotten until they send something again".into();
            }
            5..=7 => {
                let [taken, ignored, lost] = self.control.net.counts();
                self.status = format!(
                    "{taken} packets   •   {ignored} ignored, malformed or too large   •   {lost} left out, too many at once"
                );
            }
            9 => {
                let last = self.control.net.last.clone();
                let (owner, param) = last.context("Move a setting first")?;
                let address = self.address_of(owner, &param);
                let address = address.context("This setting has no address")?;
                self.status = format!("/param/{address}");
            }
            10..=13 => self.feed_tool(k - 10, d)?,
            _ => {}
        }
        Ok(())
    }
    fn net_told(&mut self) {
        let n = &self.control.net;
        self.status = match (n.set.on, n.listening(), n.trouble()) {
            (false, ..) => "Network control is off".into(),
            (_, Some(at), _) => format!("Listening at {at}"),
            (.., why) => why.unwrap_or("Not listening").into(),
        };
    }

    // -------------------------------------------------------------- monitor

    /// What is written beside the tools of these pages.
    pub fn control_panel(&self) -> Option<Panel> {
        let p = &self.control.page;
        if self.tab != Tab::Tools(3) {
            return None;
        }
        let plain = |tag: &str, text: String| Row {
            mark: Mark::Plain,
            tag: tag.into(),
            text,
        };
        let (title, fixed, mut rows) = match p.open? {
            pages::Kind::Controllers => {
                let Some((_, x)) = self.station() else {
                    let folder = self.script_folder();
                    let folder = folder.map_or(String::new(), |f| {
                        // The end of the path is what tells, so its beginning is short.
                        let home = panels::home().ok();
                        match home.and_then(|h| f.strip_prefix(h).ok().map(Path::to_path_buf)) {
                            Some(rest) => format!("~/{}", rest.display()),
                            None => f.display().to_string(),
                        }
                    });
                    let fixed = vec![
                        plain("", "No controller has a script yet.".into()),
                        plain("", "Add makes one for a port that is free. Then choose the script that fits the device.".into()),
                        plain("folder", folder),
                    ];
                    return Some(Panel {
                        title: "Monitor".into(),
                        fixed,
                        rows: vec![],
                    });
                };
                let mut fixed = vec![];
                let mut wrong = |text: String| {
                    fixed.push(Row {
                        mark: Mark::Wrong,
                        tag: "error".into(),
                        text,
                    })
                };
                let entry = self.control.stations.library.find(&x.setup.script);
                match (&x.broken, entry) {
                    (Some(f), _) => wrong(f.to_string()),
                    (_, None) => wrong(format!("There is no script {}", x.setup.script)),
                    _ => {}
                }
                for (f, n) in x.faults.iter().rev().take(4) {
                    wrong(match n {
                        1 => f.to_string(),
                        n => format!("{f} ({n} times)"),
                    });
                }
                let about = entry.and_then(|e| e.program.as_ref().ok());
                if let Some(p) = about.filter(|p| !p.about.is_empty()) {
                    fixed.push(plain("about", p.about.clone()));
                }
                if let Some(e) = entry.filter(|e| e.own()) {
                    fixed.push(plain("file", e.key.clone()));
                }
                let port = x.setup.input.as_ref().map(|id| self.port_name(id));
                let port = port.unwrap_or_else(|| "no port".into());
                (
                    format!("Monitor: {port}"),
                    fixed,
                    rows(&x.feed, p.station.which),
                )
            }
            pages::Kind::Network => {
                let n = &self.control.net;
                let mut fixed = vec![];
                if let Some(t) = n.trouble() {
                    fixed.push(Row {
                        mark: Mark::Wrong,
                        tag: "error".into(),
                        text: t.into(),
                    });
                }
                if let Some(at) = n.listening() {
                    fixed.push(plain("here", at.to_string()));
                }
                if let Some((o, p)) = &n.last {
                    // Worked out anew only when the project changes.
                    let address = self.control.net.told.as_ref();
                    let address = address.filter(|t| (t.0, &t.1) == (*o, p)).map(|t| &t.2);
                    fixed.extend(address.map(|a| plain("moved", format!("/param/{a}"))));
                }
                for c in n.clients.iter().take(4) {
                    let text = format!("{}, follows {}", c.at, c.follows());
                    fixed.push(plain("client", text));
                }
                ("Monitor".into(), fixed, rows(&n.feed, p.station.which))
            }
            _ => return None,
        };
        rows.truncate(rows.len().saturating_sub(p.station.back));
        Some(Panel { title, fixed, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::super::stations::words;
    #[test]
    fn bytes_are_told_in_words() {
        for (bytes, want) in [
            (&[0xb0u8, 20, 64][..], "b0 14 40  •  CC 20, 64, channel 1"),
            (
                &[0x9f, 60, 100],
                "9f 3c 64  •  Note 60 down, 100, channel 16",
            ),
            (&[0x90, 60, 0], "90 3c 00  •  Note 60 up, channel 1"),
            (&[0xe1, 0, 64], "e1 00 40  •  Pitch bend, 8192, channel 2"),
            (&[0xd0, 9], "d0 09  •  Pressure, 9, channel 1"),
            (&[0xf0, 0x7d, 1, 0xf7], "f0 7d 01 f7"),
        ] {
            assert_eq!(words(bytes), want);
        }
        assert!(words(&[0xf0; 40]).ends_with("and 16 more"));
    }
}
