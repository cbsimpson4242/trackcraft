// SPDX-License-Identifier: GPL-3.0-or-later
//! How loud a sound card is set in the mixer of the system. It is only read:
//! whoever turned it down did so on purpose, and with a program for that.
use super::*;
use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr, CString};

/// One control for what a card plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    pub name: String,
    /// From nothing to all that it can be.
    pub part: f32,
    pub muted: bool,
}
/// Turned down so far that hardly anything is heard.
const LOW: f32 = 0.2;
/// Controls that all of the sound goes through on most cards. Others are for
/// something beside it, such as the microphone in the speakers.
const WAYS: [&str; 7] = [
    "Master",
    "PCM",
    "Speaker",
    "Headphone",
    "Front",
    "Digital",
    "Line Out",
];
impl Knob {
    /// Whether it may be why nothing is heard.
    pub fn quiet(&self) -> bool {
        self.muted || self.part < LOW
    }
    /// Its state in words.
    pub fn says(&self) -> String {
        match self.muted {
            true => format!("{} is muted", self.name),
            false => format!("{} is at {:.0}%", self.name, self.part * 100.),
        }
    }
}

// The library that `cpal` plays through is linked already.
extern "C" {
    fn snd_mixer_open(mixer: *mut *mut c_void, mode: c_int) -> c_int;
    fn snd_mixer_close(mixer: *mut c_void) -> c_int;
    fn snd_mixer_attach(mixer: *mut c_void, name: *const c_char) -> c_int;
    fn snd_mixer_selem_register(mixer: *mut c_void, o: *mut c_void, c: *mut *mut c_void) -> c_int;
    fn snd_mixer_load(mixer: *mut c_void) -> c_int;
    fn snd_mixer_first_elem(mixer: *mut c_void) -> *mut c_void;
    fn snd_mixer_elem_next(elem: *mut c_void) -> *mut c_void;
    fn snd_mixer_selem_is_active(elem: *mut c_void) -> c_int;
    fn snd_mixer_selem_get_name(elem: *mut c_void) -> *const c_char;
    fn snd_mixer_selem_get_index(elem: *mut c_void) -> c_uint;
    fn snd_mixer_selem_has_playback_volume(elem: *mut c_void) -> c_int;
    fn snd_mixer_selem_has_playback_switch(elem: *mut c_void) -> c_int;
    fn snd_mixer_selem_has_playback_channel(elem: *mut c_void, channel: c_int) -> c_int;
    fn snd_mixer_selem_get_playback_volume_range(
        elem: *mut c_void,
        min: *mut c_long,
        max: *mut c_long,
    ) -> c_int;
    fn snd_mixer_selem_get_playback_volume(
        elem: *mut c_void,
        channel: c_int,
        value: *mut c_long,
    ) -> c_int;
    fn snd_mixer_selem_get_playback_switch(
        elem: *mut c_void,
        channel: c_int,
        value: *mut c_int,
    ) -> c_int;
}
/// A mixer of the system that is closed again in any case.
struct Mixer(*mut c_void);
impl Drop for Mixer {
    fn drop(&mut self) {
        // SAFETY: it was opened, and nobody has it any more.
        unsafe { snd_mixer_close(self.0) };
    }
}
/// The loudest side of a control.
///
/// # Safety
/// `elem` has to belong to a mixer that is open.
unsafe fn knob(elem: *mut c_void) -> Option<Knob> {
    const SIDES: c_int = 8;
    if snd_mixer_selem_is_active(elem) == 0 || snd_mixer_selem_get_index(elem) != 0 {
        return None;
    }
    let name = snd_mixer_selem_get_name(elem);
    if name.is_null() {
        return None;
    }
    let name = CStr::from_ptr(name).to_string_lossy().into_owned();
    let (mut min, mut max) = (0, 0);
    let turns = snd_mixer_selem_has_playback_volume(elem) != 0
        && snd_mixer_selem_get_playback_volume_range(elem, &mut min, &mut max) >= 0
        && max > min;
    let mutes = snd_mixer_selem_has_playback_switch(elem) != 0;
    if !turns && !mutes {
        return None;
    }
    let (mut part, mut open) = (0f32, false);
    for side in (0..SIDES).filter(|c| snd_mixer_selem_has_playback_channel(elem, *c) != 0) {
        let (mut at, mut on) = (0, 0);
        if turns && snd_mixer_selem_get_playback_volume(elem, side, &mut at) >= 0 {
            part = part.max((at - min) as f32 / (max - min) as f32);
        }
        if mutes && snd_mixer_selem_get_playback_switch(elem, side, &mut on) >= 0 {
            open |= on != 0;
        }
    }
    Some(Knob {
        name,
        part: if turns { part.clamp(0., 1.) } else { 1. },
        muted: mutes && !open,
    })
}
/// The controls of the card that a device is on. Nothing where the system does
/// not say, or where the device is no card.
pub fn read(device: &str) -> Vec<Knob> {
    let name = match identity::short(device) {
        Some(card) => format!("hw:{card}"),
        None if device == "default" => "default".into(),
        None => return vec![],
    };
    let Ok(name) = CString::new(name) else {
        return vec![];
    };
    let mut all = vec![];
    // SAFETY: the mixer is used only after every call before has succeeded, its
    // controls only while it is open, and the values are alive.
    unsafe {
        let mut mixer = std::ptr::null_mut();
        if snd_mixer_open(&mut mixer, 0) < 0 {
            return all;
        }
        let mixer = Mixer(mixer);
        let none = std::ptr::null_mut();
        if snd_mixer_attach(mixer.0, name.as_ptr()) < 0
            || snd_mixer_selem_register(mixer.0, none, std::ptr::null_mut()) < 0
            || snd_mixer_load(mixer.0) < 0
        {
            return all;
        }
        let mut elem = snd_mixer_first_elem(mixer.0);
        while !elem.is_null() {
            all.extend(knob(elem).filter(|k| WAYS.contains(&k.name.as_str())));
            elem = snd_mixer_elem_next(elem);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_that_is_turned_down_is_told_from_one_that_is_not() {
        let knob = |part, muted| Knob {
            name: "Master".into(),
            part,
            muted,
        };
        assert!(!knob(0.8, false).quiet() && !knob(0.2, false).quiet());
        assert!(knob(0.19, false).quiet() && knob(1., true).quiet());
        assert_eq!(knob(0.07, false).says(), "Master is at 7%");
        assert_eq!(knob(0.9, true).says(), "Master is muted");
        // What is no card has no mixer, and neither has one that is not there.
        assert_eq!(read("nothing of the kind"), []);
        assert_eq!(read("hw:CARD=NotThere,DEV=0"), []);
    }
}
