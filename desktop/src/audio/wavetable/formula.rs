// SPDX-License-Identifier: GPL-3.0-or-later
//! Tables from an expression. `x` runs from 0 to 1 through a cycle and `y`
//! from 0 to 1 through the table, as in `sin(tau*x) * (1-y) + saw(x) * y`.
//!
//! An expression is read into a short list of steps before anything runs. Its
//! length, its depth and the number of steps have limits, it has no loops and
//! names nothing but what stands here, so the longest one takes a known time.
use super::*;
use crate::lang::own;

/// Most characters, steps and brackets inside of each other.
pub const TEXT: usize = 500;
pub const STEPS: usize = 128;
pub const DEEP: usize = 24;

/// Names of functions with how many values they take.
pub const FUNCTIONS: [(&str, usize); 24] = [
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("atan", 1),
    ("tanh", 1),
    ("exp", 1),
    ("ln", 1),
    ("sqrt", 1),
    ("abs", 1),
    ("sign", 1),
    ("floor", 1),
    ("ceil", 1),
    ("round", 1),
    ("fract", 1),
    ("saw", 1),
    ("tri", 1),
    ("square", 1),
    ("rand", 1),
    ("min", 2),
    ("max", 2),
    ("mod", 2),
    ("pow", 2),
    ("mix", 3),
    ("clamp", 3),
];
/// What else has a name.
#[cfg(test)]
pub const NAMES: [&str; 4] = ["x", "y", "pi", "tau"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Number(f64),
    X,
    Y,
    Turn,
    Two(u8),
    Call(u8),
}
/// An expression that was found good.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula(Vec<Do>);

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    out: Vec<Do>,
    deep: usize,
}
impl Reader<'_> {
    fn here(&self) -> String {
        told!("at character {at}", at = self.at + 1)
    }
    fn next(&mut self) -> u8 {
        while self.text.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        self.text.get(self.at).copied().unwrap_or(0)
    }
    fn eat(&mut self, c: u8) -> bool {
        let there = self.next() == c;
        self.at += usize::from(there);
        there
    }
    fn put(&mut self, d: Do) -> Result<()> {
        ensure!(self.out.len() < STEPS, "This expression has too many parts");
        self.out.push(d);
        Ok(())
    }
    /// Each level has operators that bind closer than those before it.
    fn level(&mut self, n: usize) -> Result<()> {
        const LEVELS: [&[u8]; 3] = [b"<>", b"+-", b"*/%"];
        let Some(all) = LEVELS.get(n) else {
            return self.signed();
        };
        self.level(n + 1)?;
        loop {
            let c = self.next();
            if c == 0 || !all.contains(&c) {
                return Ok(());
            }
            self.at += 1;
            self.level(n + 1)?;
            self.put(Do::Two(c))?;
        }
    }
    fn signed(&mut self) -> Result<()> {
        self.deep += 1;
        ensure!(self.deep <= DEEP, "This expression is nested too deeply");
        if self.eat(b'-') {
            self.signed()?;
            self.put(Do::Turn)?;
        } else if self.eat(b'+') {
            self.signed()?;
        } else {
            self.value()?;
            // To the power of what follows, from the right to the left.
            if self.eat(b'^') {
                self.signed()?;
                self.put(Do::Two(b'^'))?;
            }
        }
        self.deep -= 1;
        Ok(())
    }
    fn value(&mut self) -> Result<()> {
        let c = self.next();
        let from = self.at;
        if c == b'(' {
            self.at += 1;
            self.level(0)?;
            ensure!(self.eat(b')'), "A bracket is not closed {here}", here = self.here());
            return Ok(());
        }
        let run = |f: fn(&u8) -> bool| self.text[from..].iter().take_while(|c| f(c)).count();
        if c.is_ascii_digit() || c == b'.' {
            let len = run(|c| c.is_ascii_digit() || *c == b'.');
            let text = std::str::from_utf8(&self.text[from..from + len])?;
            let n: Option<f64> = text.parse().ok().filter(|n: &f64| n.is_finite());
            let n = n.with_context(|| told!("\"{text}\" is not a number", text = own(text)))?;
            self.at += len;
            return self.put(Do::Number(n));
        }
        if c.is_ascii_alphabetic() {
            let len = run(|c| c.is_ascii_alphanumeric());
            let name = std::str::from_utf8(&self.text[from..from + len])?.to_ascii_lowercase();
            self.at += len;
            match &*name {
                "x" => return self.put(Do::X),
                "y" => return self.put(Do::Y),
                "pi" => return self.put(Do::Number(TAU / 2.)),
                "tau" => return self.put(Do::Number(TAU)),
                _ => {}
            }
            let known = FUNCTIONS.iter().position(|f| f.0 == name);
            let i = known.with_context(|| told!("\"{name}\" is not known here", name))?;
            let takes = FUNCTIONS[i].1;
            let wants = || match takes {
                1 => told!("{name} takes one value in brackets", name),
                n => told!("{name} takes {n} values in brackets, with commas", name, n),
            };
            ensure!(self.eat(b'('), wants());
            for k in 0..takes {
                ensure!(k == 0 || self.eat(b','), wants());
                self.level(0)?;
            }
            ensure!(self.eat(b')'), wants());
            return self.put(Do::Call(i as u8));
        }
        match c {
            0 => bail!("Something is missing at the end"),
            _ => bail!("This cannot be read {here}", here = self.here()),
        }
    }
}
impl Formula {
    pub fn read(text: &str) -> Result<Self> {
        ensure!(!text.trim().is_empty(), "Write an expression first");
        ensure!(
            text.chars().count() <= TEXT,
            "An expression has {most} characters at most",
            most = self::TEXT);
        let odd = text.chars().find(|c| !(c.is_ascii_graphic() || *c == ' '));
        if let Some(c) = odd {
            bail!("\"{sign}\" has no meaning here", sign = c.escape_default().to_string());
        }
        let mut r = Reader {
            text: text.as_bytes(),
            at: 0,
            out: vec![],
            deep: 0,
        };
        r.level(0)?;
        ensure!(r.next() == 0, "This cannot be read {here}", here = r.here());
        Ok(Self(r.out))
    }
    /// Its value at one place. It may be no number.
    pub fn at(&self, x: f64, y: f64) -> f64 {
        // Every step takes what lies on top and leaves one value.
        let mut pile = [0f64; STEPS];
        let mut n = 0;
        for d in &self.0 {
            let takes = match d {
                Do::Number(_) | Do::X | Do::Y => 0,
                Do::Turn => 1,
                Do::Two(_) => 2,
                Do::Call(i) => FUNCTIONS[*i as usize].1,
            };
            n -= takes;
            let (a, b, c) = (pile[n], pile[(n + 1) % STEPS], pile[(n + 2) % STEPS]);
            pile[n] = match d {
                Do::Number(v) => *v,
                Do::X => x,
                Do::Y => y,
                Do::Turn => -a,
                Do::Two(b'+') => a + b,
                Do::Two(b'-') => a - b,
                Do::Two(b'*') => a * b,
                Do::Two(b'/') => a / b,
                Do::Two(b'%') => a - b * (a / b).floor(),
                Do::Two(b'<') => f64::from(a < b),
                Do::Two(b'>') => f64::from(a > b),
                Do::Two(_) => a.xpowf(b),
                Do::Call(i) => call(FUNCTIONS[*i as usize].0, a, b, c),
            };
            n += 1;
        }
        pile[0]
    }
    /// A table of so many cycles.
    pub fn table(&self, name: &str, count: usize) -> Result<Own> {
        let count = count.clamp(1, MOST);
        let mut cycles = Vec::with_capacity(count);
        for k in 0..count {
            let y = k as f64 / (count - 1).max(1) as f64;
            let one = (0..sheet::SIZE).map(|i| {
                let x = i as f64 / sheet::SIZE as f64;
                let v = self.at(x, y);
                ensure!(
                    v.is_finite() && v.abs() < 1e9,
                    "This gives no usable number at x = {x:.3} and y = {y:.3}",
                    x,
                    y);
                Ok(v as f32)
            });
            cycles.push(one.collect::<Result<Vec<f32>>>()?);
        }
        // Whatever it comes to, it is brought to full scale once.
        let all: Vec<f32> = cycles.concat();
        Own::new(name, &all, sheet::SIZE).context("This gives nothing but zero")
    }
}
fn call(name: &str, a: f64, b: f64, c: f64) -> f64 {
    let turn = |a: f64| a - a.floor();
    match name {
        "sin" => a.xsin(),
        "cos" => a.xcos(),
        "tan" => a.xtan(),
        "atan" => a.xatan(),
        "tanh" => a.xtanh(),
        "exp" => a.xexp(),
        "ln" => a.xln(),
        "sqrt" => a.sqrt(),
        "abs" => a.abs(),
        "sign" => f64::from(a > 0.) - f64::from(a < 0.),
        "floor" => a.floor(),
        "ceil" => a.ceil(),
        "round" => a.round(),
        "fract" => turn(a),
        // These three have one cycle for each whole number.
        "saw" => 1. - 2. * turn(a),
        "tri" => 1. - 4. * (turn(a + 0.25) - 0.5).abs(),
        "square" => 1. - 2. * f64::from(turn(a) >= 0.5),
        "rand" => {
            let i = a.floor().clamp(-1e15, 1e15) as i64 as u64;
            f64::from(dsp::random(11, i & 0xff_ffff_ffff))
        }
        "min" => a.min(b),
        "max" => a.max(b),
        "mod" => a - b * (a / b).floor(),
        "pow" => a.xpowf(b),
        "mix" => a + (b - a) * c,
        // Not `clamp`, which gives up where the ends are the wrong way round.
        _ => a.max(b).min(c),
    }
}
