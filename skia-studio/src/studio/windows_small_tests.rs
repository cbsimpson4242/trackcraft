// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that can be on show, in the smallest window that the program
//! promises to work in: no text is cut off, lies over another one or leaves
//! what it is written on.
//!
//! `PICTURES=/path/to/folder` keeps a picture of the first place of each fault.
use super::{sharp::{made as in_layout, Way, SHOWN}, *};
use crate::{
    lang::{self, say},
    paint::marks::{self, Mark},
    studio::{commands::tests::every_page, lists::Scope, shell_tests::names},
    theme::Theme,
    Viewport, LEAST,
};
use skia_safe::{PictureRecorder, Rect};
use std::collections::{BTreeMap, BTreeSet};

const _: () = assert!(PROFILES.len() == 7);
const SMALL: (u32, u32) = SIZES[1];
/// The least height of a control with a text of eleven points.
const TOOL: f32 = 13.5;
/// Whole pixels, and a scale between.
const SCALES: [f32; 2] = [1., 1.25];

/// What a window shows, in the order of drawing, in pixels.
pub fn marked(a: &mut Studio, id: u32, dense: f32) -> Vec<Mark> {
    let pixels = |n: u32| (n as f32 * dense).round() as u32;
    let all = (pixels(SMALL.0), pixels(SMALL.1));
    let least = a.window_least().unwrap_or(LEAST);
    let (v, ..) = Viewport::on(SMALL, all, 1., a.fixed_scale(), least, 0.);
    let mut book = PictureRecorder::new();
    let canvas = book.begin_recording(Rect::from_wh(all.0 as f32, all.1 as f32), false);
    canvas.scale((v.sx, v.sy));
    marks::watch();
    // Reading them takes longer than the rest.
    thread_local!(static FONTS: Fonts = fonts());
    FONTS.with(|f| a.window_paint(id, canvas, f, (v.sx, v.sy), (v.width, v.height)));
    marks::taken()
}
/// A text of the program itself, not a name that somebody gave.
fn own(text: &str) -> bool {
    use std::sync::OnceLock;
    static ALL: OnceLock<BTreeSet<String>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        fn read(dir: &Path, out: &mut BTreeSet<String>) {
            for f in std::fs::read_dir(dir).unwrap() {
                let f = f.unwrap().path();
                let name = f.file_name().unwrap().to_string_lossy().to_string();
                if f.is_dir() {
                    read(&f, out);
                } else if name.ends_with(".rs") && !name.contains("tests") && name != "words.rs" {
                    // `words.rs` lists what controller scripts say, in files of their own.
                    let text = std::fs::read_to_string(&f).unwrap();
                    out.extend(text.split('"').skip(1).map(String::from));
                }
            }
        }
        let mut all = BTreeSet::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        read(&root.join("src"), &mut all);
        read(&root.join("../desktop/src"), &mut all);
        all
    });
    all.contains(text) || lang::now().is_some() && lang::english(text).is_some()
}
/// Texts that nobody can translate, in a language that marks what it knows.
fn unsaid(all: &[Mark], given: &BTreeSet<String>) -> Vec<Fault> {
    let texts = all.iter().filter_map(|m| match m {
        Mark::Text { text, ink, from, .. } => Some((text, *from, *ink)),
        Mark::Short(text, _, from) => Some((text, *from, Rect::default())),
        _ => None,
    });
    let word = |t: &str| {
        let words = t.split(|c: char| !c.is_alphabetic()).filter(|w| w.chars().count() > 1);
        words.into_iter().any(|w| !lang::made::SAME.contains(&w))
    };
    // Every number with a fraction has the sign of the language.
    let point = |t: &str| {
        let t: Vec<char> = t.chars().collect();
        let digit = |i: usize| t.get(i).is_some_and(char::is_ascii_digit);
        let points = (1..t.len()).filter(|&i| t[i] == '.' && digit(i - 1) && digit(i + 1)).count();
        // One that stands in the wording itself is written by who translates it.
        let marked = |i: usize| t[..i].iter().rev().find(|c| !c.is_ascii_digit()) == Some(&lang::made::MARK);
        points == 1 && !t.contains(&'/') && !(0..t.len()).any(|i| t[i] == '.' && marked(i))
    };
    // A bar and a beat of it, on a ruler.
    let beat = |t: &str, from: marks::From| {
        let at = short(from);
        let ruler = at.starts_with("workspace/roll.rs") || at.starts_with("workspace/clip.rs");
        let (bar, beat) = t.split_once('.').unwrap_or_default();
        let bar = !bar.is_empty() && bar.chars().all(|c| c.is_ascii_digit());
        ruler && bar && beat.len() == 1 && beat != "0"
    };
    let somebodys = |t: &str| {
        let start = t.strip_suffix('…').map(str::trim_end);
        // Tracks have their number before the name, and samples behind it.
        let bare = t.trim_matches(|c: char| c.is_ascii_digit() || c == ' ');
        // So have the clips of a track.
        let numbered = t.rsplit_once(' ').is_some_and(|(name, n)| given.contains(name) && n.parse::<u32>().is_ok());
        given.contains(t) || given.contains(bare) || numbered || t.starts_with('/') || t.starts_with(&*std::env::temp_dir().to_string_lossy()) || start.is_some_and(|s| given.iter().any(|g| g.starts_with(s)))
    };
    let known = |t: &str| t.contains(lang::made::MARK) || somebodys(t);
    // The help has files of its own, and is English where a language has none.
    let help = |t: &str, from: marks::From| {
        let at = short(from);
        // The line below the list is made of the help's own words and of keys.
        let part = |p: &str| manual(p.trim_matches(|c: char| c == '…' || c == ' ' || c.is_ascii_digit()));
        if at.starts_with("workspace/help.rs") && t.split(", ").filter(|p| p.contains(' ')).any(part) {
            return true;
        }
        (at.starts_with("workspace/help") || at.starts_with("workspace/palette")) && manual(t.trim_end_matches('…').trim())
    };
    let texts = texts.filter(|(t, from, _)| point(t) && !beat(t, *from) && !help(t, from) || word(t) && !known(t) && !help(t, from));
    let fault = |(t, from, at): (&String, _, _)| Fault { text: t.clone(), what: "is in no language".into(), from, at };
    texts.map(fault).collect()
}
/// What a window shows that is not in the language that marks its words.
pub fn left_over(a: &mut Studio) -> Vec<String> {
    let given = names(a);
    let id = a.window_ids()[0];
    marked(a, id, 1.);
    let all = unsaid(&marked(a, id, 1.), &given);
    all.into_iter().map(|f| format!("{}: {}", short(f.from), f.text)).collect()
}
/// If the English help says this somewhere.
fn manual(text: &str) -> bool {
    use std::sync::OnceLock;
    static ALL: OnceLock<String> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/help/en");
        let files = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
        let files = files.filter(|p| p.extension().is_some_and(|e| e == "txt"));
        files.map(|p| std::fs::read_to_string(p).unwrap()).collect()
    });
    all.contains(text)
}
fn common(a: &Rect, b: &Rect) -> Rect {
    let mut c = *a;
    if !c.intersect(*b) {
        c = Rect::default();
    }
    c
}
fn holds(a: &Rect, b: &Rect, slack: f32) -> bool {
    a.left <= b.left + slack
        && a.top <= b.top + slack
        && a.right >= b.right - slack
        && a.bottom >= b.bottom - slack
}
/// What is wrong with a text, and where that is.
struct Fault {
    text: String,
    what: String,
    from: marks::From,
    at: Rect,
}
/// Texts of one layer that can still be seen: where, and drawn by what.
type Live<'a> = Vec<(&'a str, Rect, marks::From)>;
fn crossing(live: &Live, slack: f32, bad: &mut Vec<Fault>) {
    for (i, (a, ra, from)) in live.iter().enumerate() {
        for (b, rb, other) in &live[i + 1..] {
            let c = common(ra, rb);
            // Signs above and below letters may come close to the next line.
            let high = if lang::now().is_some() { slack + 1. } else { slack };
            if c.width() > slack && c.height() > high && !(a == b && ra == rb) {
                bad.push(Fault {
                    text: a.to_string(),
                    what: format!("lies over “{b}” of {}", short(other)),
                    from,
                    at: *ra,
                });
            }
        }
    }
}
fn short(from: marks::From) -> String {
    let file = from.file().rsplit("src/").next().unwrap_or_default();
    format!("{file}:{}", from.line())
}
/// If a name that somebody gave, or a place on the disk, is a part of this.
fn somebodys(text: &str, given: &BTreeSet<String>) -> bool {
    let dir = std::env::temp_dir();
    text.contains(&*dir.to_string_lossy()) || text.starts_with('/') || given.iter().any(|g| !g.is_empty() && text.contains(g.as_str()))
}
/// What is wrong with a picture. `s` is the size of a point.
fn faults(all: &[Mark], s: f32, given: &BTreeSet<String>) -> Vec<Fault> {
    let mut bad = vec![];
    let slack = 1.5 * s;
    let own = |t: &str| own(t) && !given.contains(t) && t.chars().any(char::is_alphabetic);
    // As a button is, and no panel.
    let small = |f: &Rect| f.height() < 40. * s && f.width() < 160. * s;
    let mut live: Live = vec![];
    for (n, m) in all.iter().enumerate() {
        let mut say = |text: &str, what: String, from, at| {
            bad.push(Fault { text: text.into(), what, from, at })
        };
        match m {
            Mark::Over => {
                crossing(&live, slack, &mut bad);
                live.clear();
            }
            // A language that comes with the program has a smaller size or a
            // shorter wording for what has little room, and cuts no word of the
            // program. A made-up one has no such wordings. There something has
            // to be left, and a note says the whole text.
            Mark::Short(whole, rest, from) => {
                let (fits, program) = match lang::now() {
                    None => (false, own(whole)),
                    Some(l) if l.code.starts_with("x-") => (rest.chars().count() > 2, own(whole)),
                    Some(_) => (!rest.ends_with('…'), own(whole) || !somebodys(whole, given)),
                };
                if program && !fits {
                    say(whole, format!("has no room, “{rest}” is left"), from, Rect::default());
                }
            }
            Mark::Fill(f) => {
                // Lines for the playhead, the grid and the like may cross.
                let thin = f.width() <= 3. * s || f.height() <= 3. * s;
                live.retain(|(text, ink, from)| {
                    let c = common(ink, f);
                    if c.is_empty() {
                        return true;
                    }
                    if holds(f, ink, 0.5) {
                        if small(f) {
                            say(text, format!("is covered by something small, {f:?}"), from, *ink);
                        }
                        return false;
                    }
                    if !small(f) {
                        // A panel over the page. What looks out from below it
                        // is not to be read.
                        return c.width() < ink.width() / 3.;
                    }
                    if !thin && c.width() > slack && c.height() > slack {
                        say(text, "is covered in part".into(), from, *ink);
                    }
                    true
                });
            }
            Mark::Text { text, ink, seen, from } => {
                let on = common(ink, seen);
                if on.width() < 1. || on.height() < 1. {
                    // Scrolled out of view, or beside the window.
                    if own(text) && ink.left >= seen.right && !seen.is_empty() {
                        say(text, "is outside".into(), from, *ink);
                    }
                    continue;
                }
                if !holds(seen, ink, slack) {
                    say(text, "is cut off".into(), from, *ink);
                }
                // What it begins on: the last solid thing below its first
                // letter, with those beside it that are as high. A bar behind
                // it that shows a value is none.
                let p = (ink.left + 1., (ink.top + ink.bottom) / 2.);
                let has = |r: &Rect| p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom;
                let fills = all[..n].iter().rev().filter_map(|m| match m {
                    Mark::Fill(f) => Some(f),
                    _ => None,
                });
                // Lines are no boxes for a text, but a button too low for its
                // name is one. An overlay does not lie on what it covers.
                let layer = all[..n].iter().rev().take_while(|m| **m != Mark::Over);
                let fills = fills.take(layer.filter(|m| matches!(m, Mark::Fill(_))).count());
                let fills = fills.filter(|f| f.width() > 8. * s && f.height() > 4. * s);
                if let Some(f) = fills.clone().find(|f| has(f)) {
                    let mut row = *f;
                    for g in fills.take(400) {
                        let same = (g.top - f.top).abs() < 3. * s && (g.bottom - f.bottom).abs() < 3. * s;
                        if same && g.left <= row.right + 3. * s && g.right >= row.left - 3. * s {
                            row.join(*g);
                        }
                    }
                    // Letters may be drawn a little wider than they count, but
                    // no higher. Only a sign above or below a letter, which
                    // English does not have, may touch the rim.
                    let rim = if lang::now().is_some() { 1. } else { 0.25 } * s;
                    let high = on.top >= row.top - rim && on.bottom <= row.bottom + rim;
                    if !high || !holds(&row, &on, slack) {
                        let [l, t, r, b] = [f.left, f.top, f.right, f.bottom].map(|x| (x / s) as i32);
                        say(text, format!("leaves what it is on, {l} {t} to {r} {b}"), from, *ink);
                    }
                }
                live.push((text, on, from));
            }
        }
    }
    crossing(&live, slack, &mut bad);
    bad
}

