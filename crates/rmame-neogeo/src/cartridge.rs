//! Cartridges whose ROMs are scrambled. Everything is put in order once, when
//! the game loads. Chips that also take part while it runs are in
//! `machine/chip.rs`.
//!
//! The keys and patterns are ported from MAME 0.289. They were worked out by
//! the people named in LICENSE-MAME, next to this crate's manifest.
mod bootleg;
mod graphics;
mod keys;
mod program;
mod samples;
#[cfg(test)]
mod tests;
use crate::video::TextBanks;
use keys::{CMC42, CMC50};

/// The chips of one cartridge, without the parts every cartridge shares.
#[derive(Default)]
pub(crate) struct Roms {
    pub(crate) program: Vec<u8>,
    pub(crate) text: Vec<u8>,
    pub(crate) sprites: Vec<u8>,
    pub(crate) sound: Vec<u8>,
    pub(crate) samples: Vec<u8>,
    pub(crate) samples_b: Vec<u8>,
}

/// A number made of chosen bits of `value`, highest first.
pub(crate) fn pick<const N: usize>(value: usize, bits: [u8; N]) -> usize {
    bits.iter().fold(0, |v, bit| v << 1 | value >> bit & 1)
}

/// Bytes of text tiles without and with banks.
const SMALL: usize = 0x20000;
const LARGE: usize = 0x80000;

impl Roms {
    /// CMC42: sprites, with the text behind them.
    fn cmc42(&mut self, key: u8, text: usize) {
        CMC42.sprites(&mut self.sprites, key);
        self.text = graphics::text(&self.sprites, text);
    }

    /// CMC50: the same and the sound program.
    fn cmc50(&mut self, key: u8, text: usize) {
        self.cmc50_with_text(key);
        self.text = graphics::text(&self.sprites, text);
    }

    /// CMC50 on a board that has a text ROM of its own.
    fn cmc50_with_text(&mut self, key: u8) {
        self.cmc50_sound();
        CMC50.sprites(&mut self.sprites, key);
    }

    fn cmc50_sound(&mut self) {
        self.sound.resize(0x80000, 0);
        graphics::sound(&mut self.sound);
    }

    /// The banks of the boards that came after CMC50 are moved as well.
    fn banks(&mut self, order: &[usize]) {
        program::reorder(&mut self.program[0x100000..], 0x80000, order);
    }
}

