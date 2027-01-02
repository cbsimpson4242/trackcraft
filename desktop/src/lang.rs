// SPDX-License-Identifier: GPL-3.0-or-later
//! The words of the program in the language that somebody chose.
//!
//! English stands in the code, and without a language nothing here does
//! anything. Who a text belongs to is told by its type:
//!
//! - `&'static str` is a text of the program. Whoever shows one takes a
//!   `impl Show`, which puts it into the chosen language at that moment. Names
//!   of settings, commands and the like stay English wherever they are kept,
//!   compared or written to a file.
//! - `String`, `&String` and [`own`] are names that somebody gave, or texts
//!   that are put together already. They are shown as they are.
//! - Numbers are shown with the decimal sign of the language.
//!
//! What is put together goes through [`told!`], a `format!` whose places have
//! names, so that a language may put them in another order. [`count`] and
//! [`counted!`] are for what there are several of. `ensure!`, `bail!`,
//! `anyhow!` and `context` do the same for refusals and errors.
//!
//! The words themselves are in files, see `lang/file.rs`. All of them are read
//! on the main thread. Looking one up takes no memory and no lock, but the
//! audio thread has nothing to say anyway.
use std::{
    borrow::Cow,
    cell::Cell,
    fmt::{self, Debug, Display, Formatter, Write},
    sync::{
        atomic::{AtomicPtr, Ordering},
        OnceLock,
    },
};

pub mod file;
#[cfg(test)]
pub mod made;
pub mod rules;
pub mod turn;
pub mod twice;
pub use file::Tongue;

static NOW: AtomicPtr<Tongue> = AtomicPtr::new(std::ptr::null_mut());
thread_local! {
    /// For this thread alone: English, or another language than the program's.
    static HERE: Cell<Option<Option<&'static Tongue>>> = const { Cell::new(None) };
}
#[cfg(test)]
thread_local! {
    static HELD: Cell<bool> = const { Cell::new(false) };
}
/// The language that is spoken now. None is English as it stands in the code.
pub fn now() -> Option<&'static Tongue> {
    if let Some(here) = HERE.get() {
        return here;
    }
    // SAFETY: only `speak` stores something here, and that lives for ever.
    unsafe { NOW.load(Ordering::Acquire).as_ref() }
}
/// What to write for a word of the language now where it has no room.
pub fn shorter(word: &str) -> Option<Cow<'static, str>> {
    now()?.shorter(word)
}
/// How a text that no macro puts together could be shorter.
pub fn could_be(whole: &str, short: impl FnOnce() -> String) {
    if let Some(tongue) = now() {
        tongue.could_be(whole, short);
    }
}
/// The first letters of a text whose control has room for so many in English. In
/// another language it stays whole, and whoever draws it finds what has room.
pub fn letters(text: String, n: usize) -> String {
    match now() {
        None => text.chars().take(n).collect(),
        Some(_) => text,
    }
}
/// Go on in this language, on every thread.
pub fn speak(tongue: Option<&'static Tongue>) {
    #[cfg(test)]
    {
        // Tests run side by side. One speaks on its own thread alone, and only
        // within `speaking`.
        if HERE.get().is_some() && !HELD.get() {
            HERE.set(Some(tongue));
        }
        return;
    }
    #[allow(unreachable_code)] // As tests are gone by here.
    let to = tongue.map_or(std::ptr::null_mut(), |t| std::ptr::from_ref(t).cast_mut());
    NOW.store(to, Ordering::Release);
}
/// Do something in another language, on this thread alone.
pub fn speaking<T>(tongue: Option<&'static Tongue>, what: impl FnOnce() -> T) -> T {
    struct Back(Option<Option<&'static Tongue>>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(self.0);
        }
    }
    let _back = Back(HERE.replace(Some(tongue)));
    what()
}
/// The same in tests, whatever language the settings ask for on the way.
#[cfg(test)]
pub fn holding<T>(tongue: Option<&'static Tongue>, what: impl FnOnce() -> T) -> T {
    let before = HELD.replace(true);
    let done = speaking(tongue, what);
    HELD.set(before);
    done
}
/// Do something in English: for files, scripts and the network, which another
/// installation reads.
pub fn plainly<T>(what: impl FnOnce() -> T) -> T {
    speaking(None, what)
}

