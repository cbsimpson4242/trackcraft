// SPDX-License-Identifier: GPL-3.0-or-later
//! The message bus of the desktop, as little of it as speaking to a screen
//! reader takes: values with their signatures, messages in both byte orders,
//! and a connection over a local socket. Nothing here knows the program.
//! Everything that comes in is checked against its length before it is read.
use anyhow::{bail, ensure, Context, Result};
use std::{
    io::{BufReader, Read, Write},
    os::{
        linux::net::SocketAddrExt,
        unix::{
            fs::MetadataExt,
            net::{SocketAddr, UnixStream},
        },
    },
    time::Duration,
};

/// Larger than any message that is sent for a tree of this size.
const LARGEST: usize = 16 << 20;
/// Variants in variants, structures in lists. The bus allows 64.
const DEEPEST: u32 = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Sig(String),
    /// The signature of what is in it, which an empty one has too.
    List(String, Vec<Arg>),
    Group(Vec<Arg>),
    Pair(Box<Arg>, Box<Arg>),
    Any(Box<Arg>),
}
impl From<&str> for Arg {
    fn from(s: &str) -> Self {
        Self::Str(s.into())
    }
}
impl From<String> for Arg {
    fn from(s: String) -> Self {
        Self::Str(s)
    }
}
impl From<i32> for Arg {
    fn from(n: i32) -> Self {
        Self::I32(n)
    }
}
impl From<u32> for Arg {
    fn from(n: u32) -> Self {
        Self::U32(n)
    }
}
impl From<bool> for Arg {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<f64> for Arg {
    fn from(n: f64) -> Self {
        Self::F64(n)
    }
}
impl Arg {
    pub fn any(of: impl Into<Arg>) -> Self {
        Self::Any(Box::new(of.into()))
    }
    pub fn strings<T: AsRef<str>>(all: impl IntoIterator<Item = T>) -> Self {
        let all = all.into_iter().map(|s| s.as_ref().into()).collect();
        Self::List("s".into(), all)
    }
    /// Words with words, as attributes are.
    pub fn words(all: impl IntoIterator<Item = (String, String)>) -> Self {
        let pair = |(a, b): (String, String)| Self::Pair(Box::new(a.into()), Box::new(b.into()));
        Self::List("{ss}".into(), all.into_iter().map(pair).collect())
    }
    /// Names with values of any kind, as properties are.
    pub fn named(all: impl IntoIterator<Item = (String, Arg)>) -> Self {
        let pair = |(a, b): (String, Arg)| Self::Pair(Box::new(a.into()), Box::new(Self::any(b)));
        Self::List("{sv}".into(), all.into_iter().map(pair).collect())
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Str(s) | Self::Path(s) | Self::Sig(s) => Some(s),
            Self::Any(a) => a.text(),
            _ => None,
        }
    }
    pub fn whole(&self) -> Option<i64> {
        Some(match self {
            Self::Byte(n) => *n as i64,
            Self::I16(n) => *n as i64,
            Self::U16(n) => *n as i64,
            Self::I32(n) => *n as i64,
            Self::U32(n) => *n as i64,
            Self::I64(n) => *n,
            Self::U64(n) => i64::try_from(*n).ok()?,
            Self::Any(a) => return a.whole(),
            _ => return None,
        })
    }
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::F64(n) => Some(*n),
            Self::Any(a) => a.number(),
            _ => self.whole().map(|n| n as f64),
        }
    }
    pub fn switch(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Any(a) => a.switch(),
            _ => None,
        }
    }
    pub fn items(&self) -> &[Arg] {
        match self {
            Self::List(_, all) | Self::Group(all) => all,
            Self::Any(a) => a.items(),
            _ => &[],
        }
    }
    pub fn sign(&self, out: &mut String) {
        match self {
            Self::Byte(_) => out.push('y'),
            Self::Bool(_) => out.push('b'),
            Self::I16(_) => out.push('n'),
            Self::U16(_) => out.push('q'),
            Self::I32(_) => out.push('i'),
            Self::U32(_) => out.push('u'),
            Self::I64(_) => out.push('x'),
            Self::U64(_) => out.push('t'),
            Self::F64(_) => out.push('d'),
            Self::Str(_) => out.push('s'),
            Self::Path(_) => out.push('o'),
            Self::Sig(_) => out.push('g'),
            Self::List(of, _) => {
                out.push('a');
                out.push_str(of);
            }
            Self::Group(all) => {
                out.push('(');
                all.iter().for_each(|a| a.sign(out));
                out.push(')');
            }
            Self::Pair(a, b) => {
                out.push('{');
                a.sign(out);
                b.sign(out);
                out.push('}');
            }
            Self::Any(_) => out.push('v'),
        }
    }
    fn write(&self, out: &mut Vec<u8>) {
        let word = |out: &mut Vec<u8>, s: &str| {
            pad(out, 4);
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s.as_bytes());
            out.push(0);
        };
        match self {
            Self::Byte(n) => out.push(*n),
            Self::Bool(b) => Self::U32(*b as u32).write(out),
            Self::I16(n) => Self::U16(*n as u16).write(out),
            Self::U16(n) => {
                pad(out, 2);
                out.extend(n.to_le_bytes());
            }
            Self::I32(n) => Self::U32(*n as u32).write(out),
            Self::U32(n) => {
                pad(out, 4);
                out.extend(n.to_le_bytes());
            }
            Self::I64(n) => Self::U64(*n as u64).write(out),
            Self::U64(n) => {
                pad(out, 8);
                out.extend(n.to_le_bytes());
            }
            Self::F64(n) => Self::U64(n.to_bits()).write(out),
            // A nought would end the text early for others, and the bus would
            // hang up on it.
            Self::Str(s) if s.contains('\0') => word(out, &s.replace('\0', "")),
            Self::Str(s) | Self::Path(s) => word(out, s),
            Self::Sig(s) => {
                out.push(s.len() as u8);
                out.extend(s.as_bytes());
                out.push(0);
            }
            Self::List(of, all) => {
                pad(out, 4);
                let at = out.len();
                out.extend([0; 4]);
                pad(out, align(of));
                let from = out.len();
                all.iter().for_each(|a| a.write(out));
                let n = (out.len() - from) as u32;
                out[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
            Self::Group(all) => {
                pad(out, 8);
                all.iter().for_each(|a| a.write(out));
            }
            Self::Pair(a, b) => {
                pad(out, 8);
                a.write(out);
                b.write(out);
            }
            Self::Any(a) => {
                let mut of = String::new();
                a.sign(&mut of);
                Self::Sig(of).write(out);
                a.write(out);
            }
        }
    }
}
fn pad(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}
fn align(of: &str) -> usize {
    match of.as_bytes().first() {
        Some(b'y' | b'g' | b'v') => 1,
        Some(b'n' | b'q') => 2,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        _ => 4,
    }
}
/// Cut the first whole type off a signature.
fn first(of: &str) -> Result<(&str, &str)> {
    let b = of.as_bytes();
    let mut i = 0;
    while b.get(i) == Some(&b'a') {
        i += 1;
    }
    let (open, close) = match b.get(i) {
        Some(b'(') => (b'(', b')'),
        Some(b'{') => (b'{', b'}'),
        Some(c) if b"ybnqiuxtdsogv".contains(c) => return Ok(of.split_at(i + 1)),
        _ => bail!("A signature that is none"),
    };
    let mut deep = 0;
    for (j, c) in b.iter().enumerate().skip(i) {
        deep += (*c == open) as i32 - (*c == close) as i32;
        if deep == 0 {
            // One without anything in it would take no room, and a list of
            // them never ends.
            ensure!(j > i + 1, "A structure of nothing");
            return Ok(of.split_at(j + 1));
        }
    }
    bail!("A signature that does not end")
}