pub(crate) fn unscramble(game: &str, roms: &mut Roms) {
    let r = roms;
    match game {
        "kof98" | "kof98a" | "kof98k" | "kof98ka" => program::kof98(&mut r.program),
        // SMA and CMC42, or CMC50 in the last of them. Some boards have a
        // plain program instead of SMA.
        "kof99" | "kof99e" | "kof99h" | "kof99k" => {
            program::KOF99.unscramble(&mut r.program);
            r.cmc42(0x00, SMALL);
        }
        "kof99ka" => r.cmc42(0x00, SMALL),
        "garou" | "garouha" => {
            program::GAROU.unscramble(&mut r.program);
            r.cmc42(0x06, LARGE);
        }
        "garouh" => {
            program::GAROUH.unscramble(&mut r.program);
            r.cmc42(0x06, LARGE);
        }
        "mslug3" => {
            program::MSLUG3.unscramble(&mut r.program);
            r.cmc42(0xad, LARGE);
        }
        "mslug3a" => {
            program::MSLUG3A.unscramble(&mut r.program);
            r.cmc42(0xad, LARGE);
        }
        "mslug3h" => r.cmc42(0xad, LARGE),
        "kof2000" => {
            program::KOF2000.unscramble(&mut r.program);
            r.cmc50(0x00, LARGE);
        }
        "kof2000n" => r.cmc50(0x00, LARGE),
        // CMC42 alone.
        "bangbead" => r.cmc42(0xf8, SMALL),
        "ganryu" => r.cmc42(0x07, SMALL),
        "nitd" => r.cmc42(0xff, SMALL),
        "preisle2" => r.cmc42(0x9f, SMALL),
        "s1945p" => r.cmc42(0x05, SMALL),
        "sengoku3" | "sengoku3a" => r.cmc42(0xfe, SMALL),
        "zupapa" => r.cmc42(0xbd, SMALL),
        // CMC50 alone.
        "jockeygp" | "jockeygpa" => r.cmc50(0xac, SMALL),
        "kof2001" | "kof2001h" => r.cmc50(0x1e, SMALL),
        // CMC50 and the first use of PCM2.
        "mslug4" | "mslug4h" => {
            r.cmc50(0x31, LARGE);
            samples::halves(&mut r.samples, 8);
        }
        "ms4plus" => {
            r.cmc50_with_text(0x31);
            samples::halves(&mut r.samples, 8);
        }
        "rotd" | "rotdh" => {
            r.cmc50(0x3f, SMALL);
            samples::halves(&mut r.samples, 16);
        }
        "pnyaa" | "pnyaaa" => {
            r.cmc50(0x2e, SMALL);
            samples::halves(&mut r.samples, 4);
        }
        // The same with keys for the samples and moved program blocks.
        "kof2002" => {
            r.banks(&program::KOF2002);
            r.cmc50(0xec, SMALL);
            samples::KOF2002.unscramble(&mut r.samples);
        }
        "kf2k2pls" | "kf2k2pla" => {
            r.banks(&program::KOF2002);
            r.cmc50_with_text(0xec);
            samples::KOF2002.unscramble(&mut r.samples);
        }
        "matrim" => {
            r.banks(&program::KOF2002);
            r.cmc50(0x6a, LARGE);
            samples::MATRIM.unscramble(&mut r.samples);
        }
        "samsho5" | "samsho5a" | "samsho5h" => {
            program::reorder(&mut r.program, 0x80000, &program::SAMSHO5);
            r.cmc50(0x0f, SMALL);
            samples::SAMSHO5.unscramble(&mut r.samples);
        }
        "samsh5sp" | "samsh5sph" | "samsh5spho" => {
            program::reorder(&mut r.program, 0x80000, &program::SAMSH5SP);
            r.cmc50(0x0d, SMALL);
            samples::SAMSH5SP.unscramble(&mut r.samples);
        }
        // The same and PVC.
        "mslug5" | "mslug5h" => {
            program::MSLUG5.unscramble(&mut r.program);
            r.cmc50(0x19, SMALL);
            samples::MSLUG5.unscramble(&mut r.samples);
        }
        "svc" => {
            program::SVC.unscramble(&mut r.program);
            r.cmc50(0x57, LARGE);
            samples::SVC.unscramble(&mut r.samples);
        }
        "kof2003" => {
            program::KOF2003.unscramble(&mut r.program);
            r.cmc50(0x9d, LARGE);
            samples::KOF2003.unscramble(&mut r.samples);
        }
        "kof2003h" => {
            program::KOF2003H.unscramble(&mut r.program);
            r.cmc50(0x9d, LARGE);
            samples::KOF2003.unscramble(&mut r.samples);
        }
        _ => return copies(game, r),
    }
    // The sound processor has no more address lines than this.
    r.sound.truncate(0x40000);
}

