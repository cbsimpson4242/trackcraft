// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving presets, describing them, and the user's collections. All of it is
//! done in one small form. Files are written by a thread.
use super::*;
use crate::audio::{automation::Owner, instruments, modulation, sound};
use crate::studio::newtracks::Source;
use session::piece::Keep;
use session::preset::{
    content::{ClipSound, Content, Pattern, TrackSound},
    rack::Which,
    whole::Whole,
    Site,
};

/// One line of the form.
pub struct Field {
    pub name: &'static str,
    pub text: String,
    /// Shown while there is no text.
    pub hint: String,
    /// Values that the arrow keys go through. Any other may be typed.
    pub choices: Vec<String>,
    /// The same in English where they are words of the program, as files hold
    /// them.
    stored: Vec<String>,
    /// It was changed. Of several presets only such fields are changed.
    pub touched: bool,
    /// Typing takes the place of the text.
    fresh: bool,
    limit: usize,
}
impl Field {
    fn new(name: &'static str, text: String, limit: usize) -> Self {
        Self {
            name,
            fresh: !text.is_empty(),
            text,
            hint: String::new(),
            choices: vec![],
            stored: vec![],
            touched: false,
            limit,
        }
    }
    fn of(mut self, choices: Vec<String>) -> Self {
        self.choices = choices;
        self
    }
    /// Words of the program among them are shown in the chosen language.
    fn of_known(mut self, choices: Vec<String>) -> Self {
        self.choices = choices.iter().map(|c| known(c).words().into()).collect();
        self.stored = choices;
        self
    }
    fn meant(&self, text: String) -> String {
        let at = self.choices.iter().position(|c| *c == text);
        at.and_then(|i| self.stored.get(i).cloned()).unwrap_or(text)
    }
    fn hint(mut self, hint: &str) -> Self {
        self.hint = hint.into();
        self
    }
}
enum Job {
    /// The track or folder, if it is to keep what is on its timeline.
    Save(Box<Content>, Option<Source>),
    /// These results get another description.
    Describe(Vec<Arc<Item>>),
    /// These go into a collection, or out of it.
    Collect(Vec<String>),
    /// This collection gets another name.
    Rename(String),
    /// What is searched for now becomes a collection.
    Search,
}
pub struct Form {
    pub title: String,
    pub note: String,
    /// What the button does.
    pub action: &'static str,
    pub fields: Vec<Field>,
    pub at: usize,
    job: Job,
    /// The name of a preset that will be replaced.
    sure: Option<PathBuf>,
}
impl Form {
    fn new(title: String, action: &'static str, job: Job, fields: Vec<Field>) -> Self {
        Self {
            title,
            note: String::new(),
            action,
            fields,
            at: 0,
            job,
            sure: None,
        }
    }
    pub fn field(&self, name: &str) -> &str {
        let f = self.fields.iter().find(|f| f.name == name);
        f.map_or("", |f| f.text.trim())
    }
    /// What the fields say. Of several presets the words are added to those
    /// that each has.
    fn fill(&self, about: &mut About, many: bool) {
        for f in self.fields.iter().filter(|f| f.touched || !many) {
            let text = f.text.trim().to_string();
            match f.name {
                NAME => about.name = text,
                CATEGORY if text == *known(&about.category).words() => {}
                CATEGORY => about.category = f.meant(text),
                CREATOR => about.creator = text,
                COMMENT if text == *known(&about.comment).words() => {}
                COMMENT => about.comment = text,
                KEY => about.key = text,
                RATING => about.rating = text.parse().unwrap_or(0),
                TEMPO => about.tempo = text.replace(',', ".").parse().unwrap_or(0.),
                TAGS => {
                    let words = text.split(',').map(str::trim).filter(|t| !t.is_empty());
                    if !many {
                        about.tags = words.map(|w| lang::tagged(w).into()).collect();
                        continue;
                    }
                    for w in words {
                        match w.strip_prefix('-') {
                            Some(w) => {
                                let w = lang::tagged(w.trim());
                                about.tags.retain(|t| !t.eq_ignore_ascii_case(w));
                            }
                            None => about.tags.push(lang::tagged(w).into()),
                        }
                    }
                }
                _ => {}
            }
        }
        about.tidy();
    }
}
const NAME: &str = "Name";
const CATEGORY: &str = "Category";
const TAGS: &str = "Tags";
const CREATOR: &str = "Creator";
const COMMENT: &str = "Comment";
const RATING: &str = "Rating";
const KEY: &str = crate::lang::twice::TONALITY;
const TEMPO: &str = "Tempo";
const COLLECTION: &str = "Collection";
/// What a preset of a track keeps besides its devices and its routing.
const CLIPS: &str = "Clips";
const CURVES: &str = "Automation";
const CHILDREN: &str = "Tracks in it";
fn switch(name: &'static str, on: bool) -> Field {
    let answers = ["No", "Yes"];
    let all = answers.iter().map(|x| x.to_string()).collect();
    Field::new(name, crate::lang::say(answers[usize::from(on)]).into(), 3).of(all)
}

