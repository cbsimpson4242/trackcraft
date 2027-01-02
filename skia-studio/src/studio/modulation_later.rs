// SPDX-License-Identifier: GPL-3.0-or-later
//! What the page of modulators does with the later kinds: points of drawn
//! curves, amounts for single steps, knobs of the project, and settings on the
//! cards of sound devices. Also what a modulator will do, for its picture.
use super::*;

/// What the settings of the later kinds are for.
pub(super) const ABOUT: &[(&str, &str)] = &[
    (
        "Own table",
        "Take the shapes from a wavetable of this project in place of a set",
    ),
    ("Load table", "Choose a file of single cycles as the shapes"),
    (
        "Overlap",
        "What a note does that comes while another is held",
    ),
    ("Delay", "Time before it begins"),
    ("Points", "How many points the curve has"),
    ("Play", "Repeat it, play it once, or go there and back"),
    (
        "Place",
        "Where the point lies, from the left end to the right",
    ),
    ("Point", "The point that the next three controls set"),
    (
        "Add point or remove",
        "Add a point to the curve behind the chosen one, or take the chosen one away",
    ),
    ("Segments", "How many segments the path has"),
    ("Segment", "The segment that the next three controls set"),
    (
        "Times",
        "Take them as they are written, or stretch them with the tempo as if written at 120",
    ),
    (
        "Time scale",
        "How many times faster all segments go. Another modulator can move it",
    ),
    ("Loop way", "Begin the loop again, or go back through it"),
    ("Set", "The family of shapes that the position goes through"),
    (
        "Position",
        "Which shape of the set is heard, or where the project's knob is",
    ),
    ("Style", "Go to both sides, or only down from the knob"),
    ("Depth", "How far it goes when it is all there"),
    (
        "By pressure",
        "How much of it only comes with pressure on the key",
    ),
    ("By velocity", "How much a soft note takes away"),
    ("Repeats", "How often the shape comes in each length"),
    ("Swing", "How late every second part of a beat is"),
    ("Swung", "The note length whose second one is late"),
    (
        "Swing of",
        "Use the swing set here, that of the track, or the shuffle of the song",
    ),
    (
        "Count in",
        "Give its length in time, or in the song's beats",
    ),
    ("Lengths", "How many of these lengths it takes"),
    ("Corners", "Mix four values, or eight"),
    (
        "Layout",
        "Move along a line, or over a plane with two controls",
    ),
    ("Across", "Where the point is between left and right"),
    ("Up", "Where the point is between the bottom and the top"),
    ("Corner", "The corner whose value Level sets"),
    ("Goes on", "What brings the next step"),
    (
        "Glide time",
        "Time it takes from one step's amounts to the next ones",
    ),
    ("Filter", "Let only the low part of the sound through"),
    ("Cutoff", "Where the filter begins to take away"),
    (
        "Keeps",
        "Swing to both sides as the sound does, or take its size only",
    ),
    ("Note", "The note name whose amount Level sets"),
    (
        "Values",
        "Even steps from one end to the other, or those you draw",
    ),
    ("Notes each", "How many notes stay on one step"),
    (
        "Channel",
        "The MIDI channel it listens to, or whose amount Level sets",
    ),
    (
        "Where unknown",
        "The channel of notes that do not come from a keyboard",
    ),
    (
        "Counts",
        "The lowest free place in the chord, or one note after another",
    ),
    ("Voices", "How many places there are"),
    ("Voice", "The place whose amount Level sets"),
    ("Spread", "How the places are told apart"),
    ("Random", "Draw the same places for every note, or new ones"),
    ("Exponent", "How much Powers keeps the voices near the middle"),
    ("Each voice", "How far each voice lies from the one before it"),
    ("Value from", "Go by Centre and Span, or by a curve over all keys"),
    ("Law", "How one side makes way for the other"),
    ("Constant", "Added to whatever comes in"),
    ("Linear", "How much of the input itself is taken"),
    ("Square", "How much of the input times itself"),
    ("Cube", "How much of its third power"),
    ("Fourth power", "How much of its fourth power"),
    ("Fifth power", "How much of its fifth power"),
    ("All numbers", "Type the numbers of all powers in one line"),
    ("Begin with", "Points for a curve over the keys, to change as you like"),
    ("Rounds", "How many times Sine and Triangle go round over the stack"),
    ("Take in", "What goes through the curve"),
    (
        "Reads",
        "Lay a movement to both sides over the whole curve, or its upper half",
    ),
    ("Knob", "Which of the eight knobs of the project it reads"),
    (
        "Module",
        "The Value out module of the track's patch that it reads",
    ),
    ("Bars", "How many bars the second value takes for one round"),
    ("Tempo from", "The tempo that counts as nothing"),
    ("Tempo to", "The tempo that counts as all"),
    ("Sample", "When it takes a new value"),
    ("Choice", "Which of the modulators comes through"),
    ("Choices", "How many of them there are"),
    ("Between", "Switch from one to the next, or fade"),
    ("Level 1", "How much of the first one there is"),
    ("Level 2", "How much of the second one there is"),
    ("Level 3", "How much of the third one there is"),
    ("Level 4", "How much of the fourth one there is"),
    ("Sum", "Add them, or divide the sum by their number"),
    ("Threshold", "The level that the other one has to pass"),
    ("Gap", "How far it has to come back before it turns around"),
    ("On when", "Be on above the threshold, or below it"),
    ("Rise", "Time it takes to come on"),
    ("Fall", "Time it takes to go off"),
    (
        "Turn with",
        "Turn around with notes, or when another modulator rises",
    ),
    ("Every", "How many of them it takes to turn around"),
    ("Begins", "How it stands at first"),
    ("Mode", "Moves the setting that says how notes share voices"),
    ("Detune", "Moves how far the voices of one note lie apart"),
    ("Detune by", "Let each note have its own part of the detune"),
    ("Third", "The third movement that is taken in"),
    ("Fourth", "The fourth movement that is taken in"),
    ("Input", "The movement that is taken in"),
    (
        "Trigger",
        "The movement that counts whenever it rises past the middle",
    ),
];

