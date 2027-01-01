// SPDX-License-Identifier: GPL-3.0-or-later
//! The language by itself, against a program that is only a table.
use super::{
    super::{
        motors,
        places::{Aspect, Place},
    },
    run::{Effect, Index, Script, World, KEPT},
    *,
};
use crate::session::LiveMidi;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Places that remember what they are given.
#[derive(Default)]
pub struct Fake {
    pub at: BTreeMap<String, Value>,
    pub done: Vec<String>,
}
fn path(p: &Place, at: &[Index], a: Aspect) -> String {
    let mut at = at.iter();
    let part = |x: &&str| match *x {
        "#" | "@" => match at.next().unwrap() {
            Index::Num(n) => n.to_string(),
            Index::Text(t) => t.to_string(),
        },
        x => x.into(),
    };
    let mut out: Vec<String> = p.parts.iter().map(part).collect();
    if a != Aspect::Value {
        out.push(format!("{a:?}").to_lowercase());
    }
    out.join("/")
}
impl World for Fake {
    fn read(&mut self, p: &'static Place, at: &[Index], a: Aspect) -> Result<Value, String> {
        Ok(self.at.get(&path(p, at, a)).cloned().unwrap_or_default())
    }
    fn write(
        &mut self,
        p: &'static Place,
        at: &[Index],
        a: Aspect,
        v: &Value,
    ) -> Result<(), String> {
        self.at.insert(path(p, at, a), v.clone());
        Ok(())
    }
    fn act(&mut self, p: &'static Place, at: &[Index], args: &[Value]) -> Result<(), String> {
        let args: Vec<String> = args.iter().map(Value::show).collect();
        let args = args.join(" ");
        let one = format!("{} {args}", path(p, at, Aspect::Value));
        self.done.push(one.trim().into());
        Ok(())
    }
}
struct Bench {
    s: Script,
    w: Fake,
    now: Instant,
}
impl Bench {
    fn new(text: &str) -> Self {
        Self::with(text, &[])
    }
    fn with(text: &str, places: &[(&str, Value)]) -> Self {
        let text = format!("name \"Test\"\n{text}");
        let s = Script::load(&text, &BTreeMap::new()).unwrap_or_else(|e| panic!("{e}\n{text}"));
        let mut b = Self {
            s,
            w: Fake::default(),
            now: Instant::now(),
        };
        for (at, v) in places {
            b.w.at.insert((*at).into(), v.clone());
        }
        b.s.start(&mut b.w, b.now);
        b
    }
    fn wait(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
        self.s.tick(&mut self.w, self.now);
    }
    /// Bytes as they come out of a cable.
    fn hear(&mut self, bytes: &str) {
        let mut parser = crate::session::Parsed::default();
        for b in from_hex(bytes) {
            if let Some(m) = parser.feed(b) {
                self.s.hear(m, &mut self.w, self.now);
            }
        }
    }
    /// What the device is told by the next tick.
    fn shows(&mut self) -> String {
        self.wait(40);
        to_hex(&self.bytes())
    }
    fn cc(&mut self, control: u8, value: u8) -> bool {
        let m = LiveMidi::Control {
            channel: 0,
            control,
            value,
        };
        self.s.hear(m, &mut self.w, self.now)
    }
    fn note(&mut self, key: u8, velocity: u8) -> bool {
        let channel = 0;
        let m = match velocity {
            0 => LiveMidi::Off { channel, key },
            velocity => LiveMidi::On {
                channel,
                key,
                velocity,
            },
        };
        self.s.hear(m, &mut self.w, self.now)
    }
    /// What was written with `log` since the last time.
    fn said(&mut self) -> Vec<String> {
        let all = std::mem::take(&mut self.s.effects);
        all.into_iter()
            .filter_map(|e| match e {
                Effect::Log(t) => Some(t),
                _ => None,
            })
            .collect()
    }
    fn bytes(&mut self) -> Vec<Vec<u8>> {
        let all = std::mem::take(&mut self.s.effects);
        all.into_iter()
            .filter_map(|e| match e {
                Effect::Bytes(b) | Effect::Later(b) => Some(b),
                _ => None,
            })
            .collect()
    }
    fn faults(&mut self) -> Vec<String> {
        std::mem::take(&mut self.s.faults)
            .iter()
            .map(Fault::to_string)
            .collect()
    }
    fn at(&self, path: &str) -> f64 {
        self.w.at[path].num().unwrap()
    }
}
fn from_hex(text: &str) -> Vec<u8> {
    let all = text.split_whitespace();
    all.map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}
