use crate::{
    bus::Bus,
    video::{HEIGHT, WIDTH},
};
use rmame_core::{ArcadeInput, CoreError, LoadedRomSet, Machine, MachineMetadata};
use rmame_m68k::{Bus68k, M68k, RESET_CYCLES};

// 10 MHz pixels, 640 clocks per line, 264 lines. At 20 MHz the 68000
// receives exactly two cycles per pixel. Run both CPUs four times per line.
const SLICE: u32 = 160;

#[derive(Clone)]
pub struct PgmMachine {
    pub(crate) meta: &'static MachineMetadata,
    pub(crate) cpu: M68k,
    pub(crate) bus: Bus,
    pub(crate) overrun: u32,
    pub(crate) frame: u64,
    pub(crate) pixels: Vec<u8>,
    pub(crate) handoff: bool,
    cartridge: bool,
}

impl PgmMachine {
    pub(crate) fn new(meta: &'static MachineMetadata, roms: LoadedRomSet) -> Self {
        let mut machine = Self {
            cpu: M68k::new(),
            bus: Bus::new(meta.short_name, roms),
            meta,
            overrun: 0,
            frame: 0,
            pixels: vec![0; WIDTH * HEIGHT * 4],
            handoff: false,
            cartridge: crate::support(meta.short_name) == Some(crate::PgmSupport::Game),
        };
        machine.reset();
        machine
    }

    /// True once the BIOS has requested control transfer to title code.
    pub fn at_game_handoff(&self) -> bool {
        self.handoff
    }

    fn interrupt(&mut self, level: u8) {
        self.cpu.settle(&mut self.bus, &mut self.overrun);
        self.bus.irq |= 1 << level;
        self.cpu.interrupt_requested(self.overrun);
    }

    fn advance(&mut self) {
        if self.cartridge {
            let overrun = &mut self.overrun;
            self.cpu.run(&mut self.bus, overrun, SLICE * 2);
            self.bus.end_slice(SLICE);
            self.bus.rtc.advance(SLICE);
            return;
        }
        // Without one the BIOS runs alone and stops at the title's code.
        while self.overrun < SLICE * 2 && !self.handoff {
            // The other cartridges need companion hardware not modeled here.
            if (0x100000..0x600000).contains(&(self.cpu.pc & 0xffffff)) {
                self.handoff = true;
                break;
            }
            self.bus.cycle = self.overrun;
            self.overrun += self.cpu.step(&mut self.bus);
        }
        self.overrun = self.overrun.saturating_sub(SLICE * 2);
        self.bus.end_slice(SLICE);
        self.bus.rtc.advance(SLICE);
    }
}

impl Machine for PgmMachine {
    fn metadata(&self) -> &MachineMetadata {
        self.meta
    }

    fn reset(&mut self) {
        self.bus.reset_peripherals();
        self.bus.line = 0;
        self.bus.sound.pcm.clear();
        self.bus.sound.phase = 0;
        self.bus.sound.sample_phase = 0;
        self.bus.sound.bus.chip = Default::default();
        self.bus.sound.bus.latches = [0; 3];
        self.bus.sound.cpu.reset();
        self.cpu.reset(&mut self.bus);
        self.cpu.total_cycles = u64::from(RESET_CYCLES);
        self.overrun = RESET_CYCLES;
        self.bus.ahead = 0;
        self.handoff = false;
        self.frame = 0;
        self.pixels.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
    }

    fn run_frame(&mut self, input: &ArcadeInput) {
        self.bus.input(input, self.meta.short_name);
        // The frame begins at the leading edge of vertical blank. Scan the
        // non-visible lines first, then publish the completed visible field.
        for line in (224..264).chain(0..224) {
            self.bus.line = line;
            if line == 0 {
                self.interrupt(4);
            }
            for _ in 0..4 {
                self.advance();
            }
        }
        self.bus.line = 224;
        self.bus.video.render(!self.meta.is_bios, &mut self.pixels);
        self.bus.video.latch_sprites(&self.bus.work);
        self.interrupt(6);
        self.frame = self.frame.wrapping_add(1);
    }

    fn framebuffer_rgba(&self) -> &[u8] {
        &self.pixels
    }
    fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.bus.sound.pcm);
    }
    fn save_state(&self) -> Result<Vec<u8>, CoreError> {
        self.encode()
    }
    fn load_state(&mut self, data: &[u8]) -> Result<(), CoreError> {
        self.restore(data)
    }
    fn debug_summary(&self) -> String {
        format!(
            "[{}] frame={} PGM {} M68k(PC={:#08x} SR={:#06x}) Z80(PC={:#06x} running={}) irq={:#04x} ctrl={:#06x}",
            self.meta.short_name,
            self.frame,
            if self.handoff {
                "game handoff (unsupported)"
            } else if self.bus.asic.is_some() {
                "CAVE board"
            } else if self.cartridge {
                "plain cartridge"
            } else {
                "BIOS"
            },
            self.cpu.pc,
            self.cpu.sr,
            self.bus.sound.cpu.pc,
            self.bus.sound.running,
            self.bus.irq,
            self.bus.video.registers[5]
        )
    }
}