/// Every kind as its page can first be seen, and once more with the points of
/// its curve for those that only have one when a setting asks for it.
pub(super) fn settled() -> Vec<(Kind, Modulator)> {
    let mut out: Vec<_> = Kind::ALL
        .map(|kind| (kind, Modulator::new(kind, Home::Track)))
        .into();
    let mut drawn = Modulator::new(Kind::Stack, Home::Track);
    model::spreads::choose(&mut drawn.params, model::spreads::CURVE);
    out.push((Kind::Stack, drawn));
    let mut keys = Modulator::new(Kind::Key, Home::Track);
    model::keyed::lay(&mut keys, 0);
    out.push((Kind::Key, keys));
    out
}

/// A setting that only goes on with the choices of another one, which has the
/// control for both.
pub(super) fn goes_on(kind: Kind, param: usize) -> bool {
    kind == Kind::Stack && param == model::spreads::LATER
}
/// What a control says that stands for two settings.
pub(super) fn joined(m: &Modulator, param: usize) -> Option<&'static str> {
    let both = m.kind == Kind::Stack && param == 0;
    both.then(|| model::spreads::NAMES[model::spreads::way(&m.params)])
}
/// Another choice of such a control.
pub(super) fn join_turn(m: &Modulator, d: i32) -> Result<usize> {
    use model::spreads::{way, NAMES};
    choices::pick(way(&m.params), d, NAMES.len(), |i| NAMES[i])
}
pub(super) fn join(m: &mut Modulator, next: usize) {
    model::spreads::choose(&mut m.params, next);
}

/// The key that a point of the curve over the keys stands on.
pub(super) fn key_at(place: f32) -> String {
    let spec = &Kind::Key.specs()[0];
    spec.show((place * model::keyed::LAST).round())
}
/// Which of the curves to begin with is there.
pub(super) fn layout(m: &Modulator) -> String {
    use model::keyed::{laid, LAYOUTS};
    match laid(m) {
        Some(i) => LAYOUTS[i].into(),
        None if m.drawn() => "Your own".into(),
        None => "None".into(),
    }
}

/// The place of an input by its name.
pub(super) fn feed(kind: Kind, label: &str) -> Option<usize> {
    kind.feeds().iter().position(|f| *f == label)
}

