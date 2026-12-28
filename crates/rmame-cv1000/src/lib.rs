//! CAVE CV1000-B and CV1000-D SH7709S boards.
mod audio;
mod bus;
mod peripherals;
mod romdb;
mod sh3;
mod state;
mod video;

use bus::Bus;
use rmame_core::{ArcadeInput, CoreError, Machine, MachineMetadata, RomSetLoader};
pub use romdb::{CV1000_MACHINES, find_cv1000_machine};
use sh3::Sh3;

pub const CLOCK: u64 = 102_400_000;
const FRAME: u64 = 407 * 262 * 16;
const VBLANK: u64 = 407 * 240 * 16;
const SAMPLE_RATE: u64 = 48_000;

pub struct Cv1000Machine {
    meta: &'static MachineMetadata,
    cpu: Sh3,
    bus: Bus,
    rgba: Vec<u8>,
    pcm: Vec<i16>,
    timeline: u64,
    phase: u64,
    test_dip: bool,
}

pub fn instantiate_cv1000_machine(
    name: &str,
    loader: &RomSetLoader,
) -> Result<Cv1000Machine, CoreError> {
    let meta =
        find_cv1000_machine(name).ok_or_else(|| CoreError::UnsupportedMachine(name.into()))?;
    let mut roms = loader.load_verified(meta)?;
    let mut region = |key: &str| {
        roms.take_region(key).ok_or_else(|| CoreError::InvalidRom {
            machine: meta.short_name.into(),
            rom: key.into(),
            reason: "missing memory region".into(),
        })
    };
    let mut rom = region("maincpu")?;
    if rom.len() == 0x200000 {
        rom.extend_from_within(..);
    }
    let large = matches!(meta.short_name, "ddpdfk" | "ddpdfk10" | "dfkbl" | "dsmbl");
    let bus = Bus::new(
        rom,
        if large { 16 << 20 } else { 8 << 20 },
        region("nand")?,
        region("ymz770")?,
    );
    let family = meta.clone_of.unwrap_or(meta.short_name);
    Ok(Cv1000Machine {
        meta,
        cpu: Sh3::new(u32::from_be_bytes(bus.rom[4..8].try_into().unwrap())),
        bus,
        rgba: vec![0; 320 * 240 * 4],
        pcm: vec![],
        timeline: 0,
        phase: 0,
        test_dip: matches!(family, "ibara" | "ibarablk" | "pinkswts" | "mmpork"),
    })
}
impl Cv1000Machine {
    fn advance(&mut self, until: u64) {
        while self.timeline < until {
            let step = (CLOCK - self.phase)
                .div_ceil(SAMPLE_RATE)
                .min(until - self.timeline);
            self.timeline += step;
            self.cpu.run(&mut self.bus, self.timeline);
            self.phase += step * SAMPLE_RATE;
            if self.phase >= CLOCK {
                self.phase -= CLOCK;
                let v = self.bus.audio.sample();
                self.pcm.extend([v, v]);
            }
        }
    }
}
impl Machine for Cv1000Machine {
    fn metadata(&self) -> &MachineMetadata {
        self.meta
    }
    fn reset(&mut self) {
        self.bus.reset();
        self.cpu = Sh3::new(u32::from_be_bytes(self.bus.rom[4..8].try_into().unwrap()));
        self.timeline = 0;
        self.phase = 0;
        self.rgba.fill(0);
        self.pcm.clear();
    }
    fn run_frame(&mut self, p: &ArcadeInput) {
        self.bus.sample_input(p, self.test_dip);
        if self.meta.short_name == "mmmbanc" {
            self.bus.panel.sample(p.touch[0], self.timeline);
            // The mahjong panel has service, hopper, calibrate and payout
            // switches instead of joystick directions and shot buttons.
            self.bus.inputs[0] |= 0xe8;
            self.bus.inputs[0] &= !(u8::from(self.bus.hopper.turn()) << 3);
            self.bus.inputs[1] = !((p.p1.buttons[3] as u8) << 4 | (p.test as u8) << 6);
            self.bus.inputs[3] = 0xff;
        }
        let now = self.timeline;
        self.advance(now + VBLANK);
        self.bus.vsync();
        self.bus.video.render(
            if self.meta.screen_width == 240 {
                270
            } else {
                0
            },
            &mut self.rgba,
        );
        self.advance(now + FRAME);
        self.bus.rtc.tick(self.timeline);
    }
    fn framebuffer_rgba(&self) -> &[u8] {
        &self.rgba
    }
    fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
        out.append(&mut self.pcm);
    }
    fn save_state(&self) -> Result<Vec<u8>, CoreError> {
        Ok(self.snapshot())
    }
    fn load_state(&mut self, d: &[u8]) -> Result<(), CoreError> {
        self.restore(d)
    }
    fn debug_summary(&self) -> String {
        let c = &self.cpu;
        let b = &self.bus;
        format!(
            "CV1000 f={} pc={:08x} sr={:08x} vbr={:08x} pr={:08x} ints={} irq={} fault={:x?} nand={}/{} fpga={} gpu={} sound={} ports={} touch={} medals={} outputs={:x}",
            self.timeline / FRAME,
            c.pc,
            c.sr,
            c.vbr,
            c.pr,
            c.interrupts,
            b.irq2,
            c.fault,
            b.nand.pages,
            b.nand.reads,
            b.fpga_writes,
            b.gpu_writes,
            b.sound_writes,
            b.polls,
            b.panel.streaming,
            b.hopper.medals,
            b.outputs
        )
    }
}

#[cfg(test)]
mod tests;
