// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finger means. Its middle is known to a millimetre at best, and it
//! covers what it points at, so a small control takes fingers from around it,
//! as far as nothing else is there. The picture stays as it is.
use super::{views::View, *};

/// Every control takes a finger over at least so much of the glass, in
/// millimetres.
pub const REACH: f32 = 9.;

/// Places that lie below others. A small control on top of them comes first.
pub(super) fn ground(a: Action) -> bool {
    use arrange::Part as A;
    use strands::Part as S;
    match a {
        Clip(..) | Select(_) | Seek | Curve => true,
        Action::Arrange(part) => matches!(
            part,
            A::Field
                | A::Time
                | A::Flags
                | A::Folder(_)
                | A::Block(..)
                | A::Takes(takes::Part::Take(..))
                | A::Strand(S::Graph(_) | S::Bar(_) | S::Name(_) | S::List)
        ),
        Roll(part) => matches!(
            part,
            roll::Part::Grid | roll::Part::Panel | roll::Part::Velocity | roll::Part::Release | roll::Part::Feel | roll::Part::Ruler
        ),
        Wave(part) => matches!(
            part,
            clip::Part::Wave | clip::Part::Ruler | clip::Part::Markers
        ),
        Action::Event(part) => matches!(
            part,
            events::Part::Area | events::Part::Ruler | events::Part::Marks | events::Part::Clip(..)
        ),
        Action::Carried(part) => matches!(part, carried::Part::Area | carried::Part::List),
        Grid(part) => matches!(
            part,
            launch::Part::Area
                | launch::Part::Cell(..)
                | launch::Part::Rail(..)
                | launch::Part::Lanes
                | launch::Part::Comp(takes::Part::Take(..))
        ),
        Action::Patch(part) => matches!(part, patch::Part::Canvas | patch::Part::Popup),
        Device(part) => matches!(part, device::Part::Plot | device::Part::Row),
        Strip(part) => matches!(part, mixer::Part::Select(_)),
        Action::Inspect(part) => matches!(part, inspector::Part::Panel),
        Action::Curves(part) => {
            use curves::Part as C;
            matches!(part, C::Back | C::Panel | C::Canvas)
        }
        Action::Mixing(part) => matches!(part, colors::Part::Field | colors::Part::Bar),
        Action::Tables(part) => {
            use tables::Part as T;
            !matches!(part, T::Row(_) | T::Do(_))
        }
        Action::Library(part) => {
            use browser::Part as B;
            matches!(part, B::Backdrop | B::Panel)
        }
        Action::Help(part) => {
            use help::Part as H;
            matches!(part, H::Panel | H::Shade | H::Card)
        }
        Action::Nest(part) => matches!(part, nest::Part::List | nest::Part::Pad),
        Overlay(spot) => matches!(spot, crate::bridge::Spot::Backdrop | crate::bridge::Spot::Panel),
        Action::Tempo(part) => matches!(part, pace::Part::Graph | pace::Part::Strip),
        Action::Start(part) => matches!(part, start::Part::Panel),
        Action::Pins(part) => part == pins::Part::Ground,
        Action::Stock(part) => matches!(part, templates::Part::Panel),
        _ => false,
    }
}