/// A text of the program in the chosen language.
pub fn say(text: &'static str) -> &'static str {
    now().map_or(text, |t| t.word(text))
}
/// So many of something: `one` is the word for a single one, whose plural has
/// an "s" in English.
pub fn count(n: usize, one: &'static str) -> String {
    match now() {
        Some(t) => t.count(n, one),
        None => format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
    }
}

/// A name in small letters, as it stands within a sentence. A language has an
/// entry of its own for that, or puts its word in small letters too, unless its
/// file says that names keep their capitals.
pub fn lower(name: &str) -> String {
    let low = name.to_lowercase();
    let Some(t) = now() else {
        return low;
    };
    match (t.known(&low), t.known(name)) {
        (Some(own), _) => own.into(),
        (None, Some(word)) if t.capitals => word.into(),
        (None, Some(word)) => word.to_lowercase(),
        // It is in the language already.
        (None, None) if t.capitals && t.back(name).is_some() => name.into(),
        (None, None) => low,
    }
}
/// What a text of the chosen language is called in English, as somebody may look
/// for either. None where that is the same. "Place: name" is looked up in parts.
pub fn english(text: &str) -> Option<String> {
    let t = now()?;
    if let Some(one) = t.back(text) {
        return Some(one.into());
    }
    let (a, b) = text.split_once(": ")?;
    let (first, last) = (t.back(a), t.back(b));
    (first.is_some() || last.is_some())
        .then(|| format!("{}: {}", first.unwrap_or(a), last.unwrap_or(b)))
}
/// What a list of names is sorted by. Letters with a mark stand beside those
/// without in most languages, and one of its own comes after its letter.
pub fn order(text: &str) -> String {
    let low = text.to_lowercase();
    let Some(t) = now() else {
        return low;
    };
    let mut out = String::with_capacity(low.len());
    for c in low.chars() {
        match c {
            'ñ' if t.code == "es" => out.push_str("n~"),
            'à'..='å' => out.push('a'),
            'æ' => out.push_str("ae"),
            'ç' => out.push('c'),
            'è'..='ë' => out.push('e'),
            'ì'..='ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò'..='ö' | 'ø' => out.push('o'),
            'œ' => out.push_str("oe"),
            'ù'..='ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ß' => out.push_str("ss"),
            c => out.push(c),
        }
    }
    // Where only the marks differ, the one without comes first.
    out.push('\u{1}');
    out + &low
}
/// The name of one of the program's choices, where that is the word for it.
pub fn choice(what: &impl Debug) -> String {
    known(&format!("{what:?}")).show().into_owned()
}
/// The same in small letters.
pub fn small(what: &impl Debug) -> String {
    lower(&format!("{what:?}"))
}

/// What can be shown to the user.
pub trait Show {
    fn show(&self) -> Cow<'_, str>;
    /// The same for something that goes on with it: it is in the language now
    /// and stays as it is.
    fn said(&self) -> Words<'_> {
        Words(self.show())
    }
    /// Its decimal point is that of the language.
    fn number(&self) -> bool {
        false
    }
    /// Into a longer text, with the width and precision that are asked for.
    fn put(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.pad(&self.show())
    }
    /// A text of the program that stands alone, which an error keeps as one.
    fn word(&self) -> Option<&'static str> {
        None
    }
    /// As an error. One that somebody asks for by its type stays what it is.
    fn fault(self) -> anyhow::Error
    where
        Self: Sized,
    {
        match self.word() {
            Some(t) => anyhow::Error::msg(say(t)),
            None => anyhow::Error::msg(self.show().into_owned()),
        }
    }
}
impl Show for &'static str {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(say(self))
    }
    fn word(&self) -> Option<&'static str> {
        Some(self)
    }
}
/// A text that is in the right language already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words<'a>(Cow<'a, str>);
impl std::ops::Deref for Words<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl From<Words<'_>> for String {
    fn from(words: Words<'_>) -> Self {
        words.0.into_owned()
    }
}
impl Show for Words<'_> {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.0)
    }
}
/// What something is called: a name that somebody gave, or a word of the
/// program for what has none. As a `str` it is the English one.
#[derive(Clone, Copy, Debug)]
pub enum Name<'a> {
    Word(&'static str),
    Own(&'a str),
}
impl<'a> Name<'a> {
    /// The name that somebody gave, or this word if that is empty.
    pub fn or(own: &'a str, word: &'static str) -> Self {
        match own {
            "" => Self::Word(word),
            own => Self::Own(own),
        }
    }
    pub fn text(self) -> &'a str {
        match self {
            Self::Word(t) => say(t),
            Self::Own(t) => t,
        }
    }
    /// In the chosen language, unlike that of a `str`.
    #[allow(clippy::inherent_to_string)] // Nobody may take the English one by chance.
    pub fn to_string(self) -> String {
        self.text().into()
    }
}
impl std::ops::Deref for Name<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Self::Word(t) => t,
            Self::Own(t) => t,
        }
    }
}
impl Show for Name<'_> {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(self.text())
    }
}
impl From<Name<'_>> for String {
    fn from(name: Name<'_>) -> Self {
        name.to_string()
    }
}
impl From<Name<'_>> for Cow<'static, str> {
    fn from(name: Name<'_>) -> Self {
        match name {
            Name::Word(t) => Cow::Borrowed(t),
            Name::Own(t) => Cow::Owned(t.into()),
        }
    }
}
/// A text of the program that is kept for long, such as the name of a command.
/// It may be put together from others, and is again in the language of the day.
pub enum Title {
    Word(&'static str),
    Made(String, Box<dyn Fn() -> String + Send + Sync>),
}
impl Title {
    pub fn made(how: impl Fn() -> String + Send + Sync + 'static) -> Self {
        Self::Made(plainly(&how), Box::new(how))
    }
    /// What it is in every language, for files and for looking it up.
    pub fn english(&self) -> &str {
        match self {
            Self::Word(t) => t,
            Self::Made(t, _) => t,
        }
    }
    pub fn text(&self) -> Cow<'_, str> {
        match self {
            Self::Word(t) => Cow::Borrowed(say(t)),
            Self::Made(english, how) => match now() {
                None => Cow::Borrowed(english),
                Some(_) => Cow::Owned(how()),
            },
        }
    }
}
/// It is what is shown, like that of a `Name`.
impl Display for Title {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.text(), f)
    }
}
impl From<&'static str> for Title {
    fn from(text: &'static str) -> Self {
        Self::Word(text)
    }
}
/// Tests compare with the English words.
#[cfg(test)]
impl std::ops::Deref for Title {
    type Target = str;
    fn deref(&self) -> &str {
        self.english()
    }
}
#[cfg(test)]
impl Debug for Title {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(self.english(), f)
    }
}
#[cfg(test)]
impl PartialEq<Title> for String {
    fn eq(&self, other: &Title) -> bool {
        *self == other.english()
    }
}
#[cfg(test)]
impl PartialEq<String> for Title {
    fn eq(&self, other: &String) -> bool {
        self.english() == other
    }
}
#[cfg(test)]
impl PartialEq for Title {
    fn eq(&self, other: &Self) -> bool {
        self.english() == other.english()
    }
}
#[cfg(test)]
impl PartialEq<&str> for Name<'_> {
    fn eq(&self, other: &&str) -> bool {
        &**self == *other
    }
}
#[cfg(test)]
impl PartialEq<Said> for String {
    fn eq(&self, other: &Said) -> bool {
        *self == other.0
    }
}
impl Show for Title {
    fn show(&self) -> Cow<'_, str> {
        self.text()
    }
}
/// A name that somebody gave, or a text that is in the right language already.
#[derive(Clone, Copy, Debug)]
pub struct Own<'a>(pub &'a str);
pub fn own(text: &str) -> Own<'_> {
    Own(text)
}
impl<'a> Own<'a> {
    pub fn words(self) -> Words<'a> {
        Words(Cow::Borrowed(self.0))
    }
}
impl Show for Own<'_> {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(self.0)
    }
}
/// A text that came through many hands, such as the name of a step to undo. It
/// is put into the language if it is one of the program's, else it stays.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a>(pub &'a str);
pub fn known(text: &str) -> Known<'_> {
    Known(text)
}
impl<'a> Known<'a> {
    /// The same as `said`, for as long as the name itself is there.
    pub fn words(self) -> Words<'a> {
        Words(now().and_then(|t| t.known(self.0)).unwrap_or(Cow::Borrowed(self.0)))
    }
}
impl Show for Known<'_> {
    fn show(&self) -> Cow<'_, str> {
        now().and_then(|t| t.known(self.0)).unwrap_or(Cow::Borrowed(self.0))
    }
}
/// A tag. The words that come with the supplied sounds have entries of their own
/// in a language, with `@tag` behind the name, since "light" or "still" stand
/// for other things elsewhere. A tag that somebody gave stays as it is.
pub fn tag(text: &str) -> Words<'_> {
    match now().and_then(|t| t.known_at(TAG, text)) {
        Some(word) => Words(Cow::Borrowed(word)),
        None => known(text).words(),
    }
}
/// The tag that somebody meant who reads the chosen language.
pub fn tagged(text: &str) -> &str {
    now().and_then(|t| t.back_at(TAG, text)).unwrap_or(text)
}
const TAG: &str = "tag";
/// Several of them, with commas between.
pub fn tags(all: &[String]) -> String {
    let all: Vec<_> = all.iter().map(|t| tag(t).0).collect();
    all.join(", ")
}
impl Show for String {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}
impl Show for Cow<'static, str> {
    fn show(&self) -> Cow<'_, str> {
        match self {
            Cow::Borrowed(t) => Cow::Borrowed(say(t)),
            Cow::Owned(t) => Cow::Borrowed(t),
        }
    }
}
impl<T: Show> Show for Option<T> {
    fn show(&self) -> Cow<'_, str> {
        self.as_ref().map_or(Cow::Borrowed(""), Show::show)
    }
}
macro_rules! through {
    ($($t:ty),*) => { $(
        impl<T: Show> Show for $t {
            fn show(&self) -> Cow<'_, str> {
                (**self).show()
            }
            fn number(&self) -> bool {
                (**self).number()
            }
            fn put(&self, f: &mut Formatter<'_>) -> fmt::Result {
                (**self).put(f)
            }
        }
    )* };
}
through!(&T, &mut T);
macro_rules! shown {
    ($number:literal: $($t:ty),*) => { $(
        impl Show for $t {
            fn show(&self) -> Cow<'_, str> {
                let text = self.to_string();
                Cow::Owned(if $number { decimal(text) } else { text })
            }
            fn number(&self) -> bool {
                $number
            }
            fn put(&self, f: &mut Formatter<'_>) -> fmt::Result {
                Display::fmt(self, f)
            }
        }
    )* };
}
shown!(true: f32, f64, u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, u128);
shown!(false: char, std::path::Display<'_>, std::ffi::os_str::Display<'_>, anyhow::Error, std::io::Error);
shown!(false: fmt::Arguments<'_>, std::net::SocketAddr, std::process::ExitStatus, midly::Error);
shown!(false: trackcraft_native::util::Error, serde_json::Value, serde_json::Error);
impl Show for std::rc::Rc<str> {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(self)
    }
}

