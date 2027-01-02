// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries the packets of a shared session. Everything about the network is
//! here, on a thread of its own: which sockets there are, what may be heard,
//! and whether the network does its part.
//!
//! Nothing goes further than the networks this computer is directly part of.
//! Packets to a group have a time to live of one, those to a single member as
//! well, and only real network cards are used, no tunnels.
use super::{
    member::{Member, To, View},
    wire::{Timeline, LONGEST},
};
use crate::lang::{say, Context};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr, UdpSocket},
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex, MutexGuard,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Who can be in the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Reach {
    /// Copies of the program on this computer.
    Computer,
    /// Those on the local network as well.
    #[default]
    Network,
}
/// Where members look for each other.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub ports: Range<u16>,
    pub group: Ipv4Addr,
}
/// Of the range for a site's own use, and of no known service. The network
/// control keeps away from them.
pub(crate) const PORTS: Range<u16> = 36_420..36_428;

impl Default for Place {
    fn default() -> Self {
        Self {
            ports: PORTS,
            group: Ipv4Addr::new(239, 255, 84, 67),
        }
    }
}

/// How long the thread sleeps at most.
const STEP: Duration = Duration::from_millis(10);
/// How often to look for network cards that came or went.
const LOOK: Duration = Duration::from_secs(5);
/// Our own packets must have come back by then.
const ECHO: i64 = 2_500_000;

