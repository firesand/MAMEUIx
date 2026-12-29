//! CV1000 snapshots contain only mutable board state. Device loads and checks
//! finish before changing the machine so a rejected snapshot is non-destructive.
use super::{
    CLOCK, Cv1000Machine, FRAME, Sh3,
    peripherals::{Hopper, Nand, Panel, Rtc},
    video::Video,
};
use rmame_core::CoreError;

const HEADER: &[u8] = b"CV1K\x01";
fn invalid() -> CoreError {
    CoreError::InvalidState("incompatible or damaged CV1000 snapshot".into())
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], CoreError> {
        let (v, rest) = self.0.split_at_checked(n).ok_or_else(invalid)?;
        self.0 = rest;
        Ok(v)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], CoreError> {
        Ok(self.bytes(N)?.try_into().unwrap())
    }
    fn byte(&mut self) -> Result<u8, CoreError> {
        Ok(self.bytes(1)?[0])
    }
    fn flag(&mut self) -> Result<bool, CoreError> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid()),
        }
    }
    fn u16(&mut self) -> Result<u16, CoreError> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32, CoreError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, CoreError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
}

impl Cv1000Machine {
    pub(super) fn snapshot(&self) -> Vec<u8> {
        let b = &self.bus;
        let c = &self.cpu;
        let mut out = Vec::with_capacity(b.ram.len() + (1 << 20));
        out.extend(HEADER);
        out.extend(self.meta.short_name.as_bytes());
        out.push(0);
        for v in [
            self.timeline,
            self.phase,
            b.cycles,
            b.next_event,
            b.timer_last[0],
            b.timer_last[1],
            b.timer_last[2],
            c.interrupts,
            b.fpga_writes,
            b.gpu_writes,
            b.sound_writes,
            b.polls,
        ] {
            out.extend(v.to_le_bytes());
        }
        for v in
            c.r.into_iter()
                .chain(c.bank)
                .chain([c.pc, c.sr, c.gbr, c.vbr, c.pr, c.mach, c.macl, c.ssr, c.spc])
        {
            out.extend(v.to_le_bytes());
        }
        out.extend([c.sleep as u8, b.irq2 as u8, c.delay.is_some() as u8]);
        if let Some(dest) = c.delay {
            out.extend(dest.to_le_bytes());
        }
        out.push(c.fault.is_some() as u8);
        if let Some((pc, op)) = c.fault {
            out.extend(pc.to_le_bytes());
            out.extend(op.to_le_bytes());
        }
        let f = &b.nand;
        out.extend([f.command, f.bytes]);
        out.extend(f.addr.to_le_bytes());
        out.extend(f.column.to_le_bytes());
        out.extend(f.row.to_le_bytes());
        for v in [f.ready, f.reads, f.pages] {
            out.extend(v.to_le_bytes());
        }
        let rtc = &b.rtc;
        for v in rtc.settings {
            out.extend(v.to_le_bytes());
        }
        out.extend(rtc.time);
        out.extend(rtc.last.to_le_bytes());
        out.extend([rtc.pins, rtc.count]);
        out.extend(rtc.input.to_le_bytes());
        out.extend(rtc.output.to_le_bytes());
        let p = &b.panel;
        out.extend([p.streaming as u8, p.enquiry as u8, p.down.is_some() as u8]);
        if let Some([x, y]) = p.down {
            out.extend(x.to_le_bytes());
            out.extend(y.to_le_bytes());
        }
        for v in [p.report, p.tx_until, p.rx_until] {
            out.extend(v.to_le_bytes());
        }
        out.extend(p.fifo);
        out.push(p.len);
        out.extend(b.inputs);
        out.extend(b.regs);
        out.extend_from_slice(&b.cache);
        out.extend_from_slice(&b.ram);
        out.extend_from_slice(&self.rgba);
        out.extend((self.pcm.len() as u64).to_le_bytes());
        for &sample in &self.pcm {
            out.extend(sample.to_le_bytes());
        }
        b.audio.save(&mut out);
        b.video.save(&mut out);
        if self.meta.short_name == "mmmbanc" {
            out.extend([b.outputs, b.hopper.turn]);
            out.extend(b.hopper.medals.to_le_bytes());
        }
        out
    }
    pub(super) fn restore(&mut self, data: &[u8]) -> Result<(), CoreError> {
        let mut d = Reader(data);
        let name = self.meta.short_name.as_bytes();
        if d.bytes(HEADER.len())? != HEADER || d.bytes(name.len())? != name || d.byte()? != 0 {
            return Err(invalid());
        }
        let timeline = d.u64()?;
        let phase = d.u64()?;
        let cycles = d.u64()?;
        let next_event = d.u64()?;
        let timer_last = [d.u64()?, d.u64()?, d.u64()?];
        if !timeline.is_multiple_of(FRAME)
            || timeline > u64::MAX / 2
            || phase >= CLOCK
            || cycles < timeline
            || cycles - timeline > CLOCK
            || timer_last.iter().any(|&v| v > cycles)
        {
            return Err(invalid());
        }
        let mut c = Sh3 {
            interrupts: d.u64()?,
            ..Sh3::default()
        };
        let fpga_writes = d.u64()?;
        let gpu_writes = d.u64()?;
        let sound_writes = d.u64()?;
        let polls = d.u64()?;
        for reg in c.r.iter_mut().chain(&mut c.bank).chain([
            &mut c.pc,
            &mut c.sr,
            &mut c.gbr,
            &mut c.vbr,
            &mut c.pr,
            &mut c.mach,
            &mut c.macl,
            &mut c.ssr,
            &mut c.spc,
        ]) {
            *reg = d.u32()?;
        }
        c.sleep = d.flag()?;
        let irq2 = d.flag()?;
        if d.flag()? {
            c.delay = Some(d.u32()?);
        }
        if d.flag()? {
            c.fault = Some((d.u32()?, d.u16()?));
        }
        let nand = Nand {
            command: d.byte()?,
            bytes: d.byte()?,
            addr: d.u32()?,
            column: d.u16()?,
            row: d.u16()?,
            ready: d.u64()?,
            reads: d.u64()?,
            pages: d.u64()?,
        };
        let mut rtc = Rtc::default();
        for v in &mut rtc.settings {
            *v = d.u16()?;
        }
        rtc.time = d.array()?;
        rtc.last = d.u64()?;
        rtc.pins = d.byte()?;
        rtc.count = d.byte()?;
        rtc.input = d.u32()?;
        rtc.output = d.u16()?;
        if rtc.last > timeline || timeline - rtc.last >= CLOCK || rtc.count > 32 || nand.bytes > 4 {
            return Err(invalid());
        }
        let panel = Panel {
            streaming: d.flag()?,
            enquiry: d.flag()?,
            down: if d.flag()? {
                Some([d.u16()?, d.u16()?])
            } else {
                None
            },
            report: d.u64()?,
            tx_until: d.u64()?,
            rx_until: d.u64()?,
            fifo: d.array()?,
            len: d.byte()?,
        };
        if panel.len > 16 || panel.tx_until > u64::MAX / 2 || panel.rx_until > u64::MAX / 2 {
            return Err(invalid());
        }
        let inputs = d.array()?;
        let regs = d.array()?;
        let cache = d.bytes(self.bus.cache.len())?;
        let ram = d.bytes(self.bus.ram.len())?;
        let rgba = d.bytes(self.rgba.len())?;
        let pcm_size = usize::try_from(d.u64()?)
            .map_err(|_| invalid())?
            .checked_mul(2)
            .ok_or_else(invalid)?;
        if pcm_size % 4 != 0 {
            return Err(invalid());
        }
        let pcm = d.bytes(pcm_size)?;
        let mut audio = self.bus.audio.clone();
        let mut video = Video::new();
        audio.load(&mut d.0)?;
        video.load(&mut d.0)?;
        // States of Medal Mahjong from before it had a hopper end here.
        let (outputs, hopper) = if self.meta.short_name == "mmmbanc" && !d.0.is_empty() {
            let (outputs, turn, medals) = (d.byte()?, d.byte()?, d.u32()?);
            let motor = outputs & 1 != 0;
            (
                outputs,
                Hopper {
                    motor,
                    turn,
                    medals,
                },
            )
        } else {
            Default::default()
        };
        if !d.0.is_empty() || hopper.turn >= Hopper::MEDAL {
            return Err(invalid());
        }
        self.cpu = c;
        self.timeline = timeline;
        self.phase = phase;
        self.rgba.copy_from_slice(rgba);
        self.pcm = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        let b = &mut self.bus;
        b.cycles = cycles;
        b.next_event = next_event;
        b.timer_last = timer_last;
        b.irq2 = irq2;
        b.fpga_writes = fpga_writes;
        b.gpu_writes = gpu_writes;
        b.sound_writes = sound_writes;
        b.polls = polls;
        b.nand = nand;
        b.panel = panel;
        b.hopper = hopper;
        b.outputs = outputs;
        b.rtc = rtc;
        b.inputs = inputs;
        b.regs = regs;
        b.cache.copy_from_slice(cache);
        b.ram.copy_from_slice(ram);
        b.audio = audio;
        b.video = video;
        Ok(())
    }
}
