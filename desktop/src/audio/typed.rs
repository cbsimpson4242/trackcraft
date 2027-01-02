// SPDX-License-Identifier: GPL-3.0-or-later
//! One file for every stem type, in one shared pass.
//!
//! What a file holds goes by the rule of the stems of single tracks: a channel
//! is where it goes out, and an effect that others send to is a channel of its
//! own, with everything that was sent to it. So every track goes into the file
//! of its type as it leaves its fader, and a bus that is sent to goes whole
//! into the file of the type of that bus. What has no type goes into a file for
//! the remainder.
//!
//! On their way to the master, several types may play through the same bus: a
//! folder with all kinds of tracks in it, or the bus of the whole mix. Such a
//! bus is there once for each of them, with the same devices and settings, and
//! once more for all of them together, which is what its own sends, sidechain
//! keys and followers of others hear. Through anything linear, the files then
//! add up to the mix. A limiter or a compressor does something else to a part
//! than to the whole, so with one of them they do not. The mix is in the same
//! pass, so the difference is measured and told.
use super::{
    automation::{Owner, Param},
    mastering::{parts::Labels, Codecs, Options, Plan, Printer, Progress, Stage},
    modulation::Kind as Follow,
    routing::{Bus, Output, Send, MAX_BUSES, MAX_SENDS},
    sound::{Kind, Module, Source},
    *,
};
use crate::audio::exact::Exact;
use crate::session::stemtypes::Type;
use std::{collections::BTreeSet, fs, ops::Range};

/// The name of the file for what has no type.
pub const REST: &str = "Without a type";
/// Differences below this many decibels are what adding up in single precision
/// leaves behind.
pub const CLOSE: f64 = -100.;

#[derive(Clone, Debug)]
pub struct Summary {
    pub files: usize,
    /// In every file, at the delivered rate.
    pub frames: u64,
    pub rate: u32,
    /// Highest true peak of any file, and the name of that file.
    pub peak: f64,
    pub loudest: String,
    pub clipped: u64,
    /// The highest peak of the mix minus all of the files, in dBFS.
    pub apart: f64,
}
impl Summary {
    pub fn adds_up(&self) -> bool {
        self.apart < CLOSE
    }
}

/// The type a file is for, or none for the remainder, which comes last.
type Of = Option<Type>;
/// The project with a copy of every shared bus for each type.
struct Apart {
    session: Session,
    /// The files, and the channels that make up each: tracks, then buses.
    files: Vec<(Of, Vec<usize>)>,
    /// The channels that make up the mix.
    mix: Vec<usize>,
}

