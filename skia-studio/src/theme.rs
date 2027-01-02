// SPDX-License-Identifier: GPL-3.0-or-later
//! Every colour of the editor, in one table with a column for each theme.
//! Drawing code names a colour, and the name is looked up when something is
//! painted or mixed. A name is a number that no plain colour can be, so it
//! passes wherever a colour does.
//!
//! The letter says what a colour is for, which decides how the contrast
//! setting moves it: `t` text and other ink, `l` lines, `s` surfaces, `o` the
//! dark outline of things. Hues, `c`, and drawn objects, `x`, stay as they are.
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

/// Marks a number as a name from the table instead of a colour.
const NAMED: u32 = 0xFF00_0000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    HighContrast,
}
impl Theme {
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::HighContrast];
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::HighContrast => "High contrast",
        }
    }
}
/// A theme, with the contrast raised or lowered in steps from zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub theme: Theme,
    pub contrast: i8,
}
pub fn contrast_name(step: i8) -> &'static str {
    match step {
        ..=-1 => "Softer",
        0 => "Normal",
        1 => "Stronger",
        2 => "Strong",
        3.. => "Strongest",
    }
}

macro_rules! table {
    ($($name:ident $role:ident $dark:literal $light:literal $contrast:literal)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        enum Place { $($name),* }
        $(pub const $name: u32 = NAMED | Place::$name as u32;)*
        /// Role, and the colour in every theme.
        const TABLE: &[(&str, [u32; 3])] =
            &[$((stringify!($role), [$dark, $light, $contrast])),*];
    };
}
//  Name          Role Dark     Light    High contrast
#[rustfmt::skip]
table! {
    INK            o 0x070708 0xB9BAC1 0x000000
    WELL           s 0x0C0C0E 0xFFFFFF 0x000000
    BASE           s 0x121214 0xF6F6F8 0x000000
    PANEL          s 0x18181B 0xEEEEF1 0x0A0A0C
    RAISED         s 0x232327 0xE2E2E6 0x1A1A1E
    EDGE           l 0x5A5A61 0x949498 0x8C8C90
    RULE           l 0x2B2B2F 0xD3D3D6 0x505053
    TEXT           t 0xF2F2F0 0x161619 0xFFFFFF
    MID            t 0xC4C4C8 0x36363C 0xF2F2F2
    DIM            t 0xA4A4AA 0x515158 0xDCDCE0
    FAINT          t 0x76767E 0x7B7B83 0xA8A8B0
    RED            c 0xEA423A 0xE4483F 0xFF6257
    HOT            t 0xFF7A68 0xA31F14 0xFFC9BD
    TINT           c 0x2A1311 0xF8DFDB 0x4A1410
    ORANGE         c 0xE08A4A 0xA6591B 0xFFA763
    TEAL           c 0x3FAE9E 0x1C7A6D 0x62DCCB
    BLUE           c 0x6595DE 0x3A6CC0 0x96BDFF
    VIOLET         c 0xA583DB 0x8055C0 0xCDAFFF
    PINK           c 0xD16F98 0xB04776 0xFF9CC6
    GREEN          c 0x93AD4C 0x61761F 0xBFDD70
    DARK_INK       x 0x0D0D0F 0x0D0D0F 0x000000
    KEY            s 0x2C2C31 0xEAEAED 0x1E1E22
    LIFT           x 0xFFFFFF 0x000000 0xFFFFFF
    LIT            c 0x4A1F1B 0xFBDCD7 0x5C1009
    ON_RED         x 0x1A0806 0x1A0806 0x000000
    AMBER          c 0xF0C04A 0xF0B429 0xFFD24A
    ON_AMBER       x 0x1A0E06 0x1A0E06 0x000000
    TICK_MAJOR     l 0x9A9AA0 0x545457 0xD0D0D3
    TICK           l 0x5A5A60 0x8A8A8D 0x9D9DA0
    SHADOW         x 0x0B0B0D 0xC9C9CF 0x000000
    SHADOW_DEEP    x 0x08080A 0xA5A5AD 0x303036
    KNURL          x 0x5B5B62 0xF2F2F4 0x8A8A92
    KNURL_HOT      x 0x7A7A82 0xFFFFFF 0xB0B0B8
    SKIRT          x 0x2E2E33 0xB9B9C0 0x303036
    KNURL_LINE     x 0x1A1A1D 0x9A9AA2 0x101012
    CAP_EDGE       x 0x131315 0x8E8E96 0x000000
    CAP_TOP        x 0x404046 0xFAFAFB 0x44444A
    CAP_LOW        x 0x29292D 0xDADADF 0x202024
    CAP_SHINE      x 0x74747B 0xFFFFFF 0xC0C0C8
    PAN_THUMB      x 0x9A9AA1 0x6E6E76 0xE0E0E6
    FADER_LINE     x 0x222226 0x9A9AA2 0x101014
    FADER_TICK     l 0x4E4E54 0x9B9B9E 0x959598
    FADER_RIM      x 0x7E7E86 0x8A8A92 0xD0D0D8
    FADER_TOP      x 0x5C5C63 0xFDFDFE 0x6A6A72
    FADER_HOT      x 0x85858D 0xE9E9EE 0x9A9AA2
    FADER_FACE     x 0x38383D 0xD6D6DC 0x38383E
    FADER_LOW      x 0x2E2E33 0xC6C6CD 0x2A2A30
    FADER_LIP      x 0x4A4A50 0xE6E6EB 0x55555C
    HEADER_TOP     s 0x2A2A2E 0xF4F4F6 0x18181B
    HEADER_LOW     s 0x1B1B1E 0xE2E2E6 0x0C0C0E
    BAR_SHINE      l 0x3E3E43 0xFFFFFF 0x6A6A72
    LOGO_INK       x 0xFFF1EE 0xFFF1EE 0xFFFFFF
    BAR_EDGE       l 0x3A3A3F 0xC2C2C8 0x6A6A72
    METER_OFF      s 0x242428 0xE2E2E5 0x131316
    METER_LOW      c 0xA7302A 0xC9382F 0xE04A40
    STRIP_TOP      s 0x1F1F23 0xE8E8EB 0x0E0E11
    GRID_CHANGE    l 0x55555C 0x909093 0x9A9A9D
    GRID_BAR       l 0x303035 0xCACACD 0x626265
    GRID_BEAT      l 0x222226 0xDFDFE2 0x343437
    GRID_LOW       l 0x18181B 0xE8E8EB 0x242427
    RULER_TOP      s 0x29292D 0xDDDDE0 0x19191C
    RIM_LOW        l 0x36363B 0xBEBEC1 0x79797C
    RULER_LOW      s 0x202024 0xE7E7EA 0x0F0F12
    BAR_TICK       l 0x85858C 0x616164 0xBFBFC2
    BEAT_TICK      l 0x5C5C62 0x88888B 0x9F9FA2
    ASH            x 0x4A4A4F 0xA6A6AE 0x6A6A72
    LAMP_RIM       c 0x7A241F 0xB5322A 0xFF9A8E
    SPARK          c 0xFFC4B8 0xFFD9D2 0xFFFFFF
    BAR_HIGH       s 0x222226 0xE4E4E7 0x111114
    BAR_LOW        s 0x1A1A1D 0xEDEDF0 0x0A0A0D
    TAB_HOVER      s 0x2E2E33 0xD7D7DA 0x1E1E21
    PLATE_RIM      l 0x47474D 0xA6A6A9 0x8F8F92
    PLATE          s 0x1B1B1E 0xECECEF 0x0B0B0E
    PLATE_TOP      s 0x27272B 0xDFDFE2 0x161619
    SEAM           l 0x111113 0xC2C2C8 0x303036
    GLINT          l 0x333338 0xFFFFFF 0x505058
    IDLE           l 0x77777E 0x6C6C6F 0xB4B4B7
    SCREEN_EDGE    l 0x3E3E43 0xD0D0D6 0x6A6A72
    GHOST_FILL     s 0x1A1A1D 0xEDEDF0 0x0A0A0D
    ZERO_LINE      l 0x4A4A50 0xA2A2A5 0x929295
    SCREEN_LINE    l 0x29292D 0xD6D6D9 0x4A4A4D
    SCREEN_GRID    l 0x232327 0xDEDEE1 0x37373A
    LINE_LOW       l 0x26262A 0xDADADD 0x404043
    STATUS         s 0x101012 0xE6E6EA 0x000000
    STATUS_EDGE    l 0x303034 0xCACACD 0x626265
    TABS           s 0x0E0E10 0xD2D2D8 0x000000
    TAB_LOW        s 0x1C1C1F 0xDEDEE3 0x141418
    TAB_ON         s 0x2A2A2E 0xF4F4F6 0x2C2C32
    TAB            s 0x18181B 0xDEDEE3 0x141418
    TAB_CLOSE      s 0x3A3A40 0xC7C7CA 0x2C2C2F
    FRAME          l 0x4A4A50 0xA2A2A5 0x929295
    PICKED         c 0x5A2A24 0xF3BDB5 0x7A1C12
    LINE_BAR       l 0x5A5A62 0x8A8A8D 0x9D9DA0
    LINE_BEAT      l 0x46464C 0xA8A8AB 0x8E8E91
    VOID           s 0x0A0A0B 0xE4E4E8 0x000000
    LANE           s 0x17171A 0xF0F0F3 0x07070A
    GRID_STRONG    l 0x4A4A51 0xA2A2A5 0x929295
    GRID_MIDDLE    l 0x303035 0xCACACD 0x626265
    GRID_FINE      l 0x232327 0xDEDEE1 0x37373A
    STRIP_FACE     s 0x1C1C1F 0xEBEBEE 0x0C0C0F
    ONSET_NOTE     t 0x8C8C94 0x5C5C5F 0xC5C5C8
    ONSET_NEAR     l 0x77777F 0x6C6C6F 0xB4B4B7
    ONSET          l 0x3F3F45 0xB1B1B4 0x87878A
    TROUGH         s 0x141416 0xF9F9FA 0x000000
    LINE_HIGH      l 0x34343A 0xC2C2C5 0x717174
    YELLOW         c 0xD9B84C 0x84680E 0xF5D66A
    LEAF           c 0x4FAE6A 0x2B7C43 0x7FDD98
    SKY            c 0x4BA8D0 0x1F7496 0x7FD4F5
    INDIGO         c 0x7F7FE0 0x5C5CCB 0xB3B3FF
    CORAL          c 0xD9695F 0xB8443A 0xFF9D93
    GREY           c 0xA8A8AE 0x6B6B73 0xD0D0D6
    TAPE           c 0xFF4A40 0xD9281E 0xFF6A60
    SCENE_COLUMN   s 0x2A2A2F 0xDCDCDF 0x1A1A1D
    OFF_ICON       l 0x4A4A50 0xA2A2A5 0x929295
    CHIP_LIT       c 0x3A211E 0xFBDCD7 0x5C1009
    CHIP           s 0x26262A 0xE0E0E3 0x151518
    CHIP_RIM       c 0x7A3A33 0xD98A82 0xFF9A8E
    WIRE_AUDIO     c 0xF0A050 0xB06A14 0xFFB866
    WIRE_CONTROL   c 0x6BA8F2 0x2F6FBF 0x96C4FF
    WIRE_GATE      c 0x8CCB58 0x4C8221 0xA8E676
    WIRE_PITCH     c 0xC490F2 0x8A4FC2 0xDDB3FF
    WIRE_PHASE     c 0xF07098 0xB83E66 0xFF9DBB
    CANVAS         s 0x0A0A0C 0xFFFFFF 0x000003
    DOT            l 0x2E2E34 0xCECED1 0x5B5B5E
    NODE_RIM       l 0x44444A 0xABABAE 0x8C8C8F
    NODE           s 0x1E1E22 0xE9E9EC 0x0D0D10
    NODE_OFF       s 0x141416 0xF4F4F7 0x030306
    LINE_THIN      l 0x2C2C31 0xD1D1D4 0x545457
    CHOICE_HOT     s 0x3A3A41 0xC7C7CA 0x2C2C2F
    CHOICE         s 0x2A2A2F 0xDCDCDF 0x1A1A1D
    CHOICE_EDGE    l 0x4A4A51 0xA2A2A5 0x929295
    GROOVE         l 0x3A3A40 0xB7B7BA 0x828285
    CAP_HOT        x 0x55555D 0xC2C2CA 0x55555D
    CAP            x 0x36363C 0xD4D4DA 0x2A2A30
    POPUP          s 0x1C1C20 0xEBEBEE 0x0C0C0F
    HEAD_CORNER    s 0x141417 0xF4F4F7 0x030306
    FLAG           l 0x4A4A52 0xA2A2A5 0x929295
    VIEW_THUMB     s 0x26262A 0xE0E0E3 0x151518
    NEUTRAL_HUE    c 0xB4B4BC 0x6A6A72 0xD6D6DE
    FOLDER_ON      s 0x2E2E33 0xD7D7DA 0x1E1E21
    FOLDER         s 0x1E1E22 0xE9E9EC 0x0D0D10
    OFF_ICON_SOFT  l 0x5A5A60 0x8A8A8D 0x9D9DA0
    LINE_ZERO      l 0x2F2F34 0xCCCCCF 0x5F5F62
    LINE_MID       l 0x2A2A2F 0xD4D4D7 0x4D4D50
    WOOD           x 0x8A5A3A 0x9C6A48 0xB07850
    IVORY          x 0xE8E8E4 0xFAFAF6 0xFFFFFF
    EBONY          x 0x4A4A50 0x4A4A50 0x4A4A50
    ROD            l 0x2A2A2F 0xD4D4D7 0x4D4D50
    ROLL_SHARP     s 0x141416 0xF4F4F7 0x030306
    ROLL_ROW       s 0x1E1E21 0xE9E9EC 0x0D0D10
    SHADE          x 0x000000 0x8E8E96 0x000000
    OCTAVE         l 0x3E3E44 0xB2B2B5 0x868689
    ROLL_LINE      l 0x101012 0xDADAE0 0x2A2A30
    LINE_BEAT_ROLL l 0x4A4A52 0xA2A2A5 0x929295
    NOTCH          l 0x2E2E33 0xCECED1 0x5B5B5E
    DRUM_KEY       s 0x2E2E33 0xE3E3E7 0x202024
    BLACK_KEY      x 0x3A3A3F 0x3A3A3F 0x1C1C20
    WHITE_KEY      x 0xD6D6D3 0xFCFCFA 0xFFFFFF
    WHITE_KEY_LOW  x 0xB9B9B6 0xDADAD6 0xC8C8C4
    KEY_JOINT      x 0x55555A 0xA8A8AC 0x55555A
    AMBER_INK      t 0xF0C04A 0x7A5500 0xFFD24A
    COOL_BLUE      c 0x6FA8DC 0x2F6FA8 0xA3D0FF
    BEFORE_LINE    l 0x3A3A41 0xB7B7BA 0x828285
    GHOST          s 0x1D1D21 0xEAEAED 0x0D0D10
    PLATE_IDLE     s 0x222226 0xE4E4E7 0x111114
    SEND_BAR       c 0x3A2623 0xF0C6C0 0x7A2A22
    METER_WELL     s 0x1E1E21 0xE9E9EC 0x0D0D10
    SLATE          c 0x7E8CA8 0x586A8C 0xB4C2DE
    INSERT_RIM     l 0x47474D 0xA6A6A9 0x8F8F92
    SLOT           s 0x222226 0xE4E4E7 0x111114
    STRIP_LOW      s 0x161618 0xF1F1F4 0x050508
    FIELD_ON       s 0x2A2A2F 0xDCDCDF 0x1A1A1D
    FIELD          s 0x26262A 0xE0E0E3 0x151518
    ROW_ON         s 0x34343A 0xCFCFD2 0x252528
    ROW            s 0x1E1E22 0xE9E9EC 0x0D0D10
    LIGHT_INK      x 0xF2F2F0 0xF7F7F5 0xFFFFFF
    INK_KEY        x 0x0B0B0D 0x1C1C20 0x000000
    KEY_EDGE       l 0x6C6C74 0x737377 0xA0A0A4
    SWAY_ROW       s 0x161619 0xEFEFF2 0x000000
    SWAY_RULE      l 0x2C2C31 0xD1D1D4 0x545457
    SWAY_HOT       s 0x3E3E45 0xD0D0D6 0x34343A
    STEP_BAR       s 0x151518 0xEDEDF0 0x141417
    STAGE_LOOP     s 0x1D1D22 0xE9E9EC 0x1A1A1E
    STAGE_LINE     l 0x26262B 0xDADADD 0x505053
    ROUTE_ON       s 0x2C2C32 0xD9D9DE 0x26262A
    COST           l 0x9A9AA1 0x5C5C62 0xD0D0D3
    COST_WELL      s 0x2A2A2F 0xD4D4D9 0x26262A
    CARRIED        c 0xD8E27A 0x5F6A12 0xE2EC86
    SWAY_1         c 0x4FC3F7 0x146A90 0x5BC7F7
    SWAY_2         c 0xFFB74D 0x885913 0xFFB84D
    SWAY_3         c 0x9CCC65 0x4A6C23 0x9CCC65
    SWAY_4         c 0xBA8CF2 0x8233E1 0xCEAEF5
    SWAY_5         c 0xF48FB1 0xBF1B52 0xF6A3BF
    SWAY_6         c 0x4DD0B1 0x1D705C 0x4DD0B1
    SWAY_7         c 0xE6D35A 0x6F6210 0xE6D35A
    LANDS          c 0x57D0C0 0x0F6B62 0x7FF0E2
    CURVE_ADD      c 0x5CB8F0 0x1B639E 0x86D2FF
    CURVE_SCALE    c 0xD8A24A 0x7E5410 0xFFC96B
    SWAY_8         c 0xFF8A65 0xAF3D19 0xFFA588
    // Sound behind the notes of the piano roll, where it is loudest.
    BEHIND         x 0x414C58 0xBDC6D1 0x2F3D4D
    // Notes by channel, pitch class, layer or pad. Neighbours differ in lightness.
    NOTE_1         c 0xEB635D 0xAA2428 0xFF9F97
    NOTE_2         c 0xFF9036 0xA95602 0xFFC49C
    NOTE_3         c 0xB48807 0x715403 0xE6B12C
    NOTE_4         c 0xA7B505 0x6A7205 0xCBD95B
    NOTE_5         c 0x33A340 0x036819 0x71CC76
    NOTE_6         c 0x09C2A2 0x017B66 0x30EAC5
    NOTE_7         c 0x069EAA 0x06626B 0x10CCDC
    NOTE_8         c 0x04B8FD 0x0074A2 0x98D9FF
    NOTE_9         c 0x5D8BF8 0x2B51B9 0x97B8FF
    NOTE_10        c 0xB79DFE 0x7B56C8 0xD5C9FE
    NOTE_11        c 0xC86CCE 0x8C3293 0xEE9BF3
    NOTE_12        c 0xFF84B8 0xBA3D78 0xFEBFD6
    NOTE_13        c 0xBABABA 0x6C6C6C 0xDEDEDE
    NOTE_14        c 0x8A8A8A 0x494949 0xB9B9B9
    NOTE_15        c 0xBF7946 0x743901 0xF2A875
    NOTE_16        c 0xA2BDD9 0x566F89 0xC5E1FE
    // The picture of the program, which is the same everywhere.
    MARK_HIGH      x 0x2E333A 0x2E333A 0x2E333A
    MARK_LOW       x 0x15171A 0x15171A 0x15171A
    MARK_RIM       x 0x4A515A 0x4A515A 0x4A515A
    MARK_BARS      x 0x56D6C9 0x56D6C9 0x56D6C9
    MARK_WAVE      x 0xFFAE52 0xFFAE52 0xFFAE52
}
const COUNT: usize = TABLE.len();