/// What was found, by the line that draws it, and where that was.
#[derive(Default)]
struct Found(BTreeMap<String, BTreeMap<String, BTreeSet<String>>>, usize);
impl Found {
    /// Look at every window of the program in every theme at every scale.
    fn look(&mut self, a: &mut Studio, what: &str) {
        let _ = a.tick();
        let given = names(a);
        for (w, id) in a.window_ids().into_iter().enumerate() {
            for s in SCALES {
                // What was drawn first may be laid out for another size.
                marked(a, id, s);
                // Another language has the letters of the same fonts in all.
                let themes = if lang::now().is_some() { &Theme::ALL[..1] } else { &Theme::ALL[..] };
                for &theme in themes {
                    a.dress(theme, 0);
                    self.judge(a, id, s, &given, &format!("{what}, window {w}, {theme:?}, {s}"));
                }
            }
        }
    }
    /// One window as it is dressed now.
    fn once(&mut self, a: &mut Studio, w: usize, s: f32, what: &str) {
        let (id, given) = (a.window_ids()[w], names(a));
        self.judge(a, id, s, &given, what);
    }
    fn judge(&mut self, a: &mut Studio, id: u32, s: f32, given: &BTreeSet<String>, what: &str) {
        self.1 += 1;
        let all = marked(a, id, s);
        let marks = lang::now().is_some_and(|t| std::ptr::eq(t, lang::made::marked()));
        for f in if marks { unsaid(&all, given) } else { faults(&all, s, given) } {
            let at = [f.at.left, f.at.top].map(|x| x / s);
            let texts = self.0.entry(short(f.from)).or_default();
            let fault = format!("“{}” {}", f.text, f.what);
            if let Some(dir) = std::env::var_os("PICTURES").filter(|_| !texts.contains_key(&fault)) {
                let name: String = what.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                let png = draw(a, id, SMALL).as_image().encode(None, skia_safe::EncodedImageFormat::PNG, None);
                let _ = std::fs::write(Path::new(&dir).join(format!("{name}.png")), png.unwrap().as_bytes());
            }
            let all = texts.entry(fault).or_default();
            all.insert(format!("{what}, at {at:.0?}"));
        }
        // A control of a page is higher than what it says, with air around it.
        for h in &a.hits {
            if let (Action::Tool(i), true) = (h.action, h.h < TOOL) {
                let texts = self.0.entry("a control of a page".into()).or_default();
                let all = texts.entry(format!("is {:.1} high", h.h)).or_default();
                all.insert(format!("{what}, control {i}"));
            }
        }
    }
    fn none(self) -> Result<()> {
        let mut lines = vec![];
        for (from, texts) in &self.0 {
            lines.push(format!("{from}: {} texts", texts.len()));
            for (text, all) in texts {
                let first = all.first().unwrap();
                lines.push(format!("  {text}: {} times, first {first}", all.len()));
            }
        }
        ensure!(lines.is_empty(), "in {} pictures\n{}", self.1, lines.join("\n"));
        ensure!(self.1 > 20, "only {} pictures", self.1);
        Ok(())
    }
}
/// The program as it is, in another arrangement of windows.
fn arrange(a: &mut Studio, profile: &str) -> Result<()> {
    a.windows_start(TWO.to_vec());
    a.windows_use(profile)?;
    side_by_side(a);
    seen(a);
    Ok(())
}
/// The same with the page that was open, which an arrangement puts away.
fn arrange_page(a: &mut Studio, profile: &str) -> Result<()> {
    let (tab, sheet, mixes) = (a.tab, a.sheet(), a.layout.mixing());
    arrange(a, profile)?;
    if mixes || a.tab == tab && a.sheet() == sheet {
        return Ok(());
    }
    match sheet {
        Some(s) => a.open_sheet(s)?,
        None => a.action(Action::Tab(tab))?,
    }
    a.windows_settle();
    seen(a);
    Ok(())
}

