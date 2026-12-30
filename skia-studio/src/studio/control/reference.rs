// SPDX-License-Identifier: GPL-3.0-or-later
//! The reference of the script language and of the address space, as a file of
//! the help. It is written from the tables that the language and the network
//! themselves look things up in, so it cannot say anything else than they do.
use super::{
    net::host,
    places::{self, Kind, Place},
    script::tables,
    stations, *,
};
use crate::studio::commands::{registry, Run};
use std::fmt::Write as _;

/// One space where the table has several, and a sign of its own for what is
/// left out.
fn tidy(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").replace("...", "…")
}
fn kind(p: &Place) -> String {
    let what = match p.kind {
        Kind::Setting => "setting from 0 to 1".into(),
        Kind::Number(a, z, _) if z < 1e6 => format!("{} from {a} to {z}", p.kind.name()),
        Kind::Color => "color such as #ff0000".into(),
        Kind::Gate => "1 for down and 0 for up".into(),
        k => k.name().into(),
    };
    match (p.kind, p.write) {
        (Kind::Action(_) | Kind::Gate, _) | (_, true) => what,
        _ => format!("{what}, only to be read"),
    }
}
const CHAPTERS: [&str; 17] = [
    "Transport",
    "Tracks and the bank",
    "The device in focus",
    "Remote pages",
    "Modulators of the device",
    "User knobs",
    "Browser",
    "Windows",
    "Launcher",
    "Clips of the arrangement and markers",
    "Notes as steps",
    "Automation curves",
    "Buses and the mix",
    "Drum pads",
    "Notes and the key",
    "Commands and any setting",
    "History and the program",
];
/// Where a place stands in the text.
fn chapter(p: &Place) -> &'static str {
    match p.parts[0] {
        "transport" => "Transport",
        "track" | "bank" | "tracks" => "Tracks and the bank",
        "device" => "The device in focus",
        "remote" => "Remote pages",
        "modulators" => "Modulators of the device",
        "user" => "User knobs",
        "clip" | "clips" | "markers" => "Clips of the arrangement and markers",
        "steps" => "Notes as steps",
        "automation" => "Automation curves",
        "browser" => "Browser",
        "window" => "Windows",
        "grid" | "scenes" => "Launcher",
        "bus" | "buses" | "master" => "Buses and the mix",
        "drums" => "Drum pads",
        "notes" | "key" => "Notes and the key",
        "command" | "command_name" | "command_ready" | "param" => "Commands and any setting",
        _ => "History and the program",
    }
}

