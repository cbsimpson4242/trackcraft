// SPDX-License-Identifier: GPL-3.0-or-later
//! How many processor cores mix, and how hard they work: the setting and the
//! readings on the Session page, and a page with the share of every track and
//! bus. The setting is kept with the program's own, not in songs.
use super::*;
use crate::{
    audio::{load::Reading, pool},
    bridge::Tool,
};
use serde_json::json;

/// Rows of tracks on one page, in two cards, and of buses below their sum.
const TRACKS: usize = 10;
const BUSES: usize = 4;
/// Where the readings begin on the Session page.
pub(super) const FIRST: usize = 24;

#[derive(Default)]
pub(super) struct Engine {
    /// Zero leaves the choice to the program.
    cores: usize,
    path: Option<PathBuf>,
    /// The page with every track is on show instead of the Session page.
    pub open: bool,
    page: usize,
    /// As last read. They stay after playback has ended.
    last: Reading,
    /// Frames of stretched clips that something plainer stood in for when the
    /// counts began.
    plain: u64,
    tracks: Vec<f32>,
    buses: Vec<f32>,
}
impl Engine {
    /// The setting belongs to the program, the page and the readings to a
    /// project.
    pub fn pass_on(&mut self, next: &mut Self) {
        next.cores = self.cores;
        next.path = self.path.take();
        next.plain = self.plain;
    }
    /// Seconds of clips for which that was so, all of them added up.
    fn stood_in(&self) -> f64 {
        session::stretch::strained().saturating_sub(self.plain) as f64 / RATE as f64
    }
    fn total(&self) -> f32 {
        self.tracks.iter().chain(&self.buses).sum()
    }
    fn text(&self) -> String {
        match self.cores {
            0 => told!("Auto • {what}", what = pool::automatic()),
            n => told!("{n} of {what}", n, what = pool::cores()),
        }
    }
    /// A share of all the work, and how long that is in every block.
    fn share(&self, load: f32) -> (String, f32) {
        let total = self.total();
        if total <= 0. {
            return ("–".into(), 0.);
        }
        let micros = load * self.last.lasts.as_secs_f32() * 1e6;
        let share = load / total;
        (told!("{share:.0}% • {micros:.0} µs", share = share * 100., micros), share)
    }
}
/// What the system said when the mix asked for real-time priority, and when the
/// plug-ins in other processes did that the mix waits for. Each is None as long
/// as nothing has played that needs it.
fn urgency(mix: Option<bool>, guests: Option<bool>) -> &'static str {
    match (mix, guests) {
        (None, _) => "",
        (Some(false), _) => " • without real-time priority, which this system does not allow",
        (Some(true), None) => " • with real-time priority",
        (Some(true), Some(true)) => " • with real-time priority, plug-ins as well",
        (Some(true), Some(false)) => {
            " • with real-time priority, which this system does not allow for plug-ins"
        }
    }
}
/// Rounded up, so that what there was never reads as nothing.
fn hundredths(x: f64) -> String {
    told!("{what:.2}", what = (x * 100.).ceil() / 100.)
}
pub(super) fn percent(x: f32) -> String {
    told!("{number:.0}%", number = x * 100.)
}

