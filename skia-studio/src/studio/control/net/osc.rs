// SPDX-License-Identifier: GPL-3.0-or-later
//! Open Sound Control 1.0 in bytes: messages, bundles with time tags, and
//! patterns in addresses. Everything that comes in is taken to be wrong until
//! it has been looked at. Nothing here can fail in any other way than by
//! saying no.
use super::super::script::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Largest packet that is read, bundles within bundles, messages of a packet,
/// and values of a message.
pub const PACKET: usize = 8192;
const NESTED: u8 = 8;
const MESSAGES: usize = 256;
const VALUES: usize = 256;
/// Letters of an address.
pub const ADDRESS: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Text(String),
    Blob(Vec<u8>),
    Bool(bool),
    Nil,
    /// A bang, which some send for a button.
    Bang,
    Time(u64),
}
impl Arg {
    /// The number it stands for.
    pub fn num(&self) -> Option<f64> {
        Some(match self {
            Self::Int(n) => *n as f64,
            Self::Long(n) => *n as f64,
            Self::Float(n) => *n as f64,
            Self::Double(n) => *n,
            Self::Bool(b) => f64::from(*b),
            Self::Bang => 1.,
            _ => return None,
        })
        .filter(|n| n.is_finite())
    }
    /// The same for a script.
    pub fn value(&self) -> Value {
        match self {
            Self::Text(t) => Value::text(t),
            Self::Blob(b) => {
                Value::list(b.iter().map(|b| Value::Num((*b).into())).collect()).unwrap_or_default()
            }
            Self::Bool(b) => (*b).into(),
            Self::Bang => true.into(),
            Self::Float(n) => Value::from(*n),
            other => other.num().map_or(Value::None, Value::Num),
        }
    }
    /// A value of a script: whole numbers as such, and others with a point.
    pub fn of(v: &Value) -> Vec<Self> {
        vec![match v {
            Value::None => Self::Nil,
            Value::Bool(b) => Self::Int((*b).into()),
            Value::Num(n) if n.fract() == 0. && n.abs() < 2e9 => Self::Int(*n as i32),
            Value::Num(n) => Self::Float(*n as f32),
            Value::Text(t) => Self::Text(t.to_string()),
            Value::List(l) => return l.items.iter().take(VALUES).flat_map(Self::of).collect(),
        }]
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub address: String,
    pub args: Vec<Arg>,
}
impl Message {
    pub fn new(address: impl Into<String>, args: Vec<Arg>) -> Self {
        Self {
            address: address.into(),
            args,
        }
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn four(&mut self) -> Option<[u8; 4]> {
        self.take(4)?.try_into().ok()
    }
    fn eight(&mut self) -> Option<[u8; 8]> {
        self.take(8)?.try_into().ok()
    }
    /// A text up to its zero, filled up to four.
    fn text(&mut self) -> Option<&'a str> {
        let end = self.0.iter().position(|b| *b == 0)?;
        let whole = self.take((end + 4) & !3)?;
        if whole[end..].iter().any(|b| *b != 0) {
            return None;
        }
        std::str::from_utf8(&whole[..end]).ok()
    }
}
/// The messages of a packet with the time tag of each. None for anything that
/// is not one from end to end.
pub fn read(packet: &[u8]) -> Option<Vec<(u64, Message)>> {
    if packet.len() > PACKET || packet.is_empty() || !packet.len().is_multiple_of(4) {
        return None;
    }
    let mut out = vec![];
    element(packet, NOW, 0, &mut out)?;
    Some(out)
}
/// The tag for at once.
pub const NOW: u64 = 1;
fn element(bytes: &[u8], tag: u64, deep: u8, out: &mut Vec<(u64, Message)>) -> Option<()> {
    let mut r = Reader(bytes);
    if !bytes.starts_with(b"#bundle\0") {
        out.push((tag, message(&mut r)?));
        return (out.len() <= MESSAGES).then_some(());
    }
    if deep >= NESTED {
        return None;
    }
    r.take(8)?;
    let tag = u64::from_be_bytes(r.eight()?);
    while !r.0.is_empty() {
        let n = u32::from_be_bytes(r.four()?) as usize;
        if !n.is_multiple_of(4) || n == 0 {
            return None;
        }
        element(r.take(n)?, tag, deep + 1, out)?;
    }
    Some(())
}
fn message(r: &mut Reader<'_>) -> Option<Message> {
    let address = r.text()?;
    let fine = address.starts_with('/')
        && address.len() <= ADDRESS
        && address.bytes().all(|b| (33..127).contains(&b));
    if !fine {
        return None;
    }
    let mut args = vec![];
    // Old programs leave the types out where there is nothing to say.
    if !r.0.is_empty() {
        let types = r.text()?.strip_prefix(',')?;
        if types.len() > VALUES {
            return None;
        }
        let mut open = 0;
        for t in types.bytes() {
            args.push(match t {
                b'i' => Arg::Int(i32::from_be_bytes(r.four()?)),
                b'f' => Arg::Float(f32::from_be_bytes(r.four()?)),
                b's' | b'S' => Arg::Text(r.text()?.into()),
                b'b' => {
                    let n = u32::from_be_bytes(r.four()?) as usize;
                    if n > PACKET {
                        return None;
                    }
                    let whole = r.take((n + 3) & !3)?;
                    Arg::Blob(whole[..n].into())
                }
                b'h' => Arg::Long(i64::from_be_bytes(r.eight()?)),
                b'd' => Arg::Double(f64::from_be_bytes(r.eight()?)),
                b't' => Arg::Time(u64::from_be_bytes(r.eight()?)),
                b'c' => {
                    let c = char::from_u32(u32::from_be_bytes(r.four()?))?;
                    Arg::Text(c.into())
                }
                b'r' | b'm' => Arg::Blob(r.four()?.into()),
                b'T' => Arg::Bool(true),
                b'F' => Arg::Bool(false),
                b'N' => Arg::Nil,
                b'I' => Arg::Bang,
                // Lists are read as if they were not there.
                b'[' => {
                    open += 1;
                    continue;
                }
                b']' if open > 0 => {
                    open -= 1;
                    continue;
                }
                _ => return None,
            });
        }
        if open > 0 {
            return None;
        }
    }
    r.0.is_empty().then(|| Message {
        address: address.into(),
        args,
    })
}
fn put(out: &mut Vec<u8>, text: &str) {
    out.extend(text.bytes().filter(|b| *b != 0));
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
pub fn write(m: &Message) -> Vec<u8> {
    let mut out = vec![];
    put(&mut out, &m.address);
    let types = m.args.iter().map(|a| match a {
        Arg::Int(_) => 'i',
        Arg::Long(_) => 'h',
        Arg::Float(_) => 'f',
        Arg::Double(_) => 'd',
        Arg::Text(_) => 's',
        Arg::Blob(_) => 'b',
        Arg::Bool(true) => 'T',
        Arg::Bool(false) => 'F',
        Arg::Nil => 'N',
        Arg::Bang => 'I',
        Arg::Time(_) => 't',
    });
    put(
        &mut out,
        &std::iter::once(',').chain(types).collect::<String>(),
    );
    for a in &m.args {
        match a {
            Arg::Int(n) => out.extend(n.to_be_bytes()),
            Arg::Long(n) => out.extend(n.to_be_bytes()),
            Arg::Float(n) => out.extend(n.to_be_bytes()),
            Arg::Double(n) => out.extend(n.to_be_bytes()),
            Arg::Time(n) => out.extend(n.to_be_bytes()),
            Arg::Text(t) => put(&mut out, t),
            Arg::Blob(b) => {
                out.extend((b.len() as u32).to_be_bytes());
                out.extend(b);
                while out.len() % 4 != 0 {
                    out.push(0);
                }
            }
            Arg::Bool(_) | Arg::Nil | Arg::Bang => {}
        }
    }
    out
}
/// Several messages as one packet, each no larger than what is read. Messages
/// that are too large by themselves are left out.
pub fn bundles(all: &[Message]) -> Vec<Vec<u8>> {
    let head = || {
        let mut b = b"#bundle\0".to_vec();
        b.extend(NOW.to_be_bytes());
        b
    };
    // What goes through most networks in one piece.
    const PIECE: usize = 1400;
    let mut out = vec![];
    let mut now = head();
    for m in all {
        let bytes = write(m);
        if bytes.len() + 20 > PACKET {
            continue;
        }
        if now.len() > 16 && now.len() + 4 + bytes.len() > PIECE {
            out.push(std::mem::replace(&mut now, head()));
        }
        now.extend((bytes.len() as u32).to_be_bytes());
        now.extend(bytes);
    }
    if now.len() > 16 {
        out.push(now);
    }
    out
}
/// Seconds from 1900 to 1970.
const EPOCH: u64 = 2_208_988_800;
/// How long it is until a time tag. None for at once and for the past.
pub fn wait(tag: u64, now: SystemTime) -> Option<Duration> {
    if tag == NOW {
        return None;
    }
    let part = (tag & 0xffff_ffff) as f64 / 4_294_967_296.;
    let at = Duration::from_secs(tag >> 32).checked_add(Duration::from_secs_f64(part))?;
    let now = now.duration_since(UNIX_EPOCH).ok()? + Duration::from_secs(EPOCH);
    at.checked_sub(now).filter(|d| !d.is_zero())
}
/// The tag of a moment.
#[cfg(test)]
pub fn tag(at: SystemTime) -> u64 {
    let d = at.duration_since(UNIX_EPOCH).unwrap();
    let part = (d.subsec_nanos() as f64 / 1e9 * 4_294_967_296.) as u64;
    (d.as_secs() + EPOCH) << 32 | part
}

/// Whether an address has anything in it that stands for others.
pub fn wild(address: &str) -> bool {
    address.contains(['*', '?', '[', '{'])
}
/// Whether an address fits a pattern, part by part. `*` never goes over a
/// slash. A pattern that would take for ever fits nothing.
pub fn fits(pattern: &str, address: &str) -> bool {
    let (mut a, mut b) = (pattern.split('/'), address.split('/'));
    let mut left = 20_000;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(p), Some(x)) if part(p.as_bytes(), x.as_bytes(), &mut left) => {}
            _ => return false,
        }
    }
}
/// The same for what is between two slashes.
pub fn part(p: &[u8], x: &[u8], left: &mut u32) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    let Some((first, rest)) = p.split_first() else {
        return x.is_empty();
    };
    match first {
        b'*' => (0..=x.len()).any(|n| part(rest, &x[n..], left)),
        b'?' => !x.is_empty() && part(rest, &x[1..], left),
        b'[' => {
            let Some(end) = rest.iter().position(|b| *b == b']') else {
                return false;
            };
            let (set, rest) = (&rest[..end], &rest[end + 1..]);
            let Some((c, x)) = x.split_first() else {
                return false;
            };
            let (not, set) = match set.split_first() {
                Some((b'!', set)) => (true, set),
                _ => (false, set),
            };
            let mut has = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == b'-' {
                    has |= (set[i]..=set[i + 2]).contains(c);
                    i += 3;
                } else {
                    has |= set[i] == *c;
                    i += 1;
                }
            }
            has != not && part(rest, x, left)
        }
        b'{' => {
            let Some(end) = rest.iter().position(|b| *b == b'}') else {
                return false;
            };
            let (all, rest) = (&rest[..end], &rest[end + 1..]);
            let mut all = all.split(|b| *b == b',');
            all.any(|w| x.starts_with(w) && part(rest, &x[w.len()..], left))
        }
        c => x.first() == Some(c) && part(rest, &x[1..], left),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_go_out_and_come_back_byte_for_byte() {
        let m = Message::new("/oscillator/4/frequency", vec![Arg::Float(440.)]);
        let bytes = write(&m);
        // The first example of the public description.
        let want = b"/oscillator/4/frequency\0,f\0\0\x43\xdc\0\0";
        assert_eq!(bytes, want);
        let all = vec![
            Arg::Int(1000),
            Arg::Int(-1),
            Arg::Text("hello".into()),
            Arg::Float(1.234),
            Arg::Float(5.678),
            Arg::Blob(vec![1, 2, 3, 4, 5]),
            Arg::Long(1 << 40),
            Arg::Double(0.1),
            Arg::Bool(true),
            Arg::Bool(false),
            Arg::Nil,
            Arg::Bang,
            Arg::Time(77),
        ];
        let m = Message::new("/foo", all);
        assert_eq!(read(&write(&m)), Some(vec![(NOW, m.clone())]));
        let (a, b) = (
            Message::new("/a", vec![]),
            Message::new("/b", vec![Arg::Int(2)]),
        );
        let packets = bundles(&[a.clone(), b.clone()]);
        assert_eq!(packets.len(), 1);
        assert_eq!(read(&packets[0]), Some(vec![(NOW, a), (NOW, b)]));
        // Bundles in bundles keep their own time.
        let mut outer = b"#bundle\0".to_vec();
        outer.extend(5u64.to_be_bytes());
        let mut inner = b"#bundle\0".to_vec();
        inner.extend(9u64.to_be_bytes());
        let x = write(&Message::new("/x", vec![]));
        inner.extend((x.len() as u32).to_be_bytes());
        inner.extend(&x);
        for part in [&x, &inner] {
            outer.extend((part.len() as u32).to_be_bytes());
            outer.extend(part);
        }
        let tags: Vec<u64> = read(&outer).unwrap().iter().map(|m| m.0).collect();
        assert_eq!(tags, [5, 9]);
    }

    #[test]
    fn broken_packets_are_refused_and_nothing_worse() {
        let good = write(&Message::new(
            "/foo",
            vec![Arg::Text("abc".into()), Arg::Int(1)],
        ));
        assert!(read(&good).is_some());
        // Its first eight bytes are a message by themselves.
        for n in (0..good.len()).filter(|n| *n != 8) {
            assert!(read(&good[..n]).is_none(), "cut at {n}");
        }
        let bad: [&[u8]; 8] = [
            b"",
            b"foo\0",
            b"/foo\0\0\0\0,q\0\0",
            b"/foo\0\0\0\0xi\0\0\0\0\0\0",
            b"/a b\0\0\0\0",
            b"/foo\0\0\0\0,b\0\0\xff\xff\xff\xff",
            b"#bundle\0\0\0\0\0\0\0\0\x01\xff\xff\xff\xfc",
            b"/foo\0\0\0\0,[i\0\0\0\0\x01",
        ];
        for b in bad {
            assert_eq!(read(b), None, "{b:?}");
        }
        // Too large, and nested too deep.
        assert_eq!(read(&vec![b'/'; PACKET + 4]), None);
        let mut deep = write(&Message::new("/x", vec![]));
        for _ in 0..20 {
            let mut b = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
            b.extend((deep.len() as u32).to_be_bytes());
            b.extend(&deep);
            deep = b;
        }
        assert_eq!(read(&deep), None);
        // Noise, the same every time.
        let mut x = 1u64;
        for _ in 0..20_000 {
            let mut b = good.clone();
            for _ in 0..3 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let n = b.len();
                b[(x >> 33) as usize % n] = (x >> 20) as u8;
            }
            let _ = read(&b);
        }
    }

    #[test]
    fn patterns_fit_what_they_should() {
        for (p, x, want) in [
            ("/a/b", "/a/b", true),
            ("/a/*", "/a/bcd", true),
            ("/a/*", "/a/b/c", false),
            ("/*/level", "/track/level", true),
            ("/bank/track/[1-3]/mute", "/bank/track/2/mute", true),
            ("/bank/track/[1-3]/mute", "/bank/track/4/mute", false),
            ("/bank/track/[!1-3]/mute", "/bank/track/4/mute", true),
            ("/{play,stop}", "/stop", true),
            ("/{play,stop}", "/record", false),
            ("/tr?ck", "/track", true),
            ("/a*c*e", "/abcde", true),
            ("/a[", "/a[", false),
            ("/a{b", "/ab", false),
        ] {
            assert_eq!(fits(p, x), want, "{p} {x}");
        }
        // One that is made to take for ever comes back at once.
        let began = crate::audio::pace::Watch::start();
        let evil = format!("/{}b", "*a".repeat(60));
        assert!(!fits(&evil, &format!("/{}", "a".repeat(200))));
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn time_tags_say_how_long_to_wait() {
        let now = SystemTime::now();
        assert_eq!(wait(NOW, now), None);
        assert_eq!(wait(tag(now - Duration::from_secs(5)), now), None);
        let d = wait(tag(now + Duration::from_millis(250)), now).unwrap();
        assert!((d.as_secs_f64() - 0.25).abs() < 1e-6, "{d:?}");
        assert!(wait(u64::MAX, now).is_some());
    }
}
