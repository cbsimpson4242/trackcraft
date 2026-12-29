// SPDX-License-Identifier: GPL-3.0-or-later
//! Voltages for gear that is patched to the outputs of the device.
//!
//! A clock, a gate or a pitch is a slow signal on a single channel. It has to
//! leave together with what the mix plays at the same place of the song. The
//! devices that make voltages are read ahead of the mix like all others, so
//! what they send waits here until the mix is there: `Hub` keeps it, and the
//! thread that makes the mix takes it out block by block. The way through the
//! device is the same for both, so at the connectors they are in step.
//!
//! No loudspeaker may ever get one of these. `wiring::ways` leaves a voltage out
//! wherever anything that is heard plays to its channel, and of two devices that
//! want one channel only the first in the project has it; see `claims`.
use super::{bay, ports::Jack, *};
use automation::Owner;
use session::rig::Way;
use sound::{Kind, Module};
use std::sync::OnceLock;

/// Most connectors of one device.
pub const SLOTS: usize = 4;
/// Longest time that a voltage can be sent sooner or later, in frames.
pub const SHIFT: usize = RATE as usize / 10;

/// Settings of a device that say which channels its voltages go to, in the
/// order of its slots.
pub fn outlets(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::VoltClock => &["Clock to", "Run to", "Reset to"],
        _ => &[],
    }
}
/// Position of the setting for one slot.
pub fn place(kind: Kind, slot: usize) -> Option<usize> {
    let name = outlets(kind).get(slot)?;
    kind.specs().iter().position(|s| s.name == *name)
}
/// Whether a device sends voltages.
pub fn sends(kind: Kind) -> bool {
    !outlets(kind).is_empty()
}
/// Frames that the voltages of a device are to be later than the mix.
fn shift(m: &Module) -> i32 {
    let at = m.kind.specs().iter().position(|s| s.name == "Offset");
    let ms = at.and_then(|i| m.params.get(i)).copied().unwrap_or(0.);
    frames(ms)
}
/// An offset in milliseconds as whole frames.
pub fn frames(ms: f32) -> i32 {
    let most = SHIFT as f32;
    (ms * RATE as f32 / 1000.).round().clamp(-most, most) as i32
}

/// One voltage that leaves the computer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lead {
    pub owner: Owner,
    pub way: Way,
    pub module: u16,
    pub slot: u8,
    pub jack: Jack,
    pub shift: i32,
}
/// All voltages of a project that have a connector, in order.
pub fn leads(s: &Session) -> Vec<Lead> {
    let mut all = vec![];
    bay::each(s, &mut |owner, way, m| {
        for slot in 0..outlets(m.kind).len() {
            let at = place(m.kind, slot);
            let code = at.and_then(|i| m.params.get(i)).copied();
            all.extend(code.and_then(Jack::of_code).map(|jack| Lead {
                owner,
                way,
                module: m.id,
                slot: slot as u8,
                jack,
                shift: shift(m),
            }));
        }
    });
    all
}
/// Which of them have their connector. One that an earlier voltage has already
/// is left out.
pub fn kept(all: &[Lead]) -> Vec<bool> {
    let taken = |i: usize| all[..i].iter().any(|l| meet(l.jack, all[i].jack));
    (0..all.len()).map(|i| !taken(i)).collect()
}
/// Whether two connectors have a channel in common.
pub fn meet(a: Jack, b: Jack) -> bool {
    a.first() <= b.last() && b.first() <= a.last()
}

/// One connector of a device.
struct Wire {
    jack: Jack,
    shift: i32,
    /// Frames until the mix has come to what the device works on.
    early: AtomicU64,
    /// The next frame that is taken out.
    read: AtomicU64,
    ring: OnceLock<Box<[AtomicU32]>>,
}
/// What a device that makes voltages shares with the thread that makes the mix.
/// It outlives the device when an edit builds that again.
pub struct Hub {
    owner: Owner,
    way: Way,
    module: u16,
    wires: [Option<Wire>; SLOTS],
    now: Arc<AtomicU64>,
    /// The frame that is written next, zero before the first.
    mark: AtomicU64,
    /// What the device leaves for one that goes on in its place.
    keep: [AtomicU64; 4],
}
impl Hub {
    /// Frames made before the block that is worked on.
    pub fn now(&self) -> u64 {
        self.now.load(Relaxed)
    }
    /// The mix is `lead` frames behind the song that is read, and the device
    /// `before`.
    pub fn hold(&self, lead: usize, before: usize) {
        for w in self.wires.iter().flatten() {
            let early = lead as i64 - before as i64 + w.shift as i64;
            w.early.store(early.max(0) as u64, Relaxed);
            w.ring.get_or_init(|| {
                let n = (lead + SHIFT + 4 * BLOCK).next_power_of_two();
                (0..n).map(|_| AtomicU32::new(0)).collect()
            });
        }
    }
    /// Whether a slot goes anywhere.
    pub fn there(&self, slot: usize) -> bool {
        self.wires.get(slot).is_some_and(Option::is_some)
    }
    /// The voltage at frame `at`, as a share of the full range.
    pub fn send(&self, slot: usize, at: u64, x: f32) {
        let ring = self.wires[slot].as_ref().and_then(|w| w.ring.get());
        if let Some(ring) = ring {
            ring[at as usize & (ring.len() - 1)].store(x.clamp(-1., 1.).to_bits(), Relaxed);
        }
    }
    /// A device has written everything before frame `at`.
    pub fn written(&self, at: u64) {
        self.mark.store(at, Relaxed);
    }
    /// Whether the device goes on at `at` where one before it has stopped.
    pub fn follows(&self, at: u64) -> bool {
        at > 0 && self.mark.load(Relaxed) == at
    }
    pub fn leave(&self, n: usize, x: u64) {
        self.keep[n].store(x, Relaxed);
    }
    pub fn left(&self, n: usize) -> u64 {
        self.keep[n].load(Relaxed)
    }
}
impl Wire {
    /// Add the frames that go out with those from `from` on.
    fn take(&self, from: u64, out: &mut [Frame]) {
        let Some(ring) = self.ring.get() else { return };
        let mask = ring.len() as u64 - 1;
        let place = |at: u64| &ring[(at & mask) as usize];
        let at = (from + out.len() as u64).saturating_sub(self.early.load(Relaxed));
        let first = at.saturating_sub(out.len() as u64);
        // Where the wait has become shorter, nothing old is left behind.
        let read = self.read.load(Relaxed);
        for at in read.max(first.saturating_sub(mask))..first {
            place(at).store(0, Relaxed);
        }
        self.read.store(at, Relaxed);
        let skipped = out.len() - (at - first) as usize;
        for (at, y) in (first..at).zip(&mut out[skipped..]) {
            let x = f32::from_bits(place(at).swap(0, Relaxed));
            *y = [y[0] + x, y[1] + x];
        }
    }
}

