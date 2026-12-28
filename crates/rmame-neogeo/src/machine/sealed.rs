//! The program board of Vektorlogic's Super Bubble Pop.
//!
//! A chip sits between the program ROM and the slot. It hides three short
//! routines that the game cannot do without:
//!
//! | address  | sealed (ROM)        | open                 | used for             |
//! |----------|---------------------|----------------------|----------------------|
//! | `$3FF20` | `clr.l d0 ... rts`  | `rts`                | entering a round     |
//! | `$3FF22` |                     | `jmp $20000`         |                      |
//! | `$3FF28` | `tst.l d0 / rts`    | `addq.l #1,d0 / rts` | numbering text tiles |
//! | `$3FF2C` | `lsl.l #1,d0 / rts` | `subq.l #1,d0 / rts` | reading the joystick |
//!
//! The ROM holds sixteen identical `rts` words at `$3FF00`. The game reads one
//! of them and writes it to `$1080`, and which one it took is the command. The
//! words 4, 3, 6, 5 in that order open the routines and word 7 seals them.
//!
//! All of this follows from the game's own program. Its authors left a test of
//! the chip at `$3AEA` that opens it, compares `$3FF20` with the code expected
//! there and prints both. `the_authors_own_chip_test_passes` runs it. MAME
//! 0.289 patches the program instead. The nibbles exchanged between `$200` and
//! `$1FFF` were first described there.

const COMMANDS: std::ops::Range<usize> = 0x3ff00..0x3ff20;
const ROUTINES: std::ops::Range<usize> = COMMANDS.end..COMMANDS.end + OPEN.len();
pub(super) const PORT: usize = 0x1080;
const UNSEAL: u16 = 0x4365;
const SEAL: u16 = 7;
#[rustfmt::skip]
const OPEN: [u8; 16] = [
    0x4e, 0x75,                         // rts
    0x4e, 0xf9, 0x00, 0x02, 0x00, 0x00, // jmp    $20000
    0x52, 0x80, 0x4e, 0x75,             // addq.l #1, d0 / rts
    0x53, 0x80, 0x4e, 0x75,             // subq.l #1, d0 / rts
];

#[derive(Clone)]
pub(super) struct Sealed {
    /// The program from the command words up. The bus asks for it only beyond
    /// the end of its own copy, so other cartridges pay nothing for this one.
    rom: std::sync::Arc<[u8]>,
    /// The command word read last, and the last four given, a digit each.
    word: u8,
    given: u16,
    open: bool,
}

impl Sealed {
    pub(super) fn fit(name: &str, program: &mut Vec<u8>) -> Option<Self> {
        if name != "sbp" || program.len() < ROUTINES.end {
            return None;
        }
        for byte in &mut program[0x200..0x2000] {
            *byte = byte.rotate_left(4);
        }
        Some(Self {
            rom: program.split_off(COMMANDS.start).into(),
            word: 0,
            given: 0,
            open: false,
        })
    }

    pub(super) fn read(&mut self, addr: usize) -> u8 {
        if COMMANDS.contains(&addr) {
            self.word = ((addr - COMMANDS.start) / 2) as u8;
        } else if self.open && ROUTINES.contains(&addr) {
            return OPEN[addr - ROUTINES.start];
        }
        let at = addr.wrapping_sub(COMMANDS.start);
        self.rom.get(at).copied().unwrap_or(0xff)
    }

    pub(super) fn command(&mut self) {
        self.given = self.given << 4 | u16::from(self.word);
        if self.given == UNSEAL {
            self.open = true;
        } else if self.given & 15 == SEAL {
            self.open = false;
        }
    }

    pub(super) fn reset(&mut self) {
        (self.word, self.given, self.open) = (0, 0, false);
    }

    pub(super) fn save(&self) -> [u8; 4] {
        let [lo, hi] = self.given.to_le_bytes();
        [self.word, lo, hi, self.open.into()]
    }

    /// False if no chip can be in this state.
    pub(super) fn load(&mut self, [word, lo, hi, open]: [u8; 4]) -> bool {
        self.word = word;
        self.given = u16::from_le_bytes([lo, hi]);
        self.open = open != 0;
        word < 16 && open < 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NeoGeoMachine, instantiate_neogeo_machine, video::NEOGEO_WIDTH};
    use rmame_core::{ArcadeInput, Machine, RomSetLoader};
    use rmame_m68k::{Bus68k, M68k};

    fn sbp() -> NeoGeoMachine {
        let path = std::env::var("RMAME_ROMPATH").expect("set RMAME_ROMPATH");
        let loader = RomSetLoader::from_rompath_str(&path);
        instantiate_neogeo_machine("sbp", &loader).unwrap()
    }

    fn give(chip: &mut Sealed, words: &[usize]) {
        for word in words {
            chip.read(COMMANDS.start + 2 * word);
            chip.command();
        }
    }

