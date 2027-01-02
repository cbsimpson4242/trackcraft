// SPDX-License-Identifier: GPL-3.0-or-later
//! The files that leave the export page: which parts of the song they hold,
//! what they are called and what they say about themselves. Names and tags are
//! chosen in small forms that show what would come of it.
use super::{
    super::dialog::{Dialog, Field, Item, Purpose},
    *,
};
use crate::{
    audio::mastering::{
        names::{plan, Clash, Facts, Planned, Scheme, USUAL},
        parts::{Labels, Part},
        ranges::{stretches, Which},
        stem_names,
        tags::{takes, Tag, Tags, Told},
    },
    session::library::{day, now},
};

/// Settings of the program.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Files {
    /// How files and stems are named. Empty for the names of the program.
    pub files: String,
    pub stems: String,
    pub tags: bool,
    pub tempo: bool,
    pub key: bool,
}
impl Default for Files {
    fn default() -> Self {
        Self {
            files: String::new(),
            stems: String::new(),
            tags: true,
            tempo: true,
            key: true,
        }
    }
}
/// Ready-made names. The first two leave the text alone and empty it.
const READY: [(&str, &str); 7] = [
    ("Own text", ""),
    ("Usual", ""),
    ("Project", "{project}"),
    ("Project and take", "{project} {take}"),
    ("Project, take and part", USUAL),
    ("Date first", "{date} {project} {take}"),
    ("With format", "{project} {take} ({depth}, {rate})"),
];
const FIELDS: &str = "Fields: {project} {marker} {number} {date} {take} {depth} {rate}, \
     and for stems also {track} {stem}";
/// Most letters of a text with fields.
const TEXT: usize = 160;
/// Files and stems that the form about names shows.
const SHOWN: (usize, usize) = (4, 3);

/// One file of the master.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    from: u64,
    to: u64,
    tail: u32,
    marker: String,
    number: String,
}

/// What stands in the way of names, and what helps.
fn refuse(all: &[Planned]) -> Result<()> {
    let clash = |c: Clash| all.iter().find(|p| p.clash == Some(c)).map(|p| &p.file);
    if let Some(file) = clash(Clash::Twice) {
        bail!(
            "Several files would be called {file}. Put {{marker}} or {{number}} into the names",
            file);
    }
    if let Some(file) = clash(Clash::There) {
        bail!("{file} is there already. Put {{take}} into the names, or change them", file);
    }
    Ok(())
}
/// So many of these names as lines of text, and what the others are.
fn listed(what: &str, all: Result<Vec<Planned>>, most: usize) -> Vec<(String, bool)> {
    let mut out = match all {
        Err(e) => vec![(told!("{what}: {e:#}", what = known(what), e), true)],
        Ok(all) => {
            let some = if all.len() > most { most - 1 } else { most };
            let mut out: Vec<_> = all
                .iter()
                .take(some)
                .map(|p| match p.clash {
                    Some(c) => (told!("{file}   •   {why}", file = p.file, why = c.why()), true),
                    None => (p.file.clone(), false),
                })
                .collect();
            if let Some((first, _)) = out.first_mut() {
                *first = told!("{what}: {first}", what = known(what), first);
            }
            let rest = all.get(some..).unwrap_or(&[]);
            let taken = rest.iter().filter(|p| p.clash.is_some()).count();
            match (rest.len(), taken) {
                (0, _) => {}
                (n, 0) => out.push((told!("and {n} more", n), false)),
                (n, k) => out.push((told!("and {n} more, {k} with a name in use", n, k), true)),
            }
            out
        }
    };
    // The form stays as high as it is.
    out.resize(most, Default::default());
    out
}
fn read(text: &str) -> Result<Option<Scheme>> {
    Some(text.trim())
        .filter(|t| !t.is_empty())
        .map(Scheme::read)
        .transpose()
}