/// Boards that are not SNK's.
fn copies(game: &str, r: &mut Roms) {
    // These have some small chips wired with their halves exchanged.
    if matches!(game, "svcboot" | "svcplus" | "svcplusa" | "svcsplus") {
        r.sound.rotate_left(0x10000);
        r.sound.resize(0x40000, 0);
    }
    if matches!(game, "svcboot" | "svcplusa") {
        r.text.rotate_left(0x10000);
    }
    match game {
        "garoubl" => {
            bootleg::text_lines(&mut r.text);
            bootleg::sprites(&mut r.sprites);
        }
        "mslug3b6" => {
            bootleg::text_lines(&mut r.text);
            CMC42.sprites(&mut r.sprites, 0xad);
        }
        "ms5plus" => {
            r.cmc50_with_text(0x19);
            samples::MSLUG5.unscramble(&mut r.samples);
            bootleg::text_halves(&mut r.text);
        }
        "mslug5b" => {
            bootleg::mslug5b(&mut r.sprites, &mut r.samples);
            bootleg::text_lines(&mut r.text);
        }
        "kof97oro" => {
            bootleg::kof97oro(&mut r.program);
            bootleg::text_halves(&mut r.text);
            bootleg::sprites(&mut r.sprites);
        }
        "kog" => {
            bootleg::kog(&mut r.program);
            bootleg::text_halves(&mut r.text);
            bootleg::sprites(&mut r.sprites);
        }
        "lans2004" => {
            bootleg::lans2004(&mut r.program);
            bootleg::samples(&mut r.samples);
            bootleg::text_halves(&mut r.text);
            bootleg::sprites(&mut r.sprites);
        }
        "samsho5b" => {
            bootleg::samsho5b(&mut r.program);
            bootleg::samples(&mut r.samples);
            bootleg::text_halves(&mut r.text);
            bootleg::sprites(&mut r.sprites);
        }
        "kof2002b" => {
            r.banks(&program::KOF2002);
            samples::KOF2002.unscramble(&mut r.samples);
            r.cmc50_sound();
            bootleg::kof2002b_tiles(&mut r.sprites);
            bootleg::kof2002b_tiles(&mut r.text);
        }
        "kf2k2mp" => {
            bootleg::kf2k2mp(&mut r.program);
            samples::KOF2002.unscramble(&mut r.samples);
            r.cmc50_with_text(0xec);
            bootleg::text_lines(&mut r.text);
        }
        "kf2k2mp2" => {
            bootleg::kf2k2mp2(&mut r.program);
            samples::KOF2002.unscramble(&mut r.samples);
            r.cmc50_with_text(0xec);
            bootleg::text_halves(&mut r.text);
        }
        "kf10thep" => {
            bootleg::kf10thep(&mut r.program);
            bootleg::text_halves(&mut r.text);
        }
        "kf2k5uni" => bootleg::kf2k5uni(&mut r.program, &mut r.text, &mut r.sound),
        "kof2k4se" => bootleg::kof2k4se(&mut r.program),
        "kof10th" => bootleg::kof10th(&mut r.program),
        "cthd2003" | "ct2k3sa" | "ct2k3sp" => {
            match game {
                "cthd2003" => bootleg::quarters(&mut r.text),
                "ct2k3sp" => bootleg::ct2k3sp_text(&mut r.text),
                _ => {}
            }
            bootleg::quarters(&mut r.sound);
            bootleg::cthd_sprites(&mut r.sprites);
            bootleg::cthd2003(&mut r.program);
        }
        "matrimbl" => {
            r.banks(&program::KOF2002);
            r.text = graphics::text(&r.sprites, LARGE);
            bootleg::matrimbl_sound(&mut r.sound);
            bootleg::cthd_sprites(&mut r.sprites);
        }
        "kf2k3bl" | "kf2k3bla" | "kf2k3pl" | "kf2k3upl" => {
            CMC50.sprites(&mut r.sprites, 0x9d);
            samples::KOF2003.unscramble(&mut r.samples);
            match game {
                "kf2k3bl" => bootleg::kf2k3bl(&mut r.program),
                "kf2k3upl" => bootleg::kf2k3upl(&mut r.program),
                _ => bootleg::kf2k3pl(&mut r.program),
            }
            if game == "kf2k3upl" {
                bootleg::text_lines(&mut r.text);
            } else {
                bootleg::text_halves(&mut r.text);
            }
        }
        "svcboot" => {
            bootleg::svcboot(&mut r.program);
            bootleg::svc_sprites(&mut r.sprites);
        }
        "svcplus" => {
            bootleg::svcplus(&mut r.program);
            bootleg::svc_sprites(&mut r.sprites);
            bootleg::text_halves(&mut r.text);
        }
        "svcplusa" => {
            bootleg::svcplusa(&mut r.program);
            bootleg::svc_sprites(&mut r.sprites);
        }
        "svcsplus" => {
            bootleg::svcsplus(&mut r.program);
            bootleg::svc_sprites(&mut r.sprites);
            bootleg::text_lines(&mut r.text);
        }
        _ => return,
    }
    r.sound.truncate(0x40000);
}

/// How the text layer reaches beyond its first 4,096 tiles.
pub(crate) fn text_banks(game: &str) -> TextBanks {
    match game {
        "garou" | "garouh" | "garouha" | "mslug3" | "mslug3a" | "mslug3h" | "mslug4"
        | "mslug4h" => TextBanks::ByRow,
        "kof2000" | "kof2000n" | "svc" | "kof2003" | "kof2003h" | "matrim" | "matrimbl" => {
            TextBanks::ByCell
        }
        _ => TextBanks::One,
    }
}
