// SPDX-License-Identifier: GPL-3.0-or-later
//! A small, strict XML reader and writer for project files.
//!
//! Documents are UTF-8. Document types are refused, and with them every kind
//! of entity but the five that XML always has, so a file cannot grow while it
//! is read or name other files. Elements stand in one list, which keeps large
//! documents affordable and makes depth harmless.
use anyhow::{bail, ensure, Context, Result};
use std::{borrow::Cow, ops::Range};

const MAX_DEPTH: usize = 512;
const MAX_NODES: usize = 8_000_000;
const MAX_ATTRIBUTES: usize = 256;
const NONE: u32 = u32::MAX;

type Span = Range<u32>;
struct Node {
    name: Span,
    attrs: Range<u32>,
    /// All text directly inside, or the first part of it.
    text: Span,
    child: u32,
    next: u32,
}
pub struct Document {
    source: String,
    nodes: Vec<Node>,
    attrs: Vec<(Span, Span)>,
}
#[derive(Clone, Copy)]
pub struct Element<'a> {
    doc: &'a Document,
    at: u32,
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}
fn in_name(c: char) -> bool {
    starts_name(c) || c.is_numeric() || matches!(c, '-' | '.' | '\u{B7}')
}
/// Characters that XML 1.0 can hold at all.
fn allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' '..='\u{FFFD}' | '\u{10000}'..)
}
fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// Replace references. None if there is one that means nothing.
fn unescape(s: &str) -> Option<Cow<'_, str>> {
    if !s.contains('&') {
        return Some(s.into());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest.find(';').filter(|e| *e <= 10)?;
        let name = &rest[..end];
        rest = &rest[end + 1..];
        out.push(match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = name.strip_prefix('#')?;
                let (code, radix) = match code.strip_prefix('x') {
                    Some(hex) => (hex, 16),
                    None => (code, 10),
                };
                if !code.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let code = u32::from_str_radix(code, radix).ok()?;
                char::from_u32(code).filter(|c| allowed(*c))?
            }
        });
    }
    out.push_str(rest);
    Some(out.into())
}