/// Where the channels of a project go, tracks first and then buses.
struct Ways {
    to: Vec<Way>,
    of: Vec<Of>,
    /// It is a channel of its own, and never divided.
    whole: Vec<bool>,
    /// The types that play through a bus which leads to the master, and the
    /// ones that are not whole.
    through: Vec<BTreeSet<Order>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Master,
    Bus(usize),
    Away,
}
/// Types in the order of their files.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    Typed(Type),
    Rest,
}
impl Order {
    fn new(of: &Of) -> Self {
        of.clone().map_or(Self::Rest, Self::Typed)
    }
    fn file(self) -> Of {
        match self {
            Self::Typed(t) => Some(t),
            Self::Rest => None,
        }
    }
}
impl Ways {
    fn new(s: &Session) -> Self {
        let tracks = s.tracks.len();
        let node = |id| s.routing.index(id).map(|k| tracks + k);
        let main = node(s.routing.main);
        let way = |output: Output, own: Option<usize>| match output {
            Output::Off | Output::Port(_) => Way::Away,
            Output::Bus(id) if node(id).is_some() => Way::Bus(node(id).unwrap()),
            _ if main == own && own.is_some() => Way::Master,
            _ => main.map_or(Way::Master, Way::Bus),
        };
        let types = s.types();
        let buses = &s.routing.buses;
        let mut to: Vec<Way> = s
            .tracks
            .iter()
            .map(|t| match t.lane.rest.track {
                true => Way::Away,
                false => way(t.lane.routing.output, None),
            })
            .collect();
        to.extend(buses.iter().enumerate().map(|(k, b)| match b.off {
            true => Way::Away,
            false => way(b.output, Some(tracks + k)),
        }));
        let mut whole = vec![true; tracks];
        for (k, b) in buses.iter().enumerate() {
            let sent = |all: &[Send]| all.iter().any(|x| x.bus == b.id);
            let sent = s
                .tracks
                .iter()
                .any(|t| t.lane.lanes().iter().any(|l| sent(&l.routing.sends)))
                || buses.iter().any(|x| sent(&x.sends));
            whole.push(sent || !to.contains(&Way::Bus(tracks + k)));
        }
        let mut of = types.tracks;
        of.extend(types.buses);
        let mut ways = Self {
            through: vec![BTreeSet::new(); to.len()],
            to,
            of,
            whole,
        };
        for i in (0..ways.to.len()).filter(|i| ways.whole[*i]) {
            let path = ways.path(i);
            if let Some(path) = path {
                for k in path {
                    ways.through[k].insert(Order::new(&ways.of[i]));
                }
            }
        }
        ways
    }
    /// The buses between a channel and the master, unless it ends elsewhere or
    /// in a channel that is whole.
    fn path(&self, from: usize) -> Option<Vec<usize>> {
        let (mut at, mut path) = (from, vec![]);
        while path.len() <= self.to.len() {
            match self.to[at] {
                Way::Master => return Some(path),
                Way::Bus(k) if !self.whole[k] => {
                    path.push(k);
                    at = k;
                }
                _ => return None,
            }
        }
        None
    }
    fn divided(&self, i: usize) -> bool {
        self.through[i].len() > 1
    }
    /// Channels that are part of the mix, each with the file it is in.
    fn parts(&self) -> impl Iterator<Item = (usize, Order)> + '_ {
        let whole = (0..self.to.len()).filter(|i| self.whole[*i]);
        whole
            .filter(|i| self.path(*i).is_some())
            .map(|i| (i, Order::new(&self.of[i])))
    }
}

/// Devices that do the same to a sum as to its parts. Whatever is not in here
/// may do that as well, but nobody promises it.
pub fn linear(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Gain
            | Kind::Lowpass
            | Kind::Bandpass
            | Kind::Highpass
            | Kind::Eq
            | Kind::Reverb
            | Kind::Chorus
            | Kind::Flanger
            | Kind::Phaser
            | Kind::Tremolo
            | Kind::Echo
            | Kind::Stereo
            | Kind::Scope
            | Kind::Spectrum
            | Kind::Vector
            | Kind::Tuner
            | Kind::Isolator
            | Kind::Tilt
            | Kind::Nudge
            | Kind::Convolver
            // What they send leaves the computer. The sound passes as it is.
            | Kind::VoltOut
            | Kind::VoltClock
            | Kind::MidiControl
            | Kind::MidiProgram
            | Kind::MidiSong
            | Kind::MidiClock
            // So it does where the strip gets its key.
            | Kind::ChannelKey
    )
}
/// The setting that decides whether a device of those is one after all, and the
/// choice with which it is not: a phaser that bends what goes round in it.
/// Or one that lets a key be heard in place of the sound.
fn unless(kind: Kind) -> Option<(usize, usize)> {
    if kind == Kind::ChannelKey {
        return Some((0, 1));
    }
    let character = |s: &sound::Spec| s.name == "Character";
    let at = kind.specs().iter().position(character)?;
    (kind == Kind::Phaser).then_some((at, 1))
}
/// A device that nobody promises that of, which is this one or inside of it.
/// `moves` tells whether something else than a hand moves a setting.
fn bent<'a>(m: &'a Module, moves: &dyn Fn(&Param) -> bool) -> Option<&'a Module> {
    if !m.on || m.off {
        return None;
    }
    let warm = unless(m.kind).is_some_and(|(at, choice)| {
        let own = Param::Module {
            module: m.id,
            kind: m.kind,
            param: at as u8,
        };
        m.params[at].round() as usize == choice || moves(&own)
    });
    // A loop with devices in it ends at a limiter.
    if warm || m.held() || !linear(m.kind) {
        return Some(m);
    }
    if m.kind == Kind::ChannelKey {
        // Nothing of what is in there is heard.
        return None;
    }
    m.chains.iter().flatten().find_map(|m| bent(m, moves))
}
/// Shared buses with something on them that may treat a part in another way
/// than the whole, with what that is. While there are none, the files of all
/// types add up to the mix.
pub fn uneven(s: &Session) -> Vec<(String, String)> {
    let s = s.awake();
    let ways = Ways::new(&s);
    let mut found = vec![];
    for (k, b) in s.routing.buses.iter().enumerate() {
        if !ways.divided(s.tracks.len() + k) {
            continue;
        }
        let on = b.effects.modules.iter().filter(|_| b.effects.enabled);
        let moves = |p: &Param| {
            let mut routes = b.modulation.list.iter().flat_map(|m| &m.routes);
            let swept = crate::session::launcher::sweeps::curves(&b.sweeps);
            let mut own = b.curves.iter().chain(swept);
            own.any(|c| c.param.base() == p && !c.points.is_empty())
                || routes.any(|r| r.to.base() == p)
        };
        // One that follows the sound of the bus moves with each part instead.
        // Curves of notes and events (`Follow::Carried`) never are on a bus: they
        // move their own track, ahead of everything that types share.
        let ear = |k| matches!(k, Follow::Follower | Follow::Signal);
        let mut ears = b.modulation.list.iter();
        let ear = ears.find(|m| m.on && ear(m.kind) && m.key == 0);
        let inner = b.effects.routes.iter();
        let mut inner = inner.filter(|r| b.effects.enabled && r.source == Source::Follower);
        let what = on
            .filter_map(|m| bent(m, &moves))
            .map(Module::title)
            .next()
            .or_else(|| ear.map(|m| m.kind.name().into()))
            .or_else(|| inner.next().map(|_| Follow::Follower.name().into()));
        found.extend(what.map(|what| (b.name.clone(), what)));
    }
    found
}
/// The files there would be, by name, with the remainder last.
pub fn files(s: &Session) -> Vec<String> {
    let s = s.awake();
    let mut all: Vec<Order> = Ways::new(&s).parts().map(|p| p.1).collect();
    all.sort();
    all.dedup();
    all.into_iter().map(|o| title(&o.file())).collect()
}
fn title(of: &Of) -> String {
    of.as_ref().map_or(REST, |t| t.name()).to_owned()
}

