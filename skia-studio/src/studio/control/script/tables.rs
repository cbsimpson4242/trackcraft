// SPDX-License-Identifier: GPL-3.0-or-later
//! Every word of the language with what it does. The reader looks words up
//! here, and the reference in the help is made from the same rows, so what is
//! told there is what there is.

/// One word: how it is written, and what it does.
#[derive(Debug, PartialEq, Eq)]
pub struct Word {
    pub name: &'static str,
    pub form: &'static str,
    pub about: &'static str,
}
const fn word(name: &'static str, form: &'static str, about: &'static str) -> Word {
    Word { name, form, about }
}
fn find(all: &'static [Word], name: &str) -> Option<&'static Word> {
    all.iter().find(|w| w.name == name)
}

/// Lines that stand outside of handlers and functions.
pub const PARTS: &[Word] = &[
    word("name", "name \"Text\"", "What the script is called on the page."),
    word("about", "about \"Text\"", "One line on what it is for."),
    word(
        "match",
        "match port \"part\"  or  match identity \"f0 7e ?? 06 02\"",
        "Finds the device by a part of its port name, or by how its answer to an identity request begins. ?? fits any byte. Several lines are several ways.",
    ),
    word(
        "keys",
        "keys",
        "Whatever no control of the script takes plays notes, as from a keyboard. Without this line the port does so only when Notes is on for it.",
    ),
    word(
        "setting",
        "setting speed = 2 from 1 to 8 \"Label\"  or  setting kind = \"A\" of \"A\", \"B\" \"Label\"",
        "A value that the page shows and that you can change there. A switch is written with on or off.",
    ),
    word(
        "colors",
        "colors NAME ... end",
        "Names for values of a light, one on each line: red = 5, or red = 5 channel 2 \"#ff0000\". With a color behind it the nearest one is found for a track.",
    ),
    word(
        "let",
        "let x = 1",
        "Makes a variable. Outside of handlers it lasts as long as the script runs.",
    ),
    word(
        "function",
        "function name(a, b) ... end",
        "Something that is done from several places. return gives a value back.",
    ),
    word(
        "mode",
        "mode name ... end",
        "What the controls do while this mode is on. One mode is on at a time, first the one at the top.",
    ),
    word(
        "page",
        "page name ... end",
        "The same within a mode, or without one. Pages are turned with turn.",
    ),
    word(
        "layer",
        "layer name when shift.down ... end",
        "What controls do instead for as long as the condition holds. A layer goes before the page, the page before the mode, and the mode before the rest.",
    ),
    word(
        "bind",
        "bind fader[i] to bank.track[i].level",
        "Ties a control to a place in the program, both ways. What the control shows follows the place. Options are listed under bindings.",
    ),
    word(
        "show",
        "show light[i] = value",
        "What a light, ring, motor or display is told. It is worked out again all the time and sent when it changes.",
    ),
    word("on", "on ... end", "What to do when something happens. See events."),
];

/// Kinds of control.
pub const CONTROLS: &[Word] = &[
    word(
        "button",
        "button play note 94",
        "Down or up. Any value above zero is down.",
    ),
    word(
        "pad",
        "pad grid[64] note 35 + i",
        "A button with velocity. With the option pressure it also tells how hard it is held.",
    ),
    word("knob", "knob cut[8] cc 20 + i", "A position from 0 to 1."),
    word(
        "fader",
        "fader level[8] bend channel i",
        "The same, for a slider.",
    ),
    word(
        "encoder",
        "encoder dial[8] cc 15 + i relative signed",
        "A knob without ends, which gives steps.",
    ),
    word(
        "strip",
        "strip ribbon bend",
        "A touch strip. A position from 0 to 1.",
    ),
    word(
        "touch",
        "touch finger[8] note 103 + i",
        "A finger on a fader or knob. Name it with touch on the fader, so that its motor lets go.",
    ),
    word(
        "message",
        "message hello sysex \"f0 00 ?? 01\"",
        "Any message that begins with these bytes. ?? fits any byte.",
    ),
];
/// What a device shows.
pub const SHOWN: &[Word] = &[
    word(
        "light",
        "light play  or  light row[8] note 7 + i colors shades",
        "A light. A control of the same name and no message of its own means the message of that control.",
    ),
    word(
        "ring",
        "ring dial[8] cc 47 + i values 33 to 43",
        "Lights around a knob, or anything else that shows a place from 0 to 1.",
    ),
    word(
        "motor",
        "motor level touch finger",
        "The motor of a fader. It is not told anything while a finger is on it.",
    ),
    word(
        "display",
        "display name[8] width 7 at (i - 1) * 7 sysex \"f0 12 {at} {text} f7\"",
        "Text. It is cut or filled up to its width, and letters the device cannot show are replaced.",
    ),
];
/// Messages that a control sends or a light is told.
pub const SOURCES: &[Word] = &[
    word("cc", "cc 20", "A controller of 7 bits."),
    word(
        "fine",
        "fine 20",
        "A pair of controllers of 14 bits: this one, and the one 32 above it. It goes from 0 to 31.",
    ),
    word("note", "note 36", "A key."),
    word("nrpn", "nrpn 130", "A parameter by its long number, with 14 bits."),
    word("bend", "bend", "Pitch bend, with 14 bits."),
    word("pressure", "pressure", "Pressure of a whole channel."),
    word(
        "sysex",
        "sysex \"f0 7d {at} {value} f7\"",
        "Any bytes. For something shown, words in braces are filled in: value, high and low for its two halves, r, g and b for a color, text, at, and i. {sum} is what makes the bytes since the last f0 add up to zero.",
    ),
];
/// What may follow a control or something shown.
pub const OPTIONS: &[Word] = &[
    word("channel", "channel 1", "The channel from 1 to 16. A control without it listens to all."),
    word(
        "relative",
        "relative twos",
        "How steps are counted: twos for 1 up and 127 down, offset for 65 and 63, signed for 1 and 65.",
    ),
    word(
        "accel",
        "accel 3",
        "Steps count up to so many times more the faster an encoder is turned.",
    ),
    word(
        "takeover",
        "takeover pickup",
        "What a control does whose place in the program is somewhere else: jump goes there at once, pickup waits until it passes, scale lets both meet at an end.",
    ),
    word("pressure", "pad p note 36 pressure", "The pad sends pressure as well, of its key or its channel."),
    word("touch", "motor level touch finger", "The touch control that belongs to a motor."),
    word("colors", "light p colors shades", "The table that its values are looked up in."),
    word("values", "values 1 to 11", "The bytes for 0 and for 1. What is between is spread evenly."),
    word("rest", "rest 0", "The byte for no value at all."),
    word("width", "width 7", "Letters of a display."),
    word("at", "at i - 1", "A number for {at}, such as a place on a display."),
    word("again", "again 200", "Tell it again after so many milliseconds, even if nothing changed. For meters that fall by themselves."),
];
/// What may follow a binding.
pub const TIES: &[Word] = &[
    word("takeover", "takeover jump", "As for the control, only here."),
    word("invert", "invert", "The other way round."),
    word("from", "from 0.2 to 0.8", "Only this part of the range."),
    word("taper", "taper", "Volume the way a fader is marked, with 0 dB about three quarters up."),
    word("hold", "hold", "A button that is on only while it is down, and does not change sides."),
    word("step", "step 4", "How far one step of an encoder goes: so many choices, or parts of 128. A variable or setting may say it."),
];
/// What can happen.
pub const EVENTS: &[Word] = &[
    word("moved", "on cut[i] moved(value)", "A knob, fader or strip is somewhere else, from 0 to 1."),
    word("turned", "on dial[i] turned(steps)", "An encoder was turned, down with less than zero."),
    word("pressed", "on grid[i] pressed(velocity)", "A button, pad or touch went down, from 0 to 1."),
    word("released", "on grid[i] released", "It came up."),
    word("leaned", "on grid[i] leaned(value)", "The pressure of a pad has changed, from 0 to 1."),
    word("received", "on hello received(bytes)", "A message came. Its bytes are a list."),
    word("start", "on start", "The device is there and the script begins."),
    word("stop", "on stop", "The script ends, while the device can still be told something."),
    word("tick", "on tick", "Thirty times a second."),
    word("setting", "on setting changed", "One of its settings was changed on the page."),
    word("mode", "on mode mix entered  or  on mode mix left", "Another mode is on."),
    word("page", "on page two entered  or  on page two left", "Another page is on."),
    word(
        "change",
        "on change bank.track[i].name for i to 8 as name",
        "A value in the program is not what it was. Without for it is one value, and as may be left out.",
    ),
    word(
        "osc",
        "on osc \"/pads/*\" (address, values)",
        "A network message came from an address that the page allows.",
    ),
];
/// What a handler or function is made of.
pub const STATEMENTS: &[Word] = &[
    word("let", "let x = 1", "A variable for this block."),
    word(
        "=",
        "x = 2,  x += 1,  list[3] = 0,  bank.start = 1",
        "Gives a variable, an item, a light or a place in the program a value. There are +=, -=, *= and /= too.",
    ),
    word("if", "if a > b ... elif a == b ... else ... end", "Does one or the other."),
    word("while", "while x < 10 ... end", "Goes round for as long as it holds."),
    word("repeat", "repeat 8 ... end", "Goes round so many times."),
    word(
        "for",
        "for i = 1 to 8 ... end  or  for x in list ... end",
        "Goes round with a number that counts up, or with each item. step 2 behind it goes in twos.",
    ),
    word("break", "break", "Leaves the innermost round."),
    word("continue", "continue", "Goes on with the next round."),
    word("return", "return x", "Leaves the function or handler, with a value or without."),
    word("after", "after 500 name(x)", "Calls a function once after so many milliseconds."),
    word("every", "every 100 name(x)", "Calls it again and again. At most every 10 milliseconds."),
    word("cancel", "cancel name", "Forgets every after and every of that function."),
    word("enter", "enter mix  or  enter (text)", "Puts another mode on."),
    word("turn", "turn next,  turn previous,  turn two", "Puts another page on."),
];
/// Signs, from those that bind least.
pub const SIGNS: &[Word] = &[
    word(
        "or",
        "a or b",
        "One of them holds. The second is only looked at when the first does not.",
    ),
    word("and", "a and b", "Both hold."),
    word("not", "not a", "It does not hold."),
    word("==", "a == b,  a != b", "The same, and not the same."),
    word(
        "<",
        "a < b,  a <= b,  a > b,  a >= b",
        "Order of two numbers or two texts.",
    ),
    word(
        "+",
        "a + b,  a - b",
        "Sums. A text with + before or behind it joins, and two lists join as well.",
    ),
    word(
        "*",
        "a * b,  a / b,  a % b",
        "Products and what is left. % is never less than zero for a divisor above it.",
    ),
    word(
        "[]",
        "list[1],  text[1]",
        "One item or letter. The first is 1, and -1 is the last. Beyond the end there is none.",
    ),
];

/// Something that a script can call: its name, the fewest and most things it
/// takes, how it is written, and what it does.
#[derive(Debug, PartialEq, Eq)]
pub struct Func {
    pub name: &'static str,
    pub least: usize,
    pub most: usize,
    pub form: &'static str,
    pub about: &'static str,
}
const fn func(
    name: &'static str,
    least: usize,
    most: usize,
    form: &'static str,
    about: &'static str,
) -> Func {
    Func {
        name,
        least,
        most,
        form,
        about,
    }
}
pub const FUNCTIONS: &[Func] = &[
    func("abs", 1, 1, "abs(x)", "Without its sign."),
    func("min", 1, 16, "min(a, b)", "The least of them, or of a list."),
    func("max", 1, 16, "max(a, b)", "The greatest of them, or of a list."),
    func("floor", 1, 1, "floor(x)", "The whole number below."),
    func("ceil", 1, 1, "ceil(x)", "The whole number above."),
    func("round", 1, 2, "round(x, places)", "The nearest whole number, or so many places behind the point."),
    func("sqrt", 1, 1, "sqrt(x)", "The square root."),
    func("power", 2, 2, "power(x, y)", "x to the power of y."),
    func("clamp", 3, 3, "clamp(x, low, high)", "Kept between two numbers."),
    func("scale", 5, 5, "scale(x, a, b, c, d)", "From the range a to b into the range c to d."),
    func("random", 0, 1, "random(n)", "A number from 0 to 1, or a whole one from 1 to n."),
    func("time", 0, 0, "time()", "Milliseconds since the script began."),
    func("choose", 3, 3, "choose(what, a, b)", "a if the condition holds, else b. The other one is not worked out."),
    func("kind", 1, 1, "kind(x)", "none, switch, number, text or list."),
    func("number", 1, 1, "number(x)", "The number that a text says, or none."),
    func("text", 1, 2, "text(x, places)", "As text, with so many places behind the point."),
    func("length", 1, 1, "length(x)", "Items of a list, or letters of a text."),
    func("part", 2, 3, "part(x, from, count)", "Some items or letters, from the first one on."),
    func("find", 2, 2, "find(x, what)", "Where an item or a text is in x, or 0."),
    func("add", 2, 2, "add(list, x)", "The list with one more item at its end."),
    func("list", 1, 2, "list(count, x)", "A list with so many times the same item."),
    func("range", 2, 2, "range(a, b)", "The whole numbers from a to b as a list."),
    func("reverse", 1, 1, "reverse(list)", "Back to front."),
    func("sort", 1, 1, "sort(list)", "In order, numbers before texts."),
    func("join", 1, 2, "join(list, between)", "One text of all items."),
    func("split", 2, 2, "split(text, between)", "A list of the parts of a text."),
    func("upper", 1, 1, "upper(text)", "In capital letters."),
    func("lower", 1, 1, "lower(text)", "In small letters."),
    func("fit", 2, 2, "fit(text, width)", "Cut or filled up with spaces to so many letters."),
    func("codes", 1, 1, "codes(text)", "The letters as bytes from 32 to 126."),
    func("hex", 1, 1, "hex(\"f0 7e\")", "The bytes of such a text as a list, and such a text for a list of bytes."),
    func("both", 2, 2, "both(a, b)", "The bits that both numbers have."),
    func("either", 2, 2, "either(a, b)", "The bits that one of them has."),
    func("differ", 2, 2, "differ(a, b)", "The bits in which they differ."),
    func("shift_bits", 2, 2, "shift_bits(a, n)", "Bits moved up by n places, or down with n below zero."),
    func("nearest", 2, 2, "nearest(table, \"#ff0000\")", "The name in a table of colors that is nearest to a color."),
    func("taper", 1, 1, "taper(x)", "The level for a place of a fader that is marked in decibels."),
    func("untaper", 1, 1, "untaper(x)", "The place of the fader for a level."),
    func("key_name", 1, 1, "key_name(60)", "The name of a key, such as C4."),
    func("in_scale", 3, 3, "in_scale(key, root, scale)", "Whether a key belongs to a scale. The root is 0 for C to 11 for B, and the scale is a name."),
    func("scale_key", 3, 3, "scale_key(n, root, scale)", "The key of step n of a scale, with step 0 on the root in the lowest octave."),
    func("scale_names", 0, 0, "scale_names()", "The names of all scales as a list."),
    func(
        "grid_key",
        6,
        6,
        "grid_key(column, row, start, root, scale, layout)",
        "The key for a pad of a grid, with row 1 at the bottom. The layout is fourths, thirds, in_scale (only keys of the scale, a new row three steps up), or drums (squares of four by four).",
    ),
    func("mode_name", 0, 0, "mode_name()", "The mode that is on."),
    func("page_name", 0, 0, "page_name()", "The page that is on."),
    func("page_number", 0, 0, "page_number()", "Its place, from 1."),
    func("send", 1, 1, "send([176, 7, 100])  or  send(\"b0 07 64\")", "Sends bytes to the device. They have to be whole messages."),
    func("osc", 2, 18, "osc(\"name\", \"/address\", value)", "Sends a network message to one of the addresses that the page allows, by its place there from 1 or as host and port."),
    func("notify", 1, 1, "notify(text)", "Shows a text at the foot of the window."),
    func("log", 1, 1, "log(x)", "Writes a value to the monitor of the page."),
    func("refresh", 0, 0, "refresh()", "Tells the device everything again."),
];

pub fn control(name: &str) -> Option<&'static Word> {
    find(CONTROLS, name)
}
pub fn shown(name: &str) -> Option<&'static Word> {
    find(SHOWN, name)
}
pub fn source(name: &str) -> Option<&'static Word> {
    find(SOURCES, name)
}
pub fn option(name: &str) -> Option<&'static Word> {
    find(OPTIONS, name)
}
pub fn tie(name: &str) -> Option<&'static Word> {
    find(TIES, name)
}
pub fn event(name: &str) -> Option<&'static Word> {
    find(EVENTS, name)
}
pub fn function(name: &str) -> Option<&'static Func> {
    FUNCTIONS.iter().find(|f| f.name == name)
}
/// Words that no variable may be called.
pub fn taken(name: &str) -> bool {
    [STATEMENTS, SIGNS].iter().any(|w| find(w, name).is_some())
        || function(name).is_some()
        || matches!(
            name,
            "end" | "elif" | "else" | "to" | "in" | "as" | "on" | "off" | "none" | "yes" | "no"
        )
}

/// Every table with its heading, for the reference.
pub const TABLES: &[(&str, &[Word])] = &[
    ("Parts of a file", PARTS),
    ("Controls", CONTROLS),
    ("What a device shows", SHOWN),
    ("Messages", SOURCES),
    ("Options of controls and lights", OPTIONS),
    ("Options of bindings", TIES),
    ("Events", EVENTS),
    ("Statements", STATEMENTS),
    ("Signs", SIGNS),
];
