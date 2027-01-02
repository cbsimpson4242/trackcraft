// SPDX-License-Identifier: GPL-3.0-or-later
//! Less motion, for eyes that do not bear it. What moves by itself and not by a
//! hand asks here first: a view goes from page to page with the playhead and is
//! not pulled along, and it stops where a finger lets go of it. Levels and the
//! playhead still move, as they are what is shown.
use super::*;

impl Studio {
    /// How the view goes with the playhead.
    pub(in crate::studio) fn follows(&self) -> Follow {
        match (self.prefs.set.follow, self.prefs.set.less_motion) {
            (Follow::Smooth, true) => Follow::Page,
            (how, _) => how,
        }
    }
    /// A view may go on after the hand that moved it.
    pub(in crate::studio) fn runs_on(&self) -> bool {
        !self.prefs.set.less_motion
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{
        shell_tests::{find, see, wide},
        touch::tests::hand,
    };
    use std::time::Duration;

    /// Whether the tracks go on after a flick.
    fn flicked(a: &mut Studio, t: u64) -> Result<bool> {
        a.first = 0;
        see(a);
        let h = find(a, Select(3));
        let (x, y) = (h.x + 30., h.y + 8.);
        let (b, c, d) = (t + 20, t + 40, t + 45);
        let (up, far) = (y - 40., y - 90.);
        let text = format!(
            "{t} down finger 1 {x} {y}\n{b} move finger 1 {x} {up}\n\
             {c} move finger 1 {x} {far}\n{d} up finger 1 {x} {far}"
        );
        hand(a, &text)?;
        let on = a.touch.active();
        for k in 0..250 {
            a.touch_tick(Duration::from_millis(t + 50 + k * 16))?;
        }
        Ok(on)
    }
    #[test]
    fn less_motion_turns_pages_and_stops_where_a_finger_lets_go() -> Result<()> {
        let mut a = wide(40)?;
        a.prefs.set.follow = Follow::Smooth;
        assert_eq!(a.follows(), Follow::Smooth);
        assert!(flicked(&mut a, 0)?, "a view goes on after a flick");
        a.prefs.set.less_motion = true;
        assert_eq!(a.follows(), Follow::Page);
        assert!(!flicked(&mut a, 10_000)?, "it goes on with less motion");
        // Off stays off.
        a.prefs.set.follow = Follow::Off;
        assert_eq!(a.follows(), Follow::Off);
        // The page has a switch for it.
        a.open_settings()?;
        see(&mut a);
        let i = a.panel.tools.iter().position(|t| t.label == "Motion").unwrap();
        assert_eq!(a.panel.tools[i].value, "Less");
        a.settings_tool(i, 1)?;
        assert!(!a.prefs.set.less_motion);
        Ok(())
    }
}
