// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours that tracks, folders, clips, scenes, events and markers choose.
//!
//! A choice is a number. Zero follows something else: the place in the list or
//! the track. Small ones stand for the fixed colours of `interchange`, which a
//! theme may show in its own way. With `OWN` the lower 24 bits are a colour of
//! one's own. A project that has none of those is saved as it always was, and
//! an older program refuses a number that large, since it could not show it.
use super::interchange::{hue_rgb, PALETTE};
use anyhow::{ensure, Context, Result};

pub const OWN: u32 = 1 << 24;
/// What the fixed colours are called, in their order.
pub const NAMES: [&str; 12] = [
    "Orange", "Yellow", "Green", "Leaf", "Teal", "Sky", "Blue", "Indigo", "Violet", "Pink",
    "Coral", "Grey",
];

/// The choice of a colour of one's own.
pub fn own(rgb: u32) -> u32 {
    OWN | rgb & (OWN - 1)
}
/// The colour in a choice that is one's own.
pub fn rgb(choice: u32) -> Option<u32> {
    (choice >> 24 == 1).then_some(choice & (OWN - 1))
}
/// Whether this can be chosen where there are so many fixed ones.
pub fn valid(choice: u32, most: u8) -> bool {
    choice <= u32::from(most) || rgb(choice).is_some()
}
/// The next of the fixed colours, or the one before. A colour of one's own has
/// its place behind all of them.
pub fn turn(choice: u32, by: i32, most: u8) -> u32 {
    let all = i64::from(most) + 1;
    let now = match rgb(choice) {
        Some(_) if by > 0 => -1,
        Some(_) => 0,
        None => i64::from(choice),
    };
    (now + i64::from(by)).rem_euclid(all) as u32
}
/// The choice for a colour that a file states: a fixed one if it is exactly
/// that, else one's own.
pub(super) fn stated(rgb: u32, most: u8) -> u32 {
    let same = (1..=u32::from(most)).find(|c| hue_rgb(*c, 0) == rgb);
    same.unwrap_or(own(rgb))
}
/// What a choice is called for somebody who reads or hears it.
pub fn name(choice: u32) -> String {
    match rgb(choice) {
        Some(c) => Shade::of(c).name(),
        None => match choice as usize {
            0 => "Automatic".into(),
            n if n <= NAMES.len() => NAMES[n - 1].into(),
            // The ones that tracks take turns with have their like there.
            _ => {
                let like = super::interchange::nearest(hue_rgb(choice, 0));
                format!("{} 2", NAMES[usize::from(like) - 1])
            }
        },
    }
}

/// The same where there is little room. It can be typed again.
pub fn short(choice: u32) -> String {
    match rgb(choice) {
        Some(c) => format!("#{c:06X}"),
        None => name(choice),
    }
}
/// A choice as somebody types it: a name, a number or the six digits.
pub fn parse(text: &str, most: u8) -> Result<u32> {
    let t = text.trim().to_lowercase();
    if let Some(digits) = t.strip_prefix('#') {
        let whole = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        ensure!(whole, "Six digits follow the #, such as #3FAE9F");
        return Ok(own(u32::from_str_radix(digits, 16)?));
    }
    if t.starts_with("auto") {
        return Ok(0);
    }
    let most = u32::from(most);
    let named = (0..=most).find(|c| name(*c).to_lowercase() == t);
    named
        .or_else(|| t.parse().ok().filter(|n| *n <= most))
        .with_context(|| format!("Type the name of a color, 0 to {most}, or one such as #3FAE9F"))
}