/// Something that says itself, with words that are in the language already.
#[macro_export]
macro_rules! shows {
    ($($t:ty $(, $number:literal)?);+ $(;)?) => { $(
        impl $crate::lang::Show for $t {
            fn show(&self) -> std::borrow::Cow<'_, str> {
                let text = self.to_string();
                std::borrow::Cow::Owned(if self.number() { $crate::lang::decimal(text) } else { text })
            }
            fn number(&self) -> bool {
                $crate::shows!(@ $($number)?)
            }
            fn put(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Display::fmt(self, f)
            }
        }
    )+ };
    (@) => { false };
    (@ $number:literal) => { $number };
}

/// A number that was written with a point, as the language writes it.
pub fn decimal(text: String) -> String {
    match now() {
        Some(t) => t.apart(t.decimals(&text)),
        None => text,
    }
}
/// A number as somebody types it, with the point that the program reads. A
/// comma between digits is one where the language has it.
pub fn typed(text: &str) -> Cow<'_, str> {
    let comma = now().is_some_and(|t| t.decimal == ',');
    if !comma || !text.contains(',') {
        return Cow::Borrowed(text);
    }
    let all: Vec<char> = text.chars().collect();
    let digit = |i: Option<usize>| i.and_then(|i| all.get(i)).is_some_and(char::is_ascii_digit);
    let point = |i: usize| {
        // Between digits, or before the first one. A list has spaces after it.
        digit(Some(i + 1)) && (digit(i.checked_sub(1)) || i == 0 || !all[i - 1].is_alphanumeric())
    };
    let out = all.iter().enumerate();
    let out = out.map(|(i, &c)| if c == ',' && point(i) { '.' } else { c });
    Cow::Owned(out.collect())
}

