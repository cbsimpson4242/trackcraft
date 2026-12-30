// SPDX-License-Identifier: GPL-3.0-or-later
//! What is on show moves with two fingers, or with one in a list. A pinch
//! zooms time and height each by its own direction, and what was between the
//! fingers stays there. After a flick the view runs on until it comes to rest,
//! reaches its end or is caught.
use super::*;
use crate::touch::{
    gestures::{Pinch, FLICK},
    inertia::Fling,
};

/// A view that fingers move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    /// There is none here.
    #[default]
    None,
    /// The arrangement and the graph of the automation page.
    Lanes,
    /// The names beside it, which only go up and down.
    Heads,
    Notes,
    Audio,
    Patch,
    Grid,
    Mixer,
    /// The panel at the left.
    Side,
    /// The row of sound devices.
    Devices,
    /// The list of settings to automate.
    Settings,
    /// A list in the panel below that has several pages.
    Pages,
    /// The palette and the list of shortcuts.
    Overlay,
    /// The list of settings that notes and events can have curves for.
    Curves,
    /// The pages of the help, pictures in the curve window, the browser, and
    /// the list of all devices.
    Help,
    Board,
    Browser,
    Tree,
    /// The start page and the page of templates.
    Front,
}
impl View {
    /// Numbers above this are free for areas that belong to one contact.
    pub const LAST: u32 = 100;
    /// The views of one pane.
    pub const EACH: u32 = 20;
    pub fn number(self) -> u32 {
        self as u32
    }
    fn of(n: u32) -> Self {
        const ALL: [View; 18] = [
            View::Lanes,
            View::Heads,
            View::Notes,
            View::Audio,
            View::Patch,
            View::Grid,
            View::Mixer,
            View::Side,
            View::Devices,
            View::Settings,
            View::Pages,
            View::Overlay,
            View::Curves,
            View::Help,
            View::Board,
            View::Browser,
            View::Tree,
            View::Front,
        ];
        ALL.into_iter()
            .find(|v| v.number() == n % Self::EACH)
            .unwrap_or_default()
    }
}
/// The arrangement as the fingers found it: rows from the top of the first one,
/// and where the fingers were in time and in rows.
#[derive(Clone, Copy, Debug, Default)]
struct Lanes {
    at: f64,
    span: u64,
    zoom: f32,
    row: usize,
    /// How far down in that row, as a share of it.
    within: f32,
}
#[derive(Default)]
pub(super) struct Moving {
    view: View,
    /// The last place between the fingers, and how far they had spread.
    to: (f32, f32),
    spread: (f32, f32),
    lanes: Lanes,
    /// Where the fingers took hold of it, which stays in the list.
    from: (f32, f32),
    fling: Option<Fling>,
    /// Movement that does not make a whole step yet.
    rest: (f32, f32),
    pub grid: (f32, f32),
}
impl Moving {
    pub fn runs(&self) -> bool {
        self.fling.is_some()
    }
    pub fn stop(&mut self) {
        self.fling = None;
    }
    /// A finger came down. True if something was still moving.
    pub fn catch(&mut self) -> bool {
        self.fling.take().is_some()
    }
}
/// Whole steps of a size out of a movement, which keeps the rest.
pub(super) fn whole(rest: &mut f32, by: f32, size: f32) -> i32 {
    *rest += by;
    let n = (*rest / size.max(1.)).trunc();
    *rest -= n * size.max(1.);
    n as i32
}

