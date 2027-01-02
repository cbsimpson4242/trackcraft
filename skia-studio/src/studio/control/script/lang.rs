// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a script. Names are looked up here, once, so whatever is misspelt is
//! told with its line when the file is loaded and not in the middle of a song.
use crate::lang::{own, say};
use super::{
    super::places::{self, Aspect, Place},
    tables::{self, Func},
    Fault, Value,
};
use crate::session::control::{Reading, Takeover};
use std::rc::Rc;

/// Largest file, most lines, and how deep blocks and brackets go.
pub const MAX_FILE: usize = 256 << 10;
/// Settings of a script, which all fit on the page.
pub const SETTINGS: usize = 12;
const MAX_LINES: usize = 10_000;
const MAX_DEPTH: u32 = 24;
/// Most elements of all controls together.
const MAX_CONTROLS: usize = 2048;

type Res<T> = Result<T, Fault>;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Text(String),
    Name(String),
    Sign(&'static str),
}
impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Num(n) => write!(f, "{n}"),
            Tok::Text(t) => write!(f, "\"{t}\""),
            Tok::Name(n) => write!(f, "{n}"),
            Tok::Sign(s) => write!(f, "{s}"),
        }
    }
}
crate::shows!(Tok);
const SIGNS: [&str; 24] = [
    "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "=", "<", ">", "+", "-", "*", "/", "%", "(",
    ")", "[", "]", ",", ".", ":", "&",
];
fn tokens(no: u32, line: &str, out: &mut Vec<Tok>) -> Res<()> {
    let bad = |t: String| Err(Fault::new(no, t));
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        let Some(c) = rest.chars().next() else {
            return Ok(());
        };
        if c == '#' {
            return Ok(());
        }
        if c == '"' {
            let mut text = String::new();
            let mut chars = rest[1..].char_indices();
            loop {
                match chars.next() {
                    None => return bad(crate::lang::say("This text has no closing \"").into()),
                    Some((at, '"')) => {
                        rest = &rest[at + 2..];
                        break;
                    }
                    Some((_, '\\')) => match chars.next() {
                        Some((_, 'n')) => text.push('\n'),
                        Some((_, x @ ('"' | '\\'))) => text.push(x),
                        _ => return bad(crate::lang::say("After \\ comes n, \" or another \\").into()),
                    },
                    Some((_, x)) => text.push(x),
                }
            }
            out.push(Tok::Text(text));
            continue;
        }
        if c.is_ascii_digit() || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()) {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let n = match word.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).ok().map(f64::from),
                None => word.parse().ok().filter(|n: &f64| n.is_finite()),
            };
            let plain = word.starts_with("0x") || !word.contains(['e', 'E']);
            let Some(n) = n.filter(|_| plain) else {
                return bad(told!("{word} is not a number", word = own(word)));
            };
            out.push(Tok::Num(n));
            rest = &rest[end..];
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            out.push(Tok::Name(rest[..end].into()));
            rest = &rest[end..];
            continue;
        }
        let Some(sign) = SIGNS.iter().find(|s| rest.starts_with(**s)) else {
            return bad(told!("{c} means nothing here", c));
        };
        out.push(Tok::Sign(sign));
        rest = &rest[sign.len()..];
    }
}
struct Line {
    no: u32,
    toks: Vec<Tok>,
}
/// Lines with something on them. One goes on while a bracket is open.
fn lines(text: &str) -> Res<Vec<Line>> {
    if text.len() > MAX_FILE {
        return Err(Fault::new(1, "The file is too large"));
    }
    let mut out: Vec<Line> = vec![];
    let mut open = 0i32;
    for (i, line) in text.lines().enumerate() {
        let no = i as u32 + 1;
        if i >= MAX_LINES {
            return Err(Fault::new(no, "The file has too many lines"));
        }
        let mut toks = vec![];
        tokens(no, line, &mut toks)?;
        let bracket = |t: &Tok| match t {
            Tok::Sign("(" | "[") => 1,
            Tok::Sign(")" | "]") => -1,
            _ => 0,
        };
        let more: i32 = toks.iter().map(bracket).sum();
        match out.last_mut().filter(|_| open > 0) {
            Some(last) => last.toks.append(&mut toks),
            None if toks.is_empty() => {}
            None => out.push(Line { no, toks }),
        }
        open = (open + more).max(0);
    }
    if let Some(last) = out.last().filter(|_| open > 0) {
        return Err(Fault::new(last.no, "A bracket is never closed"));
    }
    Ok(out)
}