struct Reader<'a> {
    from: &'a [u8],
    at: usize,
    big: bool,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).context("Too long")?;
        let got = self.from.get(self.at..end).context("Cut short")?;
        self.at = end;
        Ok(got)
    }
    fn pad(&mut self, to: usize) -> Result<()> {
        let to = self.at.next_multiple_of(to);
        self.take(to - self.at).map(|_| ())
    }
    fn u16(&mut self) -> Result<u16> {
        self.pad(2)?;
        let b = self.take(2)?.try_into()?;
        Ok(match self.big {
            true => u16::from_be_bytes(b),
            false => u16::from_le_bytes(b),
        })
    }
    fn u32(&mut self) -> Result<u32> {
        self.pad(4)?;
        let b = self.take(4)?.try_into()?;
        Ok(match self.big {
            true => u32::from_be_bytes(b),
            false => u32::from_le_bytes(b),
        })
    }
    fn u64(&mut self) -> Result<u64> {
        self.pad(8)?;
        let b = self.take(8)?.try_into()?;
        Ok(match self.big {
            true => u64::from_be_bytes(b),
            false => u64::from_le_bytes(b),
        })
    }
    fn word(&mut self, n: usize) -> Result<String> {
        let s = std::str::from_utf8(self.take(n)?)?.to_string();
        self.take(1)?;
        Ok(s)
    }
    fn read(&mut self, of: &str, deep: u32) -> Result<Arg> {
        ensure!(deep < DEEPEST, "Too deep");
        Ok(match of.as_bytes()[0] {
            b'y' => Arg::Byte(self.take(1)?[0]),
            b'b' => Arg::Bool(self.u32()? != 0),
            b'n' => Arg::I16(self.u16()? as i16),
            b'q' => Arg::U16(self.u16()?),
            b'i' => Arg::I32(self.u32()? as i32),
            b'u' => Arg::U32(self.u32()?),
            b'x' => Arg::I64(self.u64()? as i64),
            b't' => Arg::U64(self.u64()?),
            b'd' => Arg::F64(f64::from_bits(self.u64()?)),
            c @ (b's' | b'o') => {
                let n = self.u32()? as usize;
                let s = self.word(n)?;
                if c == b's' {
                    Arg::Str(s)
                } else {
                    Arg::Path(s)
                }
            }
            b'g' => {
                let n = self.take(1)?[0] as usize;
                Arg::Sig(self.word(n)?)
            }
            b'v' => {
                let n = self.take(1)?[0] as usize;
                let of = self.word(n)?;
                let (one, rest) = first(&of)?;
                ensure!(rest.is_empty(), "A variant of several");
                Arg::Any(Box::new(self.read(one, deep + 1)?))
            }
            b'a' => {
                let of = &of[1..];
                let n = self.u32()? as usize;
                self.pad(align(of))?;
                let end = self.at.checked_add(n).context("Too long")?;
                ensure!(end <= self.from.len(), "Cut short");
                let mut all = vec![];
                while self.at < end {
                    all.push(self.read(of, deep + 1)?);
                }
                ensure!(self.at == end, "A list that does not end where it says");
                Arg::List(of.into(), all)
            }
            b'(' => {
                self.pad(8)?;
                Arg::Group(self.all(&of[1..of.len() - 1], deep + 1)?)
            }
            b'{' => {
                self.pad(8)?;
                let mut two = self.all(&of[1..of.len() - 1], deep + 1)?.into_iter();
                let (Some(a), Some(b), None) = (two.next(), two.next(), two.next()) else {
                    bail!("A pair that is none");
                };
                Arg::Pair(Box::new(a), Box::new(b))
            }
            _ => bail!("A type that nobody knows"),
        })
    }
    fn all(&mut self, mut of: &str, deep: u32) -> Result<Vec<Arg>> {
        let mut all = vec![];
        while !of.is_empty() {
            let (one, rest) = first(of)?;
            all.push(self.read(one, deep)?);
            of = rest;
        }
        Ok(all)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Call,
    Reply,
    Error,
    Signal,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: Kind,
    /// Nobody waits for an answer.
    pub quiet: bool,
    /// Do not start a program to answer it.
    pub asleep: bool,
    pub serial: u32,
    pub answers: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub to: String,
    pub from: String,
    pub body: Vec<Arg>,
}
impl Message {
    pub fn call(to: &str, path: &str, interface: &str, member: &str) -> Self {
        Self {
            to: to.into(),
            path: path.into(),
            interface: interface.into(),
            member: member.into(),
            ..Self::default()
        }
    }
    pub fn signal(path: &str, interface: &str, member: &str) -> Self {
        Self {
            kind: Kind::Signal,
            quiet: true,
            ..Self::call("", path, interface, member)
        }
    }
    pub fn with(mut self, body: impl IntoIterator<Item = Arg>) -> Self {
        self.body.extend(body);
        self
    }
    pub fn answer(&self, body: impl IntoIterator<Item = Arg>) -> Self {
        Self {
            kind: Kind::Reply,
            quiet: true,
            answers: self.serial,
            to: self.from.clone(),
            ..Self::default()
        }
        .with(body)
    }
    pub fn refuse(&self, error: &str, why: &str) -> Self {
        Self {
            kind: Kind::Error,
            error: format!("org.freedesktop.DBus.Error.{error}"),
            ..self.answer([why.into()])
        }
    }
    pub fn arg(&self, i: usize) -> Option<&Arg> {
        self.body.get(i)
    }
    pub fn text(&self, i: usize) -> &str {
        self.arg(i).and_then(Arg::text).unwrap_or_default()
    }
    pub fn whole(&self, i: usize) -> i64 {
        self.arg(i).and_then(Arg::whole).unwrap_or_default()
    }
    pub fn write(&self) -> Vec<u8> {
        let mut body = vec![];
        let mut of = String::new();
        for a in &self.body {
            a.sign(&mut of);
            a.write(&mut body);
        }
        let mut fields = vec![];
        let mut field = |code: u8, a: Arg| {
            fields.push(Arg::Group(vec![Arg::Byte(code), Arg::any(a)]));
        };
        for (code, s) in [
            (2, &self.interface),
            (3, &self.member),
            (4, &self.error),
            (6, &self.to),
        ] {
            if !s.is_empty() {
                field(code, s.as_str().into());
            }
        }
        if !self.path.is_empty() {
            field(1, Arg::Path(self.path.clone()));
        }
        if self.answers != 0 {
            field(5, self.answers.into());
        }
        if !of.is_empty() {
            field(8, Arg::Sig(of));
        }
        let kind = match self.kind {
            Kind::Call => 1,
            Kind::Reply => 2,
            Kind::Error => 3,
            Kind::Signal => 4,
        };
        let flags = self.quiet as u8 | (self.asleep as u8) << 1;
        let mut out = vec![b'l', kind, flags, 1];
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(self.serial.to_le_bytes());
        Arg::List("(yv)".into(), fields).write(&mut out);
        pad(&mut out, 8);
        out.extend(body);
        out
    }
    /// How long the whole message is that begins with these sixteen bytes.
    fn length(head: &[u8; 16]) -> Result<usize> {
        let mut r = Reader {
            from: head,
            at: 4,
            big: head[0] == b'B',
        };
        ensure!(matches!(head[0], b'l' | b'B'), "Not a message");
        let body = r.u32()? as usize;
        r.u32()?;
        let fields = r.u32()? as usize;
        ensure!(body <= LARGEST && fields <= LARGEST, "Too long");
        Ok((16 + fields).next_multiple_of(8) + body)
    }
    pub fn read(from: &[u8]) -> Result<Self> {
        let mut r = Reader {
            from,
            at: 0,
            big: from.first() == Some(&b'B'),
        };
        let head = r.take(4)?;
        let mut m = Self {
            kind: match head[1] {
                1 => Kind::Call,
                2 => Kind::Reply,
                3 => Kind::Error,
                4 => Kind::Signal,
                _ => bail!("A message of no known kind"),
            },
            quiet: head[2] & 1 != 0,
            asleep: head[2] & 2 != 0,
            ..Self::default()
        };
        let body = r.u32()? as usize;
        m.serial = r.u32()?;
        let fields = r.read("a(yv)", 0)?;
        let mut of = String::new();
        for f in fields.items() {
            let [code, v] = f.items() else {
                bail!("A field that is none")
            };
            let s = || v.text().unwrap_or_default().to_string();
            match code.whole() {
                Some(1) => m.path = s(),
                Some(2) => m.interface = s(),
                Some(3) => m.member = s(),
                Some(4) => m.error = s(),
                Some(5) => m.answers = v.whole().unwrap_or(0) as u32,
                Some(6) => m.to = s(),
                Some(7) => m.from = s(),
                Some(8) => of = s(),
                _ => {}
            }
        }
        r.pad(8)?;
        // Places in the body count from its beginning.
        let mut r = Reader {
            from: r.take(body)?,
            at: 0,
            big: r.big,
        };
        m.body = r.all(&of, 0)?;
        Ok(m)
    }
}