impl Studio {
    /// The settings with the part of the song that was chosen.
    fn mastering_settled(&self) -> Result<super::Settings> {
        let mut s = self.mastering_settings();
        let len = self.now.session.end();
        let part = match s.which {
            Which::Loop => self.arrange.cycle.or(Some((0, len))),
            Which::Marked => {
                let marked = self.arrange.range.filter(|r| r.0 < r.1);
                Some(marked.context("Mark some time in the arrangement first")?)
            }
            // Stems and the analysis take the range of the page.
            Which::Chosen | Which::Between | Which::Named => None,
        };
        if let Some((from, to)) = part {
            let what = lang::lower(s.which.name());
            ensure!(len == 0 || from < len, "The {what} is behind the song", what);
            s.start = (from > 0).then_some(from);
            s.end = (to < len).then_some(to);
        }
        Ok(s)
    }
    /// For everything that is one part of the song.
    pub(in crate::studio) fn mastering_options(&self) -> Result<Options> {
        self.mastering_settled()?.options(self.now.session.end())
    }
    /// Seconds behind the end, for the page.
    pub(super) fn export_rings_out(&self) -> bool {
        let several = self.mastering.settings.which.several();
        let settled = self.mastering_settled();
        several || settled.is_ok_and(|s| s.rings_out(self.now.session.end()))
    }
    /// The parts of the song that become files of the master.
    fn export_spans(&self) -> Result<Vec<Span>> {
        let (s, m) = (&self.now.session, &self.mastering.settings);
        let len = s.end();
        if m.which.several() {
            let all = stretches(s, m.which == Which::Named)?;
            let all = all.into_iter().enumerate().map(|(n, x)| Span {
                from: x.from,
                to: x.to,
                tail: if x.to >= len { m.tail } else { 0 },
                marker: x.name,
                number: told!("{number:02}", number = n + 1),
            });
            return Ok(all.collect());
        }
        Ok(vec![self.export_one()?])
    }
    fn export_facts(&self, span: &Span) -> Facts {
        let time = now();
        let here = trackcraft_native::util::ahead_of_utc(time as i64);
        Facts {
            project: self.title.clone(),
            marker: span.marker.clone(),
            number: span.number.clone(),
            date: day(time.saturating_add_signed(here)),
            ..Facts::default()
        }
    }
    /// How a recording of the master that begins at a frame is called, if there
    /// are names for exports. Its marker is the one that it begins behind.
    pub(in crate::studio) fn export_name_at(&self, at: u64) -> Result<Option<(Scheme, Facts)>> {
        let Some(scheme) = read(&self.shelf.settings.export.files)? else {
            return Ok(None);
        };
        let cues = self.now.session.cues.iter().filter(|c| c.frame <= at);
        let cue = cues.max_by_key(|c| c.frame);
        let span = Span {
            from: at,
            to: at,
            tail: 0,
            marker: cue.map_or(String::new(), |c| c.name.trim().into()),
            number: String::new(),
        };
        Ok(Some((scheme, self.export_facts(&span))))
    }
    /// What the files of the master would be called. Without a text a single
    /// one has the time in its name, so that is left to the caller.
    fn export_named(&self, spans: &[Span], text: &str) -> Result<Option<Vec<Planned>>> {
        let scheme = match read(text)? {
            Some(scheme) => scheme,
            None if self.mastering.settings.which.several() => Scheme::read(USUAL)?,
            None => return Ok(None),
        };
        let facts: Vec<Facts> = spans.iter().map(|s| self.export_facts(s)).collect();
        let spec = self.mastering_spec();
        let dir = self.place("Skia")?;
        let ending = spec.format.extension();
        Ok(Some(plan(&scheme, &facts, &spec, ending, &dir)))
    }
    /// The files that an export of the master writes.
    fn export_paths(&self) -> Result<Vec<PathBuf>> {
        let spans = self.export_spans()?;
        let text = &self.shelf.settings.export.files;
        match self.export_named(&spans, text)? {
            None => Ok(vec![self.stamped(self.mastering_spec().format.extension())?]),
            Some(all) => {
                refuse(&all)?;
                let dir = self.place("Skia")?;
                Ok(all.iter().map(|p| dir.join(&p.file)).collect())
            }
        }
    }
    /// A new folder for stems. It is called like a file of the same part.
    fn export_stems_to(&self, ending: &str) -> Result<PathBuf> {
        let Some(scheme) = read(&self.shelf.settings.export.files)? else {
            return self.stamped(ending);
        };
        let facts = [self.export_facts(&self.export_one()?)];
        let dir = self.place("Skia")?;
        let all = plan(&scheme, &facts, &self.mastering_spec(), ending, &dir);
        refuse(&all)?;
        Ok(dir.join(&all[0].file))
    }
    /// The one part that stems are made of.
    fn export_one(&self) -> Result<Span> {
        let o = self.mastering_options()?;
        let (from, to) = o.range.unwrap_or((0, self.now.session.end()));
        let cue = self.now.session.cues.iter().find(|c| c.frame == from);
        Ok(Span {
            from,
            to,
            tail: o.tail,
            marker: cue.map_or(String::new(), |c| c.name.trim().into()),
            number: String::new(),
        })
    }
    fn stamped(&self, ending: &str) -> Result<PathBuf> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        Ok(self.place("Skia")?.join(format!("Studio-{time}.{ending}")))
    }
    /// Where an export goes, once it is known that it can be made.
    pub(super) fn export_targets(&self, work: Work) -> Result<Vec<PathBuf>> {
        match work {
            Work::Master => self.export_paths(),
            Work::Stems => {
                self.mastering_options()?;
                let labels = self.stem_labels()?;
                stem_names(&self.now.session, &self.mastering_spec(), &labels)
                    .and_then(|all| refuse_stems(&all))?;
                Ok(vec![self.export_stems_to("stems")?])
            }
            Work::Types => {
                self.mastering_options()?;
                Ok(vec![self.export_stems_to("types")?])
            }
            Work::Click => {
                self.mastering_options()?;
                let ending = self.mastering_spec().format.extension();
                Ok(vec![self.stamped(&format!("click.{ending}"))?])
            }
            Work::Analyze => {
                self.mastering_options()?;
                Ok(vec![self.stamped("wav")?])
            }
        }
    }
    /// The parts of the master with a file for each.
    pub(super) fn export_parts_to(&self, paths: Vec<PathBuf>) -> Result<Vec<Part>> {
        let spans = self.export_spans()?;
        ensure!(
            spans.len() == paths.len(),
            "The markers changed. Export again"
        );
        let part = |(span, path): (Span, PathBuf)| Part {
            path,
            from: span.from,
            to: span.to,
            tail: span.tail,
            tags: self.export_tags(&self.now.session, &span),
        };
        Ok(spans.into_iter().zip(paths).map(part).collect())
    }
    fn export_tags(&self, session: &Session, span: &Span) -> Tags {
        let set = &self.shelf.settings.export;
        self.export_told(session, span, (set.tags, set.tempo, set.key))
    }
    fn export_told(
        &self,
        session: &Session,
        span: &Span,
        (on, tempo, key): (bool, bool, bool),
    ) -> Tags {
        if !on {
            return Tags::default();
        }
        let told = Told { tempo, key };
        let tags = Tags::of(session, &self.title, (span.from, span.to), told);
        // One of several says which.
        match span.number.is_empty() {
            true => tags,
            false => tags.titled(&span.marker),
        }
    }
    /// Names and tags of stems, for every way to write them.
    pub(in crate::studio) fn stem_labels(&self) -> Result<Labels> {
        let span = self.export_one()?;
        Ok(Labels {
            scheme: read(&self.shelf.settings.export.stems)?,
            facts: self.export_facts(&span),
            tags: self.export_tags(&self.now.session, &span),
        })
    }

    /// The tags of the stretch that stems are made of.
    pub(super) fn stem_tags(&self) -> Result<Tags> {
        Ok(self.export_tags(&self.now.session, &self.export_one()?))
    }

    // ---------------------------------------------------------- the page

    /// The controls behind the others, so that those keep their places.
    pub(super) fn export_tools(&self) -> Vec<Tool> {
        let set = &self.shelf.settings.export;
        let which = self.mastering.settings.which;
        let filled = self.export_filled();
        vec![
            tool("Files", "Parts", which.name(), which != Which::Chosen),
            tool(
                "Files",
                "File names",
                match (set.files.trim(), set.stems.trim()) {
                    ("", "") => lang::Name::Word("Usual"),
                    ("", stems) => lang::Name::Own(stems),
                    (files, _) => lang::Name::Own(files),
                },
                !set.files.trim().is_empty() || !set.stems.trim().is_empty(),
            ),
            tool(
                "Files",
                "Tags",
                match (set.tags, filled) {
                    (false, _) => say("Off").to_string(),
                    (_, 0) => say("Nothing filled in").into(),
                    (_, n) => told!("{n} filled in", n),
                },
                set.tags && filled > 0,
            ),
        ]
    }
    fn export_filled(&self) -> usize {
        let i = &self.now.session.info;
        [&i.title, &i.author, &i.album, &i.year, &i.comments]
            .iter()
            .filter(|t| !t.trim().is_empty())
            .count()
    }
    pub(super) fn export_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            0 => {
                let which = self.mastering.settings.which.step(d);
                self.mastering.settings.which = which;
                let name = which.name();
                // It can still be made possible, so it stays chosen.
                self.status = match self.export_spans() {
                    Err(e) => said!("{name}   •   {e:#}", name, e),
                    Ok(all) if which.several() => {
                        let n = all.len();
                        counted!(n, "{name}   •   {n} file from one export", "{name}   •   {n} files from one export", name).into()
                    }
                    Ok(all) => {
                        let (from, to) = (clock(all[0].from), clock(all[0].to));
                        said!("{name}   •   {from} to {to}", name, from, to)
                    }
                };
                Ok(())
            }
            1 => self.names_ask(),
            2 => self.tags_ask(),
            _ => bail!("Unknown mastering control"),
        }
    }
    pub fn export_which(&mut self) -> Result<()> {
        self.export_tool(0, 1)
    }

    // --------------------------------------------------------- the names

    pub fn names_ask(&mut self) -> Result<()> {
        let set = self.shelf.settings.export.clone();
        let ready = ready_of(&set.files);
        let names = READY.map(|r| say(r.0).to_string()).to_vec();
        let hint = "Studio and the time, or project, take and part";
        let items = vec![
            Item::pick("Ready-made", names, ready, "Puts a name of this kind into the field below"),
            Item::text("Files", set.files, hint, TEXT),
            Item::text("Stems", set.stems, "Number and name of the track", TEXT),
        ];
        let mut f = Dialog::new(
            Purpose::Names(ready),
            "Names of exported files",
            items,
            "Use these",
        )
        .told(vec![say(FIELDS).into()]);
        self.names_live(&mut f);
        self.dialog(f);
        Ok(())
    }
    pub(in crate::studio) fn names_live(&self, f: &mut Dialog) {
        let Purpose::Names(before) = f.purpose else {
            return;
        };
        let mut ready = f.picked(0);
        if ready != before {
            if let (Some(Field::Text { text, fresh, .. }), true) =
                (f.items.get_mut(1).map(|i| &mut i.field), ready > 0)
            {
                *text = READY[ready].1.into();
                *fresh = !text.is_empty();
            }
        } else if f.at == 1 {
            // The words say what the text is now.
            ready = ready_of(f.said(1));
            if let Some(Field::Pick { at, .. }) = f.items.first_mut().map(|i| &mut i.field) {
                *at = ready;
            }
        }
        f.purpose = Purpose::Names(ready);
        let files = self.export_spans().and_then(|spans| {
            let named = self.export_named(&spans, f.said(1))?;
            Ok(named.unwrap_or_else(|| {
                let ending = self.mastering_spec().format.extension();
                let file = told!("Studio-(time).{ending}", ending);
                vec![Planned { file, clash: None }]
            }))
        });
        let stems = read(f.said(2)).and_then(|scheme| {
            let labels = Labels {
                scheme,
                ..self.stem_labels_plain()?
            };
            stem_names(&self.now.session, &self.mastering_spec(), &labels)
        });
        f.shows = listed("Files", files, SHOWN.0);
        f.shows.extend(listed("Stems", stems, SHOWN.1));
    }
    /// What the preview of stems needs, whatever the kept text says.
    fn stem_labels_plain(&self) -> Result<Labels> {
        Ok(Labels {
            facts: self.export_facts(&self.export_one()?),
            ..Labels::default()
        })
    }
    pub(in crate::studio) fn names_done(&mut self, f: &Dialog) -> Result<bool> {
        let (files, stems) = (f.said(1), f.said(2));
        read(files).context("Files")?;
        read(stems).context("Stems")?;
        let set = &mut self.shelf.settings.export;
        (set.files, set.stems) = (files.into(), stems.into());
        self.status = match files {
            "" => say("Files have the names of the program").into(),
            text => said!("Files are called {text}", text = own(text)),
        };
        self.keep_settings();
        Ok(true)
    }

    // ---------------------------------------------------------- the tags

    pub fn tags_ask(&mut self) -> Result<()> {
        let (i, set) = (&self.now.session.info, &self.shelf.settings.export);
        let text = |label: &'static str, text: &str, hint, most| {
            let mut item = Item::text(label, text.into(), hint, most);
            if let Field::Text { fresh, .. } = &mut item.field {
                // These are texts to add to, not suggestions.
                *fresh = false;
            }
            item
        };
        let items = vec![
            text("Title", &i.title, "The name of the project", 200),
            text("Artist", &i.author, "The author of the project", 200),
            text("Album", &i.album, "", 200),
            text("Year", &i.year, "", 10),
            Item::switch("Write tags", set.tags, "Into every exported file"),
            Item::switch("Tempo", set.tempo, "Where it stays the same"),
            Item::switch(crate::lang::twice::arm::TONALITY, set.key, "Where the project has one"),
        ];
        let mut f = Dialog::new(Purpose::Tags, "Tags of exported files", items, "Use these");
        self.tags_live(&mut f);
        self.dialog(f);
        Ok(())
    }
    fn tags_info(&self, f: &Dialog) -> session::range::Info {
        let mut info = (*self.now.session.info).clone();
        // The texts of a form have no spaces around them.
        for (n, to) in [
            (0, &mut info.title),
            (1, &mut info.author),
            (2, &mut info.album),
            (3, &mut info.year),
        ] {
            if to.trim() != f.said(n) {
                *to = f.said(n).into();
            }
        }
        info
    }
    pub(in crate::studio) fn tags_live(&self, f: &mut Dialog) {
        let mut s = self.now.session.clone();
        *s.info = self.tags_info(f);
        let on = (f.on(4), f.on(5), f.on(6));
        let format = self.mastering.settings.format;
        let mut lines = match self.export_spans() {
            Err(e) => vec![(told!("{e:#}", e), true)],
            Ok(_) if !on.0 => vec![(say("Files get no tags").into(), false)],
            Ok(spans) => {
                let t = self.export_told(&s, &spans[0], on);
                if t.is_empty() {
                    let why = "Fill in one of these, and every file gets them";
                    vec![(say(why).into(), false)]
                } else {
                    let first = if spans.len() > 1 { "First file: " } else { "" };
                    let comment = match t.comment.is_empty() {
                        true => say("No comment. It comes from the project page").into(),
                        false => {
                            told!("Comment of the project: {what}", what = own(comment::brief(&t.comment)))
                        }
                    };
                    let tempo = match (on.1, t.tempo > 0.) {
                        (false, _) => say("No tempo").into(),
                        (_, true) => told!("{what} BPM", what = (t.tempo * 100.).round() / 100.),
                        _ => say("The tempo changes, so it is left out").into(),
                    };
                    let key = match (on.2, t.key.is_empty()) {
                        _ if !takes(format).contains(&Tag::Key) => {
                            told!("{format} has no place for a key", format = format.name())
                        }
                        (false, _) => say("No key").into(),
                        (_, false) => told!("Key {key}", key = t.key),
                        _ => say("No single key is set").into(),
                    };
                    vec![
                        (told!("{first}{title}", first, title = t.title), false),
                        (comment, false),
                        (told!("{tempo}   •   {key}", tempo, key), false),
                    ]
                }
            }
        };
        lines.resize(3, Default::default());
        f.shows = lines;
    }
    pub(in crate::studio) fn tags_done(&mut self, f: &Dialog) -> Result<bool> {
        let info = self.tags_info(f);
        if info != *self.now.session.info {
            self.arrange_mark("Tags", |s| {
                *s.info = info;
                Ok(())
            })?;
        }
        let set = &mut self.shelf.settings.export;
        (set.tags, set.tempo, set.key) = (f.on(4), f.on(5), f.on(6));
        self.status = match (f.on(4), self.export_filled()) {
            (false, _) => "Exported files get no tags",
            (_, 0) => "Nothing is filled in, so files get no tags",
            _ => "Exported files get these tags",
        }
        .into();
        self.keep_settings();
        Ok(true)
    }
}
/// The ready-made names with this text.
fn ready_of(text: &str) -> usize {
    let same = |r: &(&str, &str)| r.1 == text.trim();
    READY.iter().skip(1).position(same).map_or(0, |n| n + 1)
}
fn refuse_stems(all: &[Planned]) -> Result<()> {
    match all.iter().find(|p| p.clash.is_some()) {
        Some(p) => bail!(
            "Several stems would be called {file}. Put {{number}} or {{track}} into their names",
            file = p.file
        ),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