/// A network that this computer is directly part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Card {
    own: Ipv4Addr,
    net: u32,
    mask: u32,
}
impl Card {
    fn has(&self, ip: Ipv4Addr) -> bool {
        u32::from(ip) & self.mask == self.net
    }
}
/// Networks without a gateway, by the name of their card.
fn routes(text: &str) -> Vec<(&str, u32, u32)> {
    let line = |l: &'_ str| -> Option<(usize, u32, u32)> {
        let mut words = l.split_whitespace();
        let name = words.next()?.len();
        // Numbers are written as this machine keeps them in memory.
        let mut hex = || u32::from_str_radix(words.next()?, 16).ok();
        let (net, gateway, _flags) = (hex()?, hex()?, hex()?);
        let mask = l.split_whitespace().nth(7)?;
        let mask = u32::from_str_radix(mask, 16).ok()?;
        let turn = |x: u32| u32::from_be_bytes(x.to_ne_bytes());
        (gateway == 0).then_some((name, turn(net), turn(mask)))
    };
    let all = text.lines().skip(1);
    all.filter_map(|l| line(l.trim_start()).map(|(n, a, b)| (&l.trim_start()[..n], a, b)))
        .filter(|r| r.2.leading_ones() >= 8 && r.2.leading_ones() < 31)
        .collect()
}
/// The addresses that belong to this computer.
fn addresses(text: &str) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = vec![];
    let mut last = None;
    for l in text.lines() {
        if let Some((_, a)) = l.split_once("|-- ") {
            last = a.trim().parse().ok();
        } else if l.contains("/32 host LOCAL") {
            let new = last.filter(|a: &Ipv4Addr| !a.is_loopback() && !out.contains(a));
            out.extend(new);
        }
    }
    out
}
fn cards() -> Vec<Card> {
    let read = |path: String| std::fs::read_to_string(path).unwrap_or_default();
    let own = addresses(&read("/proc/net/fib_trie".into()));
    let mut out: Vec<Card> = vec![];
    for (name, net, mask) in routes(&read("/proc/net/route".into())) {
        // Wired and wireless cards. A tunnel leads somewhere else.
        if name.contains('/') || read(format!("/sys/class/net/{name}/type")).trim() != "1" {
            continue;
        }
        let card = |own: &Ipv4Addr| Card {
            own: *own,
            net,
            mask,
        };
        let mine = own.iter().map(card).find(|c| c.has(c.own));
        out.extend(mine.filter(|c| !out.contains(c)));
    }
    out
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A session that this copy takes part in, for as long as this lives.
pub(crate) struct Link {
    pub member: Arc<Mutex<Member>>,
    base: Instant,
    trouble: Arc<Mutex<Option<String>>>,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Link {
    /// `first` is the timeline if nobody else is there. Its moment counts
    /// from `base`.
    pub fn open(reach: Reach, place: &Place, first: Timeline, base: Instant) -> Result<Self> {
        let host = match reach {
            Reach::Computer => Ipv4Addr::LOCALHOST,
            Reach::Network => Ipv4Addr::UNSPECIFIED,
        };
        let mut all = place.ports.clone();
        let own = all.find_map(|p| UdpSocket::bind((host, p)).ok());
        let own = own.context("Every port of the shared session is taken on this computer")?;
        own.set_ttl(1)?;
        let port = own.local_addr()?.port();
        let seed = crate::audio::plugins::live::fresh();
        let now = base.elapsed().as_micros() as i64;
        let mut new = Self::loose(
            Member::new(now, seed, port, place.ports.clone(), first),
            base,
        );
        let mut wires = Wires {
            own,
            reach,
            place: place.clone(),
            cards: vec![],
            open: vec![],
            failed: None,
            since: base.elapsed(),
        };
        wires.look();
        let (member, quit, trouble) = (new.member.clone(), new.quit.clone(), new.trouble.clone());
        let thread = std::thread::Builder::new().name("shared-session".into());
        new.thread = Some(thread.spawn(move || wires.run(base, &member, &quit, &trouble))?);
        Ok(new)
    }
    /// Without a network. Somebody has to carry what it says.
    pub fn loose(member: Member, base: Instant) -> Self {
        Self {
            member: Arc::new(Mutex::new(member)),
            base,
            trouble: Arc::default(),
            quit: Arc::default(),
            thread: None,
        }
    }
    /// Microseconds of our own clock.
    pub fn clock(&self, at: Instant) -> f64 {
        match at.checked_duration_since(self.base) {
            Some(t) => t.as_secs_f64() * 1e6,
            None => -(self.base - at).as_secs_f64() * 1e6,
        }
    }
    pub fn moment(&self, clock: f64) -> Instant {
        self.base + Duration::from_secs_f64(clock.max(0.) / 1e6)
    }
    pub fn view(&self, at: Instant) -> View {
        locked(&self.member).view(self.clock(at) as i64)
    }
    pub fn act<T>(&self, at: Instant, f: impl FnOnce(&mut Member, i64) -> T) -> T {
        f(&mut locked(&self.member), self.clock(at) as i64)
    }
    /// Why nothing gets through, if that is so.
    pub fn trouble(&self) -> Option<String> {
        locked(&self.trouble).clone()
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.quit.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Wires {
    /// Hears everything, and speaks to single members.
    own: UdpSocket,
    reach: Reach,
    place: Place,
    cards: Vec<Card>,
    /// Speaks to the group on one card each.
    open: Vec<UdpSocket>,
    failed: Option<String>,
    /// When the cards last changed.
    since: Duration,
}
impl Wires {
    /// Take up the cards there are now. True if they are others than before.
    fn look(&mut self) -> bool {
        if self.reach == Reach::Computer {
            return false;
        }
        let new = cards();
        if new == self.cards && !new.is_empty() {
            return false;
        }
        let group = self.place.group;
        for c in &self.cards {
            let _ = self.own.leave_multicast_v4(&group, &c.own);
        }
        self.open.clear();
        self.failed = None;
        for c in &new {
            match self.speak(c.own) {
                Ok(s) => self.open.push(s),
                Err(e) => self.failed = Some(e.to_string()),
            }
        }
        let changed = new != self.cards;
        self.cards = new;
        changed
    }
    fn speak(&self, own: Ipv4Addr) -> Result<UdpSocket> {
        self.own.join_multicast_v4(&self.place.group, &own)?;
        // The card is the one whose address it is bound to.
        let s = UdpSocket::bind((own, 0))?;
        s.set_multicast_ttl_v4(1)?;
        s.set_ttl(1)?;
        Ok(s)
    }
    fn near(&self, from: IpAddr) -> bool {
        match from {
            IpAddr::V4(a) => a.is_loopback() || self.cards.iter().any(|c| c.has(a)),
            IpAddr::V6(_) => false,
        }
    }
    fn send(&mut self, out: Vec<(To, Vec<u8>)>) {
        for (to, bytes) in out {
            match to {
                // A member that is gone is noticed by its silence.
                To::One(at) => drop(self.own.send_to(&bytes, at)),
                To::All => {
                    for port in self.place.ports.clone() {
                        let _ = self.own.send_to(&bytes, (Ipv4Addr::LOCALHOST, port));
                    }
                    let mut result = Ok(());
                    let mut went = false;
                    for s in &self.open {
                        for port in self.place.ports.clone() {
                            match s.send_to(&bytes, (self.place.group, port)) {
                                Ok(_) => went = true,
                                Err(e) => result = Err(e),
                            }
                        }
                    }
                    if went {
                        self.failed = None;
                    } else if let Err(e) = result {
                        self.failed = Some(e.to_string());
                    }
                }
            }
        }
    }
    fn trouble(&self, now: i64, echo: Option<i64>) -> Option<String> {
        if self.reach == Reach::Computer {
            return None;
        }
        if self.cards.is_empty() {
            return Some(say("There is no local network. Only this computer is reached").into());
        }
        if let Some(e) = &self.failed {
            return Some(told!("This network cannot carry it: {e}", e));
        }
        let since = echo.unwrap_or(self.since.as_micros() as i64);
        (now - since > ECHO).then(|| {
            say("This network cannot carry it: packets to a group are blocked, perhaps by a firewall")
                .into()
        })
    }
    fn run(
        &mut self,
        base: Instant,
        member: &Mutex<Member>,
        quit: &AtomicBool,
        trouble: &Mutex<Option<String>>,
    ) {
        // One more than the longest packet, to notice longer ones.
        let mut buffer = [0; LONGEST + 1];
        let (mut tick, mut look) = (Instant::now(), Instant::now() + LOOK);
        let micros = |at: Instant| at.saturating_duration_since(base).as_micros() as i64;
        loop {
            let now = Instant::now();
            if now >= tick {
                tick = now + STEP;
                let (out, echo) = {
                    let mut m = locked(member);
                    m.tick(micros(now));
                    (std::mem::take(&mut m.out), m.echo)
                };
                self.send(out);
                let new = self.trouble(micros(now), echo);
                *locked(trouble) = new;
                if now >= look {
                    look = now + LOOK;
                    if self.look() {
                        self.since = now.saturating_duration_since(base);
                        locked(member).echo = None;
                    }
                }
                if quit.load(Relaxed) {
                    let out = {
                        let mut m = locked(member);
                        m.leave();
                        std::mem::take(&mut m.out)
                    };
                    self.send(out);
                    return;
                }
            }
            let wait = tick.saturating_duration_since(Instant::now());
            let _ = self
                .own
                .set_read_timeout(Some(wait.max(Duration::from_millis(1))));
            let Ok((n, from)) = self.own.recv_from(&mut buffer) else {
                continue;
            };
            let at = Instant::now();
            if !self.near(from.ip()) {
                continue;
            }
            let out = {
                let mut m = locked(member);
                let now = Instant::now();
                m.hear(micros(at), micros(now), &buffer[..n], from);
                std::mem::take(&mut m.out)
            };
            self.send(out);
        }
    }
}

/// A few ports in a row that nobody uses. No two tests get the same ones.
#[cfg(test)]
pub(crate) fn free_ports() -> Range<u16> {
    static GIVEN: Mutex<Vec<Range<u16>>> = Mutex::new(vec![]);
    let mut given = GIVEN.lock().unwrap();
    loop {
        let any = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let first = any.local_addr().unwrap().port();
        let Some(end) = first.checked_add(4) else {
            continue;
        };
        let free = |p| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, p)).is_ok();
        let mine = given.iter().all(|r| end <= r.start || r.end <= first);
        if mine && (first + 1..end).all(free) {
            given.push(first..end);
            return first..end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tempo::Bpm;

    #[test]
    fn only_networks_without_a_gateway_are_near() {
        // A network that is made up: the numbers 1, 2 and 3 in a row.
        const NET: u32 = 0x0102_0300;
        let at = |last: u32| Ipv4Addr::from(NET + last);
        let hex = |a: Ipv4Addr| format!("{:08X}", u32::from_ne_bytes(a.octets()));
        let none = Ipv4Addr::UNSPECIFIED;
        let line = |name: &str, net, gate, mask: u32| {
            let (net, gate, mask) = (hex(net), hex(gate), hex(mask.into()));
            format!("{name}\t{net}\t{gate}\t0001\t0\t0\t100\t{mask}\t0\t0\t0\n")
        };
        let text = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\n"
            .to_owned()
            + &line("one0", none, at(1), 0)
            + &line("one0", at(0), none, 0xffff_ff00)
            + &line("tun0", at(777), none, u32::MAX)
            + "nonsense\n";
        let all = routes(&text);
        assert_eq!(all, [("one0", NET, 0xffff_ff00)]);
        let host = |a: Ipv4Addr, kind| format!("     |-- {a}\n        /32 {kind}\n");
        let trie = "Main:\n  +-- /0 3 0 5\n".to_owned()
            + &host(at(7), "host LOCAL")
            + &host(Ipv4Addr::LOCALHOST, "host LOCAL")
            + &host(at(255), "link BROADCAST")
            + "Local:\n"
            + &host(at(7), "host LOCAL");
        let own = addresses(&trie);
        assert_eq!(own, [at(7)]);
        let card = Card {
            own: own[0],
            net: all[0].1,
            mask: all[0].2,
        };
        assert!(card.has(at(200)) && !card.has(at(456)));
    }

    #[test]
    fn copies_on_one_computer_find_each_other() -> Result<()> {
        let place = Place {
            ports: free_ports(),
            ..Place::default()
        };
        let base = Instant::now();
        let open = |bpm| {
            let first = Timeline {
                bpm: Bpm::whole(bpm),
                at: base.elapsed().as_micros() as i64,
                ..Timeline::default()
            };
            Link::open(Reach::Computer, &place, first, base)
        };
        // However busy the machine is, at some time they are through.
        let until = |f: &dyn Fn() -> bool| {
            let begin = Instant::now();
            while !f() {
                assert!(begin.elapsed() < Duration::from_secs(60));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let a = open(97)?;
        until(&|| a.view(Instant::now()).joined());
        let b = open(140)?;
        let both = || [&a, &b].map(|l| l.view(Instant::now()));
        until(&|| both().iter().all(|v| v.members == 2));
        let [x, y] = both();
        assert_eq!((x.session, y.timeline.bpm), (y.session, Bpm::whole(97)));
        assert_eq!((a.trouble(), b.trouble()), (None, None));
        assert!(b.act(Instant::now(), |m, now| m.tempo(now, Bpm::whole(133))));
        until(&|| a.view(Instant::now()).timeline.bpm == Bpm::whole(133));
        // Both use one steady clock here, so theirs must be the same too.
        until(&|| {
            let [x, y] = both();
            (x.offset - y.offset).abs() < 500.
        });
        // Something else on the port does no harm.
        let port = place.ports.start;
        let loud = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        for n in [0, 1, 40, 140, 1400] {
            loud.send_to(&vec![7; n], (Ipv4Addr::LOCALHOST, port))?;
        }
        until(&|| {
            let count = |l: &Link| l.view(Instant::now()).ignored.garbage;
            count(&a) + count(&b) >= 5
        });
        drop(b);
        until(&|| a.view(Instant::now()).members == 1);
        // The range holds so many and no more.
        let more: Vec<_> = (0..3).map(|_| open(120)).collect::<Result<_>>()?;
        assert!(open(120).is_err());
        drop(more);
        Ok(())
    }
}
