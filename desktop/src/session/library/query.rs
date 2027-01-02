// SPDX-License-Identifier: GPL-3.0-or-later
//! Searching the library: words, filters, collections and order.
use crate::lang::say;
use super::*;
use serde_json::{Map, Value};
use std::{
    collections::HashMap,
    sync::{Condvar, Mutex},
};

/// What an entry has to be. An empty filter lets everything through. Of
/// several values for one thing any will do, but every tag has to be there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub what: Vec<What>,
    /// Only what can go in one certain place, whether it is a device as it
    /// comes or a preset. No column shows this.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fits: Vec<preset::Kind>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub category: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub creator: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub device: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub key: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub collection: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<String>,
    /// Beats a minute, from and to, both counted in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tempo: Vec<(f32, f32)>,
    /// At least so many stars.
    #[serde(skip_serializing_if = "none")]
    pub rating: u8,
    #[serde(skip_serializing_if = "not")]
    pub favourite: bool,
    /// Used before.
    #[serde(skip_serializing_if = "not")]
    pub recent: bool,
    /// What later versions ask for.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}
fn none(x: &u8) -> bool {
    *x == 0
}
fn not(x: &bool) -> bool {
    !x
}
/// Things to filter by, one column each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facet {
    /// Favourites, recently used, and collections.
    Collection,
    Kind,
    Category,
    Tag,
    Creator,
    Device,
    Key,
    Tempo,
    Rating,
    /// The user's own folder, others, and the factory.
    Source,
}
impl Facet {
    pub const ALL: [Self; 10] = [
        Self::Collection,
        Self::Kind,
        Self::Category,
        Self::Tag,
        Self::Creator,
        Self::Device,
        Self::Key,
        Self::Tempo,
        Self::Rating,
        Self::Source,
    ];
    /// What one of its values is called in the chosen language.
    pub fn word(self, value: &str) -> lang::Words<'_> {
        match self {
            Self::Tag => lang::tag(value),
            _ => lang::known(value).words(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Collection => "Collection",
            Self::Kind => "Kind",
            Self::Category => "Category",
            Self::Tag => "Tag",
            Self::Creator => "Creator",
            Self::Device => "Device",
            Self::Key => crate::lang::twice::arm::TONALITY,
            Self::Tempo => "Tempo",
            Self::Rating => "Rating",
            Self::Source => "Place",
        }
    }
}
pub const FAVOURITES: &str = "Favorites";
pub const RECENT: &str = "Recently used";
/// Tempos to choose from, in beats a minute.
pub const TEMPOS: [(&str, f32, f32); 7] = [
    ("Up to 79", 1., 79.99),
    ("80 to 99", 80., 99.99),
    ("100 to 114", 100., 114.99),
    ("115 to 129", 115., 129.99),
    ("130 to 144", 130., 144.99),
    ("145 to 169", 145., 169.99),
    ("170 and more", 170., 1000.),
];
fn stars(n: u8) -> String {
    match n {
        5 => say("5 stars").into(),
        1 => say("1 star or more").into(),
        n => told!("{n} stars or more", n),
    }
}
impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    /// How many things it asks for besides the words.
    pub fn count(&self) -> usize {
        let one = Facet::ALL.iter().map(|f| self.chosen(*f).len());
        one.sum()
    }
    fn names(&self, of: Facet) -> Option<&Vec<String>> {
        Some(match of {
            Facet::Category => &self.category,
            Facet::Tag => &self.tags,
            Facet::Creator => &self.creator,
            Facet::Device => &self.device,
            Facet::Key => &self.key,
            Facet::Source => &self.source,
            _ => return None,
        })
    }
    fn names_mut(&mut self, of: Facet) -> Option<&mut Vec<String>> {
        Some(match of {
            Facet::Category => &mut self.category,
            Facet::Tag => &mut self.tags,
            Facet::Creator => &mut self.creator,
            Facet::Device => &mut self.device,
            Facet::Key => &mut self.key,
            Facet::Source => &mut self.source,
            _ => return None,
        })
    }
    /// The chosen values of a column, by name.
    pub fn chosen(&self, of: Facet) -> Vec<String> {
        match of {
            Facet::Collection => {
                let fixed = [(self.favourite, FAVOURITES), (self.recent, RECENT)];
                let fixed = fixed.into_iter().filter(|f| f.0).map(|f| f.1.into());
                fixed.chain(self.collection.iter().cloned()).collect()
            }
            Facet::Kind => self.what.iter().map(|w| w.name().into()).collect(),
            Facet::Tempo => {
                let name = |t: &(f32, f32)| {
                    let known = TEMPOS.iter().find(|x| (x.1, x.2) == *t);
                    known.map_or_else(|| told!("{what:.0} to {with:.0}", what = t.0, with = t.1), |x| x.0.into())
                };
                self.tempo.iter().map(name).collect()
            }
            Facet::Rating if self.rating > 0 => vec![stars(self.rating)],
            Facet::Rating => vec![],
            _ => self.names(of).cloned().unwrap_or_default(),
        }
    }
    /// Choose a value of a column, or let go of it.
    pub fn toggle(&mut self, of: Facet, name: &str) {
        fn flip<T: PartialEq>(all: &mut Vec<T>, x: T) {
            match all.iter().position(|y| *y == x) {
                Some(i) => {
                    all.remove(i);
                }
                None => all.push(x),
            }
        }
        match of {
            Facet::Collection => match name {
                FAVOURITES => self.favourite = !self.favourite,
                RECENT => self.recent = !self.recent,
                _ => flip(&mut self.collection, name.into()),
            },
            Facet::Kind => {
                if let Some(w) = What::all().find(|w| w.name() == name) {
                    flip(&mut self.what, w);
                }
            }
            Facet::Tempo => {
                if let Some(t) = TEMPOS.iter().find(|t| t.0 == name) {
                    flip(&mut self.tempo, (t.1, t.2));
                } else {
                    // One of its own, from a saved search.
                    let own = self.chosen(of).iter().position(|n| n == name);
                    own.map(|i| self.tempo.remove(i));
                }
            }
            Facet::Rating => {
                let n = (1..=5).find(|n| stars(*n) == name).unwrap_or(0);
                self.rating = if self.rating == n { 0 } else { n };
            }
            _ => {
                if let Some(all) = self.names_mut(of) {
                    flip(all, name.into());
                }
            }
        }
    }
    pub fn clear(&mut self, of: Facet) {
        match of {
            Facet::Collection => {
                (self.favourite, self.recent) = (false, false);
                self.collection.clear();
            }
            Facet::Kind => self.what.clear(),
            Facet::Tempo => self.tempo.clear(),
            Facet::Rating => self.rating = 0,
            _ => {
                if let Some(all) = self.names_mut(of) {
                    all.clear();
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    /// The best match first while there are words, and by name otherwise.
    #[default]
    Match,
    Name,
    /// Latest first.
    Date,
    Rating,
    Uses,
    Recent,
}
impl Order {
    pub const ALL: [Self; 6] = [
        Self::Match,
        Self::Name,
        Self::Date,
        Self::Rating,
        Self::Uses,
        Self::Recent,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Match => "Best match",
            Self::Name => "Name",
            Self::Date => "Date",
            Self::Rating => "Rating",
            Self::Uses => "Most used",
            Self::Recent => "Last used",
        }
    }
}

/// What a search has found.
#[derive(Clone, Default)]
pub struct Found {
    /// Tells answers apart. They come in the order of the questions.
    pub number: u64,
    pub from: Arc<Catalogue>,
    /// Positions in the catalogue.
    pub rows: Vec<u32>,
    /// What is left to choose in every column, with how many there are.
    pub facets: Vec<(Facet, Vec<(String, u32)>)>,
}
impl Found {
    pub fn item(&self, row: usize) -> Option<&Arc<Item>> {
        self.from.items.get(*self.rows.get(row)? as usize)
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        let items = &self.from.items;
        self.rows.iter().position(|&i| items[i as usize].id == id)
    }
    pub fn facet(&self, of: Facet) -> &[(String, u32)] {
        let all = self.facets.iter().find(|f| f.0 == of);
        all.map_or(&[], |f| &f.1)
    }
}

/// A filter that is ready to look at many entries.
struct Sieve<'a> {
    of: &'a Filter,
    words: Vec<String>,
    /// Members of the chosen collections that were picked by hand, and the
    /// searches of the others.
    picked: Vec<&'a std::collections::BTreeSet<String>>,
    searches: Vec<Sieve<'a>>,
    collected: bool,
}
/// Searches may name collections, which may be searches. This deep and no
/// deeper, as they could go round in a circle.
const DEEP: usize = 4;
impl<'a> Sieve<'a> {
    fn new(of: &'a Filter, book: &'a [Collection], deep: usize) -> Self {
        let chosen = |c: &&Collection| of.collection.contains(&c.name);
        let all: Vec<_> = book.iter().filter(chosen).collect();
        let searches = all.iter().filter_map(|c| c.search.as_ref());
        Self {
            words: of
                .text
                .to_lowercase()
                .split_whitespace()
                .map(String::from)
                .collect(),
            picked: all
                .iter()
                .filter(|c| !c.smart())
                .map(|c| &c.items)
                .collect(),
            searches: match deep {
                0 => vec![],
                _ => searches.map(|f| Self::new(f, book, deep - 1)).collect(),
            },
            collected: !of.collection.is_empty() || of.favourite || of.recent,
            of,
        }
    }
    fn says(&self, i: &Item) -> bool {
        let fits = &self.of.fits;
        let fit = fits.is_empty() || i.sort().is_some_and(|k| fits.contains(&k));
        if !fit || self.words.iter().all(|w| i.text.contains(w.as_str())) {
            return fit;
        }
        // Or by the name in the language in use, word by word.
        if lang::now().is_none() || !i.speaks() {
            return false;
        }
        let local = i.local_text();
        let has = |w: &String| i.text.contains(w.as_str()) || local.contains(w.as_str());
        self.words.iter().all(has)
    }
    fn passes(&self, of: Facet, i: &Item) -> bool {
        let any = |all: &[String], x: &str| {
            all.is_empty() || all.iter().any(|y| y.eq_ignore_ascii_case(x))
        };
        let f = self.of;
        match of {
            Facet::Collection => {
                !self.collected
                    || f.favourite && i.favourite
                    || f.recent && i.used > 0
                    || self.picked.iter().any(|c| c.contains(&i.id))
                    || self.searches.iter().any(|s| s.takes(i))
            }
            Facet::Kind => f.what.is_empty() || f.what.contains(&i.what),
            Facet::Category => any(&f.category, &i.about.category),
            Facet::Tag => f
                .tags
                .iter()
                .all(|t| i.about.tags.iter().any(|x| x.eq_ignore_ascii_case(t))),
            Facet::Creator => any(&f.creator, &i.about.creator),
            Facet::Device => f.device.is_empty() || i.devices.iter().any(|d| any(&f.device, d)),
            Facet::Key => any(&f.key, &i.about.key),
            Facet::Tempo => {
                let t = i.about.tempo;
                f.tempo.is_empty() || f.tempo.iter().any(|(a, b)| (*a..=*b).contains(&t))
            }
            Facet::Rating => i.about.rating >= f.rating,
            Facet::Source => any(&f.source, i.place()),
        }
    }
    fn takes(&self, i: &Item) -> bool {
        self.says(i) && Facet::ALL.iter().all(|f| self.passes(*f, i))
    }
    /// How well the words fit, more for the better.
    fn score(&self, i: &Item) -> i32 {
        let name = i.small_name();
        let local = match lang::now() {
            Some(_) if i.speaks() => i.called().to_lowercase(),
            _ => String::new(),
        };
        let word = |w: &String| rate(name, w).max(rate(&local, w));
        let sum: i32 = self.words.iter().map(word).sum();
        sum + i32::from(i.favourite) * 3 + (i.uses.min(8)) as i32
    }
}
fn rate(name: &str, w: &str) -> i32 {
    match name.find(w) {
        Some(0) if name.len() == w.len() => 100,
        Some(0) => 60,
        Some(at) if !name[..at].ends_with(char::is_alphanumeric) => 40,
        Some(_) => 20,
        None => 0,
    }
}
impl Item {
    /// It has words of the program, which are others in another language.
    fn speaks(&self) -> bool {
        !matches!(self.origin, Origin::File(_)) || !self.about.category.is_empty()
    }
    /// The sort of preset that it would be.
    pub fn sort(&self) -> Option<preset::Kind> {
        match (&self.what, &self.origin) {
            (What::Preset(kind), _) => Some(*kind),
            (What::Device, Origin::Factory(thing)) => Some(thing.kind()),
            (What::Plugin, _) => Some(preset::Kind::Plugin),
            _ => None,
        }
    }
    /// Which part of the library it is in, for the column of places.
    pub fn place(&self) -> &'static str {
        match &self.origin {
            Origin::Factory(_) => "Factory",
            Origin::Offered(..) => "Plug-ins",
            Origin::File(_) if self.what == What::Plugin => "Plug-ins",
            Origin::File(_) if self.id.starts_with(scan::OWN) => "My library",
            Origin::File(_) => "Other folders",
        }
    }
}