/// Texts of the program that it makes only while it runs, or that are single
/// words in small letters. The tool that lists all texts finds them here.
#[macro_export]
macro_rules! texts {
    ($($text:literal),+ $(,)?) => { [$($text),+] };
}
/// Which of the program's words somebody typed, in the chosen language or in
/// English.
pub fn meant(text: &str, words: &[&'static str]) -> Option<&'static str> {
    let text = text.trim().to_lowercase();
    let english = words.iter().find(|w| **w == text);
    let own = || words.iter().find(|w| say(w).to_lowercase() == text);
    english.or_else(own).copied()
}

/// Marks around what is put into a text, so that it can move to another place.
const NUMBER: char = '\u{2}';
const TEXT: char = '\u{1}';
const END: char = '\u{3}';
/// Something in the place of a longer text.
pub struct Slot<'a, T>(pub &'a T, pub bool);
impl<T: Show> Slot<'_, T> {
    fn within(&self, f: &mut Formatter<'_>, put: impl FnOnce(&mut Formatter<'_>) -> fmt::Result) -> fmt::Result {
        if !self.1 {
            return put(f);
        }
        f.write_char(if self.0.number() { NUMBER } else { TEXT })?;
        put(f)?;
        f.write_char(END)
    }
}
impl<T: Show> Display for Slot<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.within(f, |f| self.0.put(f))
    }
}
impl<T: Show + Debug> Debug for Slot<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.within(f, |f| Debug::fmt(self.0, f))
    }
}
impl<T: Show + fmt::UpperHex> fmt::UpperHex for Slot<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.within(f, |f| fmt::UpperHex::fmt(self.0, f))
    }
}
/// The places of a text, found once for every line of the program that has one.
pub struct Template {
    text: &'static str,
    found: OnceLock<(String, Vec<&'static str>)>,
}
impl Template {
    pub const fn new(text: &'static str) -> Self {
        Self { text, found: OnceLock::new() }
    }
    fn found(&self) -> &(String, Vec<&'static str>) {
        self.found.get_or_init(|| rules::places(self.text))
    }
}
/// How many different places a text has that are all in this list.
pub const fn fits(text: &str, names: &[&str]) -> bool {
    let t = text.as_bytes();
    let mut i = 0;
    while i < t.len() {
        if t[i] == b'{' {
            if i + 1 < t.len() && t[i + 1] == b'{' {
                i += 2;
                continue;
            }
            let from = i + 1;
            while t[i] != b'}' && t[i] != b':' {
                i += 1;
            }
            let mut n = 0;
            let mut known = false;
            while n < names.len() {
                let name = names[n].as_bytes();
                let mut same = name.len() == i - from;
                let mut k = 0;
                while same && k < name.len() {
                    same = name[k] == t[from + k];
                    k += 1;
                }
                known = known || same;
                n += 1;
            }
            if !known {
                return false;
            }
            while t[i] != b'}' {
                i += 1;
            }
        }
        i += 1;
    }
    true
}
/// Put a text together in the chosen language. `made` is the English one with
/// a mark around everything that was put in.
pub fn fill(template: &Template, made: String) -> String {
    let Some(tongue) = now() else {
        return made;
    };
    let (key, names) = template.found();
    let mut parts = made.split([TEXT, NUMBER]);
    parts.next();
    // What stands in a place, by the order of the places in English. A name
    // cannot have such a mark: `own` ones are cleaned when they are read.
    let numbers = made.chars().filter(|c| [TEXT, NUMBER].contains(c));
    let values: Vec<Cow<'_, str>> = parts
        .zip(numbers)
        .map(|(part, mark)| {
            let value = part.split(END).next().unwrap_or_default();
            match mark {
                NUMBER => Cow::Owned(tongue.decimals(value)),
                _ => Cow::Borrowed(value),
            }
        })
        .collect();
    if values.len() != names.len() {
        // Somebody's name holds one of the marks. English at least is whole.
        return made.replace([TEXT, NUMBER, END], "");
    }
    let find = |name: &str| names.iter().position(|n| *n == name).map(|i| &*values[i]);
    match tongue.template(key) {
        Some(parts) => {
            let whole = rules::fill(parts, &find);
            tongue.abridge(key, parts, &find, &whole);
            whole
        }
        None => {
            #[cfg(test)]
            made::missed(key);
            // A text without letters has no wording, as the sign says it all.
            let parts = rules::parts(key);
            let made = rules::fill(&parts, &find);
            tongue.abridge(key, &parts, &find, &made);
            if key.contains("}%") { tongue.apart(made) } else { made }
        }
    }
}
/// The marks have to be told apart from the text around them.
pub fn marked() -> bool {
    now().is_some()
}

/// `format!` in the chosen language. Every place has a name: `told!("{name} was
/// moved to {to}", name = track.name, to)`. A place of a text of the program is
/// put into the language as well. A number is written as the language does.
#[macro_export]
macro_rules! told {
    ($text:literal $(,)?) => {{
        const { assert!(cfg!(test) || $crate::lang::fits($text, &[]), "say what stands in every place") };
        if const { $crate::lang::fits($text, &[]) } { $crate::lang::say($text).to_string() } else { format!($text) }
    }};
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {{
        const { assert!(cfg!(test) || $crate::lang::fits($text, &[$(stringify!($name)),+]), "say what stands in every place") };
        static TEXT: $crate::lang::Template = $crate::lang::Template::new($text);
        let marked = $crate::lang::marked();
        let made = format!($text, $($name = $crate::lang::Slot(&$crate::slot!($name $(= $value)?), marked)),+);
        if marked { $crate::lang::fill(&TEXT, made) } else { made }
    }};
    // Tests may say things as they like.
    ($text:literal, $($rest:tt)*) => {{
        const { assert!(cfg!(test), "say what stands in every place, by name") };
        format!($text, $($rest)*)
    }};
}
/// `told!` as a [`Said`].
#[macro_export]
macro_rules! said {
    ($($what:tt)+) => { $crate::lang::Said::from($crate::told!($($what)+)) };
}
#[macro_export]
macro_rules! slot {
    ($name:ident) => { $name };
    ($name:ident = $value:expr) => { $value };
}
/// A text for one and another for several: `counted!(n, "{n} clip was moved",
/// "{n} clips were moved")`. More places follow as in `told!`.
#[macro_export]
macro_rules! counted {
    ($n:expr, $one:literal, $many:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {{
        const { assert!($crate::lang::fits($one, &["n" $(, stringify!($name))*])) };
        const { assert!($crate::lang::fits($many, &["n" $(, stringify!($name))*])) };
        let n = $n;
        let all: &[(&str, &dyn $crate::lang::Show)] =
            &[("n", &n) $(, (stringify!($name), &$crate::slot!($name $(= $value)?)))*];
        $crate::lang::several($crate::lang::whole(n as f64), $one, $many, all)
    }};
}
/// Which form a number takes. One with a fraction is as several are.
pub fn whole(n: f64) -> usize {
    if n.fract() == 0. {
        n as usize
    } else {
        2
    }
}
/// See [`counted!`].
pub fn several(n: usize, one: &'static str, many: &'static str, all: &[(&str, &dyn Show)]) -> String {
    let values: Vec<_> = all.iter().map(|(name, v)| (*name, v.show())).collect();
    let find = |name: &str| values.iter().find(|v| v.0 == name).map(|v| &*v.1);
    if let Some(parts) = now().and_then(|t| t.several(n, one, many)) {
        return rules::fill(parts, &find);
    }
    #[cfg(test)]
    if now().is_some() {
        made::missed(many);
    }
    rules::fill(&rules::parts(if n == 1 { one } else { many }), &find)
}

/// What `ensure!` asks.
pub fn fails(is: bool) -> bool {
    !is
}
/// `anyhow!`, `bail!` and `ensure!` in the chosen language.
#[macro_export]
macro_rules! anyhow {
    ($text:literal $(,)?) => {
        if const { $crate::lang::fits($text, &[]) } {
            $crate::lang::Show::fault($text)
        } else {
            ::anyhow::Error::msg($crate::told!($text))
        }
    };
    ($text:literal $($rest:tt)*) => { ::anyhow::Error::msg($crate::told!($text $($rest)*)) };
    ($value:expr) => { $crate::lang::Show::fault($value) };
}
#[macro_export]
macro_rules! bail {
    ($($what:tt)+) => { return Err($crate::anyhow!($($what)+)) };
}
#[macro_export]
macro_rules! ensure {
    ($is:expr $(,)?) => {
        ::anyhow::ensure!($is)
    };
    ($is:expr, $($what:tt)+) => {
        // Told this way for comparisons with numbers that are none.
        if $crate::lang::fails($is) {
            $crate::bail!($($what)+);
        }
    };
}
/// `context` of the crate `anyhow`, in the chosen language.
pub trait Context<T, E>: ::anyhow::Context<T, E> + Sized {
    fn context<C: Show>(self, what: C) -> anyhow::Result<T> {
        match what.word() {
            Some(t) => ::anyhow::Context::context(self, say(t)),
            None => ::anyhow::Context::with_context(self, || what.show().into_owned()),
        }
    }
    fn with_context<C: Show>(self, what: impl FnOnce() -> C) -> anyhow::Result<T> {
        ::anyhow::Context::with_context(self, || what().show().into_owned())
    }
}
impl<T, E, R: ::anyhow::Context<T, E>> Context<T, E> for R {}

/// A line for the user, such as the one at the bottom of the window. A text of
/// the program is put into the language when it is set.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Said(String);
impl Said {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn text(&self) -> &str {
        &self.0
    }
    /// It is this text, as it is said now.
    pub fn is(&self, text: &'static str) -> bool {
        self.0 == say(text)
    }
}
impl std::ops::Deref for Said {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}
impl std::ops::AddAssign<&str> for Said {
    fn add_assign(&mut self, more: &str) {
        self.0 += more;
    }
}
impl From<&'static str> for Said {
    fn from(text: &'static str) -> Self {
        Self(say(text).into())
    }
}
impl From<String> for Said {
    fn from(text: String) -> Self {
        Self(text)
    }
}
impl From<&String> for Said {
    fn from(text: &String) -> Self {
        Self(text.clone())
    }
}
impl From<Own<'_>> for Said {
    fn from(text: Own<'_>) -> Self {
        Self(text.0.into())
    }
}
impl From<Name<'_>> for Said {
    fn from(name: Name<'_>) -> Self {
        Self(name.to_string())
    }
}
impl From<Said> for String {
    fn from(text: Said) -> Self {
        text.0
    }
}
impl PartialEq<str> for Said {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}
impl PartialEq<&str> for Said {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}
impl PartialEq<String> for Said {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}
impl Display for Said {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(&self.0, f)
    }
}
impl Debug for Said {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Debug::fmt(&self.0, f)
    }
}
impl Show for Said {
    fn show(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.0)
    }
}

#[cfg(test)]
#[path = "lang/tests.rs"]
mod tests;