fn apart(s: &Session) -> Result<Apart> {
    let mut s = s.awake().into_owned();
    let ways = Ways::new(&s);
    let tracks = s.tracks.len();
    // Copies of a bus are turned down like the bus, whatever is in them.
    let trims = trim::Parts::new(&s);
    let trim_of = |i: usize| trims.of[i].map(|n| trims.types[n].clone());
    let mut lent: Vec<(Owner, Type)> = (0..ways.to.len())
        .filter_map(|i| {
            let owner = match i.checked_sub(tracks) {
                None => Owner::Track(i),
                Some(k) => Owner::Bus(s.routing.buses[k].id),
            };
            Some((owner, trim_of(i)?))
        })
        .collect();
    let divided: Vec<usize> = (tracks..ways.to.len())
        .filter(|i| ways.divided(*i))
        .collect();
    let mut files: Vec<(Order, Vec<usize>)> = vec![];
    for (_, order) in ways.parts() {
        if !files.iter().any(|f| f.0 == order) {
            files.push((order, vec![]));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    ensure!(
        !files.is_empty(),
        "Nothing in this project plays to the master"
    );
    // The main bus becomes one like others: every way there is spelled out.
    let id = |s: &Session, i: usize| s.routing.buses[i - tracks].id;
    if divided.iter().any(|i| id(&s, *i) == s.routing.main) {
        for i in 0..ways.to.len() {
            let to = match ways.to[i] {
                Way::Master => Output::Master,
                Way::Bus(k) => Output::Bus(id(&s, k)),
                Way::Away => continue,
            };
            *output(&mut s, i) = to;
        }
        s.routing.main = 0;
    }
    // A copy of each shared bus for each type, then the ways between them.
    let mut copies: Vec<(usize, Order, u16)> = vec![];
    let more: usize = divided.iter().map(|i| ways.through[*i].len()).sum();
    let count = s.routing.buses.len() + more;
    ensure!(
        count <= MAX_BUSES,
        "Too many buses are shared by several stem types: {count} would be needed, and up to {MAX_BUSES} fit. Export stems of tracks, or give a folder one type"
    );
    // Hardware is there once, and a pass in real time kept what came back from
    // it once: devices, and modulators that read a voltage.
    let wired = io::bay::spots(&s);
    for &i in &divided {
        let old = s.routing.buses[i - tracks].clone();
        ensure!(
            wired.iter().all(|w| w.owner != Owner::Bus(old.id)),
            "{} has hardware that several stem types share. It can play all of them, but not each",
            old.name
        );
        for order in &ways.through[i] {
            let new = s.routing.add(&old.name)?;
            let shelf = s.strands.of(old.id).clone();
            *s.routing.buses.last_mut().unwrap() = Bus {
                id: new,
                sends: vec![],
                cue: false,
                ..old.clone()
            };
            s.with_shelf(Owner::Bus(new), |l| *l = shelf);
            lent.extend(trim_of(i).map(|t| (Owner::Bus(new), t)));
            copies.push((i, order.clone(), new));
        }
    }
    let copy = |i: usize, order: &Order| {
        let found = copies.iter().find(|c| c.0 == i && c.1 == *order);
        found.map(|c| c.2)
    };
    for (i, order, new) in &copies {
        let to = match ways.to[*i] {
            Way::Bus(k) => Output::Bus(copy(k, order).context("A shared bus leads nowhere")?),
            _ => Output::Master,
        };
        let at = s.routing.index(*new).unwrap();
        s.routing.buses[at].output = to;
        if to == Output::Master {
            files
                .iter_mut()
                .find(|f| f.0 == *order)
                .unwrap()
                .1
                .push(tracks + at);
        }
    }
    let mut mix = vec![];
    for i in 0..ways.to.len() {
        match ways.to[i] {
            Way::Master if ways.divided(i) => {
                // What it has is in its copies. It plays on for the others.
                *output(&mut s, i) = Output::Off;
                mix.push(i);
            }
            Way::Master => {
                mix.push(i);
                let order = match ways.whole[i] {
                    true => Order::new(&ways.of[i]),
                    false => match ways.through[i].first() {
                        Some(order) => order.clone(),
                        None => continue,
                    },
                };
                files.iter_mut().find(|f| f.0 == order).unwrap().1.push(i);
            }
            Way::Bus(k) if ways.divided(k) && !ways.divided(i) => {
                let order = match ways.whole[i] {
                    true => Order::new(&ways.of[i]),
                    false => match ways.through[i].first() {
                        Some(order) => order.clone(),
                        None => continue,
                    },
                };
                let to = copy(k, &order).context("A shared bus leads nowhere")?;
                let from = id(&s, k);
                also(&mut s, i, from, to)?;
            }
            _ => {}
        }
    }
    s.routing.master.trims.lend(lent);
    routing::check(&s)?;
    let files = files
        .into_iter()
        .map(|(o, parts)| (o.file(), parts))
        .collect();
    Ok(Apart {
        session: s,
        files,
        mix,
    })
}
fn output(s: &mut Session, i: usize) -> &mut Output {
    let tracks = s.tracks.len();
    match i < tracks {
        true => &mut s.tracks[i].lane.routing.output,
        false => &mut s.routing.buses[i - tracks].output,
    }
}
/// Let a channel that plays into `from` play into `to` as well, with the same
/// signal: what it has behind the fader and the crossfader.
fn also(s: &mut Session, i: usize, from: u16, to: u16) -> Result<()> {
    let tracks = s.tracks.len();
    let (side, sends) = match i < tracks {
        true => {
            let r = &mut s.tracks[i].lane.routing;
            (r.side, &mut r.sends)
        }
        false => {
            let b = &mut s.routing.buses[i - tracks];
            (b.side, &mut b.sends)
        }
    };
    let send = Send {
        bus: to,
        level: 1.,
        pre: false,
    };
    if side.is_none() && sends.len() < MAX_SENDS {
        sends.push(send);
        return Ok(());
    }
    // Sends leave ahead of the crossfader, so a bus with nothing on it comes
    // in between.
    let new = s.routing.add("Way")?;
    let b = s.routing.buses.last_mut().unwrap();
    (b.output, b.sends) = (Output::Bus(from), vec![send]);
    *output(s, i) = Output::Bus(new);
    Ok(())
}

/// Write a new folder with a file for every type. Range, tail, rate and format
/// are those of an export of the master, and as with stems of tracks there is
/// no normalization.
#[cfg(test)]
pub fn render(
    session: &Session,
    path: &Path,
    opts: Options,
    progress: &Progress,
) -> Result<Summary> {
    render_as(session, path, opts, &Labels::default(), progress)
}
/// The same with tags. Files keep the names of their types.
pub fn render_as(
    session: &Session,
    path: &Path,
    opts: Options,
    labels: &Labels,
    progress: &Progress,
) -> Result<Summary> {
    opts.check(&Codecs::needed(opts.spec.format))?;
    let parent = path
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(!path.try_exists()?, "Choose a new stems folder");
    let plan = Plan::new(session, &opts)?;
    let Apart {
        session: s,
        files: all,
        mix,
    } = apart(session)?;
    allow_open_files();
    let stage = tempfile::tempdir_in(parent)?;
    let mut files = vec![];
    for (n, (of, parts)) in all.into_iter().enumerate() {
        let safe = |c: char| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        };
        let name: String = title(&of).chars().map(safe).collect();
        let name = format!("{:02} {}", n + 1, name.trim());
        let file = format!("{name}.{}", opts.spec.format.extension());
        let tags = labels.tags.titled(&title(&of));
        let printer = Printer::tagged(Some(&stage.path().join(file)), opts.spec, n as u64 + 1, &tags)?;
        files.push((parts, name, plan.feed(), printer));
    }
    let mut pcm = [0f32; BLOCK * 2];
    let mut left = [0f64; BLOCK * 2];
    let mut apart = 0f64;
    plan.play(&s, progress, |graph, _, part| {
        let n = part.len() * 2;
        left[..n].fill(0.);
        let mut one = [0f32; BLOCK * 2];
        for &i in &mix {
            one[..n].fill(0.);
            channel(graph, i, &part, &mut one[..n])?;
            left.iter_mut()
                .zip(&one[..n])
                .for_each(|(y, x)| *y += f64::from(*x));
        }
        for (parts, _, feed, printer) in &mut files {
            let out = &mut pcm[..n];
            out.fill(0.);
            for &i in &*parts {
                channel(graph, i, &part, out)?;
            }
            left.iter_mut()
                .zip(&*out)
                .for_each(|(y, x)| *y -= f64::from(*x));
            printer.write(feed.push(out)?)?;
        }
        apart = left[..n].iter().fold(apart, |a, x| a.max(x.abs()));
        Ok(())
    })?;
    let mut all = Summary {
        files: files.len(),
        frames: 0,
        rate: opts.spec.rate,
        peak: f64::NEG_INFINITY,
        loudest: String::new(),
        clipped: 0,
        apart: 20. * apart.max(1e-20).xlog10(),
    };
    let count = files.len();
    for (i, (_, name, mut feed, mut printer)) in files.into_iter().enumerate() {
        progress.step(Stage::Write, i as u64, count as u64)?;
        printer.write(feed.finish())?;
        let level = printer.finish(progress)?;
        ensure!(
            i == 0 || level.frames == all.frames,
            "Files differ in length"
        );
        all.frames = level.frames;
        all.clipped += level.clipped;
        if level.peak > all.peak {
            (all.peak, all.loudest) = (level.peak, name);
        }
    }
    // Reserve a fresh name before the finished folder takes its place.
    fs::create_dir(path)?;
    if let Err(e) = fs::rename(stage.path(), path) {
        let _ = fs::remove_dir(path);
        return Err(e.into());
    }
    let _ = stage.keep();
    File::open(parent)?.sync_all()?;
    Ok(all)
}
/// Add what a channel gives to the master, at the level it has there.
fn channel(graph: &Graph, i: usize, part: &Range<usize>, out: &mut [f32]) -> Result<()> {
    if let Some(router) = &graph.router {
        let stem = &router.stem(i)[part.start * 2..part.end * 2];
        out.iter_mut()
            .zip(stem)
            .for_each(|(y, x)| *y += x * graph.master);
        return Ok(());
    }
    let source = &graph.sources[i];
    let stem = graph.mixer.stem(i).context("Missing channel output")?;
    let stem = &stem[part.start * 2..part.end * 2];
    for (n, y) in out.iter_mut().enumerate() {
        *y += stem[n] * source.post[part.start + n / 2] * graph.master;
    }
    Ok(())
}

#[cfg(test)]
#[path = "typed/joint_tests.rs"]
mod joint_tests;
#[cfg(test)]
#[path = "typed/tests.rs"]
pub(super) mod tests;