/// Look through the whole catalogue once.
pub fn run(from: &Arc<Catalogue>, filter: &Filter, order: Order, book: &[Collection]) -> Found {
    let sieve = Sieve::new(filter, book, DEEP);
    let mut rows: Vec<u32> = vec![];
    let mut names: [HashMap<&str, u32>; Facet::ALL.len()] = Default::default();
    let mut rated = [0u32; 6];
    let mut tempos = [0u32; TEMPOS.len()];
    let searches: Vec<_> = book
        .iter()
        .map(|c| c.search.as_ref().map(|f| Sieve::new(f, book, DEEP - 1)))
        .collect();
    let mut sets = vec![0u32; book.len()];
    let (mut favourites, mut recent) = (0, 0);
    for (n, i) in from.items.iter().enumerate() {
        if !sieve.says(i) {
            continue;
        }
        let mut stops = Facet::ALL.iter().filter(|f| !sieve.passes(**f, i));
        let (first, more) = (stops.next(), stops.next().is_some());
        if more {
            continue;
        }
        if first.is_none() {
            rows.push(n as u32);
        }
        // A column offers what there would be without its own choice. Only of
        // the tags all have to be there, so that column counts what is left.
        for (at, f) in Facet::ALL.into_iter().enumerate() {
            if first.is_some_and(|x| *x != f || f == Facet::Tag) {
                continue;
            }
            let map = &mut names[at];
            match f {
                Facet::Kind => bump_name(map, i.what.name()),
                Facet::Category => bump_name(map, &i.about.category),
                Facet::Tag => i.about.tags.iter().for_each(|t| bump_name(map, t)),
                Facet::Creator => bump_name(map, &i.about.creator),
                Facet::Device => i.devices.iter().for_each(|d| bump_name(map, d)),
                Facet::Key => bump_name(map, &i.about.key),
                Facet::Source => bump_name(map, i.place()),
                Facet::Rating => {
                    let most = i.about.rating.min(5) as usize;
                    rated[1..=most].iter_mut().for_each(|x| *x += 1);
                }
                Facet::Tempo => {
                    let t = i.about.tempo;
                    if let Some(k) = TEMPOS.iter().position(|x| (x.1..=x.2).contains(&t)) {
                        tempos[k] += 1;
                    }
                }
                Facet::Collection => {
                    favourites += u32::from(i.favourite);
                    recent += u32::from(i.used > 0);
                    for ((c, search), sum) in book.iter().zip(&searches).zip(&mut sets) {
                        let has = match search {
                            Some(s) => s.takes(i),
                            None => c.items.contains(&i.id),
                        };
                        *sum += u32::from(has);
                    }
                }
            }
        }
    }
    sort(&mut rows, from, &sieve, order);
    let facets = Facet::ALL.into_iter().zip(names).map(|(f, names)| {
        let mut all: Vec<(String, u32)> = match f {
            Facet::Collection => {
                let fixed = [(FAVOURITES.into(), favourites), (RECENT.into(), recent)];
                let own = book.iter().zip(&sets).map(|(c, n)| (c.name.clone(), *n));
                fixed.into_iter().chain(own).collect()
            }
            Facet::Rating => (1..=5u8)
                .rev()
                .map(|n| (stars(n), rated[n as usize]))
                .filter(|x| x.1 > 0)
                .collect(),
            Facet::Tempo => {
                let all = TEMPOS.iter().zip(tempos).filter(|x| x.1 > 0);
                all.map(|(t, n)| (t.0.into(), n)).collect()
            }
            Facet::Kind => What::all()
                .filter_map(|w| Some((w.name().into(), *names.get(w.name())?)))
                .collect(),
            _ => {
                let mut all: Vec<_> = names.into_iter().collect();
                all.sort_by_cached_key(|x| (lang::order(&f.word(x.0)), x.0));
                all.truncate(MOST);
                all.into_iter().map(|(x, n)| (x.into(), n)).collect()
            }
        };
        // What is chosen stays in sight, so that it can be let go of.
        for name in filter.chosen(f) {
            if !all.iter().any(|x| x.0 == name) {
                all.push((name, 0));
            }
        }
        (f, all)
    });
    Found {
        number: 0,
        from: from.clone(),
        facets: facets.collect(),
        rows,
    }
}
/// Values of a column that anyone could look through.
const MOST: usize = 1 << 16;
fn bump_name<'a>(map: &mut HashMap<&'a str, u32>, name: &'a str) {
    if !name.is_empty() {
        *map.entry(name).or_default() += 1;
    }
}
/// The catalogue is sorted by name, and equals stay in that order.
fn sort(rows: &mut [u32], from: &Catalogue, sieve: &Sieve<'_>, order: Order) {
    let item = |r: &u32| &from.items[*r as usize];
    let down = std::cmp::Reverse::<u64>;
    if lang::now().is_some() {
        rows.sort_by_cached_key(|r| lang::order(&item(r).called()));
    }
    match order {
        Order::Name => {}
        Order::Match if sieve.words.is_empty() => {}
        Order::Match => rows.sort_by_cached_key(|r| -sieve.score(item(r))),
        Order::Date => rows.sort_by(|a, b| item(b).about.date.cmp(&item(a).about.date)),
        Order::Rating => rows.sort_by_key(|r| down(item(r).about.rating.into())),
        Order::Uses => rows.sort_by_key(|r| down(item(r).uses.into())),
        Order::Recent => rows.sort_by_key(|r| down(item(r).used)),
    }
}