/// The page as it is, and with the bar of pinned commands, which takes some of
/// its height.
fn both(found: &mut Found, a: &mut Studio, what: &str) -> Result<()> {
    found.look(a, what);
    let pin = commands::index("track.solo-only");
    a.pins_toggle(pin)?;
    a.windows_settle();
    found.look(a, &format!("{what} with a pinned command"));
    a.pins_toggle(pin)?;
    a.windows_settle();
    Ok(())
}
pub(super) fn pages_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    every_place(profile, &mut |a, what| both(&mut found, a, what))?;
    found.none()
}
/// What looks at the program in one of its states, and the name of that.
pub type Look<'a> = &'a mut dyn FnMut(&mut Studio, &str) -> Result<()>;
/// Looks once the browser has found what it was asked for. Threads work that
/// out, and a picture from before they answer shows less.
fn found<'a>(look: Look<'a>) -> impl FnMut(&mut Studio, &str) -> Result<()> + 'a {
    |a, what| {
        crate::studio::browser::tests::settle(a).with_context(|| what.to_string())?;
        look(a, what)
    }
}
/// Every page in this arrangement of windows, in every state that changes what
/// is on it.
pub fn every_place(profile: &str, look: Look) -> Result<()> {
    let look = &mut found(look);
    let mut wrong = None;
    let mut known = vec![];
    every_page(&mut |a| {
        let sheet = a.sheet();
        known.push(sheet);
        if a.windows.screens.is_empty() {
            if let Err(e) = arrange(a, profile) {
                wrong = Some(e);
            }
        }
        // Other windows may have begun with another page.
        if let Some(Err(e)) = sheet.map(|s| a.open_sheet(s)) {
            wrong = Some(e);
        }
        let done = look(a, &format!("{sheet:?} {profile:?}"));
        wrong = wrong.take().or(done.err());
        a.desk.height = 740.;
        a.refresh_tools(740.);
        assert_eq!(a.sheet(), sheet, "{profile:?}");
    })?;
    wrong.map_or(Ok(()), Err)?;
    // The rest of the places to go. Some are tabs without a sheet of their own.
    let mut more = vec![];
    let all = commands::registry().list.iter().enumerate();
    for (i, c) in all.filter(|(_, c)| c.id.starts_with("go.")) {
        let mut a = in_layout(profile, Theme::Dark)?;
        if a.blocked_in(i, &a.layers()).is_some() {
            continue;
        }
        a.perform(i).context(&c.id)?;
        a.windows_settle();
        if a.sheet().is_none_or(|s| !known.contains(&Some(s))) {
            look(&mut a, &format!("{} {profile:?}", c.id))?;
            more.push(c.id.clone());
        }
    }
    for id in ["go.devices", "go.mixer", "go.notes", "go.automation", "go.help"] {
        ensure!(more.iter().any(|m| *m == id), "{id} is not among {more:?}");
    }
    Ok(())
}
pub(super) fn shown_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    every_panel(profile, &mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
/// Everything that the pages and lists of later days show, and every page with
/// something on it.
pub fn every_panel(profile: &str, look: Look) -> Result<()> {
    let look = &mut found(look);
    for (name, open) in SHOWN {
        let mut a = in_layout(profile, Theme::Dark)?;
        let what = format!("{name} {profile:?}");
        open(&mut a).with_context(|| what.clone())?;
        a.windows_settle();
        look(&mut a, &what)?;
    }
    for (name, mut a) in touch::sizes::pages()? {
        arrange_page(&mut a, profile)?;
        look(&mut a, &format!("{name} {profile:?}"))?;
    }
    Ok(())
}
/// A project without a track has words of its own on many pages.
pub(super) fn empty_in(profile: &str) -> Result<()> {
    let mut found = Found::default();
    let mut a = in_layout(profile, Theme::Dark)?;
    run(&mut a, "project.close")?;
    ensure!(a.now.session.tracks.is_empty(), "There are tracks left");
    let mut seen = 0;
    let all = commands::registry().list.iter().enumerate();
    for (i, c) in all.filter(|(_, c)| c.id.starts_with("go.")) {
        if a.blocked_in(i, &a.layers()).is_none() {
            a.perform(i).context(&c.id)?;
            a.windows_settle();
            found.look(&mut a, &format!("{} without a track {profile:?}", c.id));
            seen += 1;
        }
    }
    ensure!(seen > 15, "only {seen} pages");
    found.none()
}
#[test]
fn a_project_without_a_track_has_room() -> Result<()> {
    PROFILES.iter().try_for_each(|p| empty_in(p))
}
/// A test for each arrangement, so that they run side by side.
macro_rules! arrangements {
    ($($pages:ident $shown:ident $n:literal)*) => { $(
        #[test]
        fn $pages() -> Result<()> {
            pages_in(PROFILES[$n])
        }
        #[test]
        fn $shown() -> Result<()> {
            shown_in(PROFILES[$n])
        }
    )* };
}
arrangements! {
    pages_have_room_in_one_window panels_have_room_in_one_window 0
    pages_have_room_on_a_small_display panels_have_room_on_a_small_display 1
    pages_have_room_on_a_tablet panels_have_room_on_a_tablet 2
    pages_have_room_beside_the_mixer panels_have_room_beside_the_mixer 3
    pages_have_room_beside_the_arrangement panels_have_room_beside_the_arrangement 4
    pages_have_room_in_a_studio panels_have_room_in_a_studio 5
    pages_have_room_on_three_displays panels_have_room_on_three_displays 6
}
/// Every list. A new one does not compile until it is here, too.
fn lists() -> Vec<Scope> {
    use crate::studio::clips::patterns::Aim;
    use Scope::*;
    let all = vec![
        All, History, Recent, Templates, Versions, Tracks, Flags, Keys, KeyHere, Ghosts, Devices,
        Panels, Displays, PluginMenu, PluginPrograms, PluginPresets, PluginWords, Plugins,
        PluginTroubles, PluginFolders, Remotes, RemoteSettings, Curves, KeySets, Pins, PinMenu,
        Behind, Patterns(Aim::Clips), Patterns(Aim::Slot), Patterns(Aim::Roll), Sources, Languages, LanguageGaps,
    ];
    let known = |s: &Scope| match s {
        All | History | Recent | Templates | Versions | Tracks | Flags | Keys | KeyHere => true,
        Ghosts | Devices | Panels | Displays | PluginMenu | PluginPrograms => true,
        PluginPresets | PluginWords | Plugins | PluginTroubles | PluginFolders => true,
        Remotes | RemoteSettings | Curves | KeySets | Pins | PinMenu => true,
        Behind | Patterns(_) | Sources | Languages | LanguageGaps => true,
    };
    assert!(all.iter().all(known));
    all
}
/// What lies over the page, by its words.
pub fn over(a: &Studio) -> Option<String> {
    let d = &a.desk;
    let ask = d.ask.as_ref().map(|q| format!("question {} {:?}", q.title, q.lines));
    let entry = d.entry.as_ref().map(|e| format!("field {} {}", e.title, e.note));
    let form = d.dialog.as_ref().map(|f| format!("form {}", f.title));
    let list = d.palette.as_ref().map(|p| format!("list {:?}", p.scope));
    ask.or(entry).or(form).or(list)
}
/// Everything that a command opens over the page, wherever it does.
#[test]
pub(super) fn whatever_a_command_opens_has_room() -> Result<()> {
    let mut found = Found::default();
    every_opening(&mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
pub fn every_opening(look: Look) -> Result<()> {
    let look = &mut found(look);
    let mut seen = BTreeSet::new();
    let all = &commands::registry().list;
    // What a command opens is known after a few places that it works in.
    let mut tried = vec![0; all.len()];
    for (name, state) in commands::tests::states() {
        let here = state()?;
        for (i, c) in all.iter().enumerate() {
            let known = tried[i] > 2 || !commands::tests::harmless(c);
            if known || here.blocked_in(i, &here.layers()).is_some() {
                continue;
            }
            tried[i] += 1;
            let mut a = state()?;
            if a.perform(i).is_err() {
                continue;
            }
            let Some(what) = over(&a).filter(|w| seen.insert(w.clone())) else {
                continue;
            };
            for profile in ["", "dual-studio", "tablet"] {
                let mut a = state()?;
                arrange(&mut a, profile)?;
                let there = a.blocked_in(i, &a.layers()).is_none() && a.perform(i).is_ok();
                if there && over(&a).is_some() {
                    look(&mut a, &format!("{what} on {name} {profile:?}"))?;
                }
            }
        }
    }
    let kinds = ["field ", "form ", "list "];
    let count = kinds.map(|k| seen.iter().filter(|s| s.starts_with(k)).count());
    ensure!(count[0] > 10 && count[1] > 0 && count[2] > 8, "{count:?}");
    // Those that need more than a command: a plug-in, or a file.
    for profile in PROFILES {
        let mut a = wide(4)?;
        arrange(&mut a, profile)?;
        for scope in lists() {
            a.desk.palette = None;
            a.show_list(scope)?;
            look(&mut a, &format!("list {scope:?} {profile:?}"))?;
            if a.desk.palette.is_some() {
                a.type_text("zzzz")?;
                look(&mut a, &format!("nothing in {scope:?} {profile:?}"))?;
            }
        }
    }
    Ok(())
}

/// Every question that waits for an answer, and the longest ones that a file
/// name or a fault of the disk can make.
#[test]
pub(super) fn every_question_has_room() -> Result<()> {
    let mut found = Found::default();
    every_question(&mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
pub fn every_question(look: Look) -> Result<()> {
    use crate::studio::entry::{Ask, Matter};
    let look = &mut found(look);
    let name = "A project with a rather long name for the second album";
    let long = |matter, title: String, choices: &[&'static str]| Ask {
        matter,
        title,
        lines: vec![
            say("It is no longer the version this project was read from or saved as.").into(),
            told!("Overwriting keeps it beside the project as {short}.bak.", short = lang::own(&format!("{name}.tcs"))),
            say("Esc asks again at the next start.").into(),
            say("It is no longer the version this project was read from or saved as.").into(),
        ],
        choices: choices.to_vec(),
        at: 0,
    };
    for profile in PROFILES {
        let new = || -> Result<Studio> {
            let mut a = wide(4)?;
            arrange(&mut a, profile)?;
            Ok(a)
        };
        let mut all = vec![];
        let mut a = new()?;
        run(&mut a, "track.mute")?;
        a.title = name.into();
        a.tab_close(0)?;
        all.push(a);
        let mut a = new()?;
        a.desk.map.save_set("A set of shortcuts with a long name")?;
        run(&mut a, "keyset.delete")?;
        all.push(a);
        for ask in [
            long(
                Matter::Overwrite,
                told!("{short} was changed by something else", short = lang::own(&format!("{name}.tcs"))),
                &["Overwrite", "Save under another name", "Cancel"],
            ),
            long(
                Matter::Unsaved,
                told!("{title} was not saved", title = lang::own(name)),
                &["Save under another name", "Try again", "Cancel"],
            ),
            long(
                Matter::Recover,
                say("TrackCraft ended with unsaved work last time").into(),
                &["Recover", "Leave in snapshots"],
            ),
            long(
                Matter::EmptyTrash,
                told!("Delete {what} for good?", what = arrange::count(1_000, "template")),
                &["Delete for good", "Cancel"],
            ),
        ] {
            let mut a = new()?;
            a.ask(ask);
            all.push(a);
        }
        for mut a in all {
            let what = a.desk.ask.as_ref().context("no question")?.title.clone();
            look(&mut a, &format!("{what} {profile:?}"))?;
        }
    }
    Ok(())
}
/// The page of shortcuts with each of its questions, the tour, messages,
/// cards and notes about controls, and the large keys for fingers.
#[test]
pub(super) fn what_explains_the_program_has_room() -> Result<()> {
    let mut found = Found::default();
    every_hint(&mut |a, what| {
        found.look(a, what);
        Ok(())
    })?;
    found.none()
}
pub fn every_hint(look: Look) -> Result<()> {
    use crate::studio::{help, palette};
    use sdl2::keyboard::{Keycode as K, Mod};
    let look = &mut found(look);
    for profile in PROFILES {
        let new = || -> Result<Studio> {
            let mut a = wide(4)?;
            arrange(&mut a, profile)?;
            Ok(a)
        };
        let mut a = new()?;
        run(&mut a, "help.shortcuts")?;
        look(&mut a, &format!("shortcuts {profile:?}"))?;
        let (undo, redo) = (commands::index("edit.undo"), commands::index("edit.redo"));
        let key = Some(Chord::of(K::S, Mod::LCTRLMOD));
        let ask = |add, chord| palette::Mode::Ask { command: undo, chord, add, other: redo, at: 0 };
        let modes = [
            palette::Mode::Capture { command: undo, add: false },
            palette::Mode::Capture { command: undo, add: true },
            palette::Mode::Find,
            palette::Mode::ResetAll { at: 0 },
            ask(false, key),
            ask(true, key),
            ask(false, None),
        ];
        for (n, mode) in modes.into_iter().enumerate() {
            a.desk.editor.as_mut().context("no page")?.mode = mode;
            look(&mut a, &format!("shortcuts, question {n} {profile:?}"))?;
        }
        let mut a = new()?;
        run(&mut a, "help.tour")?;
        for n in 0..help::tour::count() {
            look(&mut a, &format!("tour {n} {profile:?}"))?;
            a.tour_step(1)?;
        }
        let mut a = new()?;
        let long = "The second verse begins in four bars, and the choir comes in with it";
        a.control.notice.show(long, Instant::now() + std::time::Duration::from_secs(600));
        look(&mut a, &format!("message {profile:?}"))?;
        // Every kind of control on the page, by the card and by the note.
        let mut a = new()?;
        a.desk.help.live = true;
        seen(&mut a);
        let hits: Vec<Hit> = a.hits.iter().copied().step_by(9).collect();
        for card in [true, false] {
            a.desk.explain = card;
            for h in &hits {
                a.motion(h.x + h.w / 2., h.y + h.h / 2.);
                marked(&mut a, 0, 1.);
                a.hint_wait_over();
                look(&mut a, &format!("card {card} on {:?} {profile:?}", h.action))?;
            }
        }
        for (name, mut a) in touch::sizes::pages()? {
            arrange_page(&mut a, profile)?;
            a.prefs.set.fingers = settings::Fingers::On;
            a.touch_window(1160., 740.);
            look(&mut a, &format!("{name} for fingers {profile:?}"))?;
        }
    }
    Ok(())
}
/// Every article, as the panel of the help lays it out.
#[test]
fn every_article_has_room() -> Result<()> {
    let mut found = Found::default();
    let mut a = wide(4)?;
    arrange(&mut a, "")?;
    let all: Vec<String> = help::article::english().topics().map(|t| t.id.clone()).collect();
    ensure!(all.len() > 500, "{} topics", all.len());
    for id in all {
        a.help_open(help::Place::topic(id.clone()));
        found.once(&mut a, 0, 1.25, &format!("article {id}"));
    }
    found.none()
}
/// The window of the browser shows a few values of each column. All others have
/// room there as well, in the smallest window.
#[test]
pub(super) fn every_value_of_the_browser_has_room() -> Result<()> {
    use crate::studio::browser::{tests::settle, Place, RESULTS};
    let mut found = Found::default();
    let mut a = wide(4)?;
    a.browser_show(Place::Popup, None)?;
    settle(&mut a)?;
    let most = (0..RESULTS).map(|k| a.browser.column(k).len()).max().unwrap_or(0);
    ensure!(most > 100, "only {most} values");
    for top in (0..most).step_by(6) {
        for k in 0..RESULTS {
            a.browser.values[k].1 = top.min(a.browser.column(k).len().saturating_sub(6));
        }
        for s in SCALES {
            found.once(&mut a, 0, s, &format!("values from {top}"));
        }
    }
    found.none()
}
/// A question that only one arrangement shows holds up all others.
#[test]
fn whatever_waits_for_an_answer_is_drawn_in_every_arrangement() -> Result<()> {
    let kinds: [(&str, Way, &str); 7] = [
        ("form", |a| run(a, "track.new"), "New track"),
        ("list", |a| run(a, "help.palette"), "Find an action"),
        ("shortcuts", |a| run(a, "help.shortcuts"), "Shortcuts"),
        ("field", |a| run(a, "track.rename"), "Name of this track"),
        ("manual", |a| run(a, "help.manual"), "Manual"),
        ("tour", |a| run(a, "help.tour"), "Not now"),
        ("question", |a| run(a, "help.shortcuts").and_then(|_| {
            a.desk.editor.as_mut().context("no page")?.mode = crate::studio::palette::Mode::ResetAll { at: 0 };
            Ok(())
        }), "Cancel"),
    ];
    for profile in PROFILES {
        for (name, open, word) in kinds {
            let mut a = wide(4)?;
            arrange(&mut a, profile)?;
            let id = a.window_ids()[0];
            marked(&mut a, id, 1.);
            open(&mut a).context(name)?;
            let all = a.window_ids().into_iter().flat_map(|id| marked(&mut a, id, 1.));
            let words: Vec<String> = all.collect::<Vec<_>>().into_iter().filter_map(|m| match m {
                Mark::Text { text, .. } => Some(text),
                _ => None,
            }).collect();
            ensure!(words.iter().any(|w| w.contains(word)), "{name} {profile:?}: {words:?}");
        }
    }
    Ok(())
}

/// A track in folders of folders has less room for its level, which then goes
/// without its unit and never runs into the pan beside it.
#[test]
fn the_level_of_a_track_deep_in_folders_keeps_off_the_pan() -> Result<()> {
    for deep in 0..3 {
        let mut a = in_layout("", Theme::Dark)?;
        for n in 0..deep {
            a.now.session.fold_tracks(&[0], &format!("F{n}"))?;
        }
        a.now.session.tracks[0].lane.volume = 0.25;
        a.rebuild()?;
        for s in SCALES {
            let id = a.window_ids()[0];
            marked(&mut a, id, s);
            let all = marked(&mut a, id, s);
            let pan = *a.hits.iter().find(|h| h.action == Action::Pan(0)).unwrap();
            let level = all.iter().find_map(|m| match m {
                Mark::Text { text, ink, .. } if text.starts_with("-12.0") => {
                    let level = (ink.top / s..ink.bottom / s).contains(&(pan.y + pan.h / 2.));
                    (level && ink.left / s < pan.x).then_some(*ink)
                }
                _ => None,
            });
            let level = level.with_context(|| format!("no level, {deep} deep"))?;
            assert!(level.right / s <= pan.x, "{deep} deep at {s}: {level:?}, {pan:?}");
        }
    }
    Ok(())
}

/// Where a control has no room for its name and its value, a value that could
/// be anybody's, such as On or Open, gives way to the name.
#[test]
fn a_control_never_shows_a_lone_word_without_its_name() -> Result<()> {
    let (mut low, mut bad) = (0, vec![]);
    let all = commands::registry().list.iter().enumerate();
    for (i, c) in all.filter(|(_, c)| c.id.starts_with("go.")) {
        let mut a = in_layout("", Theme::Dark)?;
        if a.blocked_in(i, &a.layers()).is_some() {
            continue;
        }
        a.perform(i).context(&c.id)?;
        // The bar of pinned commands takes some of the height of a page.
        a.pins_toggle(commands::index("track.solo-only"))?;
        a.windows_settle();
        let id = a.window_ids()[0];
        marked(&mut a, id, 1.);
        let all = marked(&mut a, id, 1.);
        for h in &a.hits {
            let Action::Tool(n) = h.action else { continue };
            let t = &a.panel.tools[n];
            let lone = !t.value.contains(' ') && t.value.starts_with(char::is_alphabetic);
            let on = Rect::from_xywh(h.x, h.y, h.w, h.h);
            let says = |word: &str| {
                all.iter().any(|m| matches!(m, Mark::Text { text, ink, .. }
                    if text == word && holds(&on, ink, 1.)))
            };
            if lone && says(&t.value) && !says(&t.label) {
                bad.push(format!("{}: {} says only {}", c.id, t.label, t.value));
            }
            low += usize::from(lone && says(&t.label) && !says(&t.value));
        }
    }
    ensure!(bad.is_empty(), "{}", bad.join("\n"));
    ensure!(low > 5, "only {low} controls had room for one of the two");
    Ok(())
}
