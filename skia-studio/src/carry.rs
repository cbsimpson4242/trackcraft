// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries what `studio/outgoing.rs` wants to the display system and back:
//! where the pointer is, when the button came up, and the files that another
//! program may have. One of these stands beside the windows of the program.
use crate::{
    display::outgoing::{wayland_window, End, News, Outgoing, Patience, Picture, Window},
    paint::Fonts,
    screens::Screens,
    studio::{outgoing::Order, plug_windows::x11_window, Studio},
};
use anyhow::Result;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// SDL brings files that were let go over a window of this program as if they
/// came from another one, maybe a little after the end of the drag.
const LATE: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct Carrier {
    way: Option<Outgoing>,
    /// What was handed out last, and when that drag was over.
    ours: Vec<PathBuf>,
    over: Option<Instant>,
}
impl Carrier {
    /// Without a way out nothing changes in the program: a drag ends at the
    /// edge of its windows.
    pub fn open(screens: &Screens, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let way = match screens.driver() {
            // SAFETY: the connection belongs to SDL, which ends after this. See
            // `close`.
            "wayland" => screens.connection().and_then(|display| unsafe {
                Outgoing::wayland(display, Patience::default(), wake)
            }),
            "x11" => Outgoing::x11(None, Patience::default(), wake),
            _ => None,
        };
        Self {
            way,
            ..Self::default()
        }
    }
    /// Goes before the windows do.
    pub fn close(&mut self) {
        self.way = None;
    }
    /// After a move of the pointer with a button held down, by SDL.
    pub fn moved(&mut self, app: &mut Studio, screens: &Screens, id: u32, at: (f32, f32)) {
        let Some(way) = &self.way else { return };
        // X11 knows by itself, and which other window lies above which.
        let outside =
            way.is_wayland() && app.window_held() == Some(id) && !screens.holds_point(id, at);
        app.out_follow(outside);
    }
    /// The left button came up at a place that SDL tells. True if that was
    /// outside, and what was dragged is not to be let go in the program.
    pub fn up(&mut self, app: &mut Studio, screens: &Screens, id: u32, at: (f32, f32)) -> bool {
        let Some(way) = &mut self.way else {
            return false;
        };
        way.up();
        if !app.out_holds() {
            return false;
        }
        if way.settle() {
            app.out_alone();
            return true;
        }
        app.out_home();
        // It may have come back since the last move that was heard.
        screens.go(app, id, at);
        false
    }
    /// A file that came by a drag is one that went out just now.
    pub fn swallows(&self, app: &Studio, file: &Path) -> bool {
        let soon = self.over.is_some_and(|t| t.elapsed() < LATE);
        (app.out_holds() || soon) && self.ours.iter().any(|f| f == file)
    }
    /// Work off what there is to do. True if something was.
    pub fn turn(&mut self, app: &mut Studio, screens: &Screens, fonts: &Fonts) -> bool {
        #[cfg(test)]
        tests::tell(app, screens);
        let mut busy = false;
        while let Some(order) = app.out_order() {
            busy = true;
            let Some(way) = &mut self.way else {
                if let Order::Copy(files) = order {
                    app.out_copied(false, files.len());
                }
                continue;
            };
            match order {
                Order::Watch => way.watch(screens.numbers()),
                Order::Begin {
                    name,
                    count,
                    sort,
                    held,
                } => {
                    self.ours.clear();
                    if way.is_wayland() {
                        app.out_mute();
                    }
                    let id = app.window_held().unwrap_or(app.window_focus());
                    let scale = screens.picture_scale(id);
                    let picture = Picture::draw(fonts, sort, &name, count, scale);
                    way.begin(picture, screens.number(id), held);
                }
                Order::Files(files) => {
                    self.ours.clone_from(&files);
                    way.files(files);
                }
                Order::Failed => way.failed(),
                Order::Cancel => way.cancel(),
                Order::Idle => way.idle(),
                Order::Copy(files) => {
                    let n = files.len();
                    let done = way.copy(files);
                    app.out_copied(done, n);
                }
            }
        }
        busy
    }
    /// Hear the next thing that the display system has to say.
    pub fn news(&mut self, app: &mut Studio, screens: &Screens) -> Option<Result<()>> {
        let way = self.way.as_mut()?;
        let wayland = way.is_wayland();
        let news = way.news()?;
        match news {
            News::Press => {
                screens.press();
                return Some(Ok(()));
            }
            News::End(ref end) => {
                self.over = Some(Instant::now());
                if !wayland {
                    if *end == End::Home {
                        // SDL tells of the button, and says it better.
                        app.out_home();
                        return Some(Ok(()));
                    }
                } else {
                    // Nobody else knows that the button is up.
                    screens.let_go();
                }
                let elsewhere = app.out_away();
                return Some(match app.out_news(news) {
                    // Another window, of which it is not known where it is.
                    true if elsewhere => {
                        app.out_abandon();
                        Ok(())
                    }
                    true => app.window_release(),
                    false => Ok(()),
                });
            }
            News::Back(Some((number, x, y))) => {
                // Only the window that it was picked up in follows it.
                let id = app.window_held();
                let own = id.and_then(|id| Some((id, screens.number(id)?.number)));
                match own.filter(|own| own.1 == number) {
                    Some((id, _)) => {
                        app.out_news(news);
                        screens.go(app, id, (x, y));
                    }
                    None if wayland => {}
                    None => {
                        app.out_news(news);
                    }
                }
            }
            _ => {
                app.out_news(news);
            }
        }
        Some(Ok(()))
    }
}
/// The windows as the display system numbers them.
impl Screens {
    fn number(&self, id: u32) -> Option<Window> {
        let window = self.window_of(id)?;
        let number = match self.wayland() {
            true => wayland_window(window)?.1,
            false => x11_window(window)?,
        };
        Some(Window { number })
    }
    fn numbers(&self) -> Vec<Window> {
        self.ids().filter_map(|id| self.number(id)).collect()
    }
    fn connection(&self) -> Option<*mut std::ffi::c_void> {
        let first = self.ids().next()?;
        Some(wayland_window(self.window_of(first)?)?.0)
    }
}

#[cfg(test)]
#[path = "carry_tests.rs"]
pub(crate) mod tests;
#[cfg(test)]
#[path = "walk_tests.rs"]
mod walks;