/// What voice control is made for, as far as the instrument of the track has it.
fn helm(s: &Session, owner: Owner, way: Path) -> Vec<(u8, Param)> {
    let known = auto::list(s, owner);
    let inner = |p: &Param| p.past(way).map(|p| p.into_owned());
    let known: Vec<Param> = known.iter().filter_map(inner).collect();
    let of = |(output, ends): (u8, &[&str])| {
        let mine =
            |p: &&Param| matches!(p, Param::Patch { id, .. } if ends.contains(&id.as_str()));
        Some((output, known.iter().find(mine)?.clone()))
    };
    let all: [(u8, &[&str]); 3] = [
        (0, &["voice.mode"]),
        (1, &["voice.glide"]),
        (2, &["unison.detune", "voice.detune"]),
    ];
    all.into_iter().filter_map(of).collect()
}
/// Let voice control move that. What it moves already stays as it is.
pub(super) fn steer(s: &mut Session, owner: Owner, way: Path, id: u16) -> Result<()> {
    for (output, to) in helm(s, owner, way) {
        let all = model::all_in(s, owner, way).context(NONE)?;
        let m = all.get(id).context(NONE)?;
        if !m.routes.iter().any(|r| (r.output, &r.to) == (output, &to)) {
            model::assign_in(s, owner, way, id, output, &to, 1.)?;
        }
    }
    Ok(())
}
/// Take away what `steer` has added, for another kind that comes in its place.
/// Routes that somebody has changed since stay.
fn unsteer(s: &mut Session, owner: Owner, way: Path, id: u16) -> Result<()> {
    let helm = helm(s, owner, way);
    let all = model::all_mut_in(s, owner, way).context(NONE)?;
    let added = |r: &&model::Route| {
        r.on && r.amount == 1. && helm.iter().any(|h| (h.0, &h.1) == (r.output, &r.to))
    };
    let m = all.get(id).context(NONE)?;
    let gone: Vec<u16> = m.routes.iter().filter(added).map(|r| r.id).collect();
    for route in gone {
        all.disconnect(id, route);
    }
    Ok(())
}
/// Make a modulator another kind, with the routes that belong to it.
pub(super) fn retype(s: &mut Session, owner: Owner, way: Path, id: u16, kind: Kind) -> Result<()> {
    let all = model::all_in(s, owner, way).context(NONE)?;
    let old = all.get(id).context(NONE)?.kind;
    if old == Kind::Voicing && kind != old {
        unsteer(s, owner, way, id)?;
    }
    let all = model::all_mut_in(s, owner, way);
    all.context(NONE)?.retype(id, kind);
    if kind == Kind::Voicing && kind != old {
        steer(s, owner, way, id)?;
    }
    Ok(())
}

/// How near the pointer has to come to a point.
const NEAR: f32 = 10.;

/// A target of step amounts, with an amount for each step.
pub struct Cells {
    /// A route that leads there.
    pub route: u16,
    pub name: String,
    pub amounts: Vec<f32>,
    pub chosen: bool,
}

impl Studio {
    /// The step, point or corner that the page's controls set.
    pub(super) fn sway_step(&self) -> usize {
        let used = self.sway_chosen().map_or(0, Modulator::used);
        self.sway.step.min(used.max(1) - 1)
    }
    pub(super) fn sway_row_name(&self, m: &Modulator) -> String {
        let at = self.sway_step();
        match m.kind {
            Kind::Pitches => model::kinds::NOTES[at % 12].into(),
            _ => format!("{} of {}", at + 1, m.used()),
        }
    }
    /// Whether a route of the modulator acts on every frame. None for those
    /// that have no frames of their own.
    pub(super) fn sway_quick(&self, m: &Modulator, to: &Param) -> Option<bool> {
        if m.kind != Kind::Signal {
            return None;
        }
        let lane = match self.sway_owner()?.host() {
            Owner::Track(i) => {
                let t = self.now.session.tracks.get(i)?;
                t.lane.within(self.sway_way().path())
            }
            _ => None,
        };
        Some(model::rush::reach(lane, to).is_some())
    }