/// A colour by its hue in degrees, its strength and its lightness in percent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shade {
    pub hue: f32,
    pub strength: f32,
    pub light: f32,
}
impl Shade {
    pub fn of(rgb: u32) -> Self {
        let [r, g, b] = [16, 8, 0].map(|s| (rgb >> s & 255) as f32 / 255.);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let (sum, wide) = (most + least, most - least);
        let hue = match wide {
            0. => 0.,
            _ if most == r => (g - b) / wide,
            _ if most == g => 2. + (b - r) / wide,
            _ => 4. + (r - g) / wide,
        };
        let strength = match wide {
            0. => 0.,
            _ => wide / (1. - (sum - 1.).abs()),
        };
        Self {
            hue: (hue * 60.).rem_euclid(360.),
            strength: (strength * 100.).min(100.),
            light: sum * 50.,
        }
    }
    pub fn rgb(self) -> u32 {
        let (h, s) = (self.hue.rem_euclid(360.) / 60., self.strength.clamp(0., 100.) / 100.);
        let l = self.light.clamp(0., 100.) / 100.;
        let wide = (1. - (2. * l - 1.).abs()) * s;
        let low = l - wide / 2.;
        let part = |turn: f32| {
            let x = (h + turn).rem_euclid(6.);
            let share = (2. - (x - 3.).abs()).clamp(0., 1.);
            // Red is full around zero, which the turn puts at three.
            ((low + wide * share) * 255.).round() as u32
        };
        part(3.) << 16 | part(1.) << 8 | part(5.)
    }
    /// Hue, strength and lightness in whole numbers.
    pub fn numbers(self) -> [u32; 3] {
        let hue = self.hue.round() as u32 % 360;
        [hue, self.strength.round() as u32, self.light.round() as u32]
    }
    /// The name of the fixed colour that comes closest, with its numbers.
    pub fn name(self) -> String {
        let [hue, strength, light] = self.numbers();
        format!("{}, hue {hue}, lightness {light}%, strength {strength}%", self.near())
    }
    /// The name alone.
    pub fn near(self) -> &'static str {
        // By the hue, unless there is hardly any.
        if self.strength < 12. || !(4. ..=97.).contains(&self.light) {
            return match self.light {
                l if l < 8. => "Black",
                l if l > 92. => "White",
                _ => "Grey",
            };
        }
        let far = |rgb: &u32| {
            let d = (Self::of(*rgb).hue - self.hue).rem_euclid(360.);
            d.min(360. - d)
        };
        let all = PALETTE.iter().zip(NAMES).filter(|c| c.1 != "Grey");
        let best = all.min_by(|a, b| far(a.0).total_cmp(&far(b.0)));
        best.map_or("Grey", |c| c.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_comes_back_from_its_shade() {
        for r in (0..256).step_by(5) {
            for g in (0..256).step_by(5) {
                for b in (0..256).step_by(5) {
                    let c = r << 16 | g << 8 | b;
                    assert_eq!(Shade::of(c).rgb(), c, "{c:06x}");
                }
            }
        }
        let shade = |hue, strength, light| Shade { hue, strength, light };
        assert_eq!(shade(0., 100., 50.).rgb(), 0xFF0000);
        assert_eq!(shade(60., 100., 50.).rgb(), 0xFFFF00);
        assert_eq!(shade(120., 100., 50.).rgb(), 0x00FF00);
        assert_eq!(shade(240., 100., 25.).rgb(), 0x000080);
        assert_eq!(shade(359.9, 0., 100.).rgb(), 0xFFFFFF);
    }

    #[test]
    fn choices_turn_through_the_fixed_ones_and_keep_what_is_stated() {
        let mine = own(0x123456);
        assert_eq!(rgb(mine), Some(0x123456));
        assert!(valid(mine, 12) && valid(12, 12) && !valid(13, 12));
        assert!(!valid(OWN << 1, 12) && !valid(255, 18));
        assert_eq!([turn(12, 1, 12), turn(0, -1, 12), turn(5, 2, 12)], [0, 12, 7]);
        assert_eq!([turn(mine, 1, 12), turn(mine, -1, 12)], [0, 12]);
        for (i, c) in PALETTE.into_iter().enumerate() {
            assert_eq!(stated(c, 12), i as u32 + 1);
            assert_eq!(name(i as u32 + 1), NAMES[i]);
        }
        assert_eq!(stated(0x123456, 12), mine);
        // Whatever is shown can be typed, and no two are called the same.
        for c in (0..=18).chain([mine, own(0), own(0xFFFFFF)]) {
            assert_eq!(parse(&short(c), 18).unwrap(), c, "{}", short(c));
        }
        assert_eq!(parse(" teal ", 12).unwrap(), 5);
        assert_eq!(parse("7", 12).unwrap(), 7);
        for wrong in ["13", "#12345", "#12345g", "mud", "-1", ""] {
            assert!(parse(wrong, 12).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_colour_is_told_by_the_nearest_name_and_its_numbers() {
        assert_eq!(name(0), "Automatic");
        assert_eq!(name(own(0x000080)), "Indigo, hue 240, lightness 25%, strength 100%");
        for (rgb, near) in [
            (0xE08A4A, "Orange"),
            (0x000000, "Black"),
            (0xFFFFFF, "White"),
            (0x808080, "Grey"),
            (0x3FAE9F, "Teal"),
        ] {
            assert_eq!(Shade::of(rgb).near(), near, "{rgb:06x}");
        }
    }
}