struct Parser<'a> {
    s: &'a str,
    at: usize,
}
impl<'a> Parser<'a> {
    fn fail<T>(&self, what: &str) -> Result<T> {
        let line = self.s.as_bytes()[..self.at.min(self.s.len())]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        bail!("Damaged XML on line {}: {what}", line + 1)
    }
    fn rest(&self) -> &'a str {
        &self.s[self.at..]
    }
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.at).copied()
    }
    fn eat(&mut self, what: &str) -> bool {
        let there = self.rest().starts_with(what);
        if there {
            self.at += what.len();
        }
        there
    }
    fn blank(&mut self) -> bool {
        let from = self.at;
        while self.peek().is_some_and(space) {
            self.at += 1;
        }
        self.at > from
    }
    /// Everything before `end`, which is passed as well.
    fn until(&mut self, end: &str) -> Result<Range<usize>> {
        match self.rest().find(end) {
            Some(n) => {
                let from = self.at;
                self.at += n + end.len();
                Ok(from..from + n)
            }
            None => self.fail("it is cut short"),
        }
    }
    fn name(&mut self) -> Result<Span> {
        let from = self.at;
        for c in self.rest().chars() {
            if !(in_name(c) && (self.at > from || starts_name(c))) {
                break;
            }
            self.at += c.len_utf8();
        }
        if self.at == from {
            return self.fail("a name is missing");
        }
        Ok(from as u32..self.at as u32)
    }
    /// Comments and instructions between elements.
    fn aside(&mut self) -> Result<bool> {
        if self.eat("<!--") {
            let body = self.until("--")?;
            debug_assert!(body.start <= body.end);
            if !self.eat(">") {
                return self.fail("two dashes inside a comment");
            }
            Ok(true)
        } else if self.eat("<?") {
            self.until("?>")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

impl Document {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        ensure!(
            !data.starts_with(&[0xFF, 0xFE]) && !data.starts_with(&[0xFE, 0xFF]),
            "Only XML in UTF-8 can be read"
        );
        ensure!(data.len() < NONE as usize, "This XML document is too large");
        let source = String::from_utf8(data)
            .ok()
            .context("The XML is not valid UTF-8")?;
        let mut nodes: Vec<Node> = vec![];
        let mut attrs: Vec<(Span, Span)> = vec![];
        let mut p = Parser { s: &source, at: 0 };
        p.eat("\u{FEFF}");
        if p.rest().starts_with("<?xml") && p.rest().as_bytes().get(5).is_some_and(|b| space(*b)) {
            let head = p.until("?>")?;
            let head = source[head].to_ascii_lowercase();
            if let Some((_, code)) = head.split_once("encoding") {
                ensure!(
                    ["utf-8", "utf8", "us-ascii"]
                        .iter()
                        .any(|e| code.contains(e)),
                    "Only XML in UTF-8 can be read"
                );
            }
        }
        // Open elements with their last child.
        let mut open: Vec<(u32, u32)> = vec![];
        loop {
            if open.is_empty() {
                p.blank();
                if p.at == source.len() {
                    break;
                }
                if p.aside()? {
                    continue;
                }
                if p.rest().starts_with("<!") {
                    return p.fail("document types are not accepted");
                }
                if !nodes.is_empty() || p.peek() != Some(b'<') {
                    return p.fail("text outside of the document");
                }
            } else {
                let from = p.at;
                let Some(n) = p.rest().find('<') else {
                    return p.fail("it is cut short");
                };
                p.at += n;
                let text = &source[from..p.at];
                let odd = text.bytes().any(|b| b < 32 && !space(b));
                if odd || text.contains("]]>") || unescape(text).is_none() {
                    p.at = from;
                    return p.fail("text that means nothing");
                }
                let keep = |nodes: &mut Vec<Node>, span: Span| {
                    let node = &mut nodes[open[open.len() - 1].0 as usize];
                    if node.text.is_empty() {
                        node.text = span;
                    }
                };
                if !text.trim().is_empty() {
                    keep(&mut nodes, from as u32..p.at as u32);
                }
                if p.aside()? {
                    continue;
                }
                if p.eat("<![CDATA[") {
                    p.until("]]>")?;
                    continue;
                }
                if p.eat("</") {
                    let name = p.name()?;
                    p.blank();
                    let (top, _) = open.pop().context("Damaged XML")?;
                    let top = &nodes[top as usize].name;
                    let same = source[top.start as usize..top.end as usize]
                        == source[name.start as usize..name.end as usize];
                    if !same || !p.eat(">") {
                        return p.fail("elements are not closed in order");
                    }
                    continue;
                }
                if p.rest().starts_with("<!") {
                    return p.fail("unexpected declaration");
                }
            }
            p.at += 1;
            let name = p.name()?;
            let first = attrs.len();
            let closed = loop {
                let gap = p.blank();
                if p.eat("/>") {
                    break true;
                }
                if p.eat(">") {
                    break false;
                }
                if !gap {
                    return p.fail("unexpected character");
                }
                let name = p.name()?;
                p.blank();
                if !p.eat("=") {
                    return p.fail("an attribute has no value");
                }
                p.blank();
                let quote = match p.peek() {
                    Some(b'"') => "\"",
                    Some(b'\'') => "'",
                    _ => return p.fail("an attribute has no value"),
                };
                p.at += 1;
                let value = p.until(quote)?;
                let text = &source[value.clone()];
                let odd = text.bytes().any(|b| b < 32 && !space(b));
                if odd || text.contains('<') || unescape(text).is_none() {
                    return p.fail("a value that means nothing");
                }
                let word = |s: &Span| &source[s.start as usize..s.end as usize];
                if attrs[first..].iter().any(|a| word(&a.0) == word(&name)) {
                    return p.fail("an attribute stands twice");
                }
                if attrs.len() - first == MAX_ATTRIBUTES {
                    return p.fail("too many attributes");
                }
                attrs.push((name, value.start as u32..value.end as u32));
            };
            ensure!(nodes.len() < MAX_NODES, "This XML document is too large");
            let at = nodes.len() as u32;
            nodes.push(Node {
                name,
                attrs: first as u32..attrs.len() as u32,
                text: 0..0,
                child: NONE,
                next: NONE,
            });
            if let Some((parent, last)) = open.last_mut() {
                match *last {
                    NONE => nodes[*parent as usize].child = at,
                    last => nodes[last as usize].next = at,
                }
                *last = at;
            }
            if !closed {
                ensure!(open.len() < MAX_DEPTH, "This XML document is too deep");
                open.push((at, NONE));
            }
        }
        if nodes.is_empty() {
            return p.fail("there is no document");
        }
        Ok(Self {
            source,
            nodes,
            attrs,
        })
    }
    pub fn root(&self) -> Element<'_> {
        Element { doc: self, at: 0 }
    }
    fn word(&self, s: &Span) -> &str {
        &self.source[s.start as usize..s.end as usize]
    }
}
impl<'a> Element<'a> {
    fn node(&self) -> &'a Node {
        &self.doc.nodes[self.at as usize]
    }
    /// Position in the document, which tells elements apart.
    pub fn place(&self) -> u32 {
        self.at
    }
    pub fn name(&self) -> &'a str {
        self.doc.word(&self.node().name)
    }
    pub fn attrs(&self) -> impl Iterator<Item = (&'a str, Cow<'a, str>)> {
        let doc = self.doc;
        let range = &self.node().attrs;
        doc.attrs[range.start as usize..range.end as usize]
            .iter()
            .map(|(n, v)| (doc.word(n), unescape(doc.word(v)).unwrap_or_default()))
    }
    pub fn attr(&self, name: &str) -> Option<Cow<'a, str>> {
        self.attrs().find(|a| a.0 == name).map(|a| a.1)
    }
    pub fn text(&self) -> Cow<'a, str> {
        unescape(self.doc.word(&self.node().text)).unwrap_or_default()
    }
    pub fn children(&self) -> impl Iterator<Item = Element<'a>> + use<'a> {
        let doc = self.doc;
        let mut next = self.node().child;
        std::iter::from_fn(move || {
            let e = (next != NONE).then_some(Element { doc, at: next })?;
            next = e.node().next;
            Some(e)
        })
    }
    pub fn child(&self, name: &str) -> Option<Element<'a>> {
        self.children().find(|c| c.name() == name)
    }
    /// The element at the end of a path of children.
    pub fn at(&self, path: &str) -> Option<Element<'a>> {
        path.split('/').try_fold(*self, |e, name| e.child(name))
    }
    /// A number that is one. Infinities have names in some formats.
    pub fn number(&self, name: &str) -> Option<f64> {
        self.attr(name)?
            .trim()
            .parse()
            .ok()
            .filter(|x: &f64| x.is_finite())
    }
    pub fn flag(&self, name: &str) -> Option<bool> {
        match self.attr(name)?.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }
}