    /// Let the chosen route go on around the ends of its setting, or stop there.
    pub(in crate::studio) fn sway_around(&mut self) -> Result<()> {
        if let Some(why) = self.sway_around_refusal() {
            anyhow::bail!(why);
        }
        let route = self.sway_route().context("This route is gone")?;
        let id = self.sway_id().context(NONE)?;
        let mut on = false;
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            let r = m.routes.iter_mut().find(|r| r.id == route);
            let r = r.context("This route is gone")?;
            r.around = !r.around;
            on = r.around;
            Ok(())
        })?;
        self.status = match on {
            true => "Past one end it comes in at the other",
            false => "It stops at both ends",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn sway_around_refusal(&self) -> Option<&'static str> {
        let Some(m) = self.sway_chosen() else {
            return Some(NONE);
        };
        let route = self.sway_route().and_then(|id| m.route(id));
        match route {
            None => Some("Assign it to a knob first"),
            Some(r) if !model::round::meets(&r.to) => {
                Some("The two ends of this setting are different places")
            }
            Some(_) => self.sway_locked(false),
        }
    }
    /// Let the chosen route only turn its level down, or move it both ways.
    pub(in crate::studio) fn sway_down(&mut self) -> Result<()> {
        if let Some(why) = self.sway_down_refusal() {
            anyhow::bail!(why);
        }
        let route = self.sway_route().context("This route is gone")?;
        let id = self.sway_id().context(NONE)?;
        let mut on = false;
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            let r = m.routes.iter_mut().find(|r| r.id == route);
            let r = r.context("This route is gone")?;
            r.down = !r.down;
            on = r.down;
            Ok(())
        })?;
        self.status = match on {
            true => "The top of the wave is the level as it is, and the bottom takes the amount away",
            false => "The wave moves the level up and down",
        }
        .into();
        Ok(())
    }
    /// Have the chosen route ease a device towards where it leads, or not.
    pub(in crate::studio) fn sway_gently(&mut self) -> Result<()> {
        if let Some(why) = self.sway_gently_refusal() {
            anyhow::bail!(why);
        }
        let route = self.sway_route().context("This route is gone")?;
        let id = self.sway_id().context(NONE)?;
        let mut on = false;
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            let r = m.routes.iter_mut().find(|r| r.id == route);
            let r = r.context("This route is gone")?;
            r.eased = choices::either(r.eased, ["At once", "Gently"])?;
            on = r.eased;
            Ok(())
        })?;
        self.status = match on {
            true => "The device eases towards every new value, as it does after a turn of its knob",
            false => "The device is at every new value at once",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn sway_gently_refusal(&self) -> Option<&'static str> {
        let Some(m) = self.sway_chosen() else {
            return Some(NONE);
        };
        let route = self.sway_route().and_then(|id| m.route(id));
        match route {
            None => Some("Assign it to a knob first"),
            Some(r) if !model::eased::meets(&r.to) => {
                Some("Only a setting of a sound device is moved gently")
            }
            Some(_) => self.sway_locked(false),
        }
    }
    pub(in crate::studio) fn sway_down_refusal(&self) -> Option<&'static str> {
        let Some(m) = self.sway_chosen() else {
            return Some(NONE);
        };
        let route = self.sway_route().and_then(|id| m.route(id));
        match route {
            None => Some("Assign it to a knob first"),
            Some(r) if !model::fine::meets(m.kind, &r.to) => {
                Some("Only an LFO on the gain or volume of a track turns down")
            }
            Some(_) => self.sway_locked(false),
        }
    }

    /// Add one of a kind that was asked for by name.
    pub(in crate::studio) fn sway_new(&mut self, kind: Kind) -> Result<()> {
        if let Some(why) = self.sway_refusal(super::Key::Add) {
            anyhow::bail!(why);
        }
        self.sway_release()?;
        self.sway_add(kind)
    }

    // ---------------------------------------------------------- step amounts

    /// What each step does to every setting it moves.
    pub fn sway_cells(&self) -> Vec<Cells> {
        let (Some(m), Some(owner)) = (self.sway_chosen(), self.sway_owner()) else {
            return vec![];
        };
        if m.kind != Kind::Sets {
            return vec![];
        }
        let chosen = self.sway_route().and_then(|id| m.route(id)).map(|r| &r.to);
        let mut out: Vec<(&Param, Cells)> = vec![];
        for r in &m.routes {
            let at = out.iter().position(|x| *x.0 == r.to).unwrap_or_else(|| {
                let to = r.to.clone().under(self.sway_way());
                let info = auto::info(&self.now.session, owner, &to);
                let cells = Cells {
                    route: r.id,
                    name: info.map_or_else(|| r.label.clone(), |i| i.label()),
                    amounts: vec![0.; m.used()],
                    chosen: chosen == Some(&r.to),
                };
                out.push((&r.to, cells));
                out.len() - 1
            });
            if let Some(x) = out[at].1.amounts.get_mut(r.output as usize) {
                *x = if r.on { r.amount } else { 0. };
            }
        }
        out.into_iter().map(|x| x.1).collect()
    }
    /// What the chosen route moves, and how far the step on show does so.
    pub(super) fn sway_cell(&self) -> Option<(Param, f32)> {
        let m = self.sway_chosen()?;
        let to = m.route(self.sway_route()?)?.to.clone();
        let step = self.sway_step();
        let mut all = m.routes.iter();
        let mine = all.find(|r| r.to == to && r.output as usize == step);
        Some((to, mine.map_or(0., |r| r.amount)))
    }
    pub(super) fn sway_cell_clear(&mut self, route: u16, step: u8) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        self.sway.step = step as usize;
        self.sway_edit(|all| {
            let m = all.get(id).context(NONE)?;
            let to = m.route(route).context("This route is gone")?.to.clone();
            let mine = m.routes.iter().find(|r| r.to == to && r.output == step);
            if let Some(r) = mine.map(|r| r.id) {
                all.disconnect(id, r);
            }
            Ok(())
        })
    }

    // ------------------------------------------------------- drawn curves

    /// Why nothing can be drawn in the picture, which shows what a formula
    /// makes.
    pub(super) fn sway_undrawn(&self) -> Option<&'static str> {
        let m = self.sway_chosen()?;
        formed(m).then_some(match m.kind {
            Kind::Key => "Set Value from to Drawn curve to draw here",
            _ => "Set Spread to Drawn or Drawn curve to draw here",
        })
    }
    pub(in crate::studio) fn sway_numbers_refusal(&self) -> Option<&'static str> {
        let m = self.sway_chosen();
        let mine = self.sway_strip() && m.is_some_and(|m| m.kind == Kind::Formula);
        if !mine {
            return Some("Choose a modulator of the kind Polynomial first");
        }
        self.sway_locked(false)
    }
    /// Ask for the numbers of a polynomial in one line.
    pub(in crate::studio) fn sway_numbers_ask(&mut self) -> Result<()> {
        use model::shaping::{FACTORS, ORDERS};
        if let Some(why) = self.sway_numbers_refusal() {
            anyhow::bail!(why);
        }
        let m = self.sway_chosen().context(NONE)?;
        let last = (1..ORDERS).rev().find(|i| m.param(FACTORS + i) != 0.);
        let all = (0..=last.unwrap_or(0)).map(|i| m.param(FACTORS + i).to_string());
        let (id, text) = (m.id, all.collect::<Vec<_>>().join("  "));
        self.enter(
            entry::What::Numbers(id),
            "Numbers of the polynomial",
            text,
            "The constant first, then those of x, its square, and so on up to the fifth power",
        );
        Ok(())
    }
    /// Take what was typed there. Powers that are left out get a zero.
    pub(in crate::studio) fn sway_numbers(&mut self, id: u16, text: &str) -> Result<()> {
        use model::shaping::{FACTORS, ORDERS};
        let parts = text.split(|c: char| c.is_whitespace() || c == ';');
        let mut all = vec![];
        for part in parts.filter(|p| !p.is_empty()) {
            let spec = Kind::Formula.specs().get(FACTORS + all.len());
            let spec = spec.filter(|_| all.len() < ORDERS);
            let spec = spec.context("Type up to six numbers, with spaces between them")?;
            // Some write a comma where others write a point.
            let number = part.trim_end_matches(',').replace(',', ".");
            let v: f32 = number
                .parse()
                .ok()
                .with_context(|| format!("“{part}” is not a number"))?;
            anyhow::ensure!(
                (spec.min..=spec.max).contains(&v),
                "Each number lies between {} and {}",
                spec.min,
                spec.max
            );
            all.push(v);
        }
        anyhow::ensure!(!all.is_empty(), "Type at least one number");
        all.resize(ORDERS, 0.);
        self.sway_edit(|list| {
            let m = list.get_mut(id).filter(|m| m.kind == Kind::Formula);
            let m = m.context("This modulator is no longer here")?;
            m.params[FACTORS..FACTORS + ORDERS].copy_from_slice(&all);
            Ok(())
        })
    }
    pub(in crate::studio) fn sway_layout_refusal(&self) -> Option<&'static str> {
        let m = self.sway_chosen();
        let keys = m.is_some_and(|m| m.kind == Kind::Key);
        (!keys).then_some("Choose a modulator of the kind Keys first")
    }
    /// Draw one of the curves over the keys, or the next one.
    pub(in crate::studio) fn sway_layout(&mut self, which: Option<usize>, d: i32) -> Result<()> {
        use model::keyed::{laid, lay, LAYOUTS};
        if let Some(why) = self.sway_layout_refusal() {
            anyhow::bail!(why);
        }
        let m = self.sway_chosen().context(NONE)?;
        let now = laid(m);
        let step = || {
            Ok(match now {
                Some(i) => cycle(i, d, LAYOUTS.len()),
                None if d < 0 => LAYOUTS.len() - 1,
                None => 0,
            })
        };
        let next = match which {
            Some(next) => next,
            None => choices::choose(now, LAYOUTS.len(), |i| LAYOUTS[i], step)?,
        };
        let id = m.id;
        self.sway_ready(false)?;
        self.sway.step = 0;
        self.sway_edit(|all| {
            lay(all.get_mut(id).context(NONE)?, next);
            Ok(())
        })?;
        self.status = format!("{} over the keys   •   Ctrl+Z to undo", LAYOUTS[next]);
        Ok(())
    }
    /// How many voices the picture of a spread shows: those that the track's
    /// instrument stacks, or eight.
    pub fn sway_stack(&self) -> usize {
        let owner = self.sway_owner();
        let track = match owner {
            Some(Owner::Track(i)) => self.now.session.tracks.get(i),
            _ => None,
        };
        let lane = track.and_then(|t| t.lane.within(self.sway_way().path()));
        let patch = lane.and_then(|l| l.sequence.as_ref()?.patch.as_ref());
        let voices = patch.and_then(|p| p.get("stack.voices"));
        voices.map(|v| v as usize).filter(|n| *n > 1).unwrap_or(8)
    }

    pub(super) fn sway_point_refusal(&self, more: bool) -> Option<&'static str> {
        let m = self.sway_chosen()?;
        let most = m.rows().map_or(0, |r| r.most);
        if !m.drawn() {
            return Some("Only a drawn curve has points");
        }
        match more {
            true => (m.used() >= most).then_some("The curve has as many points as it can"),
            false => (m.used() <= 2).then_some("A curve keeps two points"),
        }
    }
    /// Halfway to the point behind the chosen one, on the curve.
    pub(super) fn sway_point_add(&mut self) -> Result<()> {
        let m = self.sway_chosen().context(NONE)?;
        let (id, at, n) = (m.id, self.sway_step(), m.used());
        let here = m.point(at)[0];
        let next = if at + 1 < n { m.point(at + 1)[0] } else { 1. };
        let place = if next > here {
            (here + next) / 2.
        } else {
            here / 2.
        };
        let mut new = 0;
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            new = m.point_add(place, None).context("There is no room")?;
            Ok(())
        })?;
        self.sway.step = new;
        self.status = format!("Point {} added", new + 1);
        Ok(())
    }
    pub(super) fn sway_point_remove(&mut self) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        let at = self.sway_step();
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            ensure!(m.point_remove(at), "A curve keeps two points");
            Ok(())
        })?;
        self.sway.step = at.saturating_sub(1);
        self.status = "Point removed   •   Ctrl+Z to undo".into();
        Ok(())
    }
    /// The point under the pointer.
    fn sway_point_at(&self, h: Hit, x: f32, y: f32) -> Option<usize> {
        let m = self.sway_chosen()?;
        let far = |i: usize| {
            let [place, level, _] = m.point(i);
            let (px, py) = (h.x + h.w * place, h.y + h.h * (1. - level));
            (px - x).powi(2) + (py - y).powi(2)
        };
        let near = (0..m.used()).min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
        (far(near) <= NEAR * NEAR).then_some(near)
    }
    /// Take a point, bend the line with Ctrl, or add a point where there is
    /// none.
    pub(super) fn sway_point_press(&mut self, h: Hit, x: f32, y: f32) -> Result<()> {
        let across = ((x - h.x) / h.w.max(1.)).clamp(0., 1.);
        let up = 1. - ((y - h.y) / h.h.max(1.)).clamp(0., 1.);
        let near = self.sway_point_at(h, x, y);
        let m = self.sway_chosen().context(NONE)?;
        if let Some(i) = near {
            self.sway.step = i;
            return Ok(());
        }
        if self.midi.roll.mods.ctrl {
            let before = (0..m.used()).rev().find(|&i| m.point(i)[0] <= across);
            let i = before.unwrap_or(0);
            let was = m.point(i)[2];
            self.sway.step = i;
            if let Some(Grab::Picture { bend, .. }) = &mut self.sway.grab {
                *bend = Some((y, was));
            }
            return Ok(());
        }
        let refused = self
            .sway_point_refusal(true)
            .or_else(|| self.sway_locked(false))
            .or_else(|| {
                let armed = self.armed();
                armed.then_some("Points cannot be added while curves are written")
            });
        if let Some(why) = refused {
            self.sway.grab = None;
            self.status = why.into();
            return Ok(());
        }
        let id = m.id;
        let (owner, way) = (self.sway_owner().context(NO_TRACKS)?, self.sway_way());
        let all = model::all_mut_in(&mut self.now.session, owner, way).context(NONE)?;
        let new = all.get_mut(id).and_then(|m| m.point_add(across, Some(up)));
        self.sway.step = new.context("There is no room")?;
        if let Some(Grab::Picture { changed, .. }) = &mut self.sway.grab {
            *changed = true;
        }
        // What plays hears of it at once, and it is stored on release.
        self.sway_sync();
        Ok(())
    }
    pub(super) fn sway_point_drag(
        &mut self,
        across: f32,
        up: f32,
        y: f32,
        bend: Option<(f32, f32)>,
    ) {
        let Some(m) = self.sway_chosen() else { return };
        let Some(rows) = m.rows() else { return };
        let at = self.sway_step();
        let first = rows.head + at * rows.each;
        if let Some((from, was)) = bend {
            // Upwards makes the line bulge upwards, whichever way it goes.
            let next = (at + 1).min(m.used() - 1);
            let rises = m.point(next)[1] >= m.point(at)[1];
            let by = (from - y) / 120. * if rises { -1. } else { 1. };
            self.sway_set(first + 2, (was + by).clamp(-1., 1.), Hold::Drag);
            return;
        }
        let mut moved = m.clone();
        moved.point_move(at, across, up);
        let [place, level, _] = moved.point(at);
        self.sway_set(first, place, Hold::Drag);
        self.sway_set(first + 1, level, Hold::Drag);
    }
    pub(super) fn sway_point_erase(&mut self, h: Hit, x: f32, y: f32) -> Result<()> {
        let Some(i) = self.sway_point_at(h, x, y) else {
            self.status = "Right click on a point to remove it".into();
            return Ok(());
        };
        self.sway.step = i;
        self.sway_key(Key::Point(false))
    }

    // ------------------------------------------------- values of the patch

    /// The modules of the patch that offer a value, by identity and name.
    /// Their identity and name, and whether they are on.
    fn sway_offers(&self) -> Vec<(u16, String, bool)> {
        let Some(Owner::Track(i)) = self.sway_owner() else {
            return vec![];
        };
        let t = self.now.session.tracks.get(i);
        let l = t.and_then(|t| t.lane.within(self.sway_way().path()));
        let nodes = l.map(|l| &l.modular.nodes);
        let all = nodes.into_iter().flatten().enumerate();
        let mine = all.filter(|(_, n)| n.kind == audio::modular::Kind::ValueOut);
        mine.map(|(at, n)| match n.name.as_str() {
            "" => (n.id, format!("Value out {}", at + 1), n.on),
            name => (n.id, name.into(), n.on),
        })
        .collect()
    }
    /// What the setting for that shows.
    pub(super) fn sway_offered(&self, m: &Modulator) -> String {
        let all = self.sway_offers();
        match m.offered() {
            // The oldest one that is on, as the engine has it.
            None => match all.iter().filter(|x| x.2).min_by_key(|x| x.0) {
                Some((_, name, _)) => format!("First, {name}"),
                None => "None in the patch".into(),
            },
            Some(id) => match all.into_iter().find(|x| x.0 == id) {
                Some((_, name, _)) => name,
                None => "Gone".into(),
            },
        }
    }
    /// The next one of them, as the value of that setting.
    pub(super) fn sway_offer(&self, m: &Modulator, d: i32) -> Result<f32> {
        let all = self.sway_offers();
        let now = m.offered();
        let at = now.and_then(|id| all.iter().position(|x| x.0 == id));
        let name = |i: usize| match i.checked_sub(1) {
            None => choices::Row::new("The first that is on"),
            Some(i) => choices::Row::new(&all[i].1).id(all[i].0),
        };
        let next = choices::pick(at.map_or(0, |i| i + 1), d, all.len() + 1, name)?;
        Ok(next.checked_sub(1).map_or(0., |i| f32::from(all[i].0) + 1.))
    }

    // -------------------------------------------------- knobs of the project

    /// Turn the knob that the chosen modulator reads, or write it to a curve.
    pub(super) fn sway_knob(&mut self, v: f32) {
        let Some(m) = self.sway_chosen().filter(|m| m.kind == Kind::Global) else {
            return;
        };
        let to = Param::Global(m.param(0) as u8);
        if self.armed() {
            self.take_hold(Owner::PROJECT, to, v, Hold::Drag);
            return;
        }
        if auto::write(&mut self.now.session, Owner::PROJECT, &to, v).is_ok() {
            if let Some(play) = self.handplay.sounding(&self.play) {
                play.tweak_modulator(Owner::PROJECT, &to, v);
            }
        }
    }
    /// Where the knob stands that a modulator reads.
    pub fn sway_project_knob(&self, m: &Modulator) -> f32 {
        let to = Param::Global(m.param(0) as u8);
        self.param_now(Owner::PROJECT, &to).unwrap_or(0.)
    }
    /// Give the knob a name of its own.
    pub(in crate::studio) fn sway_knob_name(&mut self, knob: usize, name: &str) -> Result<()> {
        let name: String = name.chars().take(session::globals::MAX_NAME).collect();
        let base = self.now.clone();
        let k = self.now.session.globals.knob_mut(knob);
        k.context("There is no such knob")?.name = name;
        self.commit(base);
        Ok(())
    }
    /// Ask for that name.
    pub(in crate::studio) fn sway_knob_ask(&mut self) -> Result<()> {
        if let Some(why) = self.sway_knob_refusal() {
            anyhow::bail!(why);
        }
        let knob = self.sway_chosen().map_or(0, |m| m.param(0) as usize);
        let name = self.now.session.globals.name(knob);
        let what = entry::What::Knob(knob);
        self.enter(
            what,
            "Name of the knob",
            name,
            "All tracks see it under this name",
        );
        Ok(())
    }
    pub(in crate::studio) fn sway_knob_refusal(&self) -> Option<&'static str> {
        let global =
            self.sway_strip() && self.sway_chosen().is_some_and(|m| m.kind == Kind::Global);
        if !global {
            return Some("Choose a modulator of the kind Project knob first");
        }
        self.sway_locked(false)
    }

    // ------------------------------------------------ cards of sound devices

    /// A setting on the card of a sound device on the Devices tab.
    pub(super) fn sway_card(&self, at: u8, param: u8) -> Option<(Owner, Param)> {
        let m = self.lane()?.sound.module(at as usize)?;
        let to = Param::Module {
            module: m.id,
            kind: m.kind,
            param,
        };
        Some((Owner::Track(self.now.track), self.on_track(to)))
    }
}