    #[test]
    fn only_the_right_words_in_order_open_the_routines() {
        let mut program: Vec<u8> = (0..0x100000).map(|i| (i / 3) as u8).collect();
        let plain = program.clone();
        assert!(Sealed::fit("mslug", &mut program).is_none());
        assert_eq!(program, plain);
        let mut chip = Sealed::fit("sbp", &mut program).unwrap();
        assert_eq!(program.len(), COMMANDS.start);
        assert_eq!(program[..0x200], plain[..0x200]);
        assert_eq!(program[0x204], plain[0x204].rotate_left(4));
        assert_eq!(program[0x2000..], plain[0x2000..COMMANDS.start]);

        let code = |c: &mut Sealed| ROUTINES.map(|a| c.read(a)).collect::<Vec<_>>();
        let sealed = plain[ROUTINES].to_vec();
        assert_eq!(code(&mut chip), sealed);
        for wrong in [&[4, 3, 6][..], &[7, 4, 3, 5, 6], &[4, 3, 6, 7, 5]] {
            give(&mut chip, wrong);
            assert_eq!(code(&mut chip), sealed);
        }
        give(&mut chip, &[7, 7, 4, 3, 6, 5]);
        assert_eq!(code(&mut chip), OPEN);
        let saved = chip.save();
        give(&mut chip, &[7]);
        assert_eq!(code(&mut chip), sealed);
        assert!(chip.load(saved));
        assert_eq!(code(&mut chip), OPEN);
        assert!(!chip.clone().load([16, 0, 0, 0]) && !chip.clone().load([0, 0, 0, 2]));
        chip.reset();
        assert_eq!(code(&mut chip), sealed);
        assert_eq!(chip.read(0xfffff), plain[0xfffff]);
        assert_eq!(chip.read(0x100000), 0xff);
    }

    /// The routine loops for ever, showing the difference, if a word is wrong.
    #[test]
    #[ignore = "requires local ROMs and MVS BIOS via RMAME_ROMPATH"]
    fn the_authors_own_chip_test_passes() {
        const TEST: u32 = 0x3aea;
        const DONE: u32 = 0x10_8000;
        let mut m = sbp();
        for _ in 0..300 {
            m.run_frame(&Default::default());
        }
        let passes = |bus: &mut super::super::NeoGeoBus| {
            let mut cpu = M68k::new();
            cpu.pc = TEST;
            cpu.a[7] = 0x10_f000;
            bus.write_u16(cpu.a[7], (DONE >> 16) as u16);
            bus.write_u16(cpu.a[7] + 2, DONE as u16);
            (0..200_000).any(|_| {
                cpu.step(bus);
                cpu.pc == DONE
            })
        };
        assert!(passes(&mut m.bus));
        // The test does notice: with a chip that never opens it must fail.
        m.bus.sealed = None;
        let mut whole = m.bus.p_rom.to_vec();
        whole.resize(0x100000, 0x4e);
        m.bus.p_rom = whole.into();
        assert!(!passes(&mut m.bus));
    }

    /// One credit, played by a search for good moves and then written down.
    /// Each letter walks left (a-h) or right (A-H) for longer and longer and
    /// drops the bubbles, 64 frames in all. Three levels are cleared.
    const MOVES: &str = "bcCDAfbCCdCDdCBAbcDBAFFfcGFbBeCBbdHBeBebDafdeCaHhbcFBGbb\
                         CgCaAAEHhDhhDDfbBEhCDDfbGAADBcBGAhDGBghHDchDdChbaCEFEgee";

    /// After each move the level, the tokens won and the lights lit for them.
    fn play(m: &mut NeoGeoMachine, reload: bool) -> Vec<[u8; 3]> {
        let mut heard = false;
        let mut frame = |m: &mut NeoGeoMachine, input: ArcadeInput| {
            let mut pcm = Vec::new();
            m.run_frame(&input);
            m.take_audio_samples(&mut pcm);
            heard |= pcm.iter().any(|v| v.unsigned_abs() > 1000);
        };
        for f in 1..=1450 {
            let mut input = ArcadeInput::default();
            input.p1.coin = (700..=710).contains(&f);
            input.p1.start = (800..=810).contains(&f);
            // Take the first character and the first skill level.
            input.p1.buttons[0] = (1100..=1290).contains(&f) && (f - 1100) % 120 < 8;
            frame(m, input);
        }
        let seen = MOVES.bytes().enumerate().map(|(n, letter)| {
            let walk = (letter.to_ascii_uppercase() - b'A') * 7;
            for f in 0..64 {
                let mut input = ArcadeInput::default();
                input.p1.left = letter.is_ascii_lowercase() && f < walk;
                input.p1.right = letter.is_ascii_uppercase() && f < walk;
                input.p1.buttons[0] = (walk + 2..walk + 6).contains(&f);
                frame(m, input);
            }
            if reload && n % 10 == 5 {
                let saved = m.save_state().unwrap();
                m.reset();
                m.load_state(&saved).unwrap();
            }
            let bright = |y: usize| m.framebuffer[(y * NEOGEO_WIDTH + 276) * 4 + 1] > 128;
            let lights = [115, 137, 158, 180, 202].map(bright);
            let ram = &m.bus.work_ram;
            [
                ram[0x82bd] + 1,
                ram[0x81ec],
                lights.iter().filter(|&&lit| lit).count() as u8,
            ]
        });
        let seen = seen.collect();
        assert!(heard);
        seen
    }

    #[test]
    #[ignore = "requires local ROMs and MVS BIOS via RMAME_ROMPATH"]
    fn three_levels_are_cleared_and_the_token_lights_follow() {
        let (seen, again) = std::thread::scope(|s| {
            let again = s.spawn(|| play(&mut sbp(), true));
            (play(&mut sbp(), false), again.join().unwrap())
        });
        for [level, tokens, lights] in &seen {
            assert_eq!(tokens, lights, "level {level}");
        }
        let mut won = [0; 5];
        for [level, tokens, _] in &seen {
            won[*level as usize] = won[*level as usize].max(*tokens);
        }
        assert_eq!(won, [0, 3, 3, 3, 0]);
        assert_eq!(again, seen, "a restored game went differently");
    }
}