/// Text for an attribute or an element. Characters that XML cannot hold turn
/// into spaces.
pub fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            // Kept through the clean-up of attribute values.
            '\t' | '\n' | '\r' => out.push_str(&format!("&#{};", c as u32)),
            c if !allowed(c) => out.push(' '),
            c => out.push(c),
        }
    }
}

/// Writes elements with their attributes in order, indented.
pub struct Writer {
    out: String,
    open: Vec<&'static str>,
    /// The last start tag can still take attributes.
    head: bool,
}
impl Writer {
    pub fn new() -> Self {
        Self {
            out: "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n".into(),
            open: vec![],
            head: false,
        }
    }
    fn line(&mut self) {
        if self.head {
            self.out.push_str(">\n");
            self.head = false;
        }
        for _ in 0..self.open.len() {
            self.out.push_str("  ");
        }
    }
    pub fn start(&mut self, name: &'static str) -> &mut Self {
        self.line();
        self.out.push('<');
        self.out.push_str(name);
        self.open.push(name);
        self.head = true;
        self
    }
    pub fn attr(&mut self, name: &str, value: impl std::fmt::Display) -> &mut Self {
        debug_assert!(self.head);
        self.out.push(' ');
        self.out.push_str(name);
        self.out.push_str("=\"");
        escape(&value.to_string(), &mut self.out);
        self.out.push('"');
        self
    }
    /// The shortest digits that give the same number back.
    pub fn number(&mut self, name: &str, value: f64) -> &mut Self {
        self.attr(name, format_args!("{value:?}"))
    }
    pub fn end(&mut self) -> &mut Self {
        let Some(name) = self.open.pop() else {
            return self;
        };
        if self.head {
            self.out.push_str("/>\n");
            self.head = false;
        } else {
            self.line();
            self.out.push_str("</");
            self.out.push_str(name);
            self.out.push_str(">\n");
        }
        self
    }
    /// An element that holds nothing but text.
    pub fn text(&mut self, name: &'static str, text: &str) -> &mut Self {
        self.line();
        self.out.push('<');
        self.out.push_str(name);
        self.out.push('>');
        escape(text, &mut self.out);
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push_str(">\n");
        self
    }
    pub fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.end();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Document> {
        Document::parse(s.as_bytes().to_vec())
    }