/// Whether the values of its voices come from a formula.
pub fn formed(m: &Modulator) -> bool {
    use model::spreads::{way, AMOUNTS, CURVE};
    if m.kind == Kind::Key {
        return !m.drawn();
    }
    m.kind == Kind::Stack && ![AMOUNTS, CURVE].contains(&way(&m.params))
}
/// The value of each voice of a stack, as the engine has them.
pub fn stacked(m: &Modulator, count: usize) -> Vec<f32> {
    model::spreads::picture(&m.params, seed(m.id), count)
}
/// What a modulator will do, as levels from left to right, for those that can
/// say so beforehand. Steps, stages and points are drawn in their own way.
pub fn forecast(m: &Modulator, points: usize) -> Option<Vec<f32>> {
    use kernel::{Moment, State, Struck, Tag};
    let p = &m.params;
    let fs = RATE as f64;
    // Frames in the picture, and when its key comes up.
    let ms = |i: usize| p[i] as f64 * fs / 1000.;
    let cycle = |clock: usize, rate: usize, length: usize| match p[clock] {
        x if x >= 0.5 => kernel::Lengths::beats(p[length]) * fs / 2.,
        _ => fs / p[rate] as f64,
    };
    let (all, gate) = match m.kind {
        Kind::Lfo => (cycle(1, 2, 3) * 2., f64::MAX),
        Kind::Random => (cycle(0, 1, 2) * 12., f64::MAX),
        Kind::Adsr | Kind::Ahdsr => {
            let (end, delay) = if m.kind == Kind::Adsr { (3, 6) } else { (4, 7) };
            let up: f64 = (0..end)
                .filter(|i| m.kind.specs()[*i].name != "Sustain")
                .map(ms)
                .sum();
            let up = up
                + if p[delay] > model::LEAST {
                    ms(delay)
                } else {
                    0.
                };
            let held = (up + ms(end)) * 0.25;
            (up + held + ms(end), up + held)
        }
        Kind::Gate => {
            let gate = ms(0) * 1.3 + fs / 100.;
            (gate + ms(1) * 1.3 + fs / 100., gate)
        }
        Kind::Scan => (cycle(2, 3, 4) * 2., f64::MAX),
        Kind::Vibrato => (ms(5) + ms(6) + cycle(2, 3, 4) * 4., f64::MAX),
        // Two whole pairs of parts, one of which is late.
        Kind::Swung => {
            let pair = if p[4] >= 0.5 { 1. } else { 0.5 };
            let beats = kernel::Lengths::beats(p[1]).max(pair);
            (beats * 2. * fs / 2., f64::MAX)
        }
        Kind::After => {
            let whole = ms(0) + ms(1) + ms(2);
            (whole * 1.2, whole * 0.1)
        }
        Kind::Ramp => {
            let len = if p[1] >= 0.5 {
                kernel::Lengths::beats(p[3]) * (p[4] as f64 + 1.) * fs / 2.
            } else {
                ms(2)
            };
            let times = if p[8] >= 0.5 { 2.5 } else { 1.25 };
            let delay = if p[5] > model::LEAST { ms(5) } else { 0. };
            (delay + len * times, f64::MAX)
        }
        _ => return None,
    };
    let mut s = State::default();
    // Without fading in, which would take the picture's whole width.
    let mut p = p.clone();
    match m.kind {
        Kind::Lfo => p[8] = model::LEAST,
        Kind::Random => p[5] = 0.,
        // From its own beginning, wherever that is in the song.
        Kind::Ramp => p[0] = 1.,
        Kind::Scan => p[8] = model::LEAST,
        _ => {}
    }
    // One that reads a wavetable of the project shows what is in it.
    let table = m.waves.as_ref().and_then(|w| w.table());
    let table = table.as_deref();
    let step = all / points as f64;
    let mut out = Vec::with_capacity(points);
    let mut held = false;
    for i in 0..points {
        let at = step * i as f64;
        let now = Moment {
            frame: at,
            beat: at * 2. / fs,
            tempo: 2. / fs,
            bend: 0.,
        };
        let dt = if i == 0 { 0. } else { step as f32 };
        s.advance_on(table, m.kind, &p, &now, dt, &[]);
        if i == 0 {
            let note = Struck {
                slice: [0.6, -0.3, 0.2],
                touch: [1., 0.],
                lift: None,
                stack: [0; 2],
                key: 60.,
                velocity: 1.,
                seed: 1,
                carry: Default::default(),
            };
            s.strike(m.kind, &p, &note, m.id as u32);
            s.tell(Tag::default());
            held = true;
        }
        if held && at >= gate {
            s.lift(m.kind, &p, None);
            held = false;
        }
        if !m.kind.feeds().is_empty() {
            s.join(m.kind, &p, &[0.; 4], [false; 4], &now, 0);
        }
        out.push(match table {
            Some(_) => {
                let mut all = [0.; 1];
                s.give_on(table, m.kind, &p, &now, seed(m.id), &mut all);
                all[0]
            }
            None => s.read(m.kind, &p, &now, seed(m.id))[0],
        });
    }
    Some(out)
}
/// The engine's own numbers for the random shapes.
fn seed(id: u16) -> u32 {
    session::notefx::hash(id as u64, 0x5EED) as u32
}