impl Studio {
    /// The control that a contact means, and the place on it. A pen means what
    /// is under it.
    pub(super) fn touch_aim(&self, c: &Contact) -> Option<(Hit, (f32, f32))> {
        if let Some(g) = self.touch.glass.filter(|_| c.kind == Kind::Finger) {
            let up = self.pane_up();
            let (x, y) = g.below((c.x, c.y + up))?;
            let y = y - up;
            return self.aim_at((x, y), self.touch.mm(REACH) / g.wide);
        }
        let under = self.hit(c.x, c.y);
        if c.kind != Kind::Finger {
            return under.map(|h| (h, (c.x, c.y)));
        }
        self.aim_at((c.x, c.y), self.touch.mm(REACH))
    }
    /// The same for a finger, where every control is at least so large.
    fn aim_at(&self, (x, y): (f32, f32), want: f32) -> Option<(Hit, (f32, f32))> {
        let mut y = y;
        let mut under = self.hit(x, y);
        let thin = Action::Arrange(arrange::Part::Time);
        if under.is_some_and(|h| h.action == thin) && self.touch_mode() {
            // Time is marked with the tool for it. The thin strip below the
            // bars goes with them, so that a finger can seek.
            y = self.hits.iter().find(|h| h.action == Seek)?.y + 2.;
            under = self.hit(x, y);
        }
        if under.is_some_and(|h| !ground(h.action)) {
            return under.map(|h| (h, (x, y)));
        }
        let near = self.hits.iter().filter_map(|h| {
            let at = self.aim_reach(h, under.as_ref(), (x, y), want)?;
            Some((*h, at))
        });
        let far = |p: (f32, f32)| (p.0 - x).hypot(p.1 - y);
        let best = near.min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
        best.or(under.map(|h| (h, (x, y))))
    }
    /// Where on a control beside it a finger lands, if it is near enough.
    fn aim_reach(
        &self,
        h: &Hit,
        under: Option<&Hit>,
        (x, y): (f32, f32),
        want: f32,
    ) -> Option<(f32, f32)> {
        if ground(h.action) || h.w <= 0. || h.h <= 0. {
            return None;
        }
        // An edge of something large leaves most of it to be taken as well.
        let most = |inner: f32| under.map_or(want, |_| inner / 4.).max(2.);
        let beside = |at: f32, from: f32, len: f32, room: f32, all: f32| {
            let more = ((want - len) / 2.).max(0.);
            let all = if all > 0. { all } else { f32::MAX };
            // What an edge of the window takes away is there on the other side.
            let before = (more + (from + len + more - all).max(0.)).min(room);
            let after = (more + (more - from).max(0.)).min(room);
            let (a, b) = (from - before, from + len + after);
            let inside = len.min(1.) / 2.;
            (at >= a && at < b).then(|| at.clamp(from + inside, from + len - inside))
        };
        let (w, t) = under.map_or((want, want), |u| {
            // Over an open area there is as much room as there is around it.
            let open = |len: f32| if len > want * 4. { want } else { most(len) };
            (open(u.w), open(u.h))
        });
        let at = (
            beside(x, h.x, h.w, w, self.touch.window.0)?,
            beside(y, h.y, h.h, t, self.desk.height)?,
        );
        // Something may lie on top of it there.
        let top = self.hit(at.0, at.1)?;
        (top.action == h.action && self.pane_shows(at.1)).then_some(at)
    }