/// The places that an address names, in the order to be tried.
fn places(address: &str) -> Vec<Result<SocketAddr>> {
    let plain = |s: &str| {
        // Anything beside plain letters is written as two digits.
        let mut out = vec![];
        let mut b = s.bytes();
        while let Some(c) = b.next() {
            if c == b'%' {
                let two = [b.next()?, b.next()?];
                out.push(u8::from_str_radix(std::str::from_utf8(&two).ok()?, 16).ok()?);
            } else {
                out.push(c);
            }
        }
        Some(out)
    };
    let one = |place: &str| -> Option<Result<SocketAddr>> {
        let of = place.strip_prefix("unix:")?;
        of.split(',').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            let v = plain(v)?;
            match k {
                "path" => {
                    use std::os::unix::ffi::OsStrExt;
                    let path = std::ffi::OsStr::from_bytes(&v);
                    Some(SocketAddr::from_pathname(path).context("Not a path for a socket"))
                }
                "abstract" => {
                    Some(SocketAddr::from_abstract_name(v).context("Not a name for a socket"))
                }
                _ => None,
            }
        })
    };
    address.split(';').filter_map(one).collect()
}

/// The half of a connection that sends. The other half is in `Ear`.
pub struct Line {
    socket: UnixStream,
    serial: u32,
    /// The name that the bus gave.
    pub name: String,
}
/// The half that listens, on a thread of its own.
pub struct Ear {
    socket: BufReader<UnixStream>,
}
impl Ear {
    pub fn next(&mut self) -> Result<Message> {
        let mut head = [0; 16];
        self.socket.read_exact(&mut head)?;
        let all = Message::length(&head)?;
        let mut whole = head.to_vec();
        whole.resize(all, 0);
        self.socket.read_exact(&mut whole[16..])?;
        Message::read(&whole)
    }
}
impl Line {
    pub fn open(address: &str) -> Result<(Self, Ear)> {
        let mut last = anyhow::anyhow!("The address of the message bus names no local socket");
        for place in places(address) {
            match place.and_then(Self::at) {
                Ok(both) => return Ok(both),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
    fn at(place: SocketAddr) -> Result<(Self, Ear)> {
        let mut socket = UnixStream::connect_addr(&place)?;
        // Nobody waits forever for a bus that has stopped.
        let long = Some(Duration::from_secs(3));
        socket.set_read_timeout(long)?;
        socket.set_write_timeout(long)?;
        // The bus knows who is at the other end of a local socket, and only
        // wants to hear the same.
        let who = std::fs::metadata("/proc/self")?.uid().to_string();
        let who: String = who.bytes().map(|b| format!("{b:02x}")).collect();
        socket.write_all(format!("\0AUTH EXTERNAL {who}\r\n").as_bytes())?;
        let mut said = vec![];
        while !said.ends_with(b"\r\n") {
            ensure!(said.len() < 512, "The message bus says too much");
            let mut one = [0];
            socket.read_exact(&mut one)?;
            said.push(one[0]);
        }
        ensure!(said.starts_with(b"OK "), "The message bus refuses");
        socket.write_all(b"BEGIN\r\n")?;
        let mut ear = Ear {
            socket: BufReader::new(socket.try_clone()?),
        };
        let mut line = Self {
            socket,
            serial: 0,
            name: String::new(),
        };
        let hello = line.send(Message::call(BUS, "/org/freedesktop/DBus", BUS, "Hello"))?;
        loop {
            let m = ear.next()?;
            if m.answers == hello {
                ensure!(m.kind == Kind::Reply, "The message bus refuses");
                line.name = m.text(0).into();
                break;
            }
        }
        line.socket.set_read_timeout(None)?;
        Ok((line, ear))
    }
    /// Send it, and give back the number that an answer names.
    pub fn send(&mut self, mut m: Message) -> Result<u32> {
        self.serial = self.serial.wrapping_add(1).max(1);
        m.serial = self.serial;
        self.socket.write_all(&m.write())?;
        Ok(self.serial)
    }
}
impl Drop for Line {
    fn drop(&mut self) {
        // Which ends the thread that listens.
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}
/// The bus itself, which answers under this name.
pub const BUS: &str = "org.freedesktop.DBus";

#[cfg(test)]
mod tests {
    use super::*;

    fn one_of_each() -> Vec<Arg> {
        vec![
            Arg::Byte(7),
            Arg::Bool(true),
            Arg::I16(-3),
            Arg::U16(60000),
            Arg::I32(-70000),
            Arg::U32(4_000_000_000),
            Arg::I64(-5_000_000_000),
            Arg::U64(u64::MAX),
            Arg::F64(0.1),
            "Größe • 12".into(),
            Arg::Path("/a/b".into()),
            Arg::Sig("a{sv}".into()),
            Arg::strings(["one", "", "three"]),
            Arg::List("(so)".into(), vec![]),
            Arg::Group(vec![Arg::Byte(1), Arg::F64(2.), "x".into()]),
            Arg::named([
                ("list".to_string(), Arg::List("u".into(), vec![1u32.into()])),
                ("deep".to_string(), Arg::any(Arg::any(false))),
            ]),
        ]
    }
    #[test]
    fn a_message_comes_back_as_it_was_sent() {
        let mut m = Message::call(":1.5", "/some/where", "a.b.C", "Do").with(one_of_each());
        m.serial = 9;
        m.asleep = true;
        let bytes = m.write();
        let head = bytes[..16].try_into().unwrap();
        assert_eq!(Message::length(&head).unwrap(), bytes.len());
        assert_eq!(Message::read(&bytes).unwrap(), m);
        let mut no = m.refuse("Failed", "Not now");
        no.serial = 10;
        assert_eq!(Message::read(&no.write()).unwrap(), no);
    }
    #[test]
    fn a_message_in_the_other_byte_order_is_read() {
        // A reply to number 3 with one number and one word, written out.
        let mut b = vec![b'B', 2, 1, 1, 0, 0, 0, 11, 0, 0, 0, 4, 0, 0, 0, 16];
        b.extend([5, 1, b'u', 0, 0, 0, 0, 3]);
        b.extend([8, 1, b'g', 0, 2, b'u', b's', 0]);
        b.extend([0, 0, 1, 0, 0, 0, 0, 2, b'h', b'i', 0]);
        let m = Message::read(&b).unwrap();
        assert_eq!((m.kind, m.serial, m.answers), (Kind::Reply, 4, 3));
        assert_eq!(m.body, [Arg::U32(256), "hi".into()]);
    }
    #[test]
    fn broken_messages_are_refused_and_never_crash() {
        let m = Message::call("a.b", "/c", "d.e", "F").with(one_of_each());
        let good = m.write();
        for n in 0..good.len() {
            assert!(Message::read(&good[..n]).is_err(), "{n} bytes");
        }
        // Any one byte wrong may be refused or give something else.
        for i in 0..good.len() {
            for v in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[i] = v;
                let _ = Message::read(&bad);
                let _ = Message::length(&bad[..16].try_into().unwrap());
            }
        }
        let mut deep: Arg = 1u32.into();
        for _ in 0..40 {
            deep = Arg::any(deep);
        }
        assert!(Message::read(&m.answer([deep]).write()).is_err());
        // A list of things that take no room would never end.
        for nothing in ["()", "(())", "{}", "a"] {
            let list = Arg::List(nothing.into(), vec![1u32.into(), 2u32.into()]);
            assert!(
                Message::read(&m.answer([list]).write()).is_err(),
                "{nothing}"
            );
        }
    }
    #[test]
    fn addresses_are_taken_apart() {
        let all = |a: &str| -> Vec<String> {
            let name = |p: Result<SocketAddr>| {
                let p = p.unwrap();
                let plain = p.as_pathname().map(|p| p.display().to_string());
                plain.unwrap_or_else(|| {
                    format!(
                        "@{}",
                        String::from_utf8_lossy(p.as_abstract_name().unwrap())
                    )
                })
            };
            places(a).into_iter().map(name).collect()
        };
        assert_eq!(all("unix:path=/run/bus,guid=12"), ["/run/bus"]);
        assert_eq!(
            all("unix:guid=1,path=/a%20b;unix:abstract=x/y"),
            ["/a b", "@x/y"]
        );
        assert!(all("tcp:host=127.0.0.1,port=1;nonsense;unix:path=%zz").is_empty());
        assert!(Line::open("").is_err());
    }
}
