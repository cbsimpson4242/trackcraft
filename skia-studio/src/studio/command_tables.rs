// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for wavetables and the window that makes them.
use super::{Run::Call, *};
use crate::{audio::wavetable::sheet::Fill, studio::tables::Key as K};

#[rustfmt::skip]
pub(super) fn all(r: &mut Rows) {
    use Run::Bench as B;
    r.section("Wavetables", Context::Global, 0);
    r.add("table.edit", &[], "Edit wavetable", "Open a large window for the table of the oscillator, module or modulator with the focus", Call(Studio::tables_open))
        .when(Studio::tables_refusal);
    r.add("table.choose", &[], "Choose wavetable", "Choose among pictures of the tables of the program and those that you saved", Call(Studio::tables_choose))
        .when(Studio::tables_refusal);
    r.add("table.save", &[], "Save wavetable", "Keep the table with the focus in the library, for everything that reads one", Call(Studio::tables_save))
        .when(|a| a.tables_refusal().or_else(|| a.no_library()));

    r.section("Wavetable window", Context::Bench, 0);
    r.add("bench.next", &["Tab"], "Next part of the wavetable window", "Give the keys to the wave, the levels, the phases or the list, one after the other", B(K::Face(1)));
    r.add("bench.previous", &["Shift+Tab"], "Previous part of the wavetable window", "The same the other way round", B(K::Face(-1)));
    for (id, keys, name, about, key) in [
        ("bench.left", "Left", "Place before", "Go to the place of the wave, the harmonic or the table before", K::Across(-1, false)),
        ("bench.right", "Right", "Place after", "Go to the next place of the wave, harmonic or table", K::Across(1, false)),
        ("bench.up", "Up", "Wave or harmonic up", "Raise the wave here, or the level or phase of the harmonic. In the list, go up", K::Up(1, false)),
        ("bench.down", "Down", "Wave or harmonic down", "Lower the wave here, or the level or phase of the harmonic. In the list, go down", K::Up(-1, false)),
        ("bench.up-fine", "Shift+Up", "Wave or harmonic a little up", "The same in small steps", K::Up(1, true)),
        ("bench.down-fine", "Shift+Down", "Wave or harmonic a little down", "The same in small steps", K::Up(-1, true)),
        ("bench.cycle", "Page Down", "Next cycle of the table", "Show the cycle behind this one", K::Frame(1)),
        ("bench.cycle-back", "Page Up", "Previous cycle of the table", "Show the cycle before this one", K::Frame(-1)),
    ] {
        r.add(id, &[keys], name, about, B(key)).repeats();
    }
    r.add("bench.first", &["Home"], "First place of the wave", "Go to the first place, harmonic or table", B(K::Edge(false)));
    r.add("bench.last", &["End"], "Last place of the wave", "Go to the last place, harmonic or table", B(K::Edge(true)));
    r.add("bench.mark", &["M"], "Mark cycle", "Keep this cycle as one end of what is filled. Again, and none is marked", B(K::Mark));
    r.add("bench.zero", &["Delete", "Backspace"], "Wave or harmonic to zero", "Bring the wave here to zero, silence the harmonic, or let it begin like a sine", B(K::Zero));
    r.add("bench.add", &["A"], "Add cycle", "Put a copy of this cycle behind it", B(K::More)).repeats();
    r.add("bench.remove", &["X"], "Remove cycle", "Take this cycle out of the table", B(K::Less)).repeats();
    r.add("bench.fade", &["F"], "Fill cycles by cross-fade", "Every cycle between this and the marked one becomes a mixture of both", B(K::Fill(Fill::Crossfade)));
    r.add("bench.spectrum", &["G"], "Fill cycles by spectrum", "Every cycle between this and the marked one gets levels and phases on the way from one to the other", B(K::Fill(Fill::Spectrum)));
    r.add("bench.even", &["N"], "Normalize cycles", "Every cycle reaches full scale", B(K::Even));
    r.add("bench.centre", &["O"], "Remove constant part", "Every cycle swings around zero", B(K::Centre));
    r.add("bench.start", &["P"], "Begin cycles alike", "Turn every cycle so that its first harmonic begins at zero and rises. The shapes stay", B(K::Start));
    r.add("bench.agree", &["H"], "Align phases", "Give each harmonic one phase in all cycles, so that none cancel between two of them. The shapes change", B(K::Agree));
    r.add("bench.new", &["W"], "New wavetable", "Begin with one cycle of a sine", B(K::New));
    r.add("bench.formula", &["E"], "Wavetable from expression", "Type an expression over the phase x and the place y in the table", B(K::Formula));
    r.add("bench.clip", &["K"], "Next clip for a wavetable", "Choose the clip that a table is cut from", B(K::Clip(1)));
    r.add("bench.clip-back", &["Shift+K"], "Previous clip for a wavetable", "The same the other way round", B(K::Clip(-1)));
    r.add("bench.count", &["D"], "More cycles for a new table", "Twice as many cycles from an expression or a clip", B(K::Count(1)));
    r.add("bench.count-back", &["Shift+D"], "Fewer cycles for a new table", "Half as many cycles from an expression or a clip", B(K::Count(-1)));
    r.add("bench.cut", &["R"], "Cut clip by pitch", "Cut a table from the chosen clip at the pitch that is found in it", B(K::Pitch));
    r.add("bench.cut-spectrum", &["Shift+R"], "Cut clip by spectrum", "Make each cycle from the spectrum at its place of the clip, for sounds without a pitch", B(K::Spectra));
    r.add("bench.sort", &["C"], "Next sort of wavetables", "Show the tables of another family in the list", B(K::Category(1)));
    r.add("bench.sort-back", &["Shift+C"], "Previous sort of wavetables", "Show the tables of the family before", B(K::Category(-1)));
    r.add("bench.use", &["Enter", "Keypad Enter"], "Use wavetable", "Play the chosen table of the list here", B(K::Use));
    r.add("bench.listen", &["L"], "Hear wavetable", "Play the table from its first cycle to its last, away from the song", B(K::Listen));
    r.add("bench.save", &["S"], "Save wavetable from its window", "Keep this table in the library under a name", B(K::Save));
    r.add("bench.close", &["Esc"], "Close wavetable window", "Go back to the page. The table stays as it is", B(K::Close));
}
