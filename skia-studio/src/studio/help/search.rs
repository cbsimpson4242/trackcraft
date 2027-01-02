// SPDX-License-Identifier: GPL-3.0-or-later
//! Finds topics, settings and actions by what is typed. Titles go before
//! settings, and those before words in the middle of a text.
use super::{
    article::{home, setting_row, thing, Texts},
    pages,
    text::Topic,
    Place,
};
use crate::studio::{
    asked,
    commands::{registry, Run},
    controls,
    palette::score,
};
use crate::lang::{known, Show};

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub place: Place,
    pub title: String,
    /// What it is, or the topic that it is in.
    pub side: String,
}
/// Everything that can be found, made once for a language.
#[derive(Default)]
pub struct Index {
    /// With what a match is worth beside others that fit as well.
    all: Vec<(Found, i32)>,
    /// Words of the topics, in small letters, by their place in `all`.
    words: Vec<(usize, String)>,
    /// English titles of topics that have another one in the language in use.
    english: Vec<(usize, String)>,
}
/// Topics in the order of the contents: by area, then as their table has them,
/// or as the files do.
pub fn topics(texts: &Texts) -> Vec<&Topic> {
    let mut all: Vec<&Topic> = super::article::english().topics().collect();
    let things = super::things::Thing::all();
    let at = |t: &Topic| {
        let known = thing(&t.id).and_then(|x| things.iter().position(|y| *y == x));
        known.unwrap_or(t.line)
    };
    all.retain(|t| t.id != "words" && !t.id.starts_with("tour."));
    all.sort_by_key(|t| (t.order, at(t)));
    // In the chosen language, where it has them.
    all.into_iter()
        .map(|t| texts.topic(&t.id).unwrap_or(t))
        .collect()
}
impl Index {
    pub fn new(texts: &Texts) -> Self {
        let mut index = Self::default();
        for t in topics(texts) {
            let words: Vec<&str> = t.words().collect();
            index
                .words
                .push((index.all.len(), words.join(" ").to_lowercase()));
            let english = Texts::default().title(&t.id);
            if english != texts.title(&t.id) {
                index.english.push((index.all.len(), english));
            }
            let found = Found {
                place: Place::topic(&t.id),
                title: texts.title(&t.id),
                side: texts.kind(&t.id),
            };
            index.all.push((found, 60));
            for f in thing(&t.id).map(|x| x.facts()).unwrap_or_default() {
                let title = match &f.group {
                    Some(group) => told!("{group}: {name}", group = known(group), name = known(&f.name)),
                    None => known(&f.name).show().into_owned(),
                };
                let found = Found {
                    place: Place::row(&t.id, setting_row(f.group.as_deref(), &f.name)),
                    title,
                    side: texts.title(&t.id),
                };
                index.all.push((found, 0));
            }
        }
        for c in controls::all().filter(|c| c.named()) {
            let Some(topic) = pages::of_control(&c) else {
                continue;
            };
            let found = Found {
                place: Place::row(topic, c.id()),
                title: told!("{group}: {label}", group = c.group, label = c.label),
                side: texts.title(topic),
            };
            index.all.push((found, 5));
        }
        for (at, c) in registry().list.iter().enumerate() {
            if matches!(c.run, Run::Control(..)) {
                continue;
            }
            let id = c.id.to_string();
            let place = match home(at) {
                Some(topic) => Place::row(topic, id),
                None => Place::topic(format!("command.{id}")),
            };
            let found = Found {
                place,
                title: c.name.to_string(),
                side: texts.word("command"),
            };
            index.all.push((found, 15));
        }
        index
    }
    /// The best matches for a search, first of all those by name.
    pub fn find(&self, query: &str) -> Vec<Found> {
        const MOST: usize = 200;
        const EXACT: i32 = 500;
        let low = query.trim().to_lowercase();
        let mut hits: Vec<(i32, usize)> = vec![];
        for (i, (f, worth)) in self.all.iter().enumerate() {
            // A row counts by its own name. The name of its topic only helps
            // to choose between rows, and finds the topic itself.
            let named = |w: &str| score(w, &f.title, "", "", "").is_some();
            if f.place.row.is_some() && !low.is_empty() && !low.split_whitespace().any(named) {
                continue;
            }
            let english = self.english.binary_search_by_key(&i, |e| e.0).ok();
            let english = english.and_then(|e| score(query, &self.english[e].1, "", "", ""));
            if let Some(s) = score(query, &f.title, &f.side, "", "").max(english) {
                // The group in front of a name does not make it a lesser match.
                let own = f.title.split_once(": ").map(|(_, own)| own.to_lowercase());
                let begins = match own {
                    Some(own) if !low.is_empty() && own == low => 80,
                    Some(own) if !low.is_empty() && own.starts_with(&low) => 40,
                    _ => 0,
                };
                // Its very name comes before all that is meant by other words.
                let whole = f.place.row.is_none() && f.title.to_lowercase() == low;
                hits.push((s + worth + begins + if whole { EXACT } else { 0 }, i));
            }
        }
        // Topics that only speak of it come last. Every word has to be there.
        for (i, text) in &self.words {
            if hits.iter().any(|h| h.1 == *i) {
                continue;
            }
            let has = |w: &str| {
                let starts =
                    |(at, _): (usize, &str)| !text[..at].ends_with(|c: char| c.is_alphanumeric());
                text.match_indices(w).any(starts)
            };
            if low.len() > 1 && low.split_whitespace().all(has) {
                hits.push((0, *i));
            }
        }
        // Other words for the same, as people ask for it. Without the words that
        // say nothing, names may still fit.
        for (id, worth) in asked::topics(query) {
            let own = |(f, _): &(Found, i32)| f.place == Place::topic(id);
            let Some(i) = self.all.iter().position(own) else {
                continue;
            };
            match hits.iter_mut().find(|h| h.1 == i) {
                Some(h) => h.0 = h.0.max(worth + 60),
                None => hits.push((worth + 60, i)),
            }
        }
        let plain = asked::plain(query);
        if !plain.is_empty() && plain != low {
            for (i, (f, worth)) in self.all.iter().enumerate() {
                if f.place.row.is_some() || hits.iter().any(|h| h.1 == i) {
                    continue;
                }
                if let Some(s) = score(&plain, &f.title, &f.side, "", "") {
                    hits.push((s + worth - 30, i));
                }
            }
        }
        hits.sort_by_key(|(s, i)| (-s, *i));
        hits.truncate(MOST);
        hits.into_iter().map(|h| self.all[h.1].0.clone()).collect()
    }
}
