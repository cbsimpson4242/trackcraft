// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools beside clips that are dragged out of the program.
use super::super::{
    super::{outgoing::Order, shell_tests::*},
    tests::{bytes, studio, BAR, BEAT, KEYS},
};
use super::*;
use crate::display::outgoing::{End, News};
use sdl2::keyboard::Keycode as K;

/// Press, and go on until the pointer has left the window, as the main loop
/// does.
fn leave(a: &mut Studio, from: (f32, f32)) -> Result<Vec<Order>> {
    let id = a.window_focus();
    a.window_press(from.0, from.1)?;
    for x in [20., 60., 200.] {
        a.window_motion(id, from.0 + x, from.1);
        a.out_follow(false);
        a.tick()?;
    }
    a.window_motion(id, -50., from.1);
    a.out_follow(true);
    Ok(std::iter::from_fn(|| a.out_order()).collect())
}
fn goes(all: &[Order]) -> bool {
    all.iter().any(|o| matches!(o, Order::Begin { .. }))
}

/// Only a clip that is dragged goes out. What a tool draws, plays or stretches
/// stays inside, wherever the pointer goes.
#[test]
fn strokes_of_tools_and_stretched_edges_stay_inside() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio()?;
    a.load_outgoing(Some(dir.path().into()));
    let before = bytes(&a.now.session)?;
    for tool in Tool::ALL {
        a.pick_clips(vec![(KEYS, 0)]);
        a.tool_pick(Editor::Arrange, tool)?;
        see(&mut a);
        let from = at(&a, BEAT, KEYS);
        let all = leave(&mut a, from)?;
        assert_eq!(goes(&all), tool == Tool::Pointer, "{tool:?}: {all:?}");
        if tool == Tool::Pointer {
            a.out_news(News::End(End::Refused));
        } else {
            assert!(!a.out_holds(), "{tool:?}");
        }
        // The knife finds nothing out there, and says so.
        let done = a.window_release();
        assert!(done.is_ok() || tool == Tool::Knife, "{tool:?}: {done:?}");
        a.tick()?;
        assert!(!a.listens(), "{tool:?}");
        while bytes(&a.now.session)? != before {
            a.action(Undo)?;
        }
    }
    a.tool_pick(Editor::Arrange, Tool::Pointer)?;
    see(&mut a);
    let edge = middle(find(&a, Action::Left(KEYS, 1)));
    hold(&mut a, "Alt");
    let all = leave(&mut a, edge)?;
    assert!(!goes(&all) && !a.out_holds(), "{all:?}");
    a.window_release()?;
    hold(&mut a, "");
    Ok(())
}

/// The keyboard belongs to the desktop meanwhile, so the key is seen to come up
/// while the clip is still outside.
#[test]
fn a_tool_that_is_lent_goes_back_when_the_clip_is_outside() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = studio()?;
    a.load_outgoing(Some(dir.path().into()));
    a.tool_pick(Editor::Arrange, Tool::Knife)?;
    let before = bytes(&a.now.session)?;
    for end in [End::Taken, End::Cancelled] {
        let what = format!("{end:?}");
        key(&mut a, "4")?;
        see(&mut a);
        let from = at(&a, BAR / 2, KEYS);
        assert!(goes(&leave(&mut a, from)?), "{what}");
        a.key_up(Some(K::Num4))?;
        a.tick()?;
        assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Pointer), "still in use");
        a.out_news(News::End(end));
        a.tick()?;
        assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Knife), "{what}");
        assert!(bytes(&a.now.session)? == before, "{what}");
    }
    Ok(())
}