/// The whole file, in the form that `help/text.rs` reads.
pub fn text() -> String {
    let mut out = String::from("area: Controllers\norder: 28\n");
    let o = &mut out;
    let _ = write!(
        o,
        "# guide.script-language\ntitle: The language of scripts\n\
         see: guide.controller, guide.script-functions, guide.places, page.stations\n\
         A script is a text file whose name ends with .{}, in the folder “controllers” beside the settings of the program. \
         It is read line by line. What follows a # is a note, and blank lines and spaces at the start mean nothing. \
         Names have letters, digits and _. Texts stand in \"straight quotes\".\n\
         Outside of handlers a line says what there is. Within on, function and the like, lines are done from top to bottom, up to end.\n",
        stations::ENDING,
    );
    for (title, words) in tables::TABLES {
        let _ = writeln!(o, "## {title}");
        for w in *words {
            let _ = writeln!(o, "- {}: {}", tidy(w.form), tidy(w.about));
        }
    }
    let _ = write!(
        o,
        "## Values\n\
         - A number, such as 5, -0.25 or 0x7f. There is only one kind of number.\n\
         - A text, a switch (on or off), a list in brackets, and none, which stands for nothing at all.\n\
         - Where a condition is asked for, off, 0, none and an empty text do not hold. Everything else does.\n\
         ## Limits\n\
         - One event may take {} steps and make {} MiB of values. A script that goes beyond that {} times within {} seconds is stopped.\n\
         - Its variables may keep {} MiB, and its file {} KiB. It can have {} settings.\n\
         - A script cannot open files, start programs or reach the network, other than with osc to the addresses that the page allows.\n",
        script::run::STEPS,
        script::run::BYTES >> 20,
        script::run::STRIKES,
        script::run::WITHIN.as_secs(),
        script::run::KEPT >> 20,
        script::lang::MAX_FILE >> 10,
        script::lang::SETTINGS,
    );
    o.push_str(
        "# guide.script-functions\ntitle: Functions of scripts\n\
         see: guide.script-language, guide.controller, guide.places\n\
         What a script can call by name, besides functions of its own. They give a value back, or do something with the device or the program. In a line of its own a function is written with its brackets, even if it takes nothing.\n",
    );
    for f in tables::FUNCTIONS {
        let _ = writeln!(o, "- {}: {}", tidy(f.form), tidy(f.about));
    }
    o.push_str(
        "# guide.places\ntitle: What scripts and messages can reach\n\
         see: guide.script-language, guide.addresses, guide.command-ids, guide.controller\n\
         Each place has two names: one for scripts, and in brackets the same as the address of a network message. The letter n stands for a number that counts from 1.\n\
         Volumes, pans and all other settings go from 0 to 1. A place that is not there now, such as a track beyond the last, is none.\n\
         A script cannot call something of its own like the first word of a place. Only remote, steps, markers, automation, clips, modulators and user may be used again, and then mean what the script says.\n\
         ## More about a setting\n\
         Behind the name of a setting there may be one more word, such as track.level.text or /track/level/text:\n",
    );
    for (name, _, about) in places::ASPECTS {
        let _ = writeln!(o, "- {name}: {about}");
    }
    for title in CHAPTERS {
        let _ = writeln!(o, "## {title}");
        if title == CHAPTERS[1] {
            o.push_str(
                "The words behind track are for the cursor track. They are the same for a track of the bank, as in bank.track[n].level or /bank/track/n/level, and for any track by its number, as in tracks[n].level or /tracks/n/level.\n",
            );
        }
        for p in places::all().iter().filter(|p| chapter(p) == title) {
            // The fields of a track are the same for all three.
            if matches!(p.spot, places::Spot::Track(of, _) if of != places::Of::Cursor) {
                continue;
            }
            let (script, address) = (tidy(&p.script()), tidy(&p.address()));
            let _ = writeln!(o, "- {script} ({address}), {}: {}", kind(p), tidy(p.about));
        }
    }
    let _ = write!(
        o,
        "# guide.addresses\ntitle: Network messages\n\
         see: page.network, guide.places, guide.command-ids, page.stations\n\
         Messages are those of Open Sound Control 1.0, one or several to a UDP packet of at most {} bytes. At first the port is {}. The addresses are in [guide.places|What scripts and messages can reach].\n\
         An address with a value behind it sets it, and an address without one asks for it. The answer comes back to whoever sent the message. Numbers may be whole or not, a switch is 1 or 0, and a value of nothing is a nil.\n\
         An action such as /transport/play needs no value. If there is one, 0 does nothing, so that a button that sends 1 and 0 does it once.\n\
         ## Words for clients\n",
        net::osc::PACKET,
        host::PORT,
    );
    for (_, form, about) in host::VERBS {
        let _ = writeln!(o, "- {form}: {about}");
    }
    let _ = write!(
        o,
        "## Patterns\n\
         - * stands for any letters up to the next /, and ? for one letter.\n\
         - [1-4] is one letter of these, [!1-4] is one of the others, and {{level,pan}} is one of the words.\n\
         - A message with a pattern goes to all addresses that it fits. Commands are only run one by one, and so is what is done to clips, markers, points and modulators, since their numbers change with it.\n\
         ## Bundles\n\
         Messages of a bundle are carried out in their order. If its time tag lies ahead, they wait for that moment, but no longer than {} seconds.\n\
         ## Limits of the network\n\
         - {} clients at once, each with its own cursor track if it asks for one. A new one takes the place of whoever was silent for the longest.\n\
         - Each may follow {} values. Whoever says nothing for {} seconds is forgotten, and keys and settings that it held are let go.\n\
         - Files and the settings of the program are out of reach, also by commands.\n",
        host::LATEST.as_secs(),
        host::CLIENTS,
        host::FOLLOWED,
        host::SILENCE.as_secs(),
    );
    o.push_str(
        "# guide.command-ids\ntitle: Ids of commands\n\
         see: guide.places, panel.palette, panel.shortcuts, guide.addresses\n\
         Every action of the program has an id. A script runs one with command[\"edit.undo\"](), and a message with /command/edit.undo. Those with a * cannot be run from the network, since they have to do with files, plug-ins, the settings of the program, or whatever happens to have the focus.\n",
    );
    let mut all: Vec<(&str, String)> = vec![];
    for c in &registry().list {
        if matches!(c.run, Run::Control(..)) {
            continue;
        }
        let star = if host::allowed(&c.id) { "" } else { "*" };
        match all.iter_mut().find(|a| a.0 == c.category) {
            Some(a) => {
                let _ = write!(a.1, ", {}{star}", c.id);
            }
            None => all.push((c.category, format!("{}{star}", c.id))),
        }
    }
    for (name, ids) in all {
        let _ = writeln!(o, "- {}: {ids}", name.replace(": ", ", "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::help::article::{Piece, Texts};
    use crate::studio::help::{text::Span, Place as Topic};

    fn shown(id: &str) -> Vec<(bool, String)> {
        let word = |s: &Span| match s {
            Span::Text(t) | Span::Key(t) | Span::Link(_, t) => t.clone(),
        };
        let all = Texts::default().article(&Topic::topic(id)).pieces;
        all.into_iter()
            .filter_map(|(_, p)| match p {
                Piece::Item(t) => Some((true, t.iter().map(word).collect())),
                Piece::Text(t) => Some((false, t.iter().map(word).collect())),
                _ => None,
            })
            .collect()
    }
    /// Whatever the tables have can be read in the help, word for word.
    #[test]
    fn every_word_place_and_id_is_in_the_help() {
        let has = |topic: &str, want: String| {
            let all = shown(topic);
            assert!(
                all.iter().any(|x| x.1.starts_with(&want)),
                "{topic}: {want}"
            );
        };
        for (_, words) in tables::TABLES {
            for w in *words {
                has(
                    "guide.script-language",
                    format!("{}: {}", tidy(w.form), tidy(w.about)),
                );
            }
        }
        for f in tables::FUNCTIONS {
            has(
                "guide.script-functions",
                format!("{}: {}", tidy(f.form), tidy(f.about)),
            );
        }
        for p in places::all() {
            if !matches!(p.spot, places::Spot::Track(of, _) if of != places::Of::Cursor) {
                has(
                    "guide.places",
                    format!("{} ({})", tidy(&p.script()), tidy(&p.address())),
                );
            }
        }
        for v in host::VERBS {
            has("guide.addresses", format!("{}: {}", v.1, v.2));
        }
        let ids: String = shown("guide.command-ids")
            .into_iter()
            .map(|x| x.1)
            .collect();
        for c in registry()
            .list
            .iter()
            .filter(|c| !matches!(c.run, Run::Control(..)))
        {
            assert!(ids.contains(&*c.id), "{}", c.id);
        }
    }
    /// The script of the guide is one that works.
    #[test]
    fn the_guide_has_a_script_that_can_be_read() {
        let all = shown("guide.controller");
        let from = all.iter().position(|x| x.1.starts_with("name ")).unwrap();
        let lines = all[from..].iter().filter(|x| x.0);
        let lines: Vec<&str> = lines.map(|x| x.1.as_str()).collect();
        assert_eq!(lines.last(), Some(&"end"));
        let p = script::lang::read(&lines.join("\n")).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.controls.len(), p.ports.len()), (3, 1));
    }
}