/// What a thread has written.
struct Written {
    files: Vec<PathBuf>,
    /// Files that have another name now, by identity.
    renamed: Vec<(String, String)>,
    say: String,
    defaults: bool,
}
type Defaults = HashMap<String, Arc<Content>>;
#[derive(Default)]
pub struct Keeping {
    work: Vec<JoinHandle<Result<Written>>>,
    /// Settings that new devices begin with, by kind and device.
    defaults: Arc<Defaults>,
    reading: Option<JoinHandle<Defaults>>,
}
impl Keeping {
    /// Defaults are still on their way from the disk.
    #[cfg(test)]
    pub(super) fn reads(&self) -> bool {
        self.reading.is_some()
    }
    pub(in crate::studio) fn active(&self) -> bool {
        !self.work.is_empty()
    }
}
const DEFAULTS: &str = "Defaults";
/// The name of the file with the default settings of a device.
fn default_name(kind: Kind, device: &str) -> String {
    lib::plain(&told!("{kind} - {device}", kind = kind.name(), device = known(device)))
}
fn read_defaults(dir: &Path) -> Defaults {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let files = list.map(|e| e.path()).filter(|p| {
        let ours = p.extension().is_some_and(|e| e == preset::SUFFIX);
        ours && p.metadata().is_ok_and(|m| m.len() < 64 << 20)
    });
    let one = |p: PathBuf| {
        let (content, _) = Preset::read(&p).ok()?.content().ok()?;
        Some((lib::stem(&p), Arc::new(content)))
    };
    files.take(1000).filter_map(one).collect()
}