impl Studio {
    pub(super) fn touch_grasp(&mut self, surface: u32, at: (f32, f32)) {
        let view = View::of(surface);
        let lanes = match view {
            View::Lanes => self.grasp_lanes(at),
            _ => Lanes::default(),
        };
        self.touch.view = Moving {
            view,
            to: at,
            from: at,
            spread: (1., 1.),
            lanes,
            ..Moving::default()
        };
        match view {
            View::Notes => self.view_keep(tools::Editor::Notes, true),
            View::Audio => self.view_keep(tools::Editor::Audio, true),
            View::Lanes => self.view_keep(tools::Editor::Arrange, true),
            _ => {}
        }
    }
    pub(super) fn touch_pan(&mut self, p: &Pinch) {
        let v = &mut self.touch.view;
        let by = (p.to.0 - v.to.0, p.to.1 - v.to.1);
        let more = (p.wider / v.spread.0, p.higher / v.spread.1);
        (v.to, v.spread) = (p.to, (p.wider, p.higher));
        self.touch_by(by, more);
    }
    /// Move by so many units, with things so much wider and higher around the
    /// place between the fingers.
    fn touch_by(&mut self, (dx, dy): (f32, f32), more: (f32, f32)) {
        let (x, y) = self.touch.view.to;
        match self.touch.view.view {
            View::None => {}
            View::Lanes => self.pan_lanes(),
            View::Heads => {
                let high = self.arrange.heights.get(self.first).copied().unwrap_or(40.);
                let n = whole(&mut self.touch.view.rest.1, -dy, high.max(8.));
                if self.strand_wheel(y, -n as f32) {
                    return;
                }
                self.first = (self.first as i64 + n as i64).max(0) as usize;
                self.arrange_refresh();
            }
            View::Notes => {
                let grid = self.roll_grid();
                let roll = &mut self.midi.roll;
                if more.0 != 1. {
                    roll.zoom(grid, 1. / more.0 as f64, x);
                }
                if more.1 != 1. {
                    let row = roll.row_height();
                    roll.stretch(grid, row * (more.1 - 1.), y);
                }
                let keys = dy / roll.row_height();
                roll.scroll(grid, -dx as f64 / grid.w as f64 * roll.span(), keys);
                roll.follow = false;
            }
            View::Audio => self.audio_by(dx, more.0, x),
            View::Patch => {
                let by = more.0.max(more.1);
                let by = if by > 1. { by } else { more.0.min(more.1) };
                self.patch.zoom(by, x, y);
                self.patch.pan(-dx, -dy);
            }
            View::Grid => self.touch_scroll_grid(dx, dy),
            View::Mixer => {
                let wide = |h: &Hit| match h.action {
                    Strip(mixer::Part::Select(_)) => Some(h.w),
                    _ => None,
                };
                let w = self.hits.iter().find_map(wide).unwrap_or(80.);
                let n = whole(&mut self.touch.view.rest.0, -dx, w);
                self.mixer_wheel(n as f32, 0.);
            }
            View::Side => {
                let n = whole(&mut self.touch.view.rest.1, dy, 22.);
                if n != 0 {
                    self.inspect_wheel(n as f32);
                }
            }
            View::Devices => {
                let n = whole(&mut self.touch.view.rest.0, -dx, 120.);
                if n != 0 {
                    let _ = self.device_press(device::Part::Scroll(n), x, y);
                }
            }
            View::Settings => {
                let n = whole(&mut self.touch.view.rest.1, -dy, 22.);
                if n != 0 {
                    let _ = self.curve_part(envelope::Part::Turn(n), 1);
                }
            }
            View::Pages => {
                // Sideways or up, whichever it is more of.
                let by = if dx.abs() > dy.abs() { dx } else { dy };
                let n = whole(&mut self.touch.view.rest.1, -by, 150.);
                self.library_turn(n);
            }
            View::Curves => {
                let n = whole(&mut self.touch.view.rest.1, -dy, 22.);
                if n != 0 {
                    let _ = self.carried_find_key(envelope::Key::Lane(n));
                }
            }
            View::Help | View::Board | View::Browser | View::Tree | View::Front => {
                let at = self.touch.view.from;
                let part = self.hit(at.0, at.1).map(|h| h.action);
                use templates::Part as T;
                // As far as a step of the wheel moves each of them.
                let step = match (self.touch.view.view, part) {
                    (View::Help, Some(Action::Help(help::Part::Row(_)))) => 72.,
                    (View::Board, _) => 60.,
                    (View::Browser, _) => 66.,
                    (View::Tree, _) => 44.,
                    (View::Front, Some(Action::Start(_))) => 90.,
                    (View::Front, Some(Action::Stock(T::Gone(_) | T::Restore(_)))) => 84.,
                    (View::Front, _) => 166.,
                    _ => 24.,
                };
                let n = whole(&mut self.touch.view.rest.1, dy, step) as f32;
                if n != 0. {
                    let _ = self.help_wheel(at.0, at.1, n)
                        || self.curves_wheel(at.0, at.1, n)
                        || self.browser_wheel(at.0, at.1, n)
                        || self.nest_wheel(at.0, at.1, n)
                        || self.start_wheel(at.0, at.1, n)
                        || self.stock_wheel(at.0, at.1, n);
                }
            }
            View::Overlay => {
                let n = whole(&mut self.touch.view.rest.1, dy, 78.);
                if n != 0 {
                    self.overlay_wheel(n as f32);
                }
            }
        }
    }
    pub(super) fn touch_scroll_grid(&mut self, dx: f32, dy: f32) {
        let (w, h) = self.grid_steps();
        let across = whole(&mut self.touch.view.grid.0, -dx, w);
        let down = whole(&mut self.touch.view.grid.1, -dy, h);
        if (across, down) != (0, 0) {
            self.grid_scroll(across, down);
        }
    }
    /// The fingers lift at a speed, in units a second.
    pub(super) fn touch_drop(&mut self, speed: (f32, f32)) {
        let now = self.touch.now;
        let density = self.touch.gestures.density;
        let v = &mut self.touch.view;
        if v.view != View::None {
            v.fling = Fling::new(speed, FLICK, density, now);
        }
    }
    /// A view goes on after a flick.
    pub(super) fn touch_run_on(&mut self) {
        let now = self.touch.now;
        let v = &mut self.touch.view;
        let Some(f) = &mut v.fling else { return };
        let Some((dx, dy)) = f.step(now) else {
            v.fling = None;
            return;
        };
        v.to = (v.to.0 + dx, v.to.1 + dy);
        self.touch_by((dx, dy), (1., 1.));
    }