    #[test]
    fn documents_are_read_as_written() -> Result<()> {
        let nasty = "a<b>&\"c'\t\n\r ü 𝄞";
        let mut w = Writer::new();
        w.start("Project").attr("version", "1.0");
        w.start("Track").attr("name", nasty).number("x", 0.1 + 0.2);
        w.start("Empty").end().end();
        w.text("Title", nasty);
        w.start("Track").number("x", -1e-9).attr("on", true).end();
        let text = w.finish();
        let doc = parse(&text)?;
        let root = doc.root();
        assert_eq!((root.name(), root.children().count()), ("Project", 3));
        let track = root.child("Track").unwrap();
        assert_eq!(track.attr("name").unwrap(), nasty);
        assert_eq!(track.number("x"), Some(0.1 + 0.2));
        assert!(root.at("Track/Empty").is_some() && root.at("Track/No").is_none());
        assert_eq!(root.child("Title").unwrap().text(), nasty);
        let last = root.children().last().unwrap();
        assert_eq!(
            (last.number("x"), last.flag("on")),
            (Some(-1e-9), Some(true))
        );
        // Controls cannot be written in XML at all.
        let mut w = Writer::new();
        w.start("a").attr("b", "x\0\u{1}y\u{FFFF}");
        assert_eq!(parse(&w.finish())?.root().attr("b").unwrap(), "x  y ");
        Ok(())
    }
    #[test]
    fn other_styles_are_understood() -> Result<()> {
        let doc = parse(
            "\u{FEFF}<?xml version='1.0' encoding='utf-8'?><!-- hi --><?go on?>\n\
             <a.b x = '1' y=\"&#65;&#x42;&apos;\"><!--<b>-->text<c/><![CDATA[<d>&]]></a.b >\n<!-- end -->",
        )?;
        let root = doc.root();
        assert_eq!((root.name(), &*root.text()), ("a.b", "text"));
        assert_eq!(root.attr("y").unwrap(), "AB'");
        assert_eq!(root.children().count(), 1);
        for text in ["nan", "inf", "x", ""] {
            let doc = parse(&format!("<a n='{text}'/>"))?;
            assert_eq!(doc.root().number("n"), None);
        }
        Ok(())
    }
    #[test]
    fn malformed_documents_are_errors() {
        for bad in [
            "",
            "text",
            "<a>",
            "<a></b>",
            "<a/><b/>",
            "<a/>x",
            "<a b/>",
            "<a b=1/>",
            "<a b='1' b='2'/>",
            "<a b='1'c='2'/>",
            "<a b='<'/>",
            "<a b='&x;'/>",
            "<a b='&#0;'/>",
            "<a b='&#x110000;'/>",
            "<a b='&#+1;'/>",
            "<a>&nbsp;</a>",
            "<a>]]></a>",
            "<a>\u{1}</a>",
            "<1a/>",
            "< a/>",
            "<a",
            "<!-- a -- b --><a/>",
            "<!DOCTYPE a [<!ENTITY x 'y'>]><a>&x;</a>",
            "<!DOCTYPE a SYSTEM 'file:///etc/passwd'><a/>",
            "<a><!DOCTYPE b></a>",
            "<?xml version='1.0' encoding='latin-1'?><a/>",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(Document::parse(vec![b'<', b'a', 0xFF, b'/', b'>']).is_err());
        assert!(Document::parse(vec![0xFF, 0xFE, b'<', 0]).is_err());
        let deep = "<a>".repeat(100_000);
        assert!(parse(&deep).err().unwrap().to_string().contains("too deep"));
    }
    #[test]
    fn every_cut_and_change_returns() {
        let text =
            "<?xml version=\"1.0\"?><a b=\"1\"><!-- x --><c d='&amp;'>t</c><![CDATA[z]]><é/></a>";
        for cut in 0..text.len() {
            let _ = Document::parse(text.as_bytes()[..cut].to_vec()).map(|_| panic!("{cut}"));
        }
        for at in 0..text.len() {
            for b in [b'<', b'>', b'&', b'"', b'/', b'!', 0, 0xC3] {
                let mut bad = text.as_bytes().to_vec();
                bad[at] = b;
                if let Ok(doc) = Document::parse(bad) {
                    for c in doc.root().children() {
                        let _ = (c.text(), c.attrs().count());
                    }
                }
            }
        }
    }
}