impl Studio {
    /// Read the number of cores. Only the program itself calls this, so tests
    /// never touch a real settings folder. A file that cannot be read counts
    /// as none.
    pub fn load_engine(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 4096);
        let data = small.then(|| std::fs::read(&path).ok()).flatten();
        let value = data.and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok());
        let cores = value.and_then(|v| v.get("cores")?.as_u64()).unwrap_or(0);
        // A file from a larger machine asks for all this one has.
        self.engine.cores = (cores as usize).min(pool::cores());
        self.engine.path = Some(path);
        pool::set(self.engine.cores);
    }
    /// Mix on this many cores from the next block on. Zero is automatic.
    fn set_cores(&mut self, cores: usize) -> Result<()> {
        let cores = cores.min(pool::cores());
        self.engine.cores = cores;
        pool::set(cores);
        if let Some(p) = self.handplay.sounding(&self.play) {
            p.recrew();
        }
        let count = pool::threads();
        self.status = match (cores, count) {
            (0, n) => said!("Mixing on {n} of {what} cores, chosen by itself", n, what = pool::cores()),
            (1, _) => say("Mixing on one core").into(),
            (n, _) => said!("Mixing on {n} cores", n),
        };
        if count > 1 {
            self.status += urgency(pool::granted(), audio::plugins::rank::granted());
        }
        let Some(path) = &self.engine.path else {
            return Ok(());
        };
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            let data = json!({ "version": 1, "cores": cores });
            session::swap_file(path, |f| Ok(serde_json::to_writer_pretty(f, &data)?))
        };
        write().with_context(|| {
            let path = path.display();
            told!("Cores changed until you close TrackCraft, but not saved in {path}", path)
        })
    }
    /// One core more or less than now, whoever chose that.
    pub(super) fn step_cores(&mut self, d: i32) -> Result<()> {
        let now = pool::threads() as i32;
        self.set_cores((now + d).clamp(1, pool::cores() as i32) as usize)
    }
    pub(super) fn auto_cores(&mut self) -> Result<()> {
        self.set_cores(0)
    }
    pub(super) fn forget_load(&mut self) -> Result<()> {
        if let Some(p) = self.handplay.sounding(&self.play) {
            p.load().reset();
        }
        (self.engine.last.peak, self.engine.last.late) = (self.engine.last.now, 0);
        self.engine.plain = session::stretch::strained();
        self.status = say("Peak load, late blocks and simple stretch start again").into();
        Ok(())
    }
    pub(super) fn open_engine(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.engine.open = true;
        self.status = say("Engine load   •   F1 returns to Session").into();
        Ok(())
    }
    /// Follow what plays.
    pub(super) fn engine_tick(&mut self) {
        let Some(p) = self.handplay.sounding(&self.play) else {
            self.engine.last.now = 0.;
            return;
        };
        let e = &mut self.engine;
        e.last = p.load().read();
        if self.tab == Tab::Tools(0) {
            let (tracks, buses) = (&self.now.session.tracks, &self.now.session.routing.buses);
            e.tracks.clear();
            e.tracks
                .extend((0..tracks.len()).map(|i| p.load().track(i)));
            e.buses.clear();
            e.buses.extend((0..buses.len()).map(|i| p.load().bus(i)));
        }
    }
    /// What the status line shows while something plays.
    pub(super) fn load_shown(&self) -> Option<Reading> {
        self.handplay.sounding(&self.play).is_some().then_some(self.engine.last)
    }
    /// The rows of the Session page.
    pub(super) fn engine_rows(&self, sheet: &'static str) -> [Tool; 3] {
        let e = &self.engine;
        let r = e.last;
        let load = told!("{percent} • peak {percent2}", percent = percent(r.now), percent2 = percent(r.peak));
        [
            tool(sheet, "Cores", e.text(), e.cores > 0),
            Tool {
                level: r.now.min(1.),
                ..tool(sheet, crate::lang::twice::ENGINE_LOAD, load, r.peak >= 1.)
            },
            tool(sheet, "Late blocks", r.late, r.late > 0),
        ]
    }
    pub(super) fn engine_tools(&self) -> Vec<Tool> {
        let e = &self.engine;
        let s = &self.now.session;
        let page = e.page.min(self.engine_pages() - 1);
        let turn = told!("{page} of {engine_pages}", page = page + 1, engine_pages = self.engine_pages());
        let mut all = vec![tool("Engine", "Page", turn, false)];
        all.extend(self.engine_rows("Engine"));
        let plain = e.stood_in();
        let text = match plain > 0. {
            true => told!("{hundredths} s", hundredths = hundredths(plain)),
            false => say("None").into(),
        };
        all.push(tool("Engine", "Simple stretch", text, plain > 0.));
        all.push(tool(
            "Engine",
            "Back to session",
            self.key_text("go.session"),
            false,
        ));
        let row = |group, label: String, load: f32| {
            let (value, level) = e.share(load);
            Tool {
                level,
                ..tool(group, label, value, false)
            }
        };
        let read = |all: &[f32], i: usize| all.get(i).copied().unwrap_or(0.);
        let tracks = s.tracks.iter().enumerate().skip(page * TRACKS);
        for (k, (i, t)) in tracks.take(TRACKS).enumerate() {
            let group = ["Load by track", "More tracks"][k * 2 / TRACKS];
            let mut row = row(
                group,
                told!("{number} {name}", number = i + 1, name = t.lane.name),
                read(&e.tracks, i),
            );
            row.active = i == self.now.track;
            all.push(row);
        }
        let sum = e.buses.iter().fold(0., |a, b| a + b);
        all.push(row("Load by bus", say("All buses").into(), sum));
        let buses = s.routing.buses.iter().enumerate().skip(page * BUSES);
        for (i, b) in buses.take(BUSES) {
            let label = told!("B{number} {name}", number = i + 1, name = b.name);
            all.push(row("Load by bus", label, read(&e.buses, i)));
        }
        all
    }
    fn engine_pages(&self) -> usize {
        let s = &self.now.session;
        let pages = s.tracks.len().div_ceil(TRACKS);
        pages.max(s.routing.buses.len().div_ceil(BUSES)).max(1)
    }
    /// Whether a control only concerns the engine, so that it works during a
    /// performance, too.
    pub(super) fn engine_control(&self, page: usize, i: usize) -> bool {
        let own = || self.panel.tools.get(i).is_some_and(|t| t.group == "Engine");
        page == 0 && (self.engine.open || own())
    }
    /// A row of the Session page, counted from the first of the engine's.
    pub(super) fn engine_row(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            0 => {
                let places = pool::cores() as i32 + 1;
                let next = (self.engine.cores as i32 + d.signum()).rem_euclid(places);
                self.set_cores(next as usize)
            }
            1 if self.engine.open => self.forget_load(),
            1 => self.open_engine(),
            _ => self.forget_load(),
        }
    }
    pub(super) fn engine_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let (pages, tracks) = (self.engine_pages(), self.now.session.tracks.len());
        let page = self.engine.page.min(pages - 1);
        let shown = tracks.saturating_sub(page * TRACKS).min(TRACKS);
        match k {
            0 => {
                let next = (page as i32 + d).rem_euclid(pages as i32);
                self.engine.page = next as usize;
                Ok(())
            }
            1..=3 => self.engine_row(k - 1, d),
            4 => self.forget_load(),
            5 => self.action(Tab(Tab::Tools(0))),
            k if k - 6 < shown => self.show_track(page * TRACKS + k - 6),
            _ => self.open_routing(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::simulated::Output;

    /// The number of cores is the same for the whole program, so tests that
    /// change it take turns.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        TURN.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn at(a: &Studio, label: &str) -> usize {
        let i = a.panel.tools.iter().position(|t| t.label == label);
        i.unwrap_or_else(|| panic!("no {label}"))
    }
    fn session_page() -> Result<Studio> {
        let mut a = Studio::new(None)?;
        a.action(Tab(Tab::Tools(0)))?;
        a.refresh_tools(740.);
        Ok(a)
    }
    /// Play without a device.
    fn playing(a: &mut Studio) -> Result<Output> {
        let (play, mut out) = Playback::simulated(&a.now.session, 0, true, RATE)?;
        a.play = Some(play);
        for _ in 0..40 {
            out.play(512, Instant::now());
        }
        a.tick()?;
        a.refresh_tools(740.);
        Ok(out)
    }

    #[test]
    fn the_status_line_says_who_has_real_time_priority() {
        assert_eq!(urgency(None, None), "");
        for guests in [None, Some(true), Some(false)] {
            assert!(urgency(Some(false), guests).starts_with(" • without"));
        }
        let all = [None, Some(true), Some(false)].map(|g| urgency(Some(true), g));
        assert!(all
            .iter()
            .all(|t| t.starts_with(" • with real-time priority")));
        assert!(!all[0].contains("plug-ins"));
        assert!(all[1].contains("plug-ins as well"));
        assert!(all[2].contains("does not allow for plug-ins"));
    }
    #[test]
    fn cores_change_by_pointer_and_key_and_are_kept() -> Result<()> {
        let _turn = alone();
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("not/there/yet/engine.json");
        let most = pool::cores();
        let mut a = session_page()?;
        a.load_engine(Some(path.clone()));
        assert_eq!(a.engine.cores, 0);
        let i = at(&a, "Cores");
        assert_eq!((i, a.panel.tools[i].group), (FIRST, "Engine"));
        // Around through every number and back to Auto.
        for want in (1..=most).chain([0]) {
            a.adjust(i, 1)?;
            a.refresh_tools(740.);
            assert_eq!(a.engine.cores, want);
            assert!(a.status.starts_with("Mixing on"));
        }
        assert!(a.panel.tools[i].value.starts_with("Auto"));
        a.panel.focus = Some(i);
        a.action(Activate(-1))?;
        assert_eq!(a.engine.cores, most);
        // Kept for the next start, and for the next session in this one.
        let mut b = Studio::new(None)?;
        b.load_engine(Some(path.clone()));
        assert_eq!(b.engine.cores, most);
        b.new_session()?;
        assert_eq!(b.engine.cores, most);
        a.perform(commands::index("engine.auto-cores"))?;
        assert_eq!(a.engine.cores, 0);
        // One less than what was chosen by itself. Never less than one.
        a.perform(commands::index("engine.fewer-cores"))?;
        assert_eq!(a.engine.cores, (pool::automatic() - 1).max(1));
        for _ in 0..most {
            a.perform(commands::index("engine.fewer-cores"))?;
        }
        assert_eq!(a.engine.cores, 1);
        a.perform(commands::index("engine.more-cores"))?;
        assert_eq!(a.engine.cores, 2.min(most));
        // Whatever stands in the file, the program starts.
        for bad in ["", "{", "[]", "{\"cores\": \"two\"}", "{\"cores\": -3}"] {
            std::fs::write(&path, bad)?;
            b.load_engine(Some(path.clone()));
            assert_eq!(b.engine.cores, 0, "{bad}");
        }
        std::fs::write(&path, "{\"version\": 9, \"cores\": 4000, \"more\": 1}")?;
        b.load_engine(Some(path));
        assert_eq!(b.engine.cores, most);
        b.set_cores(0)
    }

    #[test]
    fn load_is_read_while_playing_and_shared_out_to_tracks() -> Result<()> {
        let _turn = alone();
        let mut a = session_page()?;
        let bus = a.now.session.routing.add("Drums")?;
        a.now.session.tracks[1].lane.routing.output = audio::routing::Output::Bus(bus);
        assert!(a.view().load.is_none());
        let mut out = playing(&mut a)?;
        let load = a.view().load.context("Nothing to show")?;
        assert!(load.now > 0. && load.peak >= load.now && load.threads >= 1);
        let i = at(&a, "Load");
        assert!(a.panel.tools[i].value.contains("peak"));
        // It opens the page with every track.
        a.adjust(i, 1)?;
        a.refresh_tools(740.);
        assert_eq!(a.sheet(), Some(controls::Sheet::Engine));
        a.tick()?;
        a.refresh_tools(740.);
        let shares = |a: &Studio| -> f32 {
            let tools = a.panel.tools.iter();
            let rows = tools.filter(|t| t.label != "Load" && !t.label.starts_with('B'));
            rows.map(|t| t.level).sum()
        };
        assert!((shares(&a) - 1.).abs() < 0.01, "{}", shares(&a));
        assert!(a.panel.tools.iter().any(|t| t.label == "B1 Drums"));
        let i = at(&a, "4 Glass Chords");
        assert!(
            a.panel.tools[i].value.contains('%'),
            "{}",
            a.panel.tools[i].value
        );
        // Threads change while it plays, and while clips are launched.
        a.live.running = true;
        a.adjust(at(&a, "Cores"), 1)?;
        a.adjust(i, 1)?;
        assert_eq!(a.now.track, 3);
        a.live.running = false;
        out.play(512, Instant::now());
        a.adjust(at(&a, "Late blocks"), 1)?;
        assert_eq!(a.engine.last.late, 0);
        // Other tests may have clips stood in for at the same time.
        a.engine.plain = 0;
        let before = session::stretch::strained();
        a.adjust(at(&a, "Simple stretch"), 1)?;
        assert!(a.engine.plain >= before);
        a.play.take().unwrap().stop()?;
        a.tick()?;
        a.refresh_tools(740.);
        assert_eq!(a.engine.last.now, 0.);
        a.adjust(at(&a, "Back to session"), 1)?;
        a.refresh_tools(740.);
        assert_eq!(a.sheet(), Some(controls::Sheet::Session));
        a.set_cores(0)
    }

    #[test]
    fn many_tracks_and_buses_turn_pages() -> Result<()> {
        let mut a = session_page()?;
        let t = a.now.session.tracks[0].clone();
        a.now.session.tracks = vec![t; 23];
        for i in 0..14 {
            a.now.session.routing.add(&format!("Bus {i}"))?;
        }
        a.perform(commands::index("go.engine"))?;
        a.refresh_tools(740.);
        assert_eq!(a.panel.tools[0].value, "1 of 4");
        a.adjust(0, -1)?;
        a.refresh_tools(740.);
        // Past the last track, only buses are left.
        assert_eq!(a.panel.tools[0].value, "4 of 4");
        assert!(at(&a, "B14 Bus 13") > 0);
        for d in [-1, -1] {
            a.adjust(0, d)?;
        }
        a.refresh_tools(740.);
        a.adjust(at(&a, "15 Prism Arp"), 1)?;
        assert_eq!(a.now.track, 14);
        // The song is as it was.
        assert!(!a.dirty());
        Ok(())
    }
}
