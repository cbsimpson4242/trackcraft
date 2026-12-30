// SPDX-License-Identifier: GPL-3.0-or-later
//! Which panels are on show and how large they are. There are three layouts,
//! each with sizes of its own, kept for every open project and in the stored
//! workspaces.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// The arrangement above, a panel below.
    #[default]
    Arrange,
    /// The mixer in place of both.
    Mix,
    /// A tall panel for notes, clips and devices under a strip of arrangement.
    Edit,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Arrange => "Arrange",
            Self::Mix => "Mix",
            Self::Edit => "Edit",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Sizes {
    /// The panel at the left, and its width.
    side: bool,
    width: f32,
    /// Height of the panel below. Zero is automatic.
    dock: f32,
}
impl Default for Sizes {
    fn default() -> Self {
        Self {
            side: true,
            width: WIDTH,
            dock: 0.,
        }
    }
}
const WIDTH: f32 = 184.;
const NARROW: f32 = 168.;
const WIDE: f32 = 340.;
/// What is left of the panel at the left while it is hidden.
const RAIL: f32 = 16.;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    pub kind: Kind,
    sizes: [Sizes; 3],
    /// The mixer shows a strip for each stem type.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stems: bool,
    /// What else the mixer shows.
    #[serde(skip_serializing_if = "strips::Look::plain")]
    pub strips: strips::Look,
}
impl Layout {
    pub fn valid(&self) -> bool {
        let sizes = self.sizes.iter();
        self.strips.valid()
            && { sizes }.all(|s| (NARROW..=WIDE).contains(&s.width) && (0. ..=8192.).contains(&s.dock))
    }
    fn now(&self) -> &Sizes {
        &self.sizes[self.kind as usize]
    }
    fn now_mut(&mut self) -> &mut Sizes {
        &mut self.sizes[self.kind as usize]
    }
    /// The mixer has the whole window.
    pub fn mixing(&self) -> bool {
        self.kind == Kind::Mix
    }
    pub fn side_open(&self) -> bool {
        self.now().side
    }
    /// Width of the panel at the left, whether it is shown or not.
    pub fn side(&self) -> f32 {
        self.now().width
    }
    /// Width that is taken at the left.
    pub fn left(&self) -> f32 {
        if self.side_open() {
            self.now().width
        } else {
            RAIL
        }
    }
    pub(super) fn show_side(&mut self, on: bool) {
        self.now_mut().side = on;
    }
    pub(super) fn set_side(&mut self, width: f32) {
        // Pulled far enough to the left, it closes.
        let s = self.now_mut();
        s.side = width > NARROW * 0.6;
        s.width = width.clamp(NARROW, WIDE);
    }
    /// Least height of the arrangement.
    pub fn least(&self) -> f32 {
        match self.kind {
            Kind::Edit => 210.,
            _ => crate::workspace::ARRANGE_MIN,
        }
    }
}