fn to_hex(all: &[Vec<u8>]) -> String {
    let one = |m: &Vec<u8>| {
        let m: Vec<String> = m.iter().map(|b| format!("{b:02x}")).collect();
        m.join(" ")
    };
    all.iter().map(one).collect::<Vec<_>>().join(", ")
}
/// What the lines of `on start` log.
fn run(body: &str) -> Vec<String> {
    let mut b = Bench::new(&format!("on start\n{body}\nend"));
    let faults = b.faults();
    assert!(faults.is_empty(), "{faults:?}\n{body}");
    b.said()
}
fn value(e: &str) -> String {
    run(&format!("log({e})")).pop().unwrap()
}
fn fault(body: &str) -> String {
    let mut b = Bench::new(&format!("on start\n{body}\nend"));
    b.faults().first().cloned().unwrap_or_default()
}
fn refused(text: &str) -> String {
    match Script::load(&format!("name \"Test\"\n{text}"), &BTreeMap::new()) {
        Ok(_) => panic!("this was taken:\n{text}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn every_statement_does_what_the_table_says() {
    assert_eq!(
        run("let x = 1\nx = x + 1\nx += 3\nx *= 4\nx -= 2\nx /= 9\nlog(x)"),
        ["2"]
    );
    assert_eq!(
        run("for i = 1 to 3\nif i == 1\nlog(\"a\")\nelif i == 2\nlog(\"b\")\nelse\nlog(\"c\")\nend\nend"),
        ["a", "b", "c"]
    );
    assert_eq!(run("let n = 0\nwhile n < 3\nn += 1\nend\nlog(n)"), ["3"]);
    assert_eq!(run("let n = 0\nrepeat 5\nn += 2\nend\nlog(n)"), ["10"]);
    assert_eq!(
        run("for i = 10 to 1 step -4\nlog(i)\nend"),
        ["10", "6", "2"]
    );
    assert_eq!(
        run("for i = 0 to 1 step 0.1\nif i > 0.95\nlog(i)\nend\nend"),
        ["1"]
    );
    assert_eq!(
        run("for x in [3, \"b\", [1, 2]]\nlog(x)\nend"),
        ["3", "b", "1, 2"]
    );
    assert_eq!(
        run("for i = 1 to 9\nif i == 2\ncontinue\nend\nif i == 4\nbreak\nend\nlog(i)\nend"),
        ["1", "3"]
    );
    assert_eq!(run("log(1)\nreturn\nlog(2)"), ["1"]);
    // A bracket behind a word belongs to the word.
    let mut b = Bench::new("function f(x)\nif (x + 1) > 2\nreturn [x, 1][1]\nend\nreturn (x)\nend\non start\nlog(f(5))\nlog(f(0))\nend");
    assert_eq!(b.said(), ["5", "0"]);
    // Lists change in place, and copies of them do not.
    assert_eq!(
        run("let a = [1, [2, 3]]\nlet b = a\na[2][1] = 9\na[-2] = 8\nlog(a)\nlog(b)"),
        ["8, 9, 3", "1, 2, 3"]
    );
    // A variable of a block is gone behind it.
    assert!(refused("on start\nif on\nlet x = 1\nend\nlog(x)\nend")
        .contains("Line 6: There is nothing called x"));
    let mut b = Bench::new(
        "let total = 5\nfunction twice(a)\nreturn a * 2\nend\nfunction add_up(n)\nif n == 0\nreturn 0\nend\n\
         return n + add_up(n - 1)\nend\non start\nlog(twice(4))\nlog(add_up(10))\ntotal = total + 1\nlog(total)\nend",
    );
    assert_eq!(b.said(), ["8", "55", "6"]);
}

#[test]
fn values_and_signs_are_worked_out_in_order() {
    let all = [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("10 - 2 - 3", "5"),
        ("-3 % 8", "5"),
        ("7 / 2", "3.5"),
        ("0x10 + 1", "17"),
        ("1 / 3", "0.333333"),
        ("2 < 3 and 3 <= 3", "on"),
        ("not 1 == 1 or on", "on"),
        ("\"a\" < \"b\"", "on"),
        ("\"n\" + 4 + 2", "n42"),
        ("[1, 2] + [3]", "1, 2, 3"),
        ("[1, 2] == [1, 2]", "on"),
        ("none == off", "off"),
        ("\"abc\"[2]", "b"),
        ("[5, 6][-1]", "6"),
        ("[5, 6][3]", "none"),
        ("min(3, 1, 2)", "1"),
        ("max([3, 9, 2])", "9"),
        ("floor(-1.5)", "-2"),
        ("ceil(1.2)", "2"),
        ("round(2.345, 2)", "2.35"),
        ("abs(-4)", "4"),
        ("sqrt(16)", "4"),
        ("power(2, 10)", "1024"),
        ("clamp(12, 0, 7)", "7"),
        ("scale(5, 0, 10, 100, 200)", "150"),
        ("choose(1 > 2, \"a\", \"b\")", "b"),
        ("choose(on, 1, 1 / 0)", "1"),
        ("kind([])", "list"),
        ("number(\" 12.5 \")", "12.5"),
        ("number(\"x\")", "none"),
        ("text(3.14159, 2)", "3.14"),
        ("length(\"abcd\") + length([1])", "5"),
        ("part([1, 2, 3, 4], 2, 2)", "2, 3"),
        ("part(\"hello\", 3)", "llo"),
        ("find([4, 5, 6], 6)", "3"),
        ("find(\"hello\", \"lo\")", "4"),
        ("add([1], 2)", "1, 2"),
        ("list(3, 0)", "0, 0, 0"),
        ("range(3, 6)", "3, 4, 5, 6"),
        ("reverse([1, 2])", "2, 1"),
        ("sort([3, \"b\", 1, \"a\"])", "1, 3, a, b"),
        ("join([1, 2], \"-\")", "1-2"),
        ("split(\"a,b\", \",\")", "a, b"),
        ("upper(\"ab\") + lower(\"CD\")", "ABcd"),
        ("fit(\"abc\", 5) + \"|\"", "abc  |"),
        ("fit(\"abcdef\", 3)", "abc"),
        ("codes(\"Aä\")", "65, 97"),
        ("hex(\"f0 0a\")", "240, 10"),
        ("hex([240, 10])", "f0 0a"),
        ("both(12, 10)", "8"),
        ("either(12, 10)", "14"),
        ("differ(12, 10)", "6"),
        ("shift_bits(1, 7)", "128"),
        ("shift_bits(128, -7)", "1"),
        ("key_name(60)", "C4"),
        ("in_scale(61, 0, \"major\")", "off"),
        ("scale_key(7, 0, \"major\")", "12"),
        ("scale_key(36, 2, \"natural minor\")", "64"),
        ("length(scale_names())", "40"),
        ("grid_key(2, 2, 36, 0, \"major\", \"fourths\")", "42"),
        ("grid_key(1, 2, 60, 0, \"major\", \"in_scale\")", "65"),
        ("grid_key(5, 1, 36, 0, \"major\", \"drums\")", "68"),
        ("round(untaper(taper(0.6)), 3)", "0.6"),
        ("random(1)", "1"),
        ("time()", "0"),
    ];
    for (e, want) in all {
        assert_eq!(value(e), want, "{e}");
    }
    // The rest has more to do with the device or the program.
    let other = [
        "nearest",
        "mode_name",
        "page_name",
        "page_number",
        "send",
        "osc",
        "notify",
        "log",
        "refresh",
    ];
    for f in tables::FUNCTIONS {
        let shown = all.iter().any(|(e, _)| e.contains(&format!("{}(", f.name)));
        assert!(
            shown || other.contains(&f.name),
            "{} belongs in the list above",
            f.name
        );
    }
}

#[test]
fn what_is_misspelt_is_told_with_its_line() {
    for (text, want) in [
        (
            "\n\nknob a cc 20\nbind a to trak.level",
            "Line 5: trak is no place in the program. Did you mean track?",
        ),
        (
            "knob a cc 20\nbind a to track.levle",
            "Line 3: There is no place track.levle. Did you mean track.level?",
        ),
        (
            "knob a cc 200",
            "Line 2: A controller goes from 0 to 119, and number 1 would be 200",
        ),
        (
            "knob a[8] cc 114 + i",
            "Line 2: A controller goes from 0 to 119, and number 6 would be 120",
        ),
        (
            "knob a cc 20\nknob b cc 20",
            "Line 3: b 1 sends the same as a 1: CC 20",
        ),
        (
            "knob a cc 20\nknob a cc 21",
            "Line 3: There is something called a already",
        ),
        (
            "knob track cc 20",
            "Line 2: track is a place in the program. Choose another name",
        ),
        (
            "on start\nlog(\"a)\nend",
            "Line 3: This text has no closing \"",
        ),
        ("on start\nlog(1", "Line 3: A bracket is never closed"),
        ("on start\nlog(1)", "Line 2: This on has no end"),
        ("end", "Line 2: This end closes nothing"),
        (
            "on start\nlgo(1)\nend",
            "Line 3: There is no function called lgo. Did you mean log?",
        ),
        ("on start\n5 = 4\nend", "Line 3: A line cannot begin with 5"),
        (
            "on start\nlog(1) 2\nend",
            "Line 3: 2 is left over at the end of the line",
        ),
        (
            "on start\nlet x = 1 @ 2\nend",
            "Line 3: @ means nothing here",
        ),
        ("on start\n1.2.3\nend", "Line 3: 1.2.3 is not a number"),
        (
            "knob a cc 20\non a pressed(v)\nend",
            "Line 3: a is never pressed",
        ),
        (
            "knob a[4] cc 20 + i\non a moved(v)\nend",
            "Line 3: Say which one of a: a[1] to a[4], or a[i] for each",
        ),
        (
            "on start\nenter mix\nend",
            "Line 3: There is no mode called mix",
        ),
        ("on start\nabs(1, 2)\nend", "Line 3: abs is written abs(x)"),
        (
            "function f(a)\nend\non start\nf()\nend",
            "Line 5: f takes 1 values and gets 0",
        ),
        (
            "on start\ntrack.meter = 1\nend",
            "Line 3: track.meter can only be read",
        ),
        (
            "on start\ntransport.play\nend",
            "Line 3: transport.play() is something to do. Write it with ( ) behind it",
        ),
        (
            "button a note 1\nbind a to track.meter",
            "Line 3: This place can only be read. Use show",
        ),
        (
            "message m sysex \"f0 zz\"",
            "Line 2: \"zz\" is not a byte. Bytes are written 00 to ff",
        ),
        (
            "light a sysex \"f0 {valu} f7\"",
            "Line 2: {valu} is not something that can be filled in",
        ),
        (
            "setting x = 9 from 1 to 8",
            "Line 2: The first value is not one of those it can have",
        ),
        (
            "mode a\nknob b cc 1\nend",
            "Line 3: knob stands outside of modes, pages and layers",
        ),
        (
            "colors c\nred = 300\nend",
            "Line 3: A value goes from 0 to 127",
        ),
        (
            "let x = track.level",
            "Line 2: The program can only be asked in handlers, functions and rules",
        ),
        (
            "wibble 3",
            "Line 2: A line outside of handlers cannot begin with wibble",
        ),
    ] {
        assert_eq!(refused(text), want, "{text}");
    }
    let none = Script::load("knob a cc 1", &BTreeMap::new());
    assert!(none.is_err_and(|e| e.text.contains("no name")));
}

#[test]
fn what_goes_wrong_later_is_told_with_its_line_and_the_rest_goes_on() {
    for (body, want) in [
        ("log(1 / 0)", "Line 3: Nothing can be divided by 0"),
        ("log(1 + none)", "Line 3: + does not go with 1 and none"),
        (
            "let a = [1]\na[2] = 1",
            "Line 4: There is no number 2 among 1",
        ),
        (
            "log(sqrt(-1))",
            "Line 3: There is no square root of less than 0",
        ),
        (
            "send([144, 60])",
            "Line 3: These bytes are no whole messages: 144, 60",
        ),
        (
            "send(\"90 3c 80\")",
            "Line 3: These bytes are no whole messages: 90 3c 80",
        ),
        ("log(upper(3))", "Line 3: upper takes a text and gets 3"),
        ("for x in 3\nend", "Line 3: Expected a list and got 3"),
        ("log(power(10, 999))", "Line 3: This number is too large"),
        (
            "enter (\"nowhere\")",
            "Line 3: There is no mode called nowhere",
        ),
        ("turn next", "Line 3: There are no pages here"),
    ] {
        assert_eq!(fault(body), want, "{body}");
    }
    let mut b = Bench::new("button a note 1\nbutton c note 2\non a pressed(v)\nlog(1)\nlog(none + 1)\nlog(2)\nend\non c pressed(v)\nlog(3)\nend");
    b.note(1, 100);
    b.note(2, 100);
    assert_eq!(b.said(), ["1", "3"]);
    assert_eq!(b.faults().len(), 1);
}

#[test]
fn a_script_that_never_ends_is_stopped() {
    let began = Instant::now();
    let mut b = Bench::new(
        "let n = 0\nbutton a note 1\nbutton c note 2\non a pressed(v)\nwhile on\nn += 1\nend\nend\non c pressed(v)\nlog(\"fine\")\nend",
    );
    b.note(1, 100);
    let faults = b.faults();
    assert_eq!(faults.len(), 1);
    let never = "This never came to an end";
    let line = [6, 7].map(|n| format!("Line {n}: {never}"));
    assert!(line.iter().any(|l| faults[0].starts_with(l)), "{faults:?}");
    // The rest works on.
    b.note(1, 0);
    b.note(2, 100);
    assert_eq!(b.said(), ["fine"]);
    // Again and again, and it is over.
    for _ in 0..4 {
        b.note(1, 100);
        b.note(1, 0);
    }
    assert!(b.s.over && b.faults().last().unwrap().contains("was stopped"));
    b.note(2, 0);
    assert!(!b.note(2, 100) || b.said().is_empty());
    // Every other way to go on for ever.
    for body in [
        "repeat 1000000000\nend",
        "for i = 1 to 1000000000\nend",
        "let t = \"abcdefgh\"\nrepeat 40\nt = t + t\nend",
        "let l = [1]\nrepeat 40\nl = l + l\nend",
        "let l = list(4000, \"x\")\nrepeat 9999\nl = add(part(l, 2), 1)\nend",
        "let l = [1]\nrepeat 99\nl = [l]\nend",
        "let l = list(4000, list(4000, 1))\nlet m = list(4000, l)\nlog(m == list(4000, list(4000, list(4000, 1))))",
        "repeat 9999\nlog(1)\nend",
    ] {
        assert!(!fault(body).is_empty(), "{body}");
    }
    let mut b = Bench::new("function f(n)\nreturn f(n + 1)\nend\non start\nf(1)\nend");
    assert!(b.faults()[0].contains("without an end"));
    let mut b = Bench::new("function f()\nafter 0 f()\nafter 0 f()\nend\non start\nf()\nend");
    for _ in 0..200 {
        b.wait(20);
    }
    assert!(b.faults()[0].contains("Too many calls are waiting"));
    // Rules that never end are given up with the whole script.
    let mut b = Bench::new("light a[4] note i\nfunction f()\nwhile on\nend\nend\nshow a[i] = f()");
    for _ in 0..4 {
        b.wait(20);
    }
    assert!(b.s.over);
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn variables_cannot_grow_without_an_end() {
    let mut b = Bench::new(
        "let kept = []\nlet other = 7\nbutton a note 1\non a pressed(v)\nif length(kept) < 4000\nkept = add(kept, fit(\"\", 4000))\nend\nend",
    );
    let mut told = false;
    for _ in 0..3000 {
        b.note(1, 1);
        b.note(1, 0);
        let faults = b.faults();
        told |= faults
            .iter()
            .any(|f| f.contains("hold too much, kept above all"));
    }
    assert!(told);
    b.s.set("none", &Value::None, &mut b.w);
    const { assert!(KEPT < 8 << 20) };
}

#[test]
fn deep_brackets_and_blocks_are_refused() {
    assert!(refused(&format!(
        "on start\nlog({}1{})\nend",
        "(".repeat(500),
        ")".repeat(500)
    ))
    .contains("too deep"));
    assert!(refused(&format!("on start\nlog({}1)\nend", "-".repeat(5000))).contains("too deep"));
    assert!(
        refused(&format!("on start\nlog({} 1)\nend", "not ".repeat(5000))).contains("too deep")
    );
    let deep = format!(
        "on start\n{}{}\nend",
        "if on\n".repeat(200),
        "end\n".repeat(200)
    );
    assert!(refused(&deep).contains("too deep"));
    // Long sums lean to one side, which is as deep.
    let mut b = Bench::new(&format!("on start\nlog(1{})\nend", " + 1".repeat(3000)));
    assert!(b.faults()[0].contains("too deep"));
}

// ----------------------------------------------------------------- devices

#[test]
fn every_message_a_control_can_send_is_read() {
    let moved = "on a moved(x)\nlog(round(x, 3))\nend";
    let turned = "on a turned(n)\nlog(n)\nend";
    let pushed =
        "on a pressed(v)\nlog(\"down \" + round(v, 3))\nend\non a released\nlog(\"up\")\nend";
    let leaned = format!("{pushed}\non a leaned(x)\nlog(round(x, 3))\nend");
    for (control, handlers, bytes, want) in [
        (
            "knob a cc 20",
            moved,
            "b0 14 40 b0 15 7f b5 14 7f",
            &["0.504", "1"][..],
        ),
        ("knob a cc 20 channel 3", moved, "b0 14 40 b2 14 00", &["0"]),
        ("knob a channel 3 cc 20", moved, "b0 14 40 b2 14 7f", &["1"]),
        // The first half counts at once, and the second makes it exact.
        (
            "fader a fine 7",
            moved,
            "b0 07 7f b0 27 7f",
            &["0.992", "1"],
        ),
        (
            "fader a nrpn 130",
            moved,
            "b0 63 01 b0 62 02 b0 06 7f b0 26 7f",
            &["0.992", "1"],
        ),
        ("fader a nrpn 130", moved, "b0 63 01 b0 62 03 b0 06 7f", &[]),
        (
            "strip a bend",
            moved,
            "e0 00 00 e0 00 40 e0 7f 7f",
            &["0", "0.5", "1"],
        ),
        ("strip a pressure", moved, "d0 7f d0 00", &["1", "0"]),
        (
            "button a note 5",
            pushed,
            "90 05 64 80 05 00 90 05 01 90 05 00",
            &["down 0.787", "up", "down 0.008", "up"],
        ),
        (
            "button a cc 98",
            pushed,
            "b0 62 7f b0 62 00",
            &["down 1", "up"],
        ),
        // Only while it is down, and of its key or the whole channel.
        (
            "pad a note 36 pressure",
            &leaned,
            "a0 24 40 90 24 7f a0 24 40 a0 25 10 d0 7f 80 24 00 d0 10",
            &["down 1", "0.504", "1", "up"],
        ),
        (
            "encoder a cc 9 relative twos",
            turned,
            "b0 09 01 b0 09 7f b0 09 03 b0 09 7d",
            &["1", "-1", "3", "-3"],
        ),
        (
            "encoder a cc 9 relative offset",
            turned,
            "b0 09 41 b0 09 3f b0 09 43 b0 09 3d",
            &["1", "-1", "3", "-3"],
        ),
        (
            "encoder a cc 9 relative signed",
            turned,
            "b0 09 01 b0 09 41 b0 09 03 b0 09 43",
            &["1", "-1", "3", "-3"],
        ),
        (
            "encoder a nrpn 5",
            turned,
            "b0 63 00 b0 62 05 b0 60 00 b0 61 00",
            &["1", "-1"],
        ),
    ] {
        let mut b = Bench::new(&format!("{control}\n{handlers}"));
        b.hear(bytes);
        assert_eq!(b.said(), want, "{control}: {bytes}");
        assert!(b.faults().is_empty());
    }
    // The faster it is turned, the more steps, and never fewer than it said.
    let mut b = Bench::new(&format!("encoder a cc 9 accel 3\n{turned}"));
    for gap in [500, 200, 30, 10, 0] {
        b.wait(gap);
        b.hear("b0 09 01");
    }
    assert_eq!(b.said(), ["1", "1", "2", "3", "3"]);
    // Exclusive messages by how they begin.
    let mut b =
        Bench::new("message hi sysex \"f0 7d ?? 01\"\non hi received(all)\nlog(hex(all))\nend");
    for (bytes, used) in [
        ("f0 7d 05 01 09 f7", true),
        ("f0 7d 05 02 09 f7", false),
        ("f0 7d f7", false),
    ] {
        let now = b.now;
        assert_eq!(b.s.exclusive(&from_hex(bytes), &mut b.w, now), used);
    }
    assert_eq!(b.said(), ["f0 7d 05 01 09 f7"]);
    // Rows count from 1.
    let mut b = Bench::new("button a[4] note 10 + i\non a[n] pressed(v)\nlog(n)\nend\non a[2] released\nlog(\"two\")\nend");
    b.hear("90 0b 01 90 0e 01 80 0e 00 90 0c 01 80 0c 00");
    assert_eq!(b.said(), ["1", "4", "2", "two"]);
}

#[test]
fn everything_a_device_shows_is_told_to_the_byte() {
    let shades = "colors c\noff = 1\non = 9\nred = 5 \"#ff0000\"\nglow = 5 channel 3\nsky = 41 \"#0080ff\"\nend\n";
    for (shown, value, want) in [
        ("light a note 5", "on", "90 05 7f"),
        ("light a note 5", "off", "90 05 00"),
        ("light a note 5", "none", "90 05 00"),
        ("light a note 5", "17", "90 05 11"),
        ("light a note 5", "999", "90 05 7f"),
        (
            "light a cc 5 channel 3 values 2 to 100 rest 1",
            "on",
            "b2 05 64",
        ),
        (
            "light a cc 5 channel 3 values 2 to 100 rest 1",
            "none",
            "b2 05 01",
        ),
        ("light a note 5 colors c", "on", "90 05 09"),
        ("light a note 5 colors c", "off", "90 05 01"),
        ("light a note 5 colors c", "\"glow\"", "92 05 05"),
        ("light a note 5 colors c", "\"#e01010\"", "90 05 05"),
        ("light a note 5 colors c", "\"#1070f0\"", "90 05 29"),
        (
            "light a sysex \"f0 7d {i} {r} {g} {b} f7\"",
            "\"#ff8002\"",
            "f0 7d 00 7f 40 01 f7",
        ),
        ("ring a cc 48 values 33 to 43", "0", "b0 30 21"),
        ("ring a cc 48 values 33 to 43", "0.5", "b0 30 26"),
        ("ring a cc 48 values 33 to 43", "7", "b0 30 2b"),
        ("motor a bend channel 2", "0.5", "e1 00 40"),
        ("motor a bend channel 2", "1", "e1 7f 7f"),
        ("motor a fine 7", "1", "b0 07 7f b0 27 7f"),
        (
            "motor a nrpn 130",
            "0.5",
            "b0 63 01 b0 62 02 b0 06 40 b0 26 00",
        ),
        (
            "motor a sysex \"f0 7d {high} {low} f7\"",
            "0.5",
            "f0 7d 40 00 f7",
        ),
        ("motor a cc 7", "0.5", "b0 07 40"),
        ("light a pressure", "3", "d0 03"),
        (
            "display a width 6 at 9 sysex \"f0 7d {at} {text} f7\"",
            "\"Hey\"",
            "f0 7d 09 48 65 79 20 20 20 f7",
        ),
        (
            "display a sysex \"f0 7d {text} f7\" width 3",
            "12.5",
            "f0 7d 31 32 2e f7",
        ),
        (
            "display a width 2 sysex \"f0 7d {text} {sum} f7\"",
            "\"é1\"",
            "f0 7d 65 31 6d f7",
        ),
    ] {
        let mut b = Bench::new(&format!("{shades}{shown}\nshow a = {value}"));
        assert_eq!(b.shows(), want, "{shown} = {value}");
        assert_eq!(b.shows(), "", "nothing has changed since");
        assert!(b.faults().is_empty());
    }
    // A row has a number for each.
    let mut b = Bench::new("light a[3] sysex \"f0 {i} {at} {value} f7\" at i * 10\nshow a[i] = i");
    assert_eq!(b.shows(), "f0 00 0a 01 f7, f0 01 14 02 f7, f0 02 1e 03 f7");
    // A light may be told by hand, and is told the rest at the end.
    let mut b = Bench::new("button a note 1\nlight a\non start\na = on\nsend(\"f0 01 f7\")\nend\non stop\nsend([176, 1, 2])\nend");
    assert_eq!(b.shows(), "f0 01 f7, 90 01 7f");
    b.s.stop(&mut b.w);
    let bytes = b.bytes();
    assert_eq!(to_hex(&bytes), "b0 01 02, 90 01 00");
    // Meters fall by themselves, so theirs are told again.
    let mut b = Bench::new("light a cc 1 again 100\nshow a = 5");
    assert_eq!(
        [b.shows(), b.shows(), b.shows(), b.shows()],
        ["b0 01 05", "", "", "b0 01 05"]
    );
    let mut b =
        Bench::new("light a note 1\nshow a = 3\nbutton r note 2\non r pressed(v)\nrefresh()\nend");
    assert_eq!((b.shows(), b.shows()), ("90 01 03".into(), "".into()));
    b.note(2, 1);
    assert_eq!(b.shows(), "90 01 03");
    // A name that is not in the table.
    let mut b = Bench::new("colors c\nred = 5\nend\nlight a note 5 colors c\nshow a = \"rde\"");
    b.wait(40);
    assert!(b.faults()[0].contains("no color called rde"));
}

#[test]
fn a_motor_follows_and_gives_way_to_a_finger() {
    let mut b = Bench::with(
        "fader a bend channel 1 takeover jump\ntouch t note 104\nmotor a touch t\nbind a to track.level\nbind t to track.level.touch",
        &[("track/level", Value::Num(0.))],
    );
    let set = |b: &mut Bench, v: f64| b.w.at.insert("track/level".into(), v.into());
    assert_eq!(b.shows(), "e0 00 00");
    set(&mut b, 1.);
    assert_eq!(b.shows(), "e0 7f 7f");
    // A finger holds it, whatever the program does.
    b.hear("90 68 7f");
    assert_eq!(b.w.at["track/level/touch"], true.into());
    set(&mut b, 0.25);
    assert_eq!(b.shows(), "");
    b.hear("e0 00 40");
    assert!((b.at("track/level") - 0.5).abs() < 1e-3);
    b.hear("90 68 00");
    assert_eq!(b.w.at["track/level/touch"], false.into());
    // It stands where the hand left it, so it is not told.
    assert_eq!(b.shows(), "");
    set(&mut b, 0.);
    assert_eq!(b.shows(), "e0 00 00");
}

#[test]
fn a_control_takes_over_the_way_it_is_told_to() {
    let place = [("track/pan", Value::Num(0.5))];
    let knob = |way: &str| Bench::with(&format!("knob a cc 1\nbind a to track.pan {way}"), &place);
    let after = |b: &mut Bench, values: &[u8]| {
        values.iter().for_each(|v| {
            b.cc(1, *v);
        });
        (b.at("track/pan") * 1000.).round() / 1000.
    };
    assert_eq!(after(&mut knob("takeover jump"), &[0]), 0.);
    let mut b = knob("takeover pickup");
    assert_eq!(after(&mut b, &[0, 40]), 0.5, "it is not there yet");
    assert_eq!(after(&mut b, &[80]), 0.63, "it went past");
    assert_eq!(after(&mut b, &[0]), 0.);
    // Moved elsewhere, it has to be picked up again.
    b.w.at.insert("track/pan".into(), 0.9.into());
    assert_eq!(after(&mut b, &[10]), 0.9);
    let mut b = knob("takeover scale");
    let v = after(&mut b, &[0, 64]);
    assert!(v > 0.5 && v < 1., "{v}");
    assert_eq!(after(&mut b, &[127]), 1.);
    assert_eq!(after(&mut b, &[0]), 0.);
    // The other options of a binding.
    assert_eq!(after(&mut knob("takeover jump invert"), &[127]), 0.);
    assert_eq!(
        after(&mut knob("takeover jump from 0.2 to 0.8"), &[127]),
        0.8
    );
    assert_eq!(after(&mut knob("takeover jump from 0.2 to 0.8"), &[0]), 0.2);
    let v = after(&mut knob("takeover jump taper"), &[64]);
    assert!((v - f64::from(motors::volume(64. / 127.))).abs() < 1e-3, "{v}");
    let mut b = Bench::with(
        "encoder a cc 1\nlet n = 32\nbind a to track.pan step n",
        &place,
    );
    assert_eq!(after(&mut b, &[1]), 0.75);
    assert_eq!(after(&mut b, &[126]), 0.25);
    // A list of choices goes one by one.
    let steps = [
        ("track/pan", Value::Num(0.)),
        ("track/pan/steps", Value::Num(4.)),
    ];
    let mut b = Bench::with("encoder a cc 1 accel 8\nbind a to track.pan", &steps);
    assert_eq!(after(&mut b, &[1, 5]), 0.5);
    // Buttons change sides, or hold.
    let mut b =
        Bench::new("button a cc 1\nbutton h cc 2\nbind a to track.mute\nbind h to track.solo hold");
    b.w.at.insert("track/mute".into(), false.into());
    b.w.at.insert("track/solo".into(), false.into());
    for (v, want) in [(127, true), (0, true), (127, false), (0, false)] {
        b.cc(1, v);
        assert_eq!(b.w.at["track/mute"], want.into());
        b.cc(2, v);
        assert_eq!(b.w.at["track/solo"], (v > 0).into());
    }
    let mut b = Bench::new(
        "button a note 1\nbind a to transport.play\npad p note 2\nbind p to drums.pad[3].hit",
    );
    b.hear("90 01 7f 90 01 00 90 02 7f");
    assert_eq!(b.w.done, ["transport/play"]);
    assert_eq!(b.at("drums/pad/3/hit"), 1.);
    b.hear("80 02 00");
    assert_eq!(b.at("drums/pad/3/hit"), 0.);
}

#[test]
fn modes_pages_and_layers_change_what_controls_do() {
    let mut b = Bench::new(
        "button a note 1\nbutton shift note 2\nlight l note 9\n\
         button m note 3\nbutton p note 4\nbutton z note 5\n\
         on z pressed(v)\nlog(\"everywhere\")\nend\n\
         on m pressed(v)\nif mode_name() == \"one\"\nenter two\nelse\nenter (\"one\")\nend\nend\n\
         on p pressed(v)\nturn next\nlog(page_name() + page_number())\nend\n\
         mode one\nshow l = 1\non a pressed(v)\nlog(\"one\")\nend\non a released\nlog(\"one up\")\nend\n\
         layer other when shift.down\nshow l = 2\non a pressed(v)\nlog(\"shifted\")\nend\nend\nend\n\
         mode two\nshow l = 3\npage first\non a pressed(v)\nlog(\"first\")\nend\nend\n\
         page second\nshow l = 4\non a pressed(v)\nlog(\"second\")\nend\nend\nend\n\
         on mode two entered\nlog(\"in\")\nend\non mode two left\nlog(\"out\")\nend\n\
         on page second entered\nlog(\"page in\")\nend\non page second left\nlog(\"page out\")\nend",
    );
    let press = |b: &mut Bench, key: u8| {
        b.note(key, 127);
        b.note(key, 0);
        b.said()
    };
    assert_eq!(press(&mut b, 1), ["one", "one up"]);
    assert_eq!(b.shows(), "90 09 01");
    b.note(2, 1);
    assert_eq!(b.shows(), "90 09 02");
    b.note(1, 1);
    b.note(2, 0);
    // What went down in the layer comes up there, where nobody listens.
    b.note(1, 0);
    assert_eq!(b.said(), ["shifted"]);
    assert_eq!(press(&mut b, 3), ["in"]);
    assert_eq!(b.shows(), "90 09 03");
    assert_eq!(press(&mut b, 1), ["first"]);
    assert_eq!(press(&mut b, 4), ["page in", "second2"]);
    assert_eq!(b.shows(), "90 09 04");
    assert_eq!(press(&mut b, 1), ["second"]);
    assert_eq!(press(&mut b, 4), ["page out", "first1"]);
    assert_eq!(press(&mut b, 3), ["out"]);
    assert_eq!(press(&mut b, 5), ["everywhere"]);
    assert!(b.faults().is_empty());
}

#[test]
fn timers_ticks_changes_and_settings_come_when_they_should() {
    let mut b = Bench::new(
        "button a note 1\nbutton c note 2\nfunction f(x)\nlog(\"f\" + x)\nend\nfunction g()\nlog(\"g\")\nend\n\
         on a pressed(v)\nafter 105 f(7)\nevery 50 g()\nend\non c pressed(v)\ncancel g\nend",
    );
    b.note(1, 1);
    assert_eq!(b.said(), [""; 0]);
    let mut all = vec![];
    for _ in 0..12 {
        b.wait(10);
        all.extend(b.said());
    }
    assert_eq!(all, ["g", "g", "f7"]);
    b.note(2, 1);
    b.wait(500);
    assert!(b.said().is_empty());
    // Thirty times a second, however often it is looked at.
    let mut b = Bench::new(
        "let n = 0\non tick\nn += 1\nend\nbutton a note 1\non a pressed(v)\nlog(n)\nend",
    );
    for _ in 0..200 {
        b.wait(5);
    }
    b.note(1, 1);
    let n: f64 = b.said()[0].parse().unwrap();
    assert!((29. ..=31.).contains(&n), "{n}");
    // Only what is not as it was is told.
    let mut b = Bench::with(
        "on change track.name as x\nlog(x)\nend\non change bank.track[i].mute for i to 3 as on_now\nlog(i + \":\" + on_now)\nend",
        &[("track/name", "Bass".into())],
    );
    b.wait(40);
    assert!(b.said().is_empty());
    b.w.at.insert("track/name".into(), "Drums".into());
    b.w.at.insert("bank/track/2/mute".into(), true.into());
    b.wait(40);
    assert_eq!(b.said(), ["Drums", "2:on"]);
    b.wait(40);
    assert!(b.said().is_empty());
    // Settings, also those that numbers of controls are worked out from.
    let mut b = Bench::new(
        "setting first = 20 from 0 to 127 \"First\"\nknob a[8] cc first + i - 1\nlight a[8] cc first + i - 1\nshow a[i] = 3\non a[n] moved(x)\nlog(n)\nend\non setting changed\nlog(\"now \" + first)\nend",
    );
    assert!(b.cc(21, 5) && !b.cc(41, 5));
    b.shows();
    b.s.set("first", &Value::Num(40.), &mut b.w);
    assert!(!b.cc(21, 5) && b.cc(41, 5));
    assert_eq!(b.said(), ["now 40", "2"]);
    assert!(b.shows().starts_with("b0 28 03, b0 29 03"));
    // One that makes no sense changes nothing.
    b.s.set("first", &Value::Num(120.), &mut b.w);
    assert!(b.faults()[0].contains("A controller goes from 0 to 119"));
    assert!(b.cc(41, 5));
}