/// A question for the searching thread.
#[derive(Clone)]
pub struct Ask {
    pub number: u64,
    pub from: Arc<Catalogue>,
    pub filter: Filter,
    pub order: Order,
    pub book: Arc<Vec<Collection>>,
}
#[derive(Default)]
struct Desk {
    /// Only the latest question matters.
    ask: Option<Ask>,
    /// The language of whoever asks.
    tongue: Option<&'static lang::Tongue>,
    found: Option<Found>,
    closed: bool,
}
/// The searching thread. Asking and looking for an answer take no time.
pub struct Finder {
    desk: Arc<(Mutex<Desk>, Condvar)>,
}
impl Default for Finder {
    fn default() -> Self {
        let desk = Arc::new((Mutex::new(Desk::default()), Condvar::new()));
        let own = desk.clone();
        std::thread::spawn(move || {
            let (lock, bell) = &*own;
            loop {
                let (ask, tongue) = {
                    let Ok(mut d) = lock.lock() else { return };
                    while d.ask.is_none() && !d.closed {
                        let Ok(next) = bell.wait(d) else { return };
                        d = next;
                    }
                    if d.closed {
                        return;
                    }
                    (d.ask.take(), d.tongue)
                };
                let Some(ask) = ask else { continue };
                let find = || run(&ask.from, &ask.filter, ask.order, &ask.book);
                let mut found = lang::speaking(tongue, find);
                found.number = ask.number;
                let Ok(mut d) = lock.lock() else { return };
                d.found = Some(found);
            }
        });
        Self { desk }
    }
}
impl Finder {
    pub fn ask(&self, ask: Ask) {
        if let Ok(mut d) = self.desk.0.lock() {
            (d.ask, d.tongue) = (Some(ask), lang::now());
        }
        self.desk.1.notify_one();
    }
    pub fn answer(&self) -> Option<Found> {
        self.desk.0.lock().ok()?.found.take()
    }
}
impl Drop for Finder {
    fn drop(&mut self) {
        if let Ok(mut d) = self.desk.0.lock() {
            d.closed = true;
        }
        self.desk.1.notify_one();
    }
}
