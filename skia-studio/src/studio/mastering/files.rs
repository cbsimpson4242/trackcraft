// SPDX-License-Identifier: GPL-3.0-or-later
//! The files that leave the export page: which parts of the song they hold,
//! what they are called and what they say about themselves. Names and tags are
//! chosen in small forms that show what would come of it.
use super::{
    super::dialog::{Dialog, Field, Item, Purpose},
    super::filing::{self, Sort},
    *,
};
use crate::{
    audio::takes::mix::Name,
    audio::mastering::{
        names::{plan, Clash, Facts, Planned, Scheme, USUAL},
        parts::{Labels, Part},
        ranges::{stretches, Which},
        stem_names,
        tags::{takes, Tag, Tags, Told},
    },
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

/// What stands in the way of names, and what helps. One that is there already
/// is a question for later.
fn refuse(all: &[Planned]) -> Result<()> {
    match all.iter().find(|p| p.clash == Some(Clash::Twice)) {
        Some(p) => anyhow::bail!(
            "Several files would be called {}. Put {{marker}} or {{number}} into the names",
            p.file
        ),
        None => Ok(()),
    }
}
/// So many of these names as lines of text, and what the others are.
fn listed(what: &str, all: Result<Vec<Planned>>, most: usize) -> Vec<(String, bool)> {
    let mut out = match all {
        Err(e) => vec![(format!("{what}: {e:#}"), true)],
        Ok(all) => {
            let some = if all.len() > most { most - 1 } else { most };
            let mut out: Vec<_> = all
                .iter()
                .take(some)
                .map(|p| match p.clash {
                    Some(c) => (format!("{}   •   {}", p.file, c.why()), true),
                    None if p.mended => (format!("{}   •   {}", p.file, filing::MENDED), false),
                    None => (p.file.clone(), false),
                })
                .collect();
            if let Some((first, _)) = out.first_mut() {
                *first = format!("{what}: {first}");
            }
            let rest = all.get(some..).unwrap_or(&[]);
            let taken = rest.iter().filter(|p| p.clash.is_some()).count();
            match (rest.len(), taken) {
                (0, _) => {}
                (n, 0) => out.push((format!("and {n} more"), false)),
                (n, k) => out.push((format!("and {n} more, {k} with a name in use"), true)),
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
            let what = s.which.name().to_lowercase();
            ensure!(len == 0 || from < len, "The {what} is behind the song");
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
                number: format!("{:02}", n + 1),
            });
            return Ok(all.collect());
        }
        Ok(vec![self.export_one()?])
    }
    fn export_facts(&self, span: &Span) -> Facts {
        Facts {
            marker: span.marker.clone(),
            number: span.number.clone(),
            ..self.project_facts()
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
    /// What the files of the master would be called.
    fn export_named(&self, spans: &[Span], text: &str) -> Result<Vec<Planned>> {
        let scheme = match read(text)? {
            Some(scheme) => scheme,
            None if self.mastering.settings.which.several() => Scheme::read(USUAL)?,
            None => Scheme::read(filing::USUAL)?,
        };
        let facts: Vec<Facts> = spans.iter().map(|s| self.export_facts(s)).collect();
        let spec = self.mastering_spec();
        let dir = self.folder_for(Sort::Songs)?;
        let ending = spec.format.extension();
        Ok(plan(&scheme, &facts, &spec, ending, &dir))
    }
    /// The files that an export of the master writes, and whether a name had
    /// to be changed for the disk.
    fn export_paths(&self) -> Result<(Vec<PathBuf>, bool)> {
        let spans = self.export_spans()?;
        let all = self.export_named(&spans, &self.shelf.settings.export.files)?;
        refuse(&all)?;
        let dir = self.folder_for(Sort::Songs)?;
        let mended = all.iter().any(|p| p.mended);
        Ok((all.iter().map(|p| dir.join(&p.file)).collect(), mended))
    }
    /// One file or folder that is called like a file of the same part.
    fn export_one_to(&self, sort: Sort, ending: &str) -> Result<(Vec<PathBuf>, bool)> {
        self.mastering_options()?;
        let facts = [self.export_facts(&self.export_one()?)];
        let dir = self.folder_for(sort)?;
        let all = plan(&self.scheme()?, &facts, &self.mastering_spec(), ending, &dir);
        Ok((vec![dir.join(&all[0].file)], all[0].mended))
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
    /// Where an export goes, once it is known that it can be made, and whether
    /// its name had to be changed for the disk.
    pub(super) fn export_targets(&self, work: Work) -> Result<(Vec<PathBuf>, bool)> {
        match work {
            Work::Master => self.export_paths(),
            Work::Stems => {
                self.mastering_options()?;
                let labels = self.stem_labels()?;
                stem_names(&self.now.session, &self.mastering_spec(), &labels)
                    .and_then(|all| refuse_stems(&all))?;
                self.export_one_to(Sort::Stems, "stems")
            }
            Work::Types => self.export_one_to(Sort::Stems, "types"),
            Work::Click => {
                let ending = self.mastering_spec().format.extension();
                self.export_one_to(Sort::Songs, &format!("click.{ending}"))
            }
            Work::Analyze => {
                self.mastering_options()?;
                // Nothing is written but what it needs on the way.
                Ok((vec![self.place("Skia")?.join("Analysis.wav")], false))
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
                self.names_told(),
                !set.files.trim().is_empty() || !set.stems.trim().is_empty(),
            ),
            tool(
                "Files",
                "Tags",
                match (set.tags, filled) {
                    (false, _) => "Off".to_string(),
                    (_, 0) => "Nothing filled in".into(),
                    (_, n) => format!("{n} filled in"),
                },
                set.tags && filled > 0,
            ),
            self.folder_tool("Files", "Export folder", Some(Sort::Songs)),
            self.folder_tool("Files", "Stems folder", Some(Sort::Stems)),
        ]
    }
    /// The texts for names, for a control.
    pub(in crate::studio) fn names_told(&self) -> &str {
        let set = &self.shelf.settings.export;
        match (set.files.trim(), set.stems.trim()) {
            ("", "") => "Usual",
            ("", stems) => stems,
            (files, _) => files,
        }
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
                let now = self.mastering.settings.which;
                let which = choices::turn(&Which::ALL, &now, d, |w| w.name())?;
                self.mastering.settings.which = which;
                let name = which.name();
                // It can still be made possible, so it stays chosen.
                self.status = match self.export_spans() {
                    Err(e) => format!("{name}   •   {e:#}"),
                    Ok(all) if which.several() => {
                        let files = if all.len() == 1 { "file" } else { "files" };
                        format!("{name}   •   {} {files} from one export", all.len())
                    }
                    Ok(all) => {
                        let (from, to) = (clock(all[0].from), clock(all[0].to));
                        format!("{name}   •   {from} to {to}")
                    }
                };
                Ok(())
            }
            1 => self.names_ask(),
            2 => self.tags_ask(),
            3 => self.folder_press(Some(Sort::Songs), d),
            4 => self.folder_press(Some(Sort::Stems), d),
            _ => anyhow::bail!("Unknown mastering control"),
        }
    }
    pub fn export_which(&mut self) -> Result<()> {
        self.export_tool(0, 1)
    }

    // --------------------------------------------------------- the names

    pub fn names_ask(&mut self) -> Result<()> {
        let set = self.shelf.settings.export.clone();
        let ready = ready_of(&set.files);
        let names = READY.map(|r| r.0.to_string()).to_vec();
        let hint = "Project, track and take, or project, take and part";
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
        .told(vec![FIELDS.into()]);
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
            self.export_named(&spans, f.said(1))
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
        f.shows.extend(listed("Bounces", self.bounce_named(f.said(1)), 1));
        f.shows.extend(listed("MIDI files", self.midi_named(f.said(1)), 1));
    }
    /// The selected track, as a bounce of it would be called.
    fn bounce_named(&self, text: &str) -> Result<Vec<Planned>> {
        let dir = self.folder_for(Sort::Bounces)?;
        let spec = self.mastering_spec();
        let t = self.now.session.tracks.get(self.now.track);
        let track = t.map_or("Track", |t| &t.lane.name);
        let name = self.bounce_name(read(text)?, track);
        let mended = match &name {
            Name::Export(scheme, facts) => scheme.mends(facts, &spec),
            Name::Title(_) => false,
        };
        let file = saving::short(&name.path(&dir, &spec)?);
        Ok(vec![Planned { file, clash: None, mended }])
    }
    /// The whole song as a MIDI file.
    fn midi_named(&self, text: &str) -> Result<Vec<Planned>> {
        let scheme = read(text)?.map_or_else(|| Scheme::read(filing::USUAL), Ok)?;
        let dir = self.folder_for(Sort::Midi)?;
        let facts = [self.plain_facts("")];
        Ok(plan(&scheme, &facts, &self.mastering_spec(), "mid", &dir))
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
            "" => "Files have their usual names".into(),
            text => format!("Files are called {text}"),
        };
        self.keep_settings();
        Ok(true)
    }

    // ---------------------------------------------------------- the tags

    pub fn tags_ask(&mut self) -> Result<()> {
        let (i, set) = (&self.now.session.info, &self.shelf.settings.export);
        let text = |label: &str, text: &str, hint, most| {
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
            Item::switch("Key", set.key, "Where the project has one"),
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
            Err(e) => vec![(format!("{e:#}"), true)],
            Ok(_) if !on.0 => vec![("Files get no tags".into(), false)],
            Ok(spans) => {
                let t = self.export_told(&s, &spans[0], on);
                if t.is_empty() {
                    let why = "Fill in one of these, and every file gets them";
                    vec![(why.into(), false)]
                } else {
                    let first = if spans.len() > 1 { "First file: " } else { "" };
                    let comment = match t.comment.is_empty() {
                        true => "No comment. It comes from the project page".into(),
                        false => {
                            format!("Comment of the project: {}", comment::brief(&t.comment))
                        }
                    };
                    let tempo = match (on.1, t.tempo > 0.) {
                        (false, _) => "No tempo".into(),
                        (_, true) => format!("{} BPM", (t.tempo * 100.).round() / 100.),
                        _ => "The tempo changes, so it is left out".into(),
                    };
                    let key = match (on.2, t.key.is_empty()) {
                        _ if !takes(format).contains(&Tag::Key) => {
                            format!("{} has no place for a key", format.name())
                        }
                        (false, _) => "No key".into(),
                        (_, false) => format!("Key {}", t.key),
                        _ => "No single key is set".into(),
                    };
                    vec![
                        (format!("{first}{}", t.title), false),
                        (comment, false),
                        (format!("{tempo}   •   {key}"), false),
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
        Some(p) => anyhow::bail!(
            "Several stems would be called {}. Put {{number}} or {{track}} into their names",
            p.file
        ),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