// ------------------------------------------------------------------- program

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
/// What else is known of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Value,
    Down,
    Pressure,
}
#[derive(Clone, Debug)]
pub struct Expr {
    pub line: u32,
    pub ex: Ex,
}
#[derive(Clone, Debug)]
pub enum Ex {
    Lit(Value),
    Local(usize),
    Global(usize),
    List(Vec<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Item(Box<Expr>, Box<Expr>),
    Call(&'static Func, Vec<Expr>),
    /// `nearest` with the table it names.
    Nearest(usize, Box<Expr>),
    Own(usize, Vec<Expr>),
    Control(usize, Option<Box<Expr>>, Part),
    Place(Path),
    Act(Path, Vec<Expr>),
}
/// A place with its numbers still to be worked out.
#[derive(Clone, Debug)]
pub struct Path {
    pub place: &'static Place,
    pub at: Vec<Expr>,
    pub aspect: Aspect,
}
#[derive(Clone, Debug)]
pub enum Target {
    Local(usize, Vec<Expr>),
    Global(usize, Vec<Expr>),
    Place(Path),
    /// Something shown, by hand.
    Shown(usize, Option<Expr>),
}
pub type Block = Vec<Step>;
#[derive(Clone, Debug)]
pub struct Step {
    pub line: u32,
    pub st: St,
}
#[derive(Clone, Debug)]
pub enum St {
    Set(Target, Option<Op>, Expr),
    If(Vec<(Expr, Block)>, Block),
    While(Expr, Block),
    Repeat(Expr, Block),
    Count {
        slot: usize,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Block,
    },
    Each(usize, Expr, Block),
    Break,
    Continue,
    Return(Option<Expr>),
    Do(Expr),
    After {
        ms: Expr,
        again: bool,
        own: usize,
        args: Vec<Expr>,
    },
    Cancel(usize),
    Enter(Expr),
    Turn(Turn),
}
#[derive(Clone, Debug)]
pub enum Turn {
    Next,
    Previous,
    To(Expr),
}
#[derive(Clone, Debug, Default)]
pub struct Body {
    /// Values that come in, and all that it needs room for.
    pub takes: usize,
    pub slots: usize,
    pub block: Block,
}
#[derive(Clone, Debug)]
pub struct Own {
    pub body: Body,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    Pad,
    Knob,
    Fader,
    Encoder,
    Strip,
    Touch,
    Message,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Light,
    Ring,
    Motor,
    Display,
}
#[derive(Clone, Debug)]
pub enum Source {
    Cc(Expr),
    Fine(Expr),
    Note(Expr),
    Nrpn(Expr),
    Bend,
    Pressure,
    Sysex(String),
}
#[derive(Clone, Debug)]
pub struct Control {
    pub name: String,
    pub line: u32,
    pub kind: Kind,
    /// Zero for one that is not a row.
    pub count: usize,
    pub source: Source,
    pub channel: Option<Expr>,
    pub reading: Reading,
    pub accel: f32,
    pub takeover: Takeover,
    pub pressure: bool,
}
#[derive(Clone, Debug)]
pub struct Shown {
    pub line: u32,
    pub kind: Shows,
    pub count: usize,
    /// The control of the same name.
    pub control: Option<usize>,
    pub source: Option<Source>,
    pub channel: Option<Expr>,
    pub colors: Option<usize>,
    pub values: Option<(Expr, Expr)>,
    pub rest: Option<Expr>,
    pub at: Option<Expr>,
    pub touch: Option<usize>,
    pub width: usize,
    pub again: Option<u32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Shade {
    pub name: String,
    pub value: u8,
    pub channel: Option<u8>,
    pub rgb: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Colors {
    pub list: Vec<Shade>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Range {
    Number(f64, f64),
    Choice(Vec<String>),
    Switch,
    Free,
}
#[derive(Clone, Debug)]
pub struct Setting {
    pub name: String,
    pub label: String,
    pub first: Value,
    pub range: Range,
    /// Which variable has it.
    pub slot: usize,
}
impl Setting {
    /// Whether a value may be given to it.
    pub fn fits(&self, v: &Value) -> bool {
        match (&self.range, v) {
            (Range::Number(a, b), Value::Num(n)) => (*a..=*b).contains(n),
            (Range::Choice(all), Value::Text(t)) => all.iter().any(|x| **x == **t),
            (Range::Switch, Value::Bool(_)) => true,
            (Range::Free, Value::Text(t)) => t.chars().count() <= 80,
            _ => false,
        }
    }
}
/// Which elements of a row a line is about.
#[derive(Clone, Debug)]
pub enum Which {
    /// The only one there is.
    Single,
    /// Each, with its number in the first slot.
    Each,
    One(Expr),
}
#[derive(Clone, Debug)]
pub struct Bind {
    pub line: u32,
    pub control: usize,
    pub which: Which,
    pub to: Path,
    pub takeover: Option<Takeover>,
    pub invert: bool,
    pub taper: bool,
    pub hold: bool,
    pub part: Option<(f32, f32)>,
    /// How far a step goes. Worked out when one comes, so a setting may say.
    pub step: Option<Expr>,
}
#[derive(Clone, Debug)]
pub struct Rule {
    pub shown: usize,
    pub which: Which,
    pub value: Expr,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Moved,
    Turned,
    Pressed,
    Released,
    Leaned,
    Received,
    Start,
    Stop,
    Tick,
    Setting,
    /// Entered, or left.
    Mode(usize, bool),
    Page(usize, bool),
    Osc(String),
}
#[derive(Clone, Debug)]
pub struct Handler {
    pub event: Event,
    /// For events of a control.
    pub control: Option<(usize, Which)>,
    pub body: Body,
}
/// `on change`.
#[derive(Clone, Debug)]
pub struct Watch {
    pub count: usize,
    pub value: Expr,
    pub body: Body,
}
#[derive(Clone, Debug)]
pub enum Belongs {
    Always,
    Mode(String),
    Page(String),
    Layer(Expr),
}
/// Lines that hold only at times: a mode, a page, a layer, or all the rest.
#[derive(Clone, Debug)]
pub struct Scope {
    pub name: String,
    pub when: Belongs,
    /// The one it is written in.
    pub within: usize,
    pub binds: Vec<Bind>,
    pub rules: Vec<Rule>,
    pub handlers: Vec<Handler>,
    pub watches: Vec<Watch>,
}
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub name: String,
    pub about: String,
    pub ports: Vec<String>,
    pub identities: Vec<Vec<Option<u8>>>,
    /// What is left over plays notes.
    pub keys: bool,
    pub settings: Vec<Setting>,
    pub globals: Vec<String>,
    /// First values of variables, in the order of the file.
    pub first: Vec<(usize, Expr)>,
    pub colors: Vec<Colors>,
    pub controls: Vec<Control>,
    pub shown: Vec<Shown>,
    pub own: Vec<Own>,
    pub scopes: Vec<Scope>,
}
impl Program {
    pub fn modes(&self) -> impl Iterator<Item = (usize, &str)> {
        self.scopes.iter().enumerate().filter_map(|(i, s)| {
            let Belongs::Mode(name) = &s.when else {
                return None;
            };
            Some((i, name.as_str()))
        })
    }
    /// The pages of a scope, in order.
    pub fn pages(&self, within: usize) -> impl Iterator<Item = (usize, &str)> {
        let all = self.scopes.iter().enumerate();
        all.filter_map(move |(i, s)| match &s.when {
            Belongs::Page(name) if s.within == within => Some((i, name.as_str())),
            _ => None,
        })
    }
}

// -------------------------------------------------------------------- reader

/// Names that are known before the first line is read in full.
#[derive(Default)]
struct Known {
    globals: Vec<String>,
    controls: Vec<(String, Kind, usize)>,
    shown: Vec<(String, usize)>,
    colors: Vec<String>,
    own: Vec<(String, usize)>,
    modes: Vec<String>,
}
fn kind_of(word: &str) -> Option<Kind> {
    tables::control(word)?;
    Some(match word {
        "button" => Kind::Button,
        "pad" => Kind::Pad,
        "knob" => Kind::Knob,
        "fader" => Kind::Fader,
        "encoder" => Kind::Encoder,
        "strip" => Kind::Strip,
        "touch" => Kind::Touch,
        "message" => Kind::Message,
        _ => return None,
    })
}
fn shows_of(word: &str) -> Option<Shows> {
    tables::shown(word)?;
    Some(match word {
        "light" => Shows::Light,
        "ring" => Shows::Ring,
        "motor" => Shows::Motor,
        "display" => Shows::Display,
        _ => return None,
    })
}
/// Whether something may be called this.
fn free(line: u32, name: &str) -> Res<()> {
    let what = match name {
        _ if tables::taken(name) => "a word of the language",
        _ if places::root(name) && !places::later(name) => "a place in the program",
        _ => return Ok(()),
    };
    Err(Fault::new(
        line,
        told!("{name} is {what}. Choose another name", name = own(name), what),
    ))
}
fn opens(word: &str) -> bool {
    matches!(
        word,
        "function"
            | "on"
            | "mode"
            | "page"
            | "layer"
            | "if"
            | "while"
            | "repeat"
            | "for"
            | "colors"
    )
}

/// Reads one line from left to right.
struct Reader<'a, 'b> {
    k: Rc<Known>,
    line: &'a Line,
    at: usize,
    depth: u32,
    /// Variables of the block, and the most there were.
    locals: &'b mut Vec<String>,
    slots: &'b mut usize,
}
impl<'a> Reader<'a, '_> {
    fn bad<T>(&self, text: impl Into<crate::lang::Said>) -> Res<T> {
        Err(Fault::new(self.line.no, text))
    }
    fn peek(&self) -> Option<&'a Tok> {
        self.line.toks.get(self.at)
    }
    fn sign(&mut self, s: &str) -> bool {
        let yes = matches!(self.peek(), Some(Tok::Sign(x)) if *x == s);
        self.at += usize::from(yes);
        yes
    }
    fn word(&mut self, w: &str) -> bool {
        let yes = matches!(self.peek(), Some(Tok::Name(x)) if x == w);
        self.at += usize::from(yes);
        yes
    }
    fn found(&self) -> String {
        self.peek()
            .map_or(say("the end of the line").into(), Tok::to_string)
    }
    fn need(&mut self, s: &str) -> Res<()> {
        if self.sign(s) {
            return Ok(());
        }
        self.bad(told!("Expected {s} and found {what}", s = own(s), what = self.found()))
    }
    fn need_word(&mut self, w: &str) -> Res<()> {
        if self.word(w) {
            return Ok(());
        }
        self.bad(told!("Expected {w} and found {what}", w = own(w), what = self.found()))
    }
    fn name(&mut self, what: &'static str) -> Res<&'a str> {
        match self.peek() {
            Some(Tok::Name(n)) => {
                self.at += 1;
                Ok(n)
            }
            _ => self.bad(told!("Expected {what} and found {other}", what, other = self.found())),
        }
    }
    fn text(&mut self, what: &'static str) -> Res<&'a str> {
        match self.peek() {
            Some(Tok::Text(n)) => {
                self.at += 1;
                Ok(n)
            }
            _ => self.bad(told!("Expected {what} in quotation marks and found {other}", what, other = self.found())),
        }
    }
    fn number(&mut self, what: &'static str) -> Res<f64> {
        let minus = self.sign("-");
        match self.peek() {
            Some(Tok::Num(n)) => {
                self.at += 1;
                Ok(if minus { -n } else { *n })
            }
            _ => self.bad(told!("Expected {what} and found {other}", what, other = self.found())),
        }
    }
    fn end(&self) -> Res<()> {
        match self.peek() {
            None => Ok(()),
            Some(t) => self.bad(told!("{t} is left over at the end of the line", t)),
        }
    }
    fn local(&mut self, name: &str) -> Res<usize> {
        free(self.line.no, name)?;
        self.locals.push(name.into());
        *self.slots = (*self.slots).max(self.locals.len());
        if self.locals.len() > 200 {
            return self.bad("Too many variables at once");
        }
        Ok(self.locals.len() - 1)
    }
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.bad("This is nested too deep");
        }
        Ok(())
    }

    fn expr(&mut self) -> Res<Expr> {
        self.deeper()?;
        let mut a = self.all()?;
        while self.word("or") {
            let b = self.all()?;
            a = self.of(Ex::Or(a.into(), b.into()));
        }
        self.depth -= 1;
        Ok(a)
    }
    fn of(&self, ex: Ex) -> Expr {
        Expr {
            line: self.line.no,
            ex,
        }
    }
    fn all(&mut self) -> Res<Expr> {
        let mut a = self.order()?;
        while self.word("and") {
            let b = self.order()?;
            a = self.of(Ex::And(a.into(), b.into()));
        }
        Ok(a)
    }
    fn order(&mut self) -> Res<Expr> {
        if self.word("not") {
            self.deeper()?;
            let a = self.order()?;
            self.depth -= 1;
            return Ok(self.of(Ex::Not(a.into())));
        }
        let a = self.sum()?;
        const ALL: [(&str, Op); 6] = [
            ("==", Op::Eq),
            ("!=", Op::Ne),
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("<", Op::Lt),
            (">", Op::Gt),
        ];
        for (s, op) in ALL {
            if self.sign(s) {
                let b = self.sum()?;
                return Ok(self.of(Ex::Bin(op, a.into(), b.into())));
            }
        }
        Ok(a)
    }
    fn sum(&mut self) -> Res<Expr> {
        let mut a = self.product()?;
        loop {
            let op = match () {
                _ if self.sign("+") => Op::Add,
                _ if self.sign("-") => Op::Sub,
                _ => return Ok(a),
            };
            let b = self.product()?;
            a = self.of(Ex::Bin(op, a.into(), b.into()));
        }
    }
    fn product(&mut self) -> Res<Expr> {
        let mut a = self.single()?;
        loop {
            let op = match () {
                _ if self.sign("*") => Op::Mul,
                _ if self.sign("/") => Op::Div,
                _ if self.sign("%") => Op::Rem,
                _ => return Ok(a),
            };
            let b = self.single()?;
            a = self.of(Ex::Bin(op, a.into(), b.into()));
        }
    }
    fn single(&mut self) -> Res<Expr> {
        if self.sign("-") {
            self.deeper()?;
            let a = self.single()?;
            self.depth -= 1;
            return Ok(self.of(Ex::Neg(a.into())));
        }
        let mut a = self.first()?;
        while self.sign("[") {
            let at = self.expr()?;
            self.need("]")?;
            a = self.of(Ex::Item(a.into(), at.into()));
        }
        Ok(a)
    }
    fn args(&mut self, close: &'static str) -> Res<Vec<Expr>> {
        let mut all = vec![];
        while !self.sign(close) {
            if !all.is_empty() {
                self.need(",")?;
            }
            all.push(self.expr()?);
        }
        Ok(all)
    }
    fn first(&mut self) -> Res<Expr> {
        let lit = |r: &mut Self, v| {
            r.at += 1;
            Ok(r.of(Ex::Lit(v)))
        };
        match self.peek() {
            Some(Tok::Num(n)) => lit(self, Value::Num(*n)),
            Some(Tok::Text(t)) => lit(self, Value::text(t)),
            Some(Tok::Sign("(")) => {
                self.at += 1;
                let a = self.expr()?;
                self.need(")")?;
                Ok(a)
            }
            Some(Tok::Sign("[")) => {
                self.at += 1;
                let all = self.args("]")?;
                Ok(self.of(Ex::List(all)))
            }
            Some(Tok::Name(n)) => match n.as_str() {
                "on" | "yes" => lit(self, true.into()),
                "off" | "no" => lit(self, false.into()),
                "none" => lit(self, Value::None),
                _ => self.named(),
            },
            _ => self.bad(told!("Expected a value and found {what}", what = self.found())),
        }
    }
    fn variable(&self, name: &str) -> Option<Ex> {
        let local = self.locals.iter().rposition(|l| l == name);
        let global = || self.k.globals.iter().position(|g| g == name);
        local.map(Ex::Local).or_else(|| global().map(Ex::Global))
    }
    /// A variable, a function, a control or a place.
    fn named(&mut self) -> Res<Expr> {
        let name = self.name("a name")?;
        if let Some(ex) = self.variable(name) {
            return Ok(self.of(ex));
        }
        let mine = || {
            let k = &self.k;
            k.controls.iter().any(|c| c.0 == name) || k.own.iter().any(|o| o.0 == name)
        };
        if places::root(name) && !(places::later(name) && mine()) {
            return self.place(name);
        }
        if self.sign("(") {
            return self.call(name);
        }
        if let Some(i) = self.k.controls.iter().position(|c| c.0 == name) {
            let at = self.element(name, self.k.controls[i].2)?;
            let part = if self.sign(".") {
                match self.name("value, down or pressure")? {
                    "value" => Part::Value,
                    "down" => Part::Down,
                    "pressure" => Part::Pressure,
                    x => {
                        return self.bad(told!("A control has value, down and pressure, not {x}", x = own(x)))
                    }
                }
            } else {
                Part::Value
            };
            return Ok(self.of(Ex::Control(i, at.map(Box::new), part)));
        }
        self.bad(told!("There is nothing called {name}{what}", name = own(name), what = self.near(name)))
    }
    /// The number in brackets behind a row. One that is none has none.
    fn element(&mut self, name: &str, count: usize) -> Res<Option<Expr>> {
        if count == 0 {
            return Ok(None);
        }
        if !self.sign("[") {
            return self.bad(told!("Say which one of {name}: {name}[1] to {name}[{count}]", name = own(name), count));
        }
        let at = self.expr()?;
        self.need("]")?;
        Ok(Some(at))
    }
    fn near(&self, name: &str) -> String {
        let roots = places::all().iter().map(|p| p.parts[0]);
        let all = (self.k.globals.iter().map(String::as_str))
            .chain(self.locals.iter().map(String::as_str))
            .chain(self.k.controls.iter().map(|c| c.0.as_str()))
            .chain(self.k.own.iter().map(|o| o.0.as_str()))
            .chain(tables::FUNCTIONS.iter().map(|f| f.name))
            .chain(roots);
        closest(name, all)
    }
    fn call(&mut self, name: &str) -> Res<Expr> {
        if name == "nearest" {
            // Its first word is the name of a table and no variable.
            let table = self.name("the name of a table of colors")?;
            let Some(i) = self.k.colors.iter().position(|c| c == table) else {
                return self.bad(told!("There is no table of colors called {table}", table = own(table)));
            };
            self.need(",")?;
            let color = self.expr()?;
            self.need(")")?;
            return Ok(self.of(Ex::Nearest(i, color.into())));
        }
        let args = self.args(")")?;
        if let Some(i) = self.k.own.iter().position(|o| o.0 == name) {
            let takes = self.k.own[i].1;
            if args.len() != takes {
                return self.bad(told!("{name} takes {takes} values and gets {what}", name = own(name), takes, what = args.len()));
            }
            return Ok(self.of(Ex::Own(i, args)));
        }
        let Some(f) = tables::function(name) else {
            return self.bad(told!("There is no function called {name}{what}", name = own(name), what = self.near(name)));
        };
        if !(f.least..=f.most).contains(&args.len()) {
            return self.bad(told!("{name} is written {what}", name = own(name), what = f.form));
        }
        Ok(self.of(Ex::Call(f, args)))
    }
    /// The path of a place behind its first word.
    fn path(&mut self, root: &'a str) -> Res<Path> {
        let mut names: Vec<Option<&str>> = vec![Some(root)];
        let mut at = vec![];
        loop {
            if self.sign(".") {
                names.push(Some(self.name("a word")?));
            } else if self.sign("[") {
                at.push(self.expr()?);
                self.need("]")?;
                names.push(None);
            } else {
                break;
            }
        }
        if let Some(place) = places::find(&names) {
            return Ok(Path {
                place,
                at,
                aspect: Aspect::Value,
            });
        }
        let last = names.last().copied().flatten().and_then(places::aspect);
        let short = places::find(&names[..names.len() - 1]);
        if let (Some(aspect), Some(place)) = (last, short) {
            if place.kind != places::Kind::Setting {
                return self.bad(told!("{what} has nothing but its value", what = place.script()));
            }
            return Ok(Path { place, at, aspect });
        }
        let written = |names: &[Option<&str>]| {
            let mut out = String::new();
            for (i, n) in names.iter().enumerate() {
                match n {
                    None => out.push_str("[n]"),
                    Some(n) => {
                        out.push_str(if i > 0 { "." } else { "" });
                        out.push_str(n);
                    }
                }
            }
            out
        };
        let all: Vec<String> = places::all().iter().map(Place::script).collect();
        let near = closest(&written(&names), all.iter().map(String::as_str));
        self.bad(told!("There is no place {what}{near}", what = written(&names), near))
    }
    fn place(&mut self, root: &'a str) -> Res<Expr> {
        let path = self.path(root)?;
        if let places::Kind::Action(takes) = path.place.kind {
            if !self.sign("(") {
                return self.bad(told!("{what} is something to do. Write it with ( ) behind it", what = path.place.script()));
            }
            let args = self.args(")")?;
            let most = takes.split(',').filter(|t| !t.trim().is_empty()).count();
            // The key of a pressure may be left out.
            let least = if takes == "value, key" { 1 } else { most };
            if !(least..=most).contains(&args.len()) {
                return self.bad(told!("Write {what}", what = path.place.script()));
            }
            return Ok(self.of(Ex::Act(path, args)));
        }
        Ok(self.of(Ex::Place(path)))
    }
}
/// A name that may have been meant.
fn closest<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> String {
    let letters = |x: &str| {
        let mut all: Vec<char> = x.chars().take(64).collect();
        all.sort_unstable();
        all
    };
    let mine = letters(name);
    let far = |a: &str, b: &str| {
        // Letters in the wrong order are one slip.
        if letters(b) == mine {
            return 1;
        }
        // Letters to change, add or drop.
        let b: Vec<char> = b.chars().take(64).collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().take(64).enumerate() {
            let mut left = i;
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let next = (left + usize::from(x != *y))
                    .min(row[j] + 1)
                    .min(row[j + 1] + 1);
                left = std::mem::replace(&mut row[j + 1], next);
            }
        }
        row[b.len()]
    };
    // One letter is like any other, and like none.
    let all = all.filter(|x| x.len() > 1 && name.len() > 1);
    let best = all.map(|x| (far(name, x), x)).min();
    match best {
        Some((n, x)) if n <= 1 + name.chars().count() / 4 => told!(". Did you mean {x}?", x = own(x)),
        _ => String::new(),
    }
}

struct File<'a> {
    lines: &'a [Line],
    at: usize,
    known: Rc<Known>,
    depth: u32,
    out: Program,
}
/// Room for the variables of one handler or function.
#[derive(Default)]
struct Room {
    locals: Vec<String>,
    slots: usize,
}