impl Studio {
    pub fn layout_show(&mut self, kind: Kind) -> Result<()> {
        self.release()?;
        if self.library_active() {
            self.library_close()?;
        }
        self.windows.asks(kind);
        self.layout.now_mut().dock = self.panel.dock;
        let first = kind == Kind::Edit && self.layout.sizes[Kind::Edit as usize].dock == 0.;
        self.layout.kind = kind;
        if first {
            // As tall as it can be until someone says otherwise.
            self.layout.now_mut().dock = 8192.;
        }
        self.panel.dock = self.layout.now().dock;
        match kind {
            Kind::Mix => self.arrange.focus = false,
            // The pages of a sound device and of the patch are editors, too.
            Kind::Edit if !matches!(self.tab, Tab::Notes | Tab::Devices | Tab::Tools(6 | 11)) => {
                self.action(Action::Tab(Tab::Notes))?
            }
            _ => {}
        }
        self.refresh_tools(self.desk.height);
        self.reveal_row(session::folders::Row::Track(self.now.track));
        self.status = format!("{} layout", kind.name());
        Ok(())
    }
    /// The layout as it is now, to be stored.
    pub(super) fn layout_kept(&self) -> Layout {
        let mut l = self.layout.clone();
        l.now_mut().dock = self.panel.dock;
        l
    }
    pub(super) fn layout_take(&mut self, l: Layout) {
        self.layout = l;
        self.panel.dock = self.layout.now().dock;
    }
    /// Hide or show the panel at the left.
    pub fn layout_side(&mut self) -> Result<()> {
        let on = !self.layout.side_open();
        self.layout.show_side(on);
        self.inspector.focus &= on;
        self.status = if on {
            "Inspector shown"
        } else {
            "Inspector hidden"
        }
        .into();
        Ok(())
    }
    /// The divider above the lower panel, by keys.
    pub fn dock_step(&mut self, d: i32) -> Result<()> {
        if self.pane_grow(d) {
            return Ok(());
        }
        ensure!(
            !self.layout.mixing(),
            "The mixer has the whole window. Another layout has panels"
        );
        let now = self.panel.effective.max(1.);
        self.panel.dock = (now + d as f32 * 24.).clamp(216., self.panel.limit.max(216.));
        self.refresh_tools(self.desk.height);
        self.reveal_row(session::folders::Row::Track(self.now.track));
        self.status = format!("Lower panel {:.0} high", self.panel.effective);
        Ok(())
    }
    pub fn side_step(&mut self, d: i32) -> Result<()> {
        let width = self.layout.side() + d as f32 * 16.;
        self.layout.show_side(true);
        self.layout.set_side(width.max(NARROW));
        self.status = format!("Inspector {:.0} wide", self.layout.side());
        Ok(())
    }
    /// The wheel over the arrangement, the inspector or the mixer. False leaves
    /// it to whatever else is there.
    pub fn shell_wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> bool {
        use crate::workspace::{FOOT, HEAD, TOP};
        let height = self.desk.height - self.piano_room();
        let mixing = self.layout.mixing();
        let split = match mixing {
            true => height - FOOT,
            false => height - FOOT - self.panel.effective,
        };
        if y < TOP || y > height - FOOT {
            return false;
        }
        let left = self.layout.left();
        if y < split && x < left {
            self.inspect_wheel(up);
            return true;
        }
        if mixing || y >= split && self.tab == Tab::Mixer {
            if !self.row_wheel(x, y, across, up) {
                self.mixer_wheel(across, up);
            }
            return true;
        }
        y < split
            && (self.arrange_wheel(x < left + 1. + HEAD, y, across, up)
                || self.arrange_zoom(x, y, 1.5f64.powf(-up as f64)))
    }
    /// Give the keys to the arrangement, or back to the panel below.
    pub fn switch_focus(&mut self) -> Result<()> {
        self.release()?;
        if self.pane_next() {
            return Ok(());
        }
        if self.layout.mixing() {
            self.inspector.focus = !self.inspector.focus && self.layout.side_open();
        } else {
            let on = !self.arrange.focus;
            self.inspector.focus = false;
            self.arrange.focus = on;
        }
        self.status = match (self.arrange.focus, self.inspector.focus) {
            (true, _) => "Keys go to the arrangement",
            (_, true) => "Keys go to the inspector",
            _ => "Keys go to the panel",
        }
        .into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_keeps_its_own_sizes() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.refresh_tools(900.);
        let auto = a.panel.effective;
        a.dock_step(-1)?;
        assert_eq!(a.panel.effective, auto - 24.);
        a.side_step(2)?;
        a.layout_show(Kind::Edit)?;
        assert_eq!((a.tab, a.layout.side()), (Tab::Devices, WIDTH));
        assert!(a.panel.effective > auto + 100.);
        a.layout_side()?;
        assert_eq!(a.layout.left(), RAIL);
        a.layout_show(Kind::Mix)?;
        assert!(a.layout.side_open() && a.dock_step(1).is_err());
        a.layout_show(Kind::Arrange)?;
        assert_eq!(a.panel.effective, auto - 24.);
        assert_eq!(a.layout.side(), WIDTH + 32.);
        // The divider can be pulled to the edge and brought back.
        a.layout.set_side(20.);
        assert!(!a.layout.side_open() && a.layout.valid());
        a.layout_side()?;
        assert_eq!(a.layout.side(), NARROW);
        a.layout_show(Kind::Edit)?;
        assert!(!a.layout.side_open());
        let kept = serde_json::to_string(&a.layout_kept())?;
        let mut b = Studio::new(None)?;
        b.layout_take(serde_json::from_str(&kept)?);
        assert_eq!(b.layout_kept(), a.layout_kept());
        Ok(())
    }
}
