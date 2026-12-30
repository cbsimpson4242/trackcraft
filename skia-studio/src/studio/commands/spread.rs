// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys of a histogram in the inspector, and the same three controls by name
//! for whatever is selected. What each does is in `inspector/spread.rs`.
use super::*;
use inspector::spread::Dial;

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    macro_rules! turn {
        ($id:literal, $key:literal, $name:literal, $about:literal, $dial:ident, $d:literal) => {
            r.add($id, &[$key], $name, $about, Call(|a| a.spread_step(Dial::$dial, $d))).repeats().when(Studio::spread_refusal)
        };
    }
    r.section("Histograms", Context::Spread, 0);
    turn!("spread.up", "Right", "Raise centre", "Move all values of the histogram up together", Centre, 1);
    turn!("spread.down", "Left", "Lower centre", "Move all values of the histogram down together", Centre, -1);
    turn!("spread.wider", "Shift+Right", "Wider spread", "Move the values away from their centre", Width, 1);
    turn!("spread.closer", "Shift+Left", "Narrower spread", "Draw the values together towards their centre", Width, -1);
    turn!("spread.wilder", "Ctrl+Right", "More chaos", "Let chance move each value farther", Chaos, 1);
    turn!("spread.calmer", "Ctrl+Left", "Less chaos", "Let chance move each value less far", Chaos, -1);
    r.add("spread.type", &["Enter", "Keypad Enter"], "Type centre, spread and chaos", "Type the three numbers of this histogram", Call(|a| a.spread_ask(None)))
        .when(Studio::spread_refusal);
    r.add("spread.reseed", &["N"], "New seed", "Let chance fall differently. The same seed always gives the same values", Call(|a| a.spread_reseed(1)))
        .when(Studio::spread_refusal);
    r.add("spread.drop", &["Esc"], "Give up the change", "Put every value back where it was, or leave the inspector if nothing is being changed", Call(Studio::spread_escape));

    r.section("Values of the selection", Context::Global, 0);
    r.add("values.centre", &[], "Centre of the selection", "Type where the average of the selected notes, events or clips goes. The rest moves along", Call(|a| a.spread_ask(Some(Dial::Centre))))
        .when(Studio::spread_refusal);
    r.add("values.spread", &[], "Spread of the selection", "Type by how much the selected values are drawn together or apart", Call(|a| a.spread_ask(Some(Dial::Width))))
        .when(Studio::spread_refusal);
    r.add("values.chaos", &[], "Chaos in the selection", "Type how far chance may move each of the selected values", Call(|a| a.spread_ask(Some(Dial::Chaos))))
        .when(Studio::spread_refusal);
    r.add("values.histograms", &[], "Show or hide histograms", "Show in the inspector how the values of a selection are spread, or hide that", Call(Studio::spread_toggle));
}

impl Studio {
    /// Every other action keeps what a histogram is being turned to first. Only
    /// typing leaves it open.
    pub(super) fn spread_yields(&mut self, to: Context) -> Result<()> {
        match to {
            Context::Spread | Context::Text | Context::List => Ok(()),
            _ => self.spread_finish(),
        }
    }
}
