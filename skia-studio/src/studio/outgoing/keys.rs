// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the registry for what goes out to other programs. None of them may be
//! run from the network: they write and delete files.
use super::{Run::Call, *};
use crate::studio::outgoing::page::Row;

fn focus(a: &Studio) -> Option<&'static str> {
    a.out_refusal().or_else(|| a.focus_out().is_err().then_some("Select something that can be a file first"))
}
fn no(a: &Studio, row: Row) -> Option<&'static str> {
    a.out_refusal().or_else(|| a.row_refusal(row))
}
fn idle(a: &Studio) -> Option<&'static str> {
    a.out_refusal().is_none().then_some("No files are being written")
}

#[rustfmt::skip]
pub(super) fn files(r: &mut Rows) {
    r.section("Files for other programs", Context::Global, 0);
    r.add("go.files-out", &[], "Go to Files out", "Everything that can go out to other programs as a file, and the folder it lies in", Call(Studio::open_outgoing))
        .when(|a| a.capturing().then_some(TAKING));
    r.add("out.copy", &[], "Copy as files", "Put what is selected on the clipboard as files, to paste in a file manager or another program", Call(|a| a.out_copy(a.focus_out())))
        .when(focus);
    r.add("out.show", &[], "Show the file", "Write what is selected to a file and open the folder with it", Call(|a| a.out_show(a.focus_out())))
        .when(focus);
    r.add("out.tracks", &[], "Copy tracks as files", "All clips of each chosen track as one file on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Tracks))))
        .when(|a| no(a, Row::Tracks));
    r.add("out.loop", &[], "Copy loop range as files", "What the chosen tracks play between the ends of the loop, as files on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Loop))))
        .when(|a| no(a, Row::Loop));
    r.add("out.take", &[], "Copy take as a file", "The take with the focus in the take lanes as a file on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Take))))
        .when(|a| no(a, Row::Take));
    r.add("out.slice", &[], "Copy slice as a file", "The slice with the mark in the sampler, or the sample of a pad, as a file on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Slice))))
        .when(|a| no(a, Row::Slice));
    r.add("out.preset", &[], "Copy preset as a file", "The device on show, or all devices of the track, as a preset file on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Preset))))
        .when(|a| no(a, Row::Preset));
    r.add("out.made", &[], "Copy last export as a file", "The file that the last export or bounce has made, on the clipboard", Call(|a| a.out_copy(a.row_freight(Row::Made(0)))))
        .when(|a| no(a, Row::Made(0)));
    r.add("out.audio", &[], "Audio as recorded or printed", "Audio clips go out as the part of their recording that they show, or with fades, gain and stretch", Call(|a| { a.out_audio(); Ok(()) }));
    r.add("out.notes", &[], "Notes as written or played", "Note clips go out as they are written, or as the note effects play them", Call(|a| { a.out_notes(); Ok(()) }));
    r.add("out.names", &[], "Names of files out", "Say what files for other programs are called, with the fields that exports have", Call(|a| { a.out_names_ask(); Ok(()) }));
    r.add("out.folder", &[], "Open folder of files out", "Show the folder with everything that was dragged out or copied as files", Call(Studio::out_folder))
        .when(|a| a.out_no_folder().then_some("Nothing has gone out yet"));
    r.add("out.empty", &[], "Empty folder of files out", "Delete the files that were dragged out or copied. It asks first", Call(Studio::out_empty))
        .when(Studio::out_refusal);
    r.add("out.cancel", &[], "Cancel files out", "Stop writing files for other programs", Call(Studio::out_cancel))
        .when(idle);
}