    // ---------------------------------------------------------- arrangement

    /// Time and row below a place.
    fn grasp_lanes(&self, (x, y): (f32, f32)) -> Lanes {
        let Some(h) = self.field().or(self.ruler()) else {
            return Lanes::default();
        };
        let share = ((x - h.x) / h.w.max(1.)) as f64;
        let down = (y - h.y).max(0.) + self.arrange.above(self.first);
        let row = self.arrange.row_at(down);
        let row = row.unwrap_or(self.arrange.heights.len().saturating_sub(1));
        let high = self.arrange.heights.get(row).copied().unwrap_or(1.);
        Lanes {
            at: self.start as f64 + share * self.span as f64,
            span: self.span,
            zoom: self.arrange.zoom,
            row,
            within: (down - self.arrange.above(row)) / high.max(1.),
        }
    }
    /// Show what the fingers took hold of where they are now.
    fn pan_lanes(&mut self) {
        let Some(h) = self.field().or(self.ruler()) else {
            return;
        };
        let v = &self.touch.view;
        let (l, to, spread) = (v.lanes, v.to, v.spread);
        let song = self.song();
        let span = (l.span as f64 / spread.0 as f64).round() as u64;
        self.span = span.clamp(480.min(song), song);
        let share = ((to.0 - h.x) / h.w.max(1.)) as f64;
        let start = (l.at - share * self.span as f64).round().max(0.) as u64;
        self.start = start.min(song - self.span);
        let zoom = (l.zoom * spread.1).clamp(arrange::ZOOM.0, arrange::ZOOM.1);
        if zoom != self.arrange.zoom {
            self.arrange.zoom = zoom;
            self.arrange_refresh();
        }
        let high = self.arrange.heights.get(l.row).copied().unwrap_or(0.);
        let top = self.arrange.above(l.row) + l.within * high - (to.1 - h.y);
        // Rows begin at the top, so the nearest one does.
        let mut first = 0;
        while first + 1 < self.arrange.heights.len()
            && self.arrange.above(first) + self.arrange.heights[first] / 2. < top
        {
            first += 1;
        }
        self.first = first;
        self.arrange_refresh();
    }
}
