// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Linux workstation. No browser process, web content or network listener.
// The engine and the session are those of the other editor, which has pages for
// all of it. This one shows a part, so its build would complain about the rest.
// What neither editor uses is found by the build of the other one.
#[macro_use]
#[allow(dead_code)] // Classic is in English and chooses no other language.
mod lang;
#[allow(dead_code, unused_imports)] // Classic has no pages for much of it.
mod audio;
#[allow(dead_code, unused_imports)] // Classic has no pages for much of it.
mod session;
mod ui;

fn main() -> eframe::Result {
    if audio::plugins::run_helper() {
        return Ok(());
    }
    // Avoid starving the audio backend on CPU-limited desktops using Mesa's
    // software renderer. Set before spawning any threads; respect overrides.
    if std::env::var_os("LP_NUM_THREADS").is_none() {
        std::env::set_var("LP_NUM_THREADS", "1");
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_app_id("trackcraft-desktop")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    let initial = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    eframe::run_native(
        "TrackCraft",
        options,
        Box::new(move |cc| Ok(Box::new(ui::Studio::new(&cc.egui_ctx, initial)))),
    )
}