/// A path for a preset in the user's folder.
pub(in crate::studio) fn path_for(folder: &Path, kind: Kind, name: &str) -> PathBuf {
    let dir = folder.join(kind.folder());
    dir.join(format!("{}.{}", lib::plain(name), preset::SUFFIX))
}
/// Write a preset, and keep what an older one of its name has that this
/// version does not know.
pub(in crate::studio) fn write(
    path: &Path,
    about: About,
    content: &Content,
    replace: bool,
) -> Result<()> {
    let mut new = Preset::new(about, content)?;
    if let (true, Ok(old)) = (replace, Preset::read(path)) {
        new.succeed(&old);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    new.write(path, replace)
}

impl Studio {
    pub(in crate::studio) fn no_library(&self) -> Option<&'static str> {
        let none = self.library_folder().is_none();
        none.then_some("Choose a library folder in the settings first")
    }
    pub(in crate::studio) fn no_chain(&self) -> Option<&'static str> {
        let Some(site) = self.site_here() else {
            return Some(commands::NO_TRACKS);
        };
        let rack = self.now.session.rack(site, Which::All);
        let none = rack.is_ok_and(|r| r.count() == 0);
        none.then_some("There are no devices here yet")
    }
    pub(in crate::studio) fn no_clip(&self) -> Option<&'static str> {
        self.clip_kept().is_err().then_some("Select a clip first")
    }
    pub(in crate::studio) fn no_pattern(&self) -> Option<&'static str> {
        let clip = self.clip_kept().ok();
        let of = |c| Pattern::of(&self.now.session, self.now.track, &c).ok();
        let none = clip.and_then(of).is_none();
        none.then_some("Select a clip with drum notes first")
    }
    pub(in crate::studio) fn no_default(&self, there: bool) -> Option<&'static str> {
        let here = self.device_here().and_then(|h| self.default_here(h).ok());
        match here {
            None => Some("Open the page of a device of the program first"),
            Some((_, stem, _)) if there && !self.browser.keep.defaults.contains_key(&stem) => {
                Some("This device has no default of yours")
            }
            _ => None,
        }
    }
    fn about_new(&self, name: String, kind: Kind) -> About {
        let mut a = About::named(&name);
        a.creator = self.prefs.set.browser.creator.clone();
        a.date = lib::day(lib::now());
        if matches!(kind, Kind::Clip | Kind::Pattern) {
            a.tempo = self.now.session.bpm_at(self.cursor).f32();
        }
        a
    }

    // --------------------------------------------------------------- saving

    /// Open the form for a new preset.
    fn save_form(&mut self, content: Content, name: String) -> Result<()> {
        self.save_form_of(content, name, None)
    }
    fn save_form_of(
        &mut self,
        mut content: Content,
        name: String,
        source: Option<Source>,
    ) -> Result<()> {
        if let Some(why) = self.no_library() {
            bail!(why);
        }
        self.browser_start();
        self.ports_name(&mut content);
        let kind = content.kind();
        let about = self.about_new(name, kind);
        let mut form = Form::new(
            told!("Save as preset   •   {kind}", kind = kind.name()),
            "Save",
            Job::Save(Box::new(content), source),
            self.about_fields(What::Preset(kind), &about),
        );
        form.note = say("It goes to your library, with everything it needs inside").into();
        if let Some(source) = source {
            form.fields.push(switch(CLIPS, false));
            form.fields.push(switch(CURVES, false));
            if matches!(source, Source::Folder(_)) {
                form.fields.push(switch(CHILDREN, true));
            }
        }
        self.form_open(form);
        Ok(())
    }
    fn about_fields(&self, what: What, a: &About) -> Vec<Field> {
        let given = |pick: fn(&Item) -> &str| {
            let all = self.browser.catalogue();
            let mine = all.items.iter().filter(|i| i.what == what);
            let mut names: Vec<String> = mine.map(|i| pick(i).to_string()).collect();
            names.sort_unstable();
            names.dedup();
            names.retain(|n| !n.is_empty());
            names
        };
        let mut categories: Vec<String> = what.categories().iter().map(|c| (*c).into()).collect();
        for c in given(|i| &i.about.category) {
            if !categories.contains(&c) {
                categories.push(c);
            }
        }
        let stars = (0..=5).map(|n| n.to_string()).collect();
        let tempo = match a.tempo > 0. {
            true => told!("{what}", what = (a.tempo * 100.).round() / 100.),
            false => String::new(),
        };
        let keys = [
            "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        let keys = keys.iter().map(|k| k.to_string());
        let minor = keys.clone().map(|k| k + "m");
        vec![
            Field::new(NAME, a.name.clone(), preset::MAX_NAME).hint("A name of its own"),
            Field::new(CATEGORY, known(&a.category).words().into(), preset::MAX_NAME)
                .of_known(categories)
                .hint("Left and Right choose, or type one"),
            Field::new(TAGS, lang::tags(&a.tags), 400).hint("Words with commas between them"),
            Field::new(CREATOR, a.creator.clone(), preset::MAX_NAME)
                .of(given(|i| &i.about.creator)),
            Field::new(COMMENT, known(&a.comment).words().into(), preset::MAX_COMMENT),
            Field::new(RATING, a.rating.to_string(), 1).of(stars),
            Field::new(KEY, a.key.clone(), preset::MAX_NAME).of(keys.chain(minor).collect()),
            Field::new(TEMPO, tempo, 8).hint("Beats a minute"),
        ]
    }
    /// The settings that plug-ins have now belong in the preset.
    fn settle_save(&mut self) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        self.release()?;
        self.trial_end();
        self.hosted_flush();
        Ok(())
    }
    pub(in crate::studio) fn device_save(&mut self, pad: bool) -> Result<()> {
        self.settle_save()?;
        let here = match pad {
            true => self
                .pad_here()
                .context("Open the pads of a drum machine first")?,
            false => self
                .device_here()
                .context("Open the page of a device first")?,
        };
        let (content, name) = self.device_content(here)?;
        self.save_form(content, name)
    }
    pub(in crate::studio) fn device_content(
        &self,
        (site, which): (Site, Which),
    ) -> Result<(Content, String)> {
        let rack = self.now.session.rack(site, which)?;
        ensure!(
            rack.count() > 0 || !rack.modulation.list.is_empty(),
            "Choose a device first"
        );
        let kind = session::preset::content::kind_of(&rack, which);
        let names = rack.names();
        let named = match &rack.voice {
            Some(session::preset::rack::Voice::Collected(p, _)) => p.name.clone(),
            _ if which == Which::All => self.site_name(site),
            // The name that the user gave a container.
            _ => match (which, &rack.rig) {
                (Which::Voice | Which::Rig, Some((rig, _))) => rig.name.clone(),
                (Which::Notes(_), _) => rack.notes.0[0].name.clone(),
                _ => String::new(),
            },
        };
        let name = match (named.is_empty(), names.first()) {
            (true, Some(name)) => name.clone(),
            (true, None) => self.site_name(site),
            (false, _) => named,
        };
        Ok((Content::Rack(kind, Box::new(rack)), name))
    }
    pub(in crate::studio) fn chain_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let site = self.site_here().context(commands::NO_TRACKS)?;
        let rack = self.now.session.rack(site, Which::All)?;
        ensure!(rack.count() > 0, "There are no devices here yet");
        let name = self.site_name(site);
        self.save_form(Content::Rack(Kind::Chain, Box::new(rack)), name)
    }
    pub(in crate::studio) fn track_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let s = &self.now.session;
        if let Some(f) = self.arrange.folder.and_then(|id| s.folder(id)) {
            let source = Source::Folder(f.id);
            let (name, whole) = (f.name.clone(), Whole::of(s, &[], &[f.id], Keep::NOTHING)?);
            return self.save_form_of(Content::Whole(Box::new(whole)), name, Some(source));
        }
        let sound = TrackSound::of(s, self.now.track)?;
        let name = sound.lane.name.clone();
        let source = Source::Track(self.now.track);
        self.save_form_of(Content::Track(Box::new(sound)), name, Some(source))
    }
    /// What the form of a track or folder says that the preset keeps. A track
    /// without anything on its timeline is a preset that earlier builds know.
    fn whole_kept(&self, form: &Form, source: Source) -> Result<Option<Content>> {
        let on = |name: &str| {
            let said = form.field(name).to_lowercase();
            said.starts_with('y')
        };
        let keep = Keep {
            clips: on(CLIPS),
            audio: on(CLIPS),
            automation: on(CURVES),
        };
        let s = &self.now.session;
        let mut whole = match source {
            Source::Track(_) if keep == Keep::NOTHING => return Ok(None),
            Source::Track(i) => Whole::of(s, &[i], &[], keep)?,
            Source::Folder(id) => Whole::of(s, &[], &[id], keep)?,
            Source::Bus(_) => bail!("Save the chain of a bus instead"),
        };
        if matches!(source, Source::Folder(_)) && !on(CHILDREN) {
            whole.alone()?;
        }
        let mut content = Content::Whole(Box::new(whole));
        self.ports_name(&mut content);
        Ok(Some(content))
    }
    /// The chosen slot of the launcher, or the chosen clip.
    fn clip_kept(&self) -> Result<session::Clip> {
        let t = self.now.session.tracks.get(self.now.track);
        let t = t.context(commands::NO_TRACKS)?;
        let slot = self.grid_ready() && !self.live.head;
        let clip = match slot {
            true => t.lane.slot(self.live.slot).cloned(),
            false => t.lane.clips.get(self.now.clip).cloned(),
        };
        clip.filter(|c| !c.is_blank())
            .context("Select a clip first")
    }
    pub(in crate::studio) fn clip_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let clip = self.clip_kept()?;
        let sound = ClipSound::of(&self.now.session, self.now.track, &clip)?;
        let name = match sound.name() {
            "" => self.owner_name(Owner::Track(self.now.track)),
            name => name.into(),
        };
        self.save_form(Content::Clip(Box::new(sound)), name)
    }
    pub(in crate::studio) fn pattern_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let clip = self.clip_kept()?;
        let p = Pattern::of(&self.now.session, self.now.track, &clip)?;
        let name = match clip.cue().name.as_str() {
            "" => told!("{owner_name} pattern", owner_name = self.owner_name(Owner::Track(self.now.track))),
            name => name.into(),
        };
        self.save_form(Content::Pattern(p), name)
    }
    pub(in crate::studio) fn curve_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let drawn = self.curve_drawn()?;
        self.save_form(Content::Curve(drawn), say("Automation curve").into())
    }

    /// A curve of a modulator, a module or a device.
    pub(in crate::studio) fn shape_save(&mut self, content: Content) -> Result<()> {
        self.settle_save()?;
        self.save_form(content, say("Drawn curve").into())
    }

    /// A wavetable, under the name that it has.
    pub(in crate::studio) fn table_save(&mut self, content: Content, name: String) -> Result<()> {
        self.settle_save()?;
        self.save_form(content, name)
    }

    // ------------------------------------------------------------- defaults

    /// What a default would hold, the name of its file and of the device.
    fn default_here(&self, here: (Site, Which)) -> Result<(Content, String, String)> {
        let (content, _) = self.device_content(here)?;
        let kind = content.kind();
        ensure!(
            matches!(
                kind,
                Kind::Device | Kind::Instrument | Kind::Kit | Kind::Notes | Kind::Modulator
            ),
            "Only devices of the program can have defaults"
        );
        ensure!(
            content.rack().is_none_or(|r| r.rig.is_none()),
            "Containers of instruments always begin empty. Save this one as a preset"
        );
        let old = |r: &session::preset::rack::Rack| {
            !r.chain.is_empty()
                || matches!(r.voice, Some(session::preset::rack::Voice::Classic(..)))
        };
        ensure!(
            !content.rack().is_some_and(old),
            "This device always begins with the settings of the factory"
        );
        let names = content.rack().map_or(vec![], |r| r.names());
        let device = names.first().context("Choose a device first")?.clone();
        Ok((content, default_name(kind, &device), device))
    }
    /// New devices of this sort begin with the settings of the one in focus.
    pub(in crate::studio) fn default_save(&mut self) -> Result<()> {
        self.settle_save()?;
        let folder = self.library_folder();
        let folder = folder.context("Choose a library folder in the settings first")?;
        let here = self
            .device_here()
            .context("Open the page of a device first")?;
        let (mut content, stem, device) = self.default_here(here)?;
        if let Some(rack) = content.rack_mut() {
            // Of a container only its own settings count, not what is in it.
            for m in &mut rack.sound.modules {
                m.chains = sound::Module::new(m.kind).chains;
            }
            for d in &mut rack.notes.0 {
                d.chains = session::notefx::Device::new(d.kind).chains;
            }
            // What moves it, or what it moves, is chosen anew each time.
            match rack.notes.is_empty() && rack.count() == 0 {
                true => rack.modulation.list.iter_mut().for_each(|m| {
                    m.routes.clear();
                    (m.inputs, m.more) = Default::default();
                }),
                false => rack.modulation = Default::default(),
            }
        }
        self.ports_name(&mut content);
        let path = folder
            .join(DEFAULTS)
            .join(format!("{stem}.{}", preset::SUFFIX));
        let mut about = self.about_new(told!("{device} default", device), content.kind());
        about.tags = vec!["Default".into()];
        // It counts at once, not when it is written. All are read again then,
        // and what is being read now does not know this one.
        self.browser.keep.reading = None;
        let defaults = Arc::make_mut(&mut self.browser.keep.defaults);
        defaults.insert(stem, Arc::new(content.clone()));
        self.status = said!("New {device} devices begin like this one", device);
        self.browser.keep.work.push(std::thread::spawn(move || {
            write(&path, about, &content, true)?;
            Ok(Written {
                files: vec![path],
                renamed: vec![],
                say: String::new(),
                defaults: true,
            })
        }));
        Ok(())
    }
    /// The settings of the factory count again.
    pub(in crate::studio) fn default_forget(&mut self) -> Result<()> {
        let here = self
            .device_here()
            .context("Open the page of a device first")?;
        let (_, stem, device) = self.default_here(here)?;
        ensure!(
            !self.browser.keep.active(),
            "The library is being written. Try again in a moment"
        );
        let known = Arc::make_mut(&mut self.browser.keep.defaults).remove(&stem);
        ensure!(known.is_some(), "{device} has no default of yours", device);
        let folder = self.library_folder().context("No library folder")?;
        let path = folder
            .join(DEFAULTS)
            .join(format!("{stem}.{}", preset::SUFFIX));
        std::fs::remove_file(&path)?;
        self.library_look(vec![path]);
        self.defaults_read();
        self.status = said!("New {device} devices begin with the settings of the factory", device);
        Ok(())
    }
    pub(in crate::studio) fn defaults_read(&mut self) {
        if let Some(folder) = self.library_folder() {
            let dir = folder.join(DEFAULTS);
            let read = std::thread::spawn(move || read_defaults(&dir));
            self.browser.keep.reading = Some(read);
        }
    }
    fn default_of(&self, kind: Kind, device: &str) -> Option<&session::preset::rack::Rack> {
        self.browser
            .keep
            .defaults
            .get(&default_name(kind, device))?
            .rack()
    }
    /// Devices that were just added begin with the settings that the user wants
    /// them to have.
    pub(in crate::studio) fn fresh_modules(&self, p: &mut sound::Patch) {
        if self.browser.keep.defaults.is_empty() {
            return;
        }
        let old = self.sound_patch().cloned().unwrap_or_default();
        for i in 0..p.len() {
            let Some(m) = p.module_mut(i) else { continue };
            let (id, on, kind) = (m.id, m.on, m.kind);
            let there = old.index_of(id).and_then(|i| old.module(i));
            let plain = sound::Module {
                id,
                on,
                ..sound::Module::new(kind)
            };
            if there.is_some_and(|x| x.kind == kind) || *m != plain {
                continue;
            }
            if let Some(own) = self.fresh_module(kind) {
                *m = sound::Module { id, on, ..own };
            }
        }
    }
    pub(in crate::studio) fn fresh_module(&self, kind: sound::Kind) -> Option<sound::Module> {
        let own = self.default_of(Kind::Device, kind.name())?;
        let own = Content::Rack(Kind::Device, Box::new(own.clone()));
        let own = self.ports_find(own);
        let own = own.rack()?.sound.modules.first()?;
        let empty = own.chains.iter().flatten().all(|m| m.chains == [vec![]]);
        (own.kind == kind && empty).then(|| own.clone())
    }
    /// The user's default in place of a device as the factory has it, and the
    /// ports of this machine that have the names in it.
    pub(in crate::studio) fn fresh_content(&self, item: &Item, content: Content) -> Content {
        let plain = matches!(&item.origin, Origin::Factory(thing) if thing.plain());
        let name = content.rack().and_then(|r| r.names().first().cloned());
        let own = name
            .filter(|_| plain)
            .and_then(|n| self.default_of(content.kind(), &n));
        self.ports_find(match own {
            Some(rack) => Content::Rack(content.kind(), Box::new(rack.clone())),
            None => content,
        })
    }
    pub(in crate::studio) fn fresh_voice(
        &self,
        kind: instruments::Kind,
    ) -> Option<(instruments::Patch, session::bank::Bank)> {
        let of = match kind {
            instruments::Kind::Drums => Kind::Kit,
            _ => Kind::Instrument,
        };
        match &self.default_of(of, kind.name())?.voice {
            Some(session::preset::rack::Voice::Collected(p, bank)) if p.kind == kind => {
                Some((*p.clone(), bank.clone()))
            }
            _ => None,
        }
    }
    pub(in crate::studio) fn fresh_notes(
        &self,
        kind: session::notefx::Kind,
    ) -> Option<session::notefx::Device> {
        let chain = &self.default_of(Kind::Notes, kind.name())?.notes;
        chain.0.first().filter(|d| d.kind == kind).cloned()
    }
    /// Its own settings only: what it moves is chosen anew each time.
    pub(in crate::studio) fn fresh_modulator(
        &self,
        kind: modulation::Kind,
    ) -> Option<modulation::Modulator> {
        let all = &self.default_of(Kind::Modulator, kind.name())?.modulation;
        let plain = modulation::Modulator::new(kind, modulation::Home::Track);
        let same =
            |m: &&modulation::Modulator| m.kind == kind && m.params.len() == plain.params.len();
        all.list.first().filter(same).cloned()
    }

    // ----------------------------------------------------------- describing

    pub(in crate::studio) fn describe_open(&mut self) -> Result<()> {
        let all = self.browser.subjects();
        let first = all.first().context("Choose a result first")?.clone();
        let many = all.len() > 1;
        let mut fields = self.about_fields(first.what, &first.about);
        if many {
            fields.remove(0);
            for f in &mut fields {
                f.text.clear();
                f.fresh = false;
                f.hint = say("As each of them has it").into();
            }
            fields[1].hint = say("Added to each. A minus takes a tag away, as in -old").into();
        } else if !first.describes_itself() {
            // The name of a file is its name.
            fields.remove(0);
        }
        let title = match many {
            true => told!("Describe {all} results", all = all.len()),
            false => told!("Describe {name}", name = first.called()),
        };
        let mut form = Form::new(title, "Change", Job::Describe(all), fields);
        form.note = match many {
            true => say("Only the fields that you change are changed").into(),
            false if first.describes_itself() => say("The description is written into the file").into(),
            false => say("The file stays as it is. Your library remembers this").into(),
        };
        self.form_open(form);
        Ok(())
    }
    fn describe_done(&mut self, form: &Form, items: &[Arc<Item>]) -> Result<()> {
        let many = items.len() > 1;
        let own = self.library_folder();
        let mut files: Vec<(PathBuf, About, String)> = vec![];
        let mut noted = 0;
        for i in items {
            let mut about = i.about.clone();
            form.fill(&mut about, many);
            ensure!(!about.name.is_empty(), "Type a name first");
            match i.path().filter(|_| i.describes_itself()) {
                Some(path) => files.push((path.to_owned(), about, i.id.clone())),
                None => {
                    let old = i.about.clone();
                    self.browser.note(|book| {
                        book.mark(&i.id).about.learn(&old, &about);
                        book.tidy(&i.id);
                    });
                    noted += 1;
                }
            }
        }
        self.browser.marked.clear();
        self.status = said!("{what} described", what = arrange::count(items.len(), "result"));
        if files.is_empty() {
            return Ok(());
        }
        let say = counted!(files.len() + noted, "{n} result described", "{n} results described");
        self.browser.keep.work.push(std::thread::spawn(move || {
            let mut out = Written {
                files: vec![],
                renamed: vec![],
                say,
                defaults: false,
            };
            for (path, about, id) in files {
                let name = about.name.clone();
                let own = own.as_deref();
                preset::describe(&path, |a| {
                    let (date, other) = (a.date.clone(), std::mem::take(&mut a.other));
                    *a = about;
                    (a.date, a.other) = (date, other);
                })
                .with_context(|| told!("{name} was not changed", name))?;
                out.files.push(path.clone());
                // In the user's folder a file is called like its preset.
                let file = lib::plain(&name);
                let mine = own.is_some_and(|o| path.starts_with(o));
                if mine && file != lib::stem(&path) {
                    let to = path.with_file_name(format!("{file}.{}", preset::SUFFIX));
                    // Never over another one.
                    if std::fs::hard_link(&path, &to).is_ok() {
                        std::fs::remove_file(&path)?;
                        out.renamed
                            .push((id, session::library::scan::id_of(own, &to)));
                        out.files.push(to);
                    }
                }
            }
            Ok(out)
        }));
        Ok(())
    }

    // ---------------------------------------------------------- collections

    fn sets(&self, smart: bool) -> Vec<String> {
        let all = self.browser.book.collections.iter();
        let mine = all.filter(|c| smart || !c.smart());
        mine.map(|c| c.name.clone()).collect()
    }
    pub(in crate::studio) fn collect_open(&mut self) -> Result<()> {
        let all = self.browser.subjects();
        ensure!(!all.is_empty(), "Choose a result first");
        let what = match &all[..] {
            [one] => one.about.name.clone(),
            all => arrange::count(all.len(), "result"),
        };
        let ids = all.iter().map(|i| i.id.clone()).collect();
        let sets = self.sets(false);
        let field = Field::new(COLLECTION, sets.first().cloned().unwrap_or_default(), 80)
            .of(sets)
            .hint("Type a name for a new one");
        let mut form = Form::new(
            told!("Collection for {what}", what),
            "Add",
            Job::Collect(ids),
            vec![field],
        );
        form.note = say("What is in it already is taken out of it").into();
        self.form_open(form);
        Ok(())
    }
    pub(in crate::studio) fn search_save(&mut self) -> Result<()> {
        ensure!(
            !self.browser.filter.is_empty(),
            "Type a search or choose filters first"
        );
        let text = self.browser.filter.text.trim().to_string();
        let mut form = Form::new(
            say("Save this search as a collection").into(),
            "Save",
            Job::Search,
            vec![Field::new(NAME, text, 80).hint("A name for it")],
        );
        form.note = say("It always holds whatever the search finds").into();
        self.form_open(form);
        Ok(())
    }
    fn collection_here(&self) -> Result<Collection> {
        let at = self.browser.values[0].0;
        let name = self.browser.column(0).get(at).map(|v| v.0.clone());
        let name = name.filter(|n| n != FAVOURITES && n != RECENT);
        let found = name.and_then(|n| self.browser.book.collection(&n).cloned());
        found.context("Choose one of your collections first")
    }
    pub(in crate::studio) fn collection_rename(&mut self) -> Result<()> {
        let name = self.collection_here()?.name;
        let field = Field::new(NAME, name.clone(), 80);
        let title = told!("New name for {name}", name);
        self.form_open(Form::new(title, "Rename", Job::Rename(name), vec![field]));
        Ok(())
    }
    pub(in crate::studio) fn collection_delete(&mut self) -> Result<()> {
        let name = self.collection_here()?.name;
        let key = format!("collection:{name}");
        if self.browser.sure.take().as_ref() != Some(&key) {
            self.browser.sure = Some(key);
            self.status =
                said!("Delete the collection {name}? The same again does it. Its results stay", name);
            return Ok(());
        }
        self.browser
            .note(|b| b.collections.retain(|c| c.name != name));
        self.browser.filter.collection.retain(|c| *c != name);
        self.browser_again();
        self.status = said!("Collection {name} deleted", name);
        Ok(())
    }
    fn collect_done(&mut self, name: &str, ids: &[String]) -> Result<()> {
        let name = name.trim().to_string();
        let there = self.browser.book.collection(&name).cloned();
        ensure!(
            there.as_ref().is_none_or(|c| !c.smart()),
            "{name} is a saved search. Choose another collection",
            name);
        let all = there
            .as_ref()
            .is_some_and(|c| ids.iter().all(|id| c.items.contains(id)));
        let done = self.browser.note(|book| {
            if there.is_none() {
                book.collect(&name, None)?;
            }
            for c in book.collections.iter_mut().filter(|c| c.name == name) {
                for id in ids {
                    match all {
                        true => c.items.remove(id),
                        false => c.items.insert(id.clone()),
                    };
                }
            }
            Ok::<_, anyhow::Error>(())
        });
        done?;
        self.browser.marked.clear();
        self.browser_again();
        let what = arrange::count(ids.len(), "result");
        self.status = match all {
            true => said!("{what} taken out of {name}", what, name),
            false => said!("{what} added to {name}", what, name),
        };
        Ok(())
    }

    // ------------------------------------------------------------- the form

    fn form_open(&mut self, form: Form) {
        self.hear_stop();
        self.browser.sure = None;
        self.browser.carry = None;
        self.browser.form = Some(form);
        self.status = say("Enter confirms, Esc cancels, Tab goes to the next field").into();
    }
    pub(in crate::studio) fn form_type(&mut self, text: &str) {
        let Some(form) = &mut self.browser.form else {
            return;
        };
        let at = form.at;
        let Some(f) = form.fields.get_mut(at) else {
            return;
        };
        if std::mem::take(&mut f.fresh) {
            f.text.clear();
        }
        append(&mut f.text, text, f.limit);
        f.touched = true;
        form.sure = None;
    }
    fn form_turn(&mut self, at: usize, d: i32) {
        let Some(f) = self
            .browser
            .form
            .as_mut()
            .and_then(|f| f.fields.get_mut(at))
        else {
            return;
        };
        if f.choices.is_empty() {
            return;
        }
        let n = f.choices.len() as i32;
        let now = f
            .choices
            .iter()
            .position(|c| c.eq_ignore_ascii_case(&f.text));
        let next = match now {
            Some(i) => (i as i32 + d).rem_euclid(n),
            None if d > 0 => 0,
            None => n - 1,
        };
        f.text = f.choices[next as usize].clone();
        (f.touched, f.fresh) = (true, true);
    }
    pub(in crate::studio) fn form_key(&mut self, k: Key) -> Result<()> {
        let Some(form) = &mut self.browser.form else {
            return Ok(());
        };
        let n = form.fields.len();
        let at = form.at;
        match k {
            Key::Move(d) | Key::Side(d) => {
                form.at = (at as i32 + d).rem_euclid(n as i32) as usize;
                if let Some(f) = form.fields.get_mut(form.at) {
                    f.fresh = !f.text.is_empty();
                }
            }
            Key::Edge(last) => form.at = if last { n - 1 } else { 0 },
            Key::Across(d) => self.form_turn(at, d),
            Key::Erase => {
                let f = &mut form.fields[at];
                f.fresh = false;
                f.touched |= f.text.pop().is_some();
                form.sure = None;
            }
            Key::Wipe => {
                let f = &mut form.fields[at];
                (f.fresh, f.touched) = (false, true);
                f.text.clear();
                form.sure = None;
            }
            Key::Close => {
                self.browser.form = None;
                self.status = say("Cancelled").into();
            }
            Key::Use(_) => return self.form_done(),
            _ => {}
        }
        Ok(())
    }
    pub(in crate::studio) fn form_press(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Input(k) => {
                if let Some(f) = self.browser.form.as_mut() {
                    f.at = (k as usize).min(f.fields.len().saturating_sub(1));
                }
            }
            Part::Turn(k, d) => {
                self.form_press(Part::Input(k))?;
                self.form_turn(k as usize, d);
            }
            Part::Do(k @ (Key::Use(_) | Key::Close)) => return self.form_key(k),
            _ => {}
        }
        Ok(())
    }
    /// A refused form stays open.
    fn form_done(&mut self) -> Result<()> {
        let Some(mut form) = self.browser.form.take() else {
            return Ok(());
        };
        let done = self.form_apply(&mut form);
        if !matches!(done, Ok(true)) {
            self.browser.form = Some(form);
        }
        done.map(|_| ())
    }
    /// False asks for another confirmation.
    fn form_apply(&mut self, form: &mut Form) -> Result<bool> {
        match &form.job {
            Job::Save(content, source) => {
                let mut about = self.about_new(String::new(), content.kind());
                form.fill(&mut about, false);
                ensure!(!about.name.is_empty(), "Type a name first");
                let folder = self
                    .library_folder()
                    .context("Choose a library folder first")?;
                let path = path_for(&folder, content.kind(), &about.name);
                let there = path.exists();
                if there && form.sure.as_ref() != Some(&path) {
                    form.note = told!(
                        "There is a preset called {name} already. Enter again replaces it",
                        name = about.name
                    );
                    self.status = form.note.clone().into();
                    form.sure = Some(path);
                    return Ok(false);
                }
                let content = match *source {
                    Some(source) => self.whole_kept(form, source)?.map(Box::new),
                    None => None,
                }
                .unwrap_or_else(|| content.clone());
                self.status = said!("Saving {name}", name = about.name);
                self.browser.keep.work.push(std::thread::spawn(move || {
                    let say = told!("{name} saved in your library", name = about.name);
                    write(&path, about, &content, there)?;
                    Ok(Written {
                        files: vec![path],
                        renamed: vec![],
                        say,
                        defaults: false,
                    })
                }));
            }
            Job::Describe(items) => {
                let items = items.clone();
                self.describe_done(form, &items)?;
            }
            Job::Collect(ids) => {
                let ids = ids.clone();
                self.collect_done(form.field(COLLECTION), &ids)?;
            }
            Job::Search => {
                let name = form.field(NAME).to_string();
                ensure!(
                    name != FAVOURITES && name != RECENT,
                    "There is a collection of this name"
                );
                let filter = Filter {
                    fits: vec![],
                    ..self.browser.filter.clone()
                };
                ensure!(
                    !filter.collection.contains(&name),
                    "A search cannot look into itself. Choose another name"
                );
                self.browser
                    .note(|book| book.collect(&name, Some(filter)))?;
                self.browser_again();
                self.status = said!("Search saved as {name}", name);
            }
            Job::Rename(old) => {
                let (old, name) = (old.clone(), form.field(NAME).to_string());
                ensure!(!name.is_empty(), "Type a name first");
                let taken = self.sets(true).contains(&name) || name == FAVOURITES || name == RECENT;
                ensure!(name == old || !taken, "There is a collection of this name");
                self.browser.note(|book| {
                    for c in &mut book.collections {
                        if c.name == old {
                            c.name = name.clone();
                        }
                        // Searches that look into it go on doing so.
                        let inside = c.search.iter_mut().flat_map(|f| &mut f.collection);
                        inside
                            .filter(|n| **n == old)
                            .for_each(|n| *n = name.clone());
                    }
                });
                let chosen = self.browser.filter.collection.iter_mut();
                chosen
                    .filter(|n| **n == old)
                    .for_each(|n| *n = name.clone());
                self.browser_again();
                self.status = said!("{old} is called {name} now", old, name);
            }
        }
        Ok(true)
    }
    pub(in crate::studio) fn keep_tick(&mut self) -> Result<()> {
        let keep = &mut self.browser.keep;
        if keep.reading.as_ref().is_some_and(|r| r.is_finished()) {
            if let Some(Ok(all)) = keep.reading.take().map(JoinHandle::join) {
                keep.defaults = Arc::new(all);
            }
        }
        let Some(k) = keep.work.iter().position(|w| w.is_finished()) else {
            return Ok(());
        };
        let done = keep.work.remove(k).join();
        let done = done.unwrap_or_else(|_| Err(anyhow!("The writer stopped")));
        if done.is_err() {
            self.defaults_read();
        }
        let done = done.context("The preset was not written")?;
        if !done.renamed.is_empty() {
            self.browser.note(|book| {
                for (old, new) in &done.renamed {
                    book.renamed(old, new);
                }
            });
            let here = self.browser.item().map(|i| i.id.clone());
            let moved = done.renamed.iter().find(|r| Some(&r.0) == here.as_ref());
            self.browser.stay = moved.map(|r| r.1.clone());
        }
        self.library_look(done.files);
        if !done.say.is_empty() {
            self.status = done.say.into();
        }
        if done.defaults {
            self.defaults_read();
        }
        Ok(())
    }
}