impl<'a> File<'a> {
    fn reader<'b>(&self, room: &'b mut Room, line: &'a Line) -> Reader<'a, 'b> {
        Reader {
            k: self.known.clone(),
            line,
            at: 0,
            depth: 0,
            locals: &mut room.locals,
            slots: &mut room.slots,
        }
    }
    fn names(&mut self) -> Res<()> {
        let mut known = Known::default();
        let mut open: Vec<(u32, &str)> = vec![];
        for l in self.lines {
            let Some(Tok::Name(first)) = l.toks.first() else {
                return Err(Fault::new(
                    l.no,
                    told!("A line cannot begin with {what}", what = l.toks[0]),
                ));
            };
            let second = match l.toks.get(1) {
                Some(Tok::Name(n)) => Some(n.clone()),
                _ => None,
            };
            let bad = |t: String| Err(Fault::new(l.no, t));
            if first == "end" {
                if open.pop().is_none() {
                    return bad(say("This end closes nothing").into());
                }
                continue;
            }
            let top = open.is_empty();
            // A value that is given is no block, whatever it is called.
            let given = matches!(l.toks.get(1), Some(Tok::Sign("=")));
            let count = || match l.toks.get(2..5) {
                Some([Tok::Sign("["), Tok::Num(n), Tok::Sign("]")])
                    if (1. ..=128.).contains(n) && n.fract() == 0. =>
                {
                    Ok(*n as usize)
                }
                Some([Tok::Sign("["), ..]) => {
                    Err(Fault::new(l.no, "A row has 1 to 128 of them, such as [8]"))
                }
                _ => Ok(0),
            };
            if top && !given {
                let word = first.as_str();
                let named = ["let", "setting", "function", "colors"].contains(&word)
                    || kind_of(word).is_some()
                    || shows_of(word).is_some();
                if let (true, Some(name)) = (named, second.clone()) {
                    free(l.no, &name)?;
                    let k = &mut known;
                    let same = k.globals.contains(&name)
                        || k.own.iter().any(|o| o.0 == name)
                        || k.colors.contains(&name);
                    let control = k.controls.iter().any(|c| c.0 == name);
                    let shown = k.shown.iter().any(|c| c.0 == name);
                    let twice = match word {
                        w if shows_of(w).is_some() => same || shown,
                        w if kind_of(w).is_some() => same || control,
                        _ => same || control || shown,
                    };
                    if twice {
                        return bad(told!("There is something called {name} already", name));
                    }
                    match word {
                        "let" | "setting" => k.globals.push(name),
                        "colors" => k.colors.push(name),
                        "function" => {
                            let args = l.toks[2..].iter();
                            let args = args.filter(|t| matches!(t, Tok::Name(_))).count();
                            k.own.push((name, args));
                        }
                        w => match kind_of(w) {
                            Some(kind) => k.controls.push((name, kind, count()?)),
                            None => k.shown.push((name, count()?)),
                        },
                    }
                }
            }
            if first == "mode" && top {
                if let Some(name) = second {
                    if known.modes.contains(&name) {
                        return bad(told!("There is a mode called {name} already", name));
                    }
                    known.modes.push(name);
                }
            }
            if opens(first) && !given {
                open.push((l.no, first));
            }
        }
        if let Some((no, word)) = open.last() {
            return Err(Fault::new(*no, told!("This {word} has no end", word = own(word))));
        }
        self.known = known.into();
        Ok(())
    }
    fn next(&mut self) -> Option<&'a Line> {
        self.at += 1;
        self.lines.get(self.at - 1)
    }
    fn is(&self, words: &[&str]) -> bool {
        let first = self.lines.get(self.at).and_then(|l| l.toks.first());
        matches!(first, Some(Tok::Name(n)) if words.contains(&n.as_str()))
    }

    // ------------------------------------------------------------ statements

    /// Statements up to `end`, `else` or `elif`, which are left.
    fn block(&mut self, room: &mut Room) -> Res<Block> {
        self.depth += 1;
        let kept = room.locals.len();
        let mut out = vec![];
        while !self.is(&["end", "else", "elif"]) {
            let line = self.next().expect("every block has its end");
            if self.depth > MAX_DEPTH {
                return Err(Fault::new(line.no, "Blocks are nested too deep"));
            }
            let st = self.statement(line, room)?;
            out.push(Step { line: line.no, st });
        }
        room.locals.truncate(kept);
        self.depth -= 1;
        Ok(out)
    }
    /// The rest of a block with its `end`.
    fn rest(&mut self, room: &mut Room) -> Res<Block> {
        let out = self.block(room)?;
        let line = self.next().expect("every block has its end");
        if !matches!(&line.toks[0], Tok::Name(n) if n == "end") {
            return Err(Fault::new(
                line.no,
                told!("There is no if for this {what}", what = line.toks[0]),
            ));
        }
        if let Some(t) = line.toks.get(1) {
            return Err(Fault::new(line.no, told!("{t} is left over behind end", t)));
        }
        Ok(out)
    }
    fn statement(&mut self, line: &'a Line, room: &mut Room) -> Res<St> {
        let mut r = self.reader(room, line);
        let first = r.name("a word")?;
        // Nothing else can have the name of one of these words, so whatever
        // follows, a bracket too, belongs to it.
        if tables::STATEMENTS.iter().any(|w| w.name == first) {
            let plain = |st| Ok(st);
            match first {
                "let" => {
                    let name = r.name("the name of a variable")?;
                    r.need("=")?;
                    let v = r.expr()?;
                    r.end()?;
                    let slot = r.local(name)?;
                    return Ok(St::Set(Target::Local(slot, vec![]), None, v));
                }
                "if" => {
                    let on = r.expr()?;
                    r.end()?;
                    return self.branches(on, room);
                }
                "while" | "repeat" => {
                    let v = r.expr()?;
                    r.end()?;
                    let body = self.rest(room)?;
                    return Ok(if first == "while" {
                        St::While(v, body)
                    } else {
                        St::Repeat(v, body)
                    });
                }
                "for" => {
                    let name = r.name("the name of a variable")?;
                    if r.word("in") {
                        let list = r.expr()?;
                        r.end()?;
                        let slot = r.local(name)?;
                        let body = self.rest(room)?;
                        room.locals.pop();
                        return Ok(St::Each(slot, list, body));
                    }
                    r.need("=")?;
                    let from = r.expr()?;
                    r.need_word("to")?;
                    let to = r.expr()?;
                    let step = if r.word("step") {
                        Some(r.expr()?)
                    } else {
                        None
                    };
                    r.end()?;
                    let slot = r.local(name)?;
                    let body = self.rest(room)?;
                    room.locals.pop();
                    return Ok(St::Count {
                        slot,
                        from,
                        to,
                        step,
                        body,
                    });
                }
                "break" | "continue" => {
                    r.end()?;
                    return plain(if first == "break" {
                        St::Break
                    } else {
                        St::Continue
                    });
                }
                "return" => {
                    let v = if r.peek().is_some() {
                        Some(r.expr()?)
                    } else {
                        None
                    };
                    r.end()?;
                    return plain(St::Return(v));
                }
                "after" | "every" => {
                    let ms = r.sum()?;
                    let name = r.name("the name of a function")?;
                    r.need("(")?;
                    let call = r.call(name)?;
                    r.end()?;
                    let Ex::Own(own, args) = call.ex else {
                        return r.bad(told!("{name} is no function of this script", name = own(name)));
                    };
                    return Ok(St::After {
                        ms,
                        again: first == "every",
                        own,
                        args,
                    });
                }
                "cancel" => {
                    let name = r.name("the name of a function")?;
                    r.end()?;
                    let Some(i) = r.k.own.iter().position(|o| o.0 == name) else {
                        return r.bad(told!("There is no function called {name}", name = own(name)));
                    };
                    return plain(St::Cancel(i));
                }
                "enter" => {
                    if r.sign("(") {
                        let v = r.expr()?;
                        r.need(")")?;
                        r.end()?;
                        return Ok(St::Enter(v));
                    }
                    let name = r.name("the name of a mode")?;
                    r.end()?;
                    if !r.k.modes.iter().any(|m| m == name) {
                        let near = closest(name, r.k.modes.iter().map(String::as_str));
                        return r.bad(told!("There is no mode called {name}{near}", name = own(name), near));
                    }
                    return Ok(St::Enter(r.of(Ex::Lit(name.into()))));
                }
                "turn" => {
                    let to = match r.name("next, previous or the name of a page")? {
                        "next" => Turn::Next,
                        "previous" => Turn::Previous,
                        name => Turn::To(r.of(Ex::Lit(name.into()))),
                    };
                    r.end()?;
                    return plain(St::Turn(to));
                }
                _ => {}
            }
        }
        // Something that gets a value, or is done.
        r.at = 0;
        if let Some(i) = r.k.shown.iter().position(|s| s.0 == first) {
            // A control of the same name has no values to give.
            r.at = 1;
            let which = r.element(first, r.k.shown[i].1)?;
            r.need("=")?;
            let v = r.expr()?;
            r.end()?;
            return Ok(St::Set(Target::Shown(i, which), None, v));
        }
        let left = r.single()?;
        const GIVE: [(&str, Option<Op>); 5] = [
            ("=", None),
            ("+=", Some(Op::Add)),
            ("-=", Some(Op::Sub)),
            ("*=", Some(Op::Mul)),
            ("/=", Some(Op::Div)),
        ];
        for (s, op) in GIVE {
            if !r.sign(s) {
                continue;
            }
            let to = r.target(left)?;
            let v = r.expr()?;
            r.end()?;
            return Ok(St::Set(to, op, v));
        }
        r.end()?;
        match left.ex {
            Ex::Call(..) | Ex::Own(..) | Ex::Act(..) => Ok(St::Do(left)),
            _ => r.bad(told!("{first} on a line of its own does nothing", first = own(first))),
        }
    }
    fn branches(&mut self, on: Expr, room: &mut Room) -> Res<St> {
        let mut all = vec![(on, self.block(room)?)];
        loop {
            let line = self.next().expect("every if has its end");
            let mut r = self.reader(room, line);
            match r.name("end")? {
                "elif" => {
                    let on = r.expr()?;
                    r.end()?;
                    let body = self.block(room)?;
                    all.push((on, body));
                }
                "else" => {
                    r.end()?;
                    let other = self.rest(room)?;
                    return Ok(St::If(all, other));
                }
                _ => {
                    r.end()?;
                    return Ok(St::If(all, vec![]));
                }
            }
        }
    }
    /// What stands between a head and its `end`.
    fn body(&mut self, takes: usize, room: &mut Room) -> Res<Body> {
        let block = self.rest(room)?;
        Ok(Body {
            takes,
            slots: room.slots.max(takes),
            block,
        })
    }

    // ----------------------------------------------------------------- parts

    fn source(&self, r: &mut Reader<'_, '_>, out: bool) -> Res<Option<Source>> {
        let Some(Tok::Name(word)) = r.peek() else {
            return Ok(None);
        };
        // Pressure is an option of a pad, too.
        if tables::source(word).is_none() {
            return Ok(None);
        }
        r.at += 1;
        Ok(Some(match word.as_str() {
            "cc" => Source::Cc(r.expr()?),
            "fine" => Source::Fine(r.expr()?),
            "note" => Source::Note(r.expr()?),
            "nrpn" => Source::Nrpn(r.expr()?),
            "bend" => Source::Bend,
            "pressure" => Source::Pressure,
            _ => {
                let text = r.text("the bytes of a message")?;
                let checked = if out {
                    super::device::template(text).map(|_| ())
                } else {
                    super::pattern(text).map(|_| ())
                };
                if let Err(e) = checked {
                    return r.bad(e);
                }
                Source::Sysex(text.into())
            }
        }))
    }
    fn control(&mut self, kind: Kind, line: &'a Line) -> Res<()> {
        let mut room = Room {
            locals: vec!["i".into()],
            slots: 1,
        };
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let name = r.name("a name")?;
        let count = self.known.controls.iter().find(|c| c.0 == name).unwrap().2;
        r.at += if count > 0 { 3 } else { 0 };
        let mut source = self.source(&mut r, false)?;
        let mut c = Control {
            name: name.into(),
            line: line.no,
            kind,
            count,
            source: Source::Bend,
            channel: None,
            reading: Reading::Absolute,
            accel: 1.,
            takeover: Takeover::Pickup,
            pressure: false,
        };
        if kind == Kind::Encoder {
            c.reading = Reading::Twos;
        }
        while r.peek().is_some() {
            // The message may stand behind an option as well.
            if source.is_none() {
                source = self.source(&mut r, false)?;
                if source.is_some() {
                    continue;
                }
            }
            let word = r.name("an option")?;
            match word {
                "channel" => c.channel = Some(r.expr()?),
                "relative" => {
                    c.reading = match r.name("twos, offset or signed")? {
                        "twos" => Reading::Twos,
                        "offset" => Reading::Offset,
                        "signed" => Reading::Signed,
                        x => {
                            return r.bad(told!("Steps are counted as twos, offset or signed, not {x}", x = own(x)))
                        }
                    };
                    if kind != Kind::Encoder {
                        return r.bad("Only an encoder is relative");
                    }
                }
                "accel" => {
                    c.accel = r.number("a number")? as f32;
                    if kind != Kind::Encoder || !(1. ..=32.).contains(&c.accel) {
                        return r.bad("accel is for encoders and goes from 1 to 32");
                    }
                }
                "takeover" => c.takeover = r.takeover()?,
                "pressure" if kind == Kind::Pad => c.pressure = true,
                x if tables::option(x).is_some() => {
                    return r.bad(told!("{x} is no option of this kind of control", x = own(x)))
                }
                x => return r.bad(told!("There is no option called {x}", x = own(x))),
            }
        }
        let Some(source) = source else {
            return r.bad(told!("Say what {name} sends: cc, fine, note, nrpn, bend, pressure or sysex", name = own(name)));
        };
        c.source = source;
        let long = matches!(c.source, Source::Sysex(_));
        if long != (kind == Kind::Message) {
            return r.bad(if long {
                "Only a message is told by its bytes"
            } else {
                "A message is written with sysex and its bytes"
            });
        }
        if kind == Kind::Encoder && !matches!(c.source, Source::Cc(_) | Source::Nrpn(_)) {
            return r.bad("Encoders send cc or nrpn");
        }
        self.out.controls.push(c);
        Ok(())
    }
    fn shown(&mut self, kind: Shows, line: &'a Line) -> Res<()> {
        let mut room = Room {
            locals: vec!["i".into()],
            slots: 1,
        };
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let name = r.name("a name")?;
        let mut count = self.known.shown.iter().find(|c| c.0 == name).unwrap().1;
        r.at += if count > 0 { 3 } else { 0 };
        let control = self.known.controls.iter().position(|c| c.0 == name);
        if let Some(i) = control {
            let own = self.known.controls[i].2;
            if count > 0 && count != own {
                return r.bad(told!("{name} is a control with another number of them", name = crate::lang::own(name)));
            }
            count = own;
        }
        let source = self.source(&mut r, true)?;
        let sends = control.map(|i| self.known.controls[i].1);
        let mut s = Shown {
            line: line.no,
            kind,
            count,
            control,
            source,
            channel: None,
            colors: None,
            values: None,
            rest: None,
            at: None,
            touch: None,
            width: 8,
            again: None,
        };
        while r.peek().is_some() {
            if s.source.is_none() {
                s.source = self.source(&mut r, true)?;
                if s.source.is_some() {
                    continue;
                }
            }
            let word = r.name("an option")?;
            match word {
                "channel" => s.channel = Some(r.expr()?),
                "colors" => {
                    let table = r.name("the name of a table of colors")?;
                    let Some(i) = self.known.colors.iter().position(|c| c == table) else {
                        return r.bad(told!("There is no table of colors called {table}", table = own(table)));
                    };
                    s.colors = Some(i);
                }
                "values" => {
                    let a = r.expr()?;
                    r.need_word("to")?;
                    s.values = Some((a, r.expr()?));
                }
                "rest" => s.rest = Some(r.expr()?),
                "at" => s.at = Some(r.expr()?),
                "touch" => {
                    let name = r.name("the name of a touch control")?;
                    let all = &self.known.controls;
                    let Some(i) = all.iter().position(|c| c.0 == name && c.1 == Kind::Touch) else {
                        return r.bad(told!("There is no touch control called {name}", name = own(name)));
                    };
                    if all[i].2 != count {
                        return r.bad(told!("{name} has another number of them", name = own(name)));
                    }
                    s.touch = Some(i);
                }
                "width" => {
                    let n = r.number("a number of letters")?;
                    if !(1. ..=256.).contains(&n) {
                        return r.bad("A display has 1 to 256 letters");
                    }
                    s.width = n as usize;
                }
                "again" => {
                    let n = r.number("milliseconds")?;
                    if !(20. ..=60_000.).contains(&n) {
                        return r.bad("again goes from 20 to 60000 milliseconds");
                    }
                    s.again = Some(n as u32);
                }
                x => return r.bad(told!("{x} is no option of something shown", x = own(x))),
            }
        }
        if s.source.is_none() && sends.is_none_or(|k| k == Kind::Message) {
            return r.bad(told!("Say what {name} is told: cc, fine, note, nrpn, bend, pressure or sysex", name = own(name)));
        }
        if kind == Shows::Display && !matches!(s.source, Some(Source::Sysex(_))) {
            return r.bad("A display is told with sysex and {text} in it");
        }
        self.out.shown.push(s);
        Ok(())
    }
    fn setting(&mut self, line: &'a Line) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let name = r.name("a name")?;
        r.need("=")?;
        let first = match r.first()?.ex {
            Ex::Lit(v @ (Value::Bool(_) | Value::Num(_) | Value::Text(_))) => v,
            _ => return r.bad("A setting begins with a number, a text, on or off"),
        };
        let range = if r.word("from") {
            let a = r.number("a number")?;
            r.need_word("to")?;
            Range::Number(a, r.number("a number")?)
        } else if r.word("of") {
            let mut all = vec![r.text("a choice")?.to_string()];
            while r.sign(",") {
                all.push(r.text("a choice")?.into());
            }
            Range::Choice(all)
        } else {
            match &first {
                Value::Bool(_) => Range::Switch,
                Value::Text(_) => Range::Free,
                _ => return r.bad("Say how far this number goes: from 1 to 16"),
            }
        };
        let label = match r.peek() {
            Some(_) => r.text("a label")?.to_string(),
            None => name.into(),
        };
        r.end()?;
        let slot = self.known.globals.iter().position(|g| g == name).unwrap();
        let s = Setting {
            name: name.into(),
            label,
            first,
            range,
            slot,
        };
        if !s.fits(&s.first) {
            return r.bad("The first value is not one of those it can have");
        }
        if self.out.settings.len() >= SETTINGS {
            return r.bad(told!("A script has at most {settings} settings", settings = SETTINGS));
        }
        self.out.settings.push(s);
        Ok(())
    }
    fn colors(&mut self, line: &'a Line) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        r.name("a name")?;
        r.end()?;
        let mut list: Vec<Shade> = vec![];
        while !self.is(&["end"]) {
            let line = self.next().expect("every table has its end");
            let mut r = self.reader(&mut room, line);
            let name = r.name("a name")?.to_string();
            r.need("=")?;
            let value = r.number("a value from 0 to 127")?;
            let channel = match r.word("channel") {
                true => Some(r.number("a channel")?),
                false => None,
            };
            let rgb = match r.peek() {
                Some(_) => {
                    let t = r.text("a color such as \"#ff0000\"")?;
                    let Some(c) = rgb(t) else {
                        return r.bad(told!("\"{t}\" is not a color. Write it as \"#ff0000\"", t = own(t)));
                    };
                    Some(c)
                }
                None => None,
            };
            r.end()?;
            if !(0. ..=127.).contains(&value) || value.fract() != 0. {
                return r.bad("A value goes from 0 to 127");
            }
            if channel.is_some_and(|c| !(1. ..=16.).contains(&c)) {
                return r.bad("Channels go from 1 to 16");
            }
            if list.iter().any(|s| s.name == name) {
                return r.bad(told!("{name} is in this table already", name));
            }
            list.push(Shade {
                name,
                value: value as u8,
                channel: channel.map(|c| c as u8 - 1),
                rgb,
            });
        }
        self.rest(&mut room)?;
        self.out.colors.push(Colors { list });
        Ok(())
    }
    /// Which elements a line is about, with `i` or another name for each.
    fn which(r: &mut Reader<'_, '_>, name: &str, count: usize) -> Res<Which> {
        if count == 0 {
            r.locals.push(String::new());
            *r.slots = (*r.slots).max(1);
            return Ok(Which::Single);
        }
        if let Some([Tok::Sign("["), Tok::Name(n), Tok::Sign("]")]) =
            r.line.toks.get(r.at..r.at + 3)
        {
            if r.variable(n).is_none() {
                r.at += 3;
                r.local(n)?;
                return Ok(Which::Each);
            }
        }
        if !matches!(r.peek(), Some(Tok::Sign("["))) {
            return r.bad(told!("Say which one of {name}: {name}[1] to {name}[{count}], or {name}[i] for each", name = own(name), count));
        }
        let one = r.element(name, count)?.expect("a row was counted");
        r.locals.push(String::new());
        *r.slots = (*r.slots).max(1);
        Ok(Which::One(one))
    }
    fn bind(&mut self, line: &'a Line, scope: usize) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let name = r.name("the name of a control")?;
        let Some(control) = r.k.controls.iter().position(|c| c.0 == name) else {
            let near = closest(name, r.k.controls.iter().map(|c| c.0.as_str()));
            return r.bad(told!("There is no control called {name}{near}", name = own(name), near));
        };
        let (_, kind, count) = r.k.controls[control].clone();
        if kind == Kind::Message {
            return r.bad("A message has no value to bind. Use on ... received");
        }
        let which = Self::which(&mut r, name, count)?;
        r.need_word("to")?;
        let root = r.name("a place in the program")?;
        if !places::root(root) {
            let near = closest(root, places::all().iter().map(|p| p.parts[0]));
            return r.bad(told!("{root} is no place in the program{near}", root = own(root), near));
        }
        let to = r.path(root)?;
        if to.aspect == Aspect::Touch && !matches!(kind, Kind::Button | Kind::Pad | Kind::Touch) {
            return r.bad("Bind a touch control to .touch");
        }
        let action = match to.place.kind {
            places::Kind::Action("") => true,
            places::Kind::Action(_) => {
                return r.bad(told!("{what} needs values. Use on ... pressed", what = to.place.script()))
            }
            _ if !to.place.write
                || matches!(to.aspect, Aspect::Text | Aspect::Name | Aspect::Steps) =>
            {
                return r.bad("This place can only be read. Use show")
            }
            _ => false,
        };
        let turned = matches!(kind, Kind::Encoder | Kind::Knob | Kind::Fader | Kind::Strip);
        if action && turned {
            return r.bad("Bind a button to something that is done");
        }
        if turned && matches!(to.place.kind, places::Kind::Text | places::Kind::Color) {
            return r.bad("A knob cannot give a text");
        }
        let mut b = Bind {
            line: line.no,
            control,
            which,
            to,
            takeover: None,
            invert: false,
            taper: false,
            hold: false,
            part: None,
            step: None,
        };
        while r.peek().is_some() {
            let word = r.name("an option")?;
            match tables::tie(word).map(|w| w.name) {
                Some("takeover") => b.takeover = Some(r.takeover()?),
                Some("invert") => b.invert = true,
                Some("taper") => b.taper = true,
                Some("hold") => b.hold = true,
                Some("from") => {
                    let a = r.number("a number from 0 to 1")?;
                    r.need_word("to")?;
                    let z = r.number("a number from 0 to 1")?;
                    if ![a, z].iter().all(|x| (0. ..=1.).contains(x)) || a == z {
                        return r.bad("The range goes from 0 to 1");
                    }
                    b.part = Some((a as f32, z as f32));
                }
                Some("step") => b.step = Some(r.expr()?),
                _ => return r.bad(told!("{word} is no option of a binding", word = own(word))),
            }
        }
        self.out.scopes[scope].binds.push(b);
        Ok(())
    }
    fn rule(&mut self, line: &'a Line, scope: usize) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let name = r.name("the name of a light or display")?;
        let Some(shown) = r.k.shown.iter().position(|c| c.0 == name) else {
            let near = closest(name, r.k.shown.iter().map(|c| c.0.as_str()));
            return r.bad(told!("There is no light, ring, motor or display called {name}{near}", name = own(name), near));
        };
        // Rows of a control are as long as the control's.
        let control = r.k.controls.iter().find(|c| c.0 == name);
        let count = control.map_or(r.k.shown[shown].1, |c| c.2);
        let which = Self::which(&mut r, name, count)?;
        r.need("=")?;
        let value = r.expr()?;
        r.end()?;
        self.out.scopes[scope].rules.push(Rule {
            shown,
            which,
            value,
        });
        Ok(())
    }
    /// The names in brackets behind an event.
    fn takes(r: &mut Reader<'_, '_>, most: usize) -> Res<usize> {
        let mut n = 0;
        if r.sign("(") {
            while !r.sign(")") {
                if n > 0 {
                    r.need(",")?;
                }
                let name = r.name("a name")?;
                r.local(name)?;
                n += 1;
            }
        }
        if n > most {
            return r.bad(match most {
                0 => say("Nothing comes with this event").to_string(),
                1 => say("Only one value comes with this event").into(),
                n => told!("Only {n} values come with this event", n),
            });
        }
        // Whatever is not named still comes.
        for _ in n..most {
            r.locals.push(String::new());
            *r.slots = (*r.slots).max(r.locals.len());
        }
        r.end()?;
        Ok(n)
    }
    fn on(&mut self, line: &'a Line, scope: usize) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        r.at = 1;
        let first = r.name("an event")?;
        if first == "change" {
            return self.watch(line, scope);
        }
        let control = r.k.controls.iter().position(|c| c.0 == first);
        let (event, control, takes) = if let Some(i) = control {
            let (_, kind, count) = r.k.controls[i].clone();
            let which = Self::which(&mut r, first, count)?;
            let word = r.name("what happens to it")?;
            use Kind::*;
            let (event, fits, takes) = match word {
                "moved" => (Event::Moved, matches!(kind, Knob | Fader | Strip), 1),
                "turned" => (Event::Turned, kind == Encoder, 1),
                "pressed" => (Event::Pressed, matches!(kind, Button | Pad | Touch), 1),
                "released" => (Event::Released, matches!(kind, Button | Pad | Touch), 0),
                "leaned" => (Event::Leaned, kind == Pad, 1),
                "received" => (Event::Received, kind == Message, 1),
                x => {
                    let near = closest(x, tables::EVENTS.iter().map(|e| e.name));
                    return r.bad(told!("There is no event called {x}{near}", x = own(x), near));
                }
            };
            if !fits {
                return r.bad(told!("{first} is never {word}", first = own(first), word = own(word)));
            }
            Self::takes(&mut r, takes)?;
            (event, Some((i, which)), 1 + takes)
        } else {
            let whole = scope == 0;
            let event = match first {
                "start" if whole => Event::Start,
                "stop" if whole => Event::Stop,
                "tick" => Event::Tick,
                "setting" if whole => {
                    r.need_word("changed")?;
                    Event::Setting
                }
                "mode" | "page" if whole => {
                    let name = r.name("its name")?;
                    let entered = match r.name("entered or left")? {
                        "entered" => true,
                        "left" => false,
                        x => return r.bad(told!("A {first} is entered or left, not {x}", first = own(first), x = own(x))),
                    };
                    let is = |s: &Scope| match (&s.when, first) {
                        (Belongs::Mode(n), "mode") | (Belongs::Page(n), "page") => n == name,
                        _ => false,
                    };
                    let Some(at) = self.out.scopes.iter().position(is) else {
                        return r.bad(told!("There is no {first} called {name} above this line", first = own(first), name = own(name)));
                    };
                    if first == "mode" {
                        Event::Mode(at, entered)
                    } else {
                        Event::Page(at, entered)
                    }
                }
                "osc" if whole => {
                    let address = r.text("an address")?;
                    if !address.starts_with('/') {
                        return r.bad("An address begins with /");
                    }
                    let address = address.to_string();
                    Self::takes(&mut r, 2)?;
                    let body = self.body(2, &mut room)?;
                    self.out.scopes[scope].handlers.push(Handler {
                        event: Event::Osc(address),
                        control: None,
                        body,
                    });
                    return Ok(());
                }
                x if tables::event(x).is_some() && !whole => {
                    return r.bad(told!("on {x} stands outside of modes, pages and layers", x = own(x)))
                }
                x => {
                    let controls = r.k.controls.iter().map(|c| c.0.as_str());
                    let events = tables::EVENTS.iter().map(|e| e.name);
                    let near = closest(x, controls.chain(events));
                    return r.bad(told!("There is no control or event called {x}{near}", x = own(x), near));
                }
            };
            Self::takes(&mut r, 0)?;
            (event, None, 0)
        };
        let body = self.body(takes, &mut room)?;
        self.out.scopes[scope].handlers.push(Handler {
            event,
            control,
            body,
        });
        Ok(())
    }
    fn watch(&mut self, line: &'a Line, scope: usize) -> Res<()> {
        let mut room = Room::default();
        // The name that counts is known before the value that uses it.
        let toks = &line.toks;
        let each = toks
            .iter()
            .position(|t| matches!(t, Tok::Name(n) if n == "for"));
        let mut count = 0;
        let mut r = self.reader(&mut room, line);
        match each.map(|i| toks.get(i + 1..i + 4)) {
            Some(Some([Tok::Name(n), Tok::Name(to), Tok::Num(x)]))
                if to == "to" && (1. ..=128.).contains(x) && x.fract() == 0. =>
            {
                count = *x as usize;
                r.local(n)?;
            }
            Some(_) => return r.bad("Write it as for i to 8, with at most 128"),
            None => {
                r.locals.push(String::new());
                *r.slots = 1;
            }
        }
        r.at = 2;
        let value = r.expr()?;
        r.at += if count > 0 { 4 } else { 0 };
        if r.word("as") {
            let name = r.name("a name")?;
            r.local(name)?;
        } else {
            r.locals.push(String::new());
            *r.slots = (*r.slots).max(2);
        }
        r.end()?;
        let body = self.body(2, &mut room)?;
        self.out.scopes[scope]
            .watches
            .push(Watch { count, value, body });
        Ok(())
    }
    fn scope(&mut self, when: Belongs, name: String, within: usize) -> Res<()> {
        self.out.scopes.push(Scope {
            name,
            when,
            within,
            binds: vec![],
            rules: vec![],
            handlers: vec![],
            watches: vec![],
        });
        let at = self.out.scopes.len() - 1;
        while !self.is(&["end"]) {
            let line = self.next().expect("every block has its end");
            self.part(line, at)?;
        }
        self.rest(&mut Room::default())?;
        Ok(())
    }
    /// One line outside of handlers.
    fn part(&mut self, line: &'a Line, scope: usize) -> Res<()> {
        let mut room = Room::default();
        let mut r = self.reader(&mut room, line);
        let first = r.name("a word")?;
        let top = scope == 0;
        let kind = kind_of(first);
        let shows = shows_of(first);
        if !top
            && (kind.is_some()
                || shows.is_some()
                || matches!(
                    first,
                    "let"
                        | "setting"
                        | "function"
                        | "colors"
                        | "name"
                        | "about"
                        | "match"
                        | "mode"
                        | "keys"
                ))
        {
            return r.bad(told!("{first} stands outside of modes, pages and layers", first = own(first)));
        }
        match first {
            "name" | "about" => {
                let text = r.text("a text")?.trim().to_string();
                r.end()?;
                if text.is_empty() || text.chars().count() > 200 {
                    return r.bad("This text has 1 to 200 letters");
                }
                let to = if first == "name" {
                    &mut self.out.name
                } else {
                    &mut self.out.about
                };
                *to = text;
            }
            "match" => match r.name("port or identity")? {
                "port" => loop {
                    let part = r.text("a part of the port's name")?;
                    if part.trim().is_empty() {
                        return r.bad("An empty name fits every port");
                    }
                    let part = part.to_lowercase();
                    let more = r.sign(",");
                    if !more {
                        r.end()?;
                    }
                    self.out.ports.push(part);
                    if !more {
                        return Ok(());
                    }
                    // Reading goes on behind the comma.
                    r = Reader {
                        k: self.known.clone(),
                        line,
                        at: r.at,
                        depth: 0,
                        locals: &mut room.locals,
                        slots: &mut room.slots,
                    };
                },
                "identity" => {
                    let text = r.text("the bytes of its answer")?;
                    r.end()?;
                    let p = match super::pattern(text) {
                        Ok(p) => p,
                        Err(e) => return r.bad(e),
                    };
                    if p.len() < 4 || p.iter().all(Option::is_none) {
                        return r.bad("These bytes fit too many devices");
                    }
                    self.out.identities.push(p);
                }
                x => return r.bad(told!("A device is found by port or identity, not {x}", x = own(x))),
            },
            "keys" => {
                r.end()?;
                self.out.keys = true;
            }
            "setting" => self.setting(line)?,
            "colors" => self.colors(line)?,
            "let" => {
                let name = r.name("a name")?;
                r.need("=")?;
                let v = r.expr()?;
                r.end()?;
                let slot = r.k.globals.iter().position(|g| g == name).unwrap();
                self.out.first.push((slot, v));
            }
            "function" => {
                r.name("a name")?;
                r.need("(")?;
                r.at -= 1;
                let takes = Self::takes(&mut r, 16)?;
                r.locals.truncate(takes);
                *r.slots = takes;
                let body = self.body(takes, &mut room)?;
                self.out.own.push(Own { body });
            }
            "mode" => {
                let name = r.name("a name")?.to_string();
                r.end()?;
                self.scope(Belongs::Mode(name.clone()), name, 0)?;
            }
            "page" => {
                let name = r.name("a name")?.to_string();
                r.end()?;
                let outer = &self.out.scopes[scope].when;
                if !matches!(outer, Belongs::Always | Belongs::Mode(_)) {
                    return r.bad("A page stands in a mode or outside of everything");
                }
                if self.out.pages(scope).any(|p| p.1 == name) {
                    return r.bad(told!("There is a page called {name} already", name));
                }
                self.scope(Belongs::Page(name.clone()), name, scope)?;
            }
            "layer" => {
                let name = r.name("a name")?.to_string();
                r.need_word("when")?;
                let when = r.expr()?;
                r.end()?;
                if matches!(self.out.scopes[scope].when, Belongs::Layer(_)) {
                    return r.bad("A layer cannot stand in a layer");
                }
                self.scope(Belongs::Layer(when), name, scope)?;
            }
            "bind" => self.bind(line, scope)?,
            "show" => self.rule(line, scope)?,
            "on" => self.on(line, scope)?,
            x => {
                if let Some(kind) = kind {
                    return self.control(kind, line);
                }
                if let Some(kind) = shows {
                    return self.shown(kind, line);
                }
                let words = [tables::PARTS, tables::CONTROLS, tables::SHOWN];
                let near = closest(x, words.into_iter().flatten().map(|w| w.name));
                return r.bad(told!("A line outside of handlers cannot begin with {x}{near}", x = own(x), near));
            }
        }
        Ok(())
    }
}
impl Reader<'_, '_> {
    fn takeover(&mut self) -> Res<Takeover> {
        Ok(match self.name("jump, pickup or scale")? {
            "jump" => Takeover::Jump,
            "pickup" => Takeover::Pickup,
            "scale" => Takeover::Scale,
            x => {
                return self.bad(told!("A control takes over by jump, pickup or scale, not {x}", x = own(x)))
            }
        })
    }
    /// What can be given a value.
    fn target(&self, e: Expr) -> Res<Target> {
        let mut at = vec![];
        let mut e = e;
        loop {
            match e.ex {
                Ex::Item(list, i) => {
                    at.insert(0, *i);
                    e = *list;
                }
                Ex::Local(n) => return Ok(Target::Local(n, at)),
                Ex::Global(n) => return Ok(Target::Global(n, at)),
                Ex::Place(p) if at.is_empty() => {
                    let fits = p.place.write && matches!(p.aspect, Aspect::Value | Aspect::Touch);
                    if !fits {
                        return self.bad(told!("{what} can only be read", what = p.place.script()));
                    }
                    return Ok(Target::Place(p));
                }
                _ => return self.bad("This cannot be given a value"),
            }
        }
    }
}
/// `#ff8000` as a number.
pub fn rgb(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

/// Read a whole script.
pub fn read(text: &str) -> Res<Rc<Program>> {
    let lines = lines(text)?;
    let mut f = File {
        lines: &lines,
        at: 0,
        known: Rc::default(),
        depth: 0,
        out: Program::default(),
    };
    f.names()?;
    f.out.scopes.push(Scope {
        name: String::new(),
        when: Belongs::Always,
        within: 0,
        binds: vec![],
        rules: vec![],
        handlers: vec![],
        watches: vec![],
    });
    while let Some(line) = f.next() {
        f.part(line, 0)?;
    }
    if f.out.name.is_empty() {
        return Err(Fault::new(
            1,
            "The script has no name. Begin with name \"...\"",
        ));
    }
    let count = |n: usize| n.max(1);
    let all: usize = (f.out.controls.iter().map(|c| count(c.count)))
        .chain(f.out.shown.iter().map(|s| count(s.count)))
        .sum();
    if all > MAX_CONTROLS {
        return Err(Fault::new(1, "The script has too many controls"));
    }
    f.out.globals = f.known.globals.clone();
    // Functions are called by their place, which is that of their names.
    debug_assert!(f.out.own.len() == f.known.own.len());
    Ok(Rc::new(f.out))
}
