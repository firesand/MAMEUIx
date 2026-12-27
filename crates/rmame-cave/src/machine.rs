//! One machine owns its clock phases, IRQ lines, mutable EEPROM and audio queue.
//! Timing and register references: MAME src/mame/atlus/cave.cpp.
use crate::{
    Board, VideoRam,
    bus::Bus,
    eeprom::Eeprom,
    panels::{Displays, Panels},
};
use rmame_core::{
    AUDIO_SAMPLE_RATE, ArcadeInput, CoreError, LoadedRomSet, Machine, MachineMetadata,
};
use rmame_m68k::M68k;

// 15,625 lines/s, 271.5 lines per frame. This division is exact.
const fn frame_clocks(hz: u32) -> u32 {
    (hz / 15_625) * 543 / 2
}
const WATCHDOG: u32 = 16_000_000 / 10 * 54;
const MAGIC: &[u8] = b"RCAVE001";

pub(super) fn invalid(reason: &str) -> CoreError {
    CoreError::InvalidState(reason.into())
}

pub(super) fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], CoreError> {
    let (value, rest) = input
        .split_first_chunk()
        .ok_or_else(|| invalid("truncated CAVE state"))?;
    *input = rest;
    Ok(*value)
}

pub(super) fn read_words(input: &mut &[u8], words: &mut [u16]) -> Result<(), CoreError> {
    let (raw, rest) = input
        .split_at_checked(words.len() * 2)
        .ok_or_else(|| invalid("truncated CAVE RAM"))?;
    for (word, bytes) in words.iter_mut().zip(raw.as_chunks::<2>().0) {
        *word = u16::from_le_bytes(*bytes);
    }
    *input = rest;
    Ok(())
}

pub struct CaveMachine {
    meta: &'static MachineMetadata,
    cpu: M68k,
    bus: Bus,
    video: Displays,
    frame: u64,
    overshoot: u32,
    sample_phase: u32,
    rgba: Vec<u8>,
    pcm: Vec<i16>,
}

impl CaveMachine {
    pub(super) fn new(
        meta: &'static MachineMetadata,
        board: Board,
        mut roms: LoadedRomSet,
    ) -> Result<Self, CoreError> {
        let mut bus = Bus::new(board, &mut roms)?;
        let mut cpu = M68k::new();
        cpu.reset(&mut bus);
        let mut video = Displays::new(board, &mut roms);
        let mut rgba = vec![0; (meta.screen_width * meta.screen_height * 4) as usize];
        video.render(&bus.ram, bus.panels.as_deref(), &mut rgba);
        Ok(Self {
            meta,
            cpu,
            bus,
            video,
            frame: 0,
            overshoot: 0,
            sample_phase: 0,
            rgba,
            pcm: Vec::with_capacity(1670),
        })
    }

    /// Advance to the next hardware event. An instruction which crosses a
    /// deadline is paid for exactly once, including across frame boundaries.
    fn advance(&mut self, mut clocks: u32) {
        let hz = self.bus.board.main_hz();
        while clocks > 0 {
            let until_sample = (hz - self.sample_phase).div_ceil(AUDIO_SAMPLE_RATE);
            let mut ticks = clocks.min(until_sample);
            if let Some(panels) = &self.bus.panels {
                ticks = ticks.min(panels.until_irq());
            }
            if self.bus.board.z80() {
                while self.overshoot < ticks {
                    self.overshoot += self.cpu.step(&mut self.bus);
                    // The command latch suspends the main CPU while the
                    // Z80 accepts the word. Sound clocks continue to run.
                    self.overshoot += self.bus.audio.take_wait_cycles();
                }
            } else if self.overshoot < ticks {
                self.overshoot += self
                    .cpu
                    .run_cycles(&mut self.bus, (ticks - self.overshoot) as i32)
                    as u32;
            }
            self.overshoot -= ticks;
            if let Some(panels) = &mut self.bus.panels {
                panels.clock(ticks);
            }
            if self.bus.board.medal() {
                self.bus.medal.clock(ticks, hz);
                self.bus.eeprom.clock(ticks);
            }
            self.sample_phase += ticks * AUDIO_SAMPLE_RATE;
            if self.sample_phase >= hz {
                self.sample_phase -= hz;
                let (l, r) = self.bus.audio.sample();
                self.pcm.extend([l, r]);
            }
            clocks -= ticks;
        }
    }