    /// How a finger works what it means.
    pub(super) fn touch_what(&self, hit: &Hit) -> What {
        use arrange::Part as A;
        // With the audition tool a finger lets slots and results be heard.
        match hit.action {
            Grid(launch::Part::Cell(..) | launch::Part::Play(..)) if self.listening() => {
                return What::Tool(View::Grid);
            }
            Action::Library(browser::Part::Row(_)) if self.listening() => {
                return What::Tool(View::Browser);
            }
            _ => {}
        }
        if self.touch_grips(hit) {
            return What::Grip;
        }
        match hit.action {
            // Panels in front of everything.
            Overlay(crate::bridge::Spot::Row(_)) => What::List(View::Overlay),
            Overlay(crate::bridge::Spot::Panel) => What::List(View::Overlay),
            Overlay(_) | Action::Command(_) | Action::Step(_) | Tab(_) | Focus(_) | Activate(_) => What::Button,
            Select(_) | Action::Arrange(A::Folder(_)) if !self.layout.mixing() => {
                What::List(View::Heads)
            }
            Action::Arrange(A::Strand(strands::Part::Name(_) | strands::Part::List)) => {
                What::List(View::Heads)
            }
            Action::Arrange(A::Strand(strands::Part::Pick(_))) => What::List(View::Heads),
            Strip(mixer::Part::Select(_)) | Select(_) => What::List(View::Mixer),
            Action::Inspect(inspector::Part::Row(_) | inspector::Part::Panel) => {
                What::List(View::Side)
            }
            Device(device::Part::Row | device::Part::Open(_)) => What::List(View::Devices),
            Auto(envelope::Part::Pick(_)) => What::List(View::Settings),
            Action::Help(help::Part::Panel | help::Part::Link(_) | help::Part::Row(_)) => {
                What::List(View::Help)
            }
            Action::Curves(curves::Part::Row(_)) => What::List(View::Board),
            Action::Tables(tables::Part::Row(_)) => What::List(View::Board),
            Action::Library(
                browser::Part::Panel
                | browser::Part::Column(_)
                | browser::Part::Value(..)
                | browser::Part::Row(_),
            ) => What::List(View::Browser),
            Action::Nest(nest::Part::List | nest::Part::Row(_)) => What::List(View::Tree),
            Action::Start(start::Part::Panel | start::Part::Row(_)) => What::List(View::Front),
            Action::Stock(
                templates::Part::Panel | templates::Part::Card(_) | templates::Part::Gone(_),
            ) => What::List(View::Front),
            Clip(..) | Left(..) | Right(..) | FadeIn(..) | FadeOut(..) => What::Tool(View::Lanes),
            Action::Arrange(
                A::Field | A::Block(..) | A::Takes(takes::Part::Take(..)) | A::Time | A::Edge(_),
            )
            | Action::Arrange(A::Strand(strands::Part::Graph(_)))
            | Action::Event(events::Part::Clip(..))
            | Action::Tempo(pace::Part::Graph | pace::Part::Strip)
            | Seek => What::Tool(View::Lanes),
            Curve => What::Tool(View::Lanes),
            Roll(roll::Part::Grid | roll::Part::Velocity | roll::Part::Release | roll::Part::Feel | roll::Part::Ruler) => {
                What::Tool(View::Notes)
            }
            Wave(
                clip::Part::Wave | clip::Part::Ruler | clip::Part::Markers | clip::Part::Brace,
            )
            | Action::Event(events::Part::Area | events::Part::Ruler | events::Part::Marks) => {
                What::Tool(View::Audio)
            }
            // They lie over the notes, or over the events of a clip.
            Action::Carried(carried::Part::Area) if self.roll_ready() => What::Tool(View::Notes),
            Action::Carried(carried::Part::Area) => What::Tool(View::Audio),
            Action::Carried(carried::Part::Pick(_) | carried::Part::List) => {
                What::List(View::Curves)
            }
            Action::Patch(patch::Part::Canvas) => What::Tool(View::Patch),
            // A swipe over them chooses what is heard.
            Grid(launch::Part::Comp(takes::Part::Take(..))) => What::Tool(View::None),
            Grid(
                launch::Part::Area
                | launch::Part::Label(_)
                | launch::Part::GroupLabel(_)
                | launch::Part::RailLabel(_),
            ) => What::List(View::Grid),
            a if button(a) => What::Button,
            _ => What::Tool(View::None),
        }
    }
}
/// It only does something when it is let go.
fn button(a: Action) -> bool {
    match a {
        Play | Stop | Loop | Record | Save | Export | Undo | Redo | Snap | New | Browse => true,
        ZoomIn | ZoomOut | Fit | Split | Duplicate | Delete | ScrollUp | ScrollDown => true,
        Previous | Next | Mute(_) | Solo(_) | ToggleFx(_) | Tool(_) | Cell(_) => true,
        Roll(roll::Part::Do(_) | roll::Part::Tools(_) | roll::Part::RowMute(_)) => true,
        Wave(clip::Part::Do(_)) | Action::Event(events::Part::Do(_)) => true,
        Auto(envelope::Part::Do(_) | envelope::Part::Lane(_)) => true,
        Action::Carried(part) => {
            use carried::Part as C;
            matches!(part, C::Trace(_) | C::Do(_) | C::Turn(_))
        }
        Action::Hand(part) => !matches!(part, tools::Part::Strip),
        Action::Patch(patch::Part::Do(_)) => true,
        Grid(part) => !matches!(
            part,
            launch::Part::Across
                | launch::Part::Down
                | launch::Part::Lanes
                | launch::Part::Comp(takes::Part::Take(..))
        ),
        Action::Project(part) => !matches!(part, projects::Part::Tab(_)),
        Action::Start(_) | Action::Stock(_) => true,
        Action::Rows(part) => !matches!(part, rows::Part::Cell(..)),
        Action::Piano(part) => part != piano::Part::Keys,
        Action::Pins(_) => true,
        Action::Touch(part) => part != Part::Board,
        Device(device::Part::Power(_) | device::Part::Scroll(_)) => true,
        Strip(part) => {
            use mixer::Part as M;
            !matches!(part, M::Bar | M::Insert(..))
        }
        Action::Arrange(part) => {
            use arrange::Part as A;
            use strands::Part as S;
            matches!(
                part,
                A::Fold(_)
                    | A::Clear
                    | A::Takes(
                        takes::Part::Open(..)
                            | takes::Part::Arm(_)
                            | takes::Part::Alone(..)
                            | takes::Part::Mark(..)
                    )
            ) || matches!(part, A::Strand(s) if !matches!(s, S::Edge(_) | S::Bar(_)))
        }
        Action::Inspect(inspector::Part::Fold) => true,
        Action::Curves(part) => part != curves::Part::Canvas,
        Action::Mixing(part) => !matches!(part, colors::Part::Field | colors::Part::Bar),
        Action::Tables(part) => matches!(part, tables::Part::Row(_) | tables::Part::Do(_)),
        Action::Help(part) => !matches!(part, help::Part::Edge),
        Action::Library(part) => part != browser::Part::Bar,
        Action::Window(part) => !matches!(part, windows::Part::Divider(_)),
        Action::Nest(part) => {
            use nest::Part as N;
            matches!(part, N::Fold(_) | N::Power(_) | N::Do(_) | N::PadAdd)
        }
        Sway(part) => {
            use modulation::Part as M;
            !matches!(part, M::Handle(_) | M::Picture | M::Amount(_) | M::Cell(..) | M::Card(..))
        }
        _ => false,
    }
}