/// All voltages of one playback.
pub struct Volts {
    leads: Vec<Lead>,
    hubs: Vec<Arc<Hub>>,
}
impl Volts {
    pub fn new(s: &Session, now: &Arc<AtomicU64>) -> Self {
        let leads = leads(s);
        let mut hubs: Vec<Hub> = vec![];
        for (l, kept) in leads.iter().zip(kept(&leads)) {
            let same = |h: &Hub| (h.owner, h.way, h.module) == (l.owner, l.way, l.module);
            let hub = match hubs.iter().position(same) {
                Some(i) => &mut hubs[i],
                None => {
                    hubs.push(Hub {
                        owner: l.owner,
                        way: l.way,
                        module: l.module,
                        wires: Default::default(),
                        now: now.clone(),
                        mark: AtomicU64::new(0),
                        keep: Default::default(),
                    });
                    hubs.last_mut().unwrap()
                }
            };
            hub.wires[l.slot as usize] = kept.then(|| Wire {
                jack: l.jack,
                shift: l.shift,
                early: AtomicU64::new(0),
                read: AtomicU64::new(0),
                ring: OnceLock::new(),
            });
        }
        Self {
            leads,
            hubs: hubs.into_iter().map(Arc::new).collect(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.leads.is_empty()
    }
    pub fn fits(&self, s: &Session) -> bool {
        self.leads == leads(s)
    }
    pub fn find(&self, owner: Owner, way: Way, module: u16) -> Option<Arc<Hub>> {
        let mut all = self.hubs.iter();
        all.find(|h| (h.owner, h.way, h.module) == (owner, way, module))
            .cloned()
    }
    fn wires(&self) -> impl Iterator<Item = &Wire> {
        self.hubs.iter().flat_map(|h| h.wires.iter().flatten())
    }
    /// The strands that they go out on.
    pub fn feeds(&self) -> impl Iterator<Item = Feed> + '_ {
        self.wires().map(|w| Feed::Volts(w.jack))
    }
    /// Add what goes to a connector with the block from frame `from` on.
    pub fn take(&self, jack: Jack, from: u64, out: &mut [Frame]) {
        for w in self.wires().filter(|w| w.jack == jack) {
            w.take(from, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voltage_waits_for_the_mix_and_leaves_nothing_behind() {
        let hub = Hub {
            owner: Owner::Track(0),
            way: Way::default(),
            module: 1,
            wires: [
                Some(Wire {
                    jack: Jack::Mono(3),
                    shift: -5,
                    early: Default::default(),
                    read: Default::default(),
                    ring: OnceLock::new(),
                }),
                None,
                None,
                None,
            ],
            now: Default::default(),
            mark: Default::default(),
            keep: Default::default(),
        };
        hub.hold(100, 40);
        let wire = hub.wires[0].as_ref().unwrap();
        let mut heard = vec![];
        for block in 0..8u64 {
            (0..64).for_each(|i| hub.send(0, block * 64 + i, (block * 64 + i) as f32 / 1000.));
            let mut out = [[0.; 2]; 64];
            wire.take(block * 64, &mut out);
            heard.extend(out);
        }
        for (i, x) in heard.iter().enumerate() {
            let want = i.checked_sub(55).map_or(0., |n| n as f32 / 1000.);
            assert_eq!(*x, [want; 2], "{i}");
        }
        // The device is gone, and so is what it sent.
        let mut rest = vec![[0.; 2]; 20_000];
        rest.chunks_mut(256)
            .enumerate()
            .for_each(|(i, b)| wire.take(512 + i as u64 * 256, b));
        assert!(rest[55..].iter().all(|x| *x == [0.; 2]));
    }

    #[test]
    fn the_first_of_two_on_one_channel_has_it() {
        let lead = |module, jack| Lead {
            owner: Owner::Track(0),
            way: Way::default(),
            module,
            slot: 0,
            jack,
            shift: 0,
        };
        let all = [
            lead(1, Jack::Mono(3)),
            lead(2, Jack::Mono(3)),
            lead(3, Jack::Pair(2)),
            lead(4, Jack::Mono(5)),
        ];
        assert_eq!(kept(&all), [true, false, false, true]);
    }
}