thread_local! {
    /// The colours in force. Only the thread that draws looks at them.
    static NOW: [Cell<u32>; COUNT] = std::array::from_fn(|i| Cell::new(TABLE[i].1[0]));
    static SHOWN: Cell<Look> = const { Cell::new(Look { theme: Theme::Dark, contrast: 0 }) };
}
thread_local! {
    /// Colours of one's own as this theme shows them.
    static FITTED: RefCell<BTreeMap<u32, u32>> = const { RefCell::new(BTreeMap::new()) };
}
/// A colour that somebody chose freely, moved as little as it takes to stand
/// out from the ground of this theme and to carry text.
pub fn seen(rgb: u32) -> u32 {
    if let Some(c) = FITTED.with(|f| f.borrow().get(&rgb).copied()) {
        return c;
    }
    let (away, text) = match SHOWN.with(Cell::get).theme {
        Theme::Light => (0x000000, 4.5),
        Theme::HighContrast => (0xFFFFFF, 7.),
        _ => (0xFFFFFF, 4.5),
    };
    let steps = (0..=32).map(|k| blend(rgb, away, k as f32 / 32.));
    let good = |c: &u32| ratio(*c, BASE) >= 3. && ratio(ink_on(*c), *c) >= text;
    let c = { steps }.find(good).unwrap_or(away);
    FITTED.with(|f| {
        let mut all = f.borrow_mut();
        if all.len() >= 1024 {
            all.clear();
        }
        all.insert(rgb, c);
    });
    c
}
/// Draw in these colours from now on, on this thread.
pub fn wear(look: Look) {
    if SHOWN.with(|s| s.replace(look)) == look {
        return;
    }
    NOW.with(|now| {
        for (cell, row) in now.iter().zip(TABLE) {
            cell.set(shade(look, row));
        }
    });
    FITTED.with(|f| f.borrow_mut().clear());
}
/// A colour of the table under a theme and contrast.
fn shade(look: Look, (role, colors): &(&str, [u32; 3])) -> u32 {
    let k = look.theme as usize;
    let (c, base) = (colors[k], TABLE[(BASE & 0xFFFF) as usize].1[k]);
    // Ink goes away from the ground, and the ground from the ink.
    let (ink, ground) = match look.theme {
        Theme::Light => (0x000000, 0xFFFFFF),
        _ => (0xFFFFFF, 0x000000),
    };
    let step = look.contrast.clamp(-1, 3) as f32;
    match (*role, step >= 0.) {
        ("t", true) => blend(c, ink, step * 0.25),
        ("t", false) => blend(c, base, 0.1),
        ("l", true) => blend(c, ink, step * 0.12),
        ("l", false) => blend(c, base, 0.3),
        ("s", true) => blend(c, ground, step * 0.22),
        ("s", false) => blend(c, base, 0.2),
        ("o", true) => blend(c, 0x000000, step * 0.05),
        _ => c,
    }
}
/// The colour behind a name. Colours that are none stay as they are.
pub fn lookup(c: u32) -> u32 {
    match c >> 24 {
        0 => c,
        _ => NOW.with(|n| n[(c & 0xFFFF) as usize].get()),
    }
}
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    [16, 8, 0].iter().fold(0, |out, &s| {
        let (p, q) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        out | ((p + (q - p) * t).round() as u32) << s
    })
}
/// Part of the way from one colour to another.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    blend(lookup(a), lookup(b), t)
}
/// Relative luminance after WCAG 2, from 0 to 1.
fn luminance(c: u32) -> f32 {
    let part = |s: u32| {
        let x = (lookup(c) >> s & 255) as f32 / 255.;
        match x <= 0.04045 {
            true => x / 12.92,
            false => ((x + 0.055) / 1.055).powf(2.4),
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}
/// Contrast ratio of two colours after WCAG 2, from 1 to 21.
pub fn ratio(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
/// Dark or light ink, whichever reads better on `ground`.
pub fn ink_on(ground: u32) -> u32 {
    let dark = ratio(DARK_INK, ground) >= ratio(LIGHT_INK, ground);
    let soft = if dark { DARK_INK } else { LIGHT_INK };
    // Halfway between light and dark it takes all there is.
    match ratio(soft, ground) >= 4.6 {
        true => soft,
        false if ratio(0x000000, ground) >= ratio(0xFFFFFF, ground) => 0x000000,
        false => 0xFFFFFF,
    }
}
/// How much of its colour the softest note has.
pub fn note_floor() -> f32 {
    match SHOWN.with(Cell::get).theme {
        // Bright enough for dark names on every note.
        Theme::HighContrast => 0.82,
        _ => 0.38,
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