    fn end_blank(&mut self) {
        self.bus.blanking = false;
        self.bus.toggle = !self.bus.toggle;
    }

    /// Two ordinary power cycles let Namco's own initialization routines
    /// program the erased settings EEPROM and then format battery-backed RAM.
    /// Neither the game image nor the settings are patched or pre-seeded.
    pub(super) fn initialize_backup(&mut self) {
        eprintln!(
            "[{}] initializing blank EEPROM and backup RAM with two power cycles",
            self.meta.short_name
        );
        for _ in 0..2 {
            // Allow the slowest board (Battle Scratch) to finish and display
            // its power-off prompt before resetting the devices.
            for _ in 0..450 {
                self.run_frame(&ArcadeInput::default());
                self.pcm.clear();
            }
            self.reset();
        }
    }
}

impl Machine for CaveMachine {
    fn metadata(&self) -> &MachineMetadata {
        self.meta
    }

    fn reset(&mut self) {
        self.bus.reset();
        self.cpu = M68k::new();
        self.cpu.reset(&mut self.bus);
        self.video.reset();
        self.video
            .render(&self.bus.ram, self.bus.panels.as_deref(), &mut self.rgba);
        self.pcm.clear();
        self.frame = 0;
        self.overshoot = 0;
        self.sample_phase = 0;
    }

    fn run_frame(&mut self, input: &ArcadeInput) {
        let hz = self.bus.board.main_hz();
        let frame = frame_clocks(hz);
        let blank = hz / 500;
        let watchdog = match self.bus.board {
            Board::Ppsatan => hz,
            b if b.namco() => 3 * hz,
            Board::Gaia | Board::Metmqstr => 3 * hz,
            board if board.sprite013() => WATCHDOG,
            _ => 0,
        };
        if watchdog != 0 {
            if self.bus.watchdog >= watchdog {
                self.bus.reset_devices();
                self.cpu.reset(&mut self.bus);
                self.video.reset();
                self.overshoot = 0;
            }
            self.bus.watchdog += frame;
        }
        self.bus.input.update(self.bus.board, input);
        if let Some(panels) = &mut self.bus.panels {
            panels.sample(input);
        }
        if self.bus.board.medal() {
            self.bus.medal.sample_inputs(input);
        }
        // The 2 ms blanking interval can wrap into the next frame. The
        // interrupt latch stays set until the 68000 reads the acknowledge port.
        let lead = match self.bus.board {
            Board::Donpachi | Board::Ddonpach => 90 * 16,
            Board::Feveron | Board::Agallet => 100 * 16,
            board if board.delayed_sprites() => frame,
            _ => blank,
        };
        let mut elapsed = 0;
        if self.bus.board == Board::Agallet && self.frame == 0 {
            // The reset supervisor pulses RESET again 1 ms into power-up.
            elapsed = hz / 1000;
            self.advance(elapsed);
            self.cpu.reset(&mut self.bus);
        }
        if self.bus.blanking && lead < blank {
            elapsed = blank - lead;
            self.advance(elapsed);
            self.end_blank();
        }
        self.advance(frame - lead - elapsed);
        self.video.latch(&self.bus.ram, self.bus.panels.as_deref());
        self.bus.vblank_pending = true;
        self.bus.blanking = true;
        self.advance(lead.min(blank));
        if lead >= blank {
            self.end_blank();
            if self.bus.board.delayed_sprites() {
                self.bus.startup_pending = true;
            }
            self.advance(lead - blank);
        }
        self.video
            .render(&self.bus.ram, self.bus.panels.as_deref(), &mut self.rgba);
        self.frame = self.frame.wrapping_add(1);
    }

    fn framebuffer_rgba(&self) -> &[u8] {
        &self.rgba
    }

    fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.pcm);
    }

    fn save_state(&self) -> Result<Vec<u8>, CoreError> {
        let b = &self.bus;
        let ram = &b.ram;
        let mut out = Vec::with_capacity(0x60000);
        out.extend(MAGIC);
        out.extend(self.meta.short_name.as_bytes());
        out.push(0);
        out.extend(self.frame.to_le_bytes());
        out.extend(self.overshoot.to_le_bytes());
        out.extend(self.sample_phase.to_le_bytes());
        out.extend(b.watchdog.to_le_bytes());
        out.extend([
            b.vblank_pending as u8,
            b.startup_pending as u8,
            b.blanking as u8,
            b.toggle as u8,
        ]);
        out.extend(b.input.held.map(u8::from));
        out.extend(b.input.pulses);
        if b.board.medal() {
            b.medal.save(&mut out);
        }
        if let Some(panels) = &b.panels {
            panels.save(&mut out);
        }
        self.cpu.save_state(&mut out);
        for block in [
            &b.work[..],
            &b.extra,
            &ram.sprites,
            &ram.palette,
            &ram.regs,
            ram.ctrl.as_flattened(),
            &ram.layers[0],
            &ram.layers[1],
            &ram.layers[2],
        ] {
            for word in block {
                out.extend(word.to_le_bytes());
            }
        }
        b.eeprom.save(&mut out);
        b.audio.save(&mut out);
        out.extend((self.pcm.len() as u64).to_le_bytes());
        for sample in &self.pcm {
            out.extend(sample.to_le_bytes());
        }
        self.video.save(&mut out);
        Ok(out)
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), CoreError> {
        // Parse into fresh mutable storage first. Bad input must leave the
        // running machine unchanged, including the sound and sprite latches.
        let mut bytes = data
            .strip_prefix(MAGIC)
            .and_then(|s| s.strip_prefix(self.meta.short_name.as_bytes()))
            .and_then(|s| s.strip_prefix(&[0]))
            .ok_or_else(|| invalid("incompatible CAVE save or ROM set"))?;
        let frame = u64::from_le_bytes(take(&mut bytes)?);
        let overshoot = u32::from_le_bytes(take(&mut bytes)?);
        let sample_phase = u32::from_le_bytes(take(&mut bytes)?);
        let watchdog = u32::from_le_bytes(take(&mut bytes)?);
        let [vblank, startup, blanking, toggle, c1, c2] = take(&mut bytes)?;
        let pulses: [u8; 2] = take(&mut bytes)?;
        let hz = self.bus.board.main_hz();
        let clocks_per_frame = frame_clocks(hz);
        let medal = if self.bus.board.medal() {
            crate::medal::Medal::load(&mut bytes, hz)?
        } else {
            Default::default()
        };
        let panels = if self.bus.panels.is_some() {
            Some(Panels::load(&mut bytes)?)
        } else {
            None
        };
        let impulse = if self.bus.board.medal() { 10 } else { 6 };
        if overshoot > 1024
            || sample_phase >= hz
            || watchdog > WATCHDOG + clocks_per_frame
            || [vblank, startup, blanking, toggle, c1, c2]
                .iter()
                .any(|&v| v > 1)
            || pulses.iter().any(|&v| v > impulse)
        {
            return Err(invalid("invalid CAVE clocks or I/O state"));
        }
        let mut cpu = M68k::new();
        cpu.load_state(&mut bytes).map_err(invalid)?;
        let mut work = vec![0; self.bus.work.len()];
        let mut extra = vec![0; self.bus.extra.len()];
        let mut ram = VideoRam::default();
        for block in [
            &mut work[..],
            &mut extra,
            &mut ram.sprites,
            &mut ram.palette,
            &mut ram.regs,
            ram.ctrl.as_flattened_mut(),
        ] {
            read_words(&mut bytes, block)?;
        }
        for layer in &mut ram.layers {
            read_words(&mut bytes, layer)?;
        }
        let eeprom = Eeprom::load_timed(&mut bytes, if self.bus.board.namco() { hz } else { 0 })?;
        let mut audio = self.bus.audio.clone();
        audio.load(&mut bytes)?;
        let count = u64::from_le_bytes(take(&mut bytes)?);
        if count % 2 != 0 || count > (bytes.len() / 2) as u64 {
            return Err(invalid("invalid CAVE audio queue"));
        }
        let (raw, latch) = bytes.split_at(count as usize * 2);
        let pcm = raw
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        self.video.load_exact(latch)?;
        self.cpu = cpu;
        self.frame = frame;
        self.overshoot = overshoot;
        self.sample_phase = sample_phase;
        self.pcm = pcm;
        let b = &mut self.bus;
        b.work = work;
        b.extra = extra;
        b.ram = ram;
        b.eeprom = eeprom;
        b.audio = audio;
        b.medal = medal;
        b.panels = panels;
        b.watchdog = watchdog;
        b.input.pulses = pulses;
        b.input.held = [c1 != 0, c2 != 0];
        b.blanking = blanking != 0;
        b.toggle = toggle != 0;
        b.vblank_pending = vblank != 0;
        b.startup_pending = startup != 0;
        self.video
            .render(&b.ram, b.panels.as_deref(), &mut self.rgba);
        Ok(())
    }

    fn debug_summary(&self) -> String {
        format!(
            "[{}] frame={} M68k(PC={:#08x} SR={:#06x}) irq={} cycles={}",
            self.meta.short_name,
            self.frame,
            self.cpu.pc,
            self.cpu.sr,
            self.bus.ipl(),
            self.cpu.total_cycles
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Tiny interrupt-driven program. The handler reads the VBlank ACK port,
    // increments a word in work RAM and returns to the STOP loop.
    fn diagnostic() -> CaveMachine {
        let mut roms = LoadedRomSet::default();
        let mut program = vec![0; 0x200];
        program[..4].copy_from_slice(&0x110000u32.to_be_bytes());
        program[4..8].copy_from_slice(&0x100u32.to_be_bytes());
        program[100..104].copy_from_slice(&0x140u32.to_be_bytes());
        for (pos, words) in [
            (0x100, &[0x4e72u16, 0x2000, 0x60fa][..]),
            (
                0x140,
                &[0x3039, 0x0080, 0x0004, 0x5279, 0x0010, 0x0000, 0x4e73][..],
            ),
        ] {
            for (dst, word) in program[pos..].as_chunks_mut::<2>().0.iter_mut().zip(words) {
                *dst = word.to_be_bytes();
            }
        }
        roms.regions.insert("maincpu".into(), program);
        roms.regions.insert("eeprom".into(), vec![0; 128]);
        CaveMachine::new(
            crate::find_cave_machine("ddonpach").unwrap(),
            Board::Ddonpach,
            roms,
        )
        .unwrap()
    }

    #[test]
    fn one_acknowledged_vblank_per_frame_with_exact_clock_and_sample_totals() {
        let mut m = diagnostic();
        for n in 1..=125 {
            m.run_frame(&ArcadeInput::default());
            assert_eq!(m.bus.work[0], n);
            assert_eq!(
                m.cpu.total_cycles - m.overshoot as u64,
                u64::from(n) * 278_016
            );
        }
        assert_eq!(m.pcm.len() / 2, 104_256);
    }

    #[test]
    fn load_is_atomic_preserves_queued_samples_and_rejects_wrong_sets() {
        let mut m = diagnostic();
        let mut input = ArcadeInput::default();
        input.p1.coin = true;
        m.run_frame(&input);
        let state = m.save_state().unwrap();
        let mut next = diagnostic();
        let mut wrong = state.clone();
        wrong[MAGIC.len()] = b'?';
        assert!(next.load_state(&wrong).is_err());
        next.load_state(&state).unwrap();
        assert_eq!(next.save_state().unwrap(), state);
        m.run_frame(&input);
        let expected = m.save_state().unwrap();
        for length in [0, 10, 32, 200, 10000, state.len() - 1] {
            assert!(m.load_state(&state[..length]).is_err());
        }
        assert_eq!(m.save_state().unwrap(), expected);
        next.run_frame(&input);
        assert_eq!(next.save_state().unwrap(), expected);
        next.reset();
        assert_eq!(
            next.save_state().unwrap(),
            diagnostic().save_state().unwrap()
        );
    }
}
