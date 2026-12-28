//! Frame-boundary snapshots. Only mutable state is serialized. ROM chips
//! remain in the loaded machine. The last frame and pending audio are needed
//! because the next VBLANK has already latched the following sprite list.
use crate::PgmMachine;
use rmame_core::{CoreError, crc32_ieee};

const VERSION: u8 = 5;
fn invalid(message: &str) -> CoreError {
    CoreError::InvalidState(message.to_string())
}

struct Input<'a>(&'a [u8]);
impl Input<'_> {
    fn bytes(&mut self, dst: &mut [u8]) -> Result<(), CoreError> {
        let (part, rest) = self
            .0
            .split_at_checked(dst.len())
            .ok_or_else(|| invalid("truncated PGM state"))?;
        dst.copy_from_slice(part);
        self.0 = rest;
        Ok(())
    }
    fn get<const N: usize>(&mut self) -> Result<[u8; N], CoreError> {
        let mut dst = [0; N];
        self.bytes(&mut dst)?;
        Ok(dst)
    }
    fn word(&mut self) -> Result<u32, CoreError> {
        Ok(u32::from_le_bytes(self.get()?))
    }
    fn words(&mut self, out: &mut [u16]) -> Result<(), CoreError> {
        for v in out {
            *v = u16::from_le_bytes(self.get()?);
        }
        Ok(())
    }
    fn flag(&mut self) -> Result<bool, CoreError> {
        match self.get()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(invalid("invalid PGM flag")),
        }
    }
}

impl PgmMachine {
    pub(crate) fn encode(&self) -> Result<Vec<u8>, CoreError> {
        let b = &self.bus;
        let v = &b.video;
        let z = &b.sound;
        let chip = &z.bus.chip;
        let r = &b.rtc;
        let mut out = Vec::with_capacity(655360 + z.pcm.len() * 2);
        out.extend(b"PGM");
        out.push(VERSION);
        out.extend(self.meta.short_name.as_bytes());
        out.push(0);
        out.extend(self.frame.to_le_bytes());
        out.extend(self.overrun.to_le_bytes());
        out.extend([self.handoff as u8, b.irq, b.coin_lines]);
        out.extend(b.line.to_le_bytes());
        for n in b.meters {
            out.extend(n.to_le_bytes());
        }
        self.cpu.save_state(&mut out);
        for block in [
            &b.ports[..],
            &b.work,
            &v.bg,
            &v.text,
            &v.rows,
            &v.palette,
            &v.sprites,
            &v.zoom,
            &v.latched_zoom,
            &v.registers,
        ] {
            for w in block {
                out.extend(w.to_le_bytes());
            }
        }
        out.extend(r.clock);
        out.extend(r.ram);
        out.extend([r.addr, r.shifted, r.input, r.bits]);
        out.extend(r.phase.to_le_bytes());
        z.cpu.save_state(&mut out);
        out.push(z.running as u8);
        for n in [z.phase, z.overrun, z.sample_phase] {
            out.extend(n.to_le_bytes());
        }
        out.extend(&z.bus.ram);
        out.extend(z.bus.latches);
        out.extend([
            chip.reg,
            chip.voice,
            chip.last,
            chip.enabled,
            chip.pending,
            chip.voice_irq as u8,
        ]);
        out.extend(chip.phase.to_le_bytes());
        for level in chip.history {
            out.extend(level.to_le_bytes());
        }
        out.extend(chip.sum.to_le_bytes());
        out.push(chip.count);
        out.extend(chip.dac.to_le_bytes());
        out.extend(chip.speaker.to_le_bytes());
        for t in &chip.timers {
            out.extend([t.scale, t.preset]);
            out.extend(t.period.to_le_bytes());
            out.extend(t.phase.to_le_bytes());
        }
        for voice in &chip.voices {
            for n in &voice.reg {
                out.extend(n.to_le_bytes());
            }
            out.extend(voice.volume.to_le_bytes());
            out.push(voice.on as u8);
        }
        out.extend(b.ahead.to_le_bytes());
        out.extend(z.port.to_le_bytes());
        if let Some((_, asic)) = &b.asic {
            out.extend(asic.argument.to_le_bytes());
            out.extend(asic.key.to_le_bytes());
            out.extend(asic.response.to_le_bytes());
            out.push(asic.slot);
            for n in asic.slots {
                out.extend(n.to_le_bytes());
            }
        }
        out.extend(&self.pixels);
        for sample in &z.pcm {
            out.extend(sample.to_le_bytes());
        }
        out.extend(crc32_ieee(&out).to_le_bytes());
        Ok(out)
    }

    pub(crate) fn restore(&mut self, data: &[u8]) -> Result<(), CoreError> {
        let (payload, checksum) = data
            .split_at_checked(data.len().saturating_sub(4))
            .ok_or_else(|| invalid("short PGM state"))?;
        let Some((&version, body)) = payload.strip_prefix(b"PGM").and_then(|p| p.split_first())
        else {
            return Err(invalid("missing PGM state header"));
        };
        if !(1..=VERSION).contains(&version) {
            return Err(invalid("wrong PGM state version"));
        }
        let mut bytes = Input(
            body.strip_prefix(self.meta.short_name.as_bytes())
                .and_then(|p| p.strip_prefix(&[0]))
                .ok_or_else(|| invalid("wrong PGM state version or machine"))?,
        );
        if crc32_ieee(payload).to_le_bytes() != checksum {
            return Err(invalid("corrupt PGM state"));
        }
        // Parse into a private copy, so an error leaves the machine untouched.
        let mut next = self.clone();
        let b = &mut next.bus;
        let v = &mut b.video;
        next.frame = u64::from_le_bytes(bytes.get()?);
        next.overrun = bytes.word()?;
        next.handoff = bytes.flag()?;
        [b.irq, b.coin_lines] = bytes.get()?;
        b.line = u16::from_le_bytes(bytes.get()?);
        for n in &mut b.meters {
            *n = bytes.word()?;
        }
        next.cpu.load_state(&mut bytes.0).map_err(invalid)?;
        if next.overrun >= 320 || b.irq & !0x50 != 0 || b.coin_lines > 15 || b.line >= 264 {
            return Err(invalid("invalid PGM board timing"));
        }
        for block in [
            &mut b.ports[..],
            &mut b.work,
            &mut v.bg,
            &mut v.text,
            &mut v.rows,
            &mut v.palette,
            &mut v.sprites,
            &mut v.zoom,
            &mut v.latched_zoom,
            &mut v.registers,
        ] {
            bytes.words(block)?;
        }
        let r = &mut b.rtc;
        r.clock = bytes.get()?;
        r.ram = bytes.get()?;
        [r.addr, r.shifted, r.input, r.bits] = bytes.get()?;
        r.phase = bytes.word()?;
        if r.addr > 15 || r.input > 1 || r.bits > 11 || r.phase >= 10_000_000 {
            return Err(invalid("invalid PGM RTC"));
        }
        let z = &mut b.sound;
        z.cpu.load_state(&mut bytes.0).map_err(invalid)?;
        z.running = bytes.flag()?;
        z.phase = bytes.word()?;
        z.overrun = bytes.word()?;
        z.sample_phase = bytes.word()?;
        if z.phase >= 10_000_000 || z.sample_phase >= 10_000_000 || z.overrun >= 256 {
            return Err(invalid("invalid PGM sound clock"));
        }
        bytes.bytes(&mut z.bus.ram)?;
        z.bus.latches = bytes.get()?;
        let chip = &mut z.bus.chip;
        [chip.reg, chip.voice, chip.last, chip.enabled, chip.pending] = bytes.get()?;
        chip.voice_irq = bytes.flag()?;
        chip.phase = bytes.word()?;
        if chip.voice > 31 || chip.last > 31 || chip.pending > 3 || chip.phase >= 1024 {
            return Err(invalid("invalid ICS2115 voice selection"));
        }
        const MAX_MIX: u32 = 32 * 2 * 32768;
        if version == 1 {
            // v1 retained just the last mono sample, after speaker gain.
            let previous = i16::from_le_bytes(bytes.get()?);
            chip.history = [previous as i32 * 10; 4];
            chip.sum = 0;
            chip.count = 0;
            chip.phase %= chip.period();
        } else {
            for level in &mut chip.history {
                *level = i32::from_le_bytes(bytes.get()?);
            }
            chip.sum = i32::from_le_bytes(bytes.get()?);
            [chip.count] = bytes.get()?;
            if chip.phase >= chip.period()
                || chip.count as u32 >= chip.divisor()
                || chip.sum.unsigned_abs() > MAX_MIX * chip.count as u32
                || chip.history.iter().any(|v| v.unsigned_abs() > MAX_MIX)
            {
                return Err(invalid("invalid ICS2115 audio history"));
            }
        }
        if version >= 3 {
            chip.dac = i32::from_le_bytes(bytes.get()?);
            chip.speaker = i16::from_le_bytes(bytes.get()?);
            if chip.dac.unsigned_abs() > MAX_MIX {
                return Err(invalid("invalid ICS2115 DAC level"));
            }
        } else {
            // Older saves had no separate held DAC or host samples.
            chip.dac = chip.history[3];
            chip.speaker = chip.interpolate(z.phase as f64 / 10_000_000.);
        }
        for t in &mut chip.timers {
            [t.scale, t.preset] = bytes.get()?;
            let period = bytes.word()?;
            if period == 0 {
                t.period = 0;
            } else {
                t.reload();
            }
            t.phase = bytes.word()?;
            if t.phase >= period.max(1) || t.period != period {
                return Err(invalid("invalid ICS2115 timer"));
            }
        }
        for voice in &mut chip.voices {
            bytes.words(&mut voice.reg)?;
            voice.volume = bytes.word()?;
            voice.on = bytes.flag()?;
        }
        // Before v4 both sides of the board met at each slice boundary.
        b.ahead = if version >= 4 { bytes.word()? } else { 0 };
        if b.ahead >= 160 {
            return Err(invalid("invalid PGM sound lead"));
        }
        // Before v5 an instruction accessed its port as it began.
        let z = &mut b.sound;
        z.port = if version >= 5 { bytes.word()? } else { 0 };
        if z.port > 12 || (z.port != 0 && z.overrun > z.port) {
            return Err(invalid("invalid PGM sound port access"));
        }
        if let Some((_, asic)) = &mut b.asic {
            if version < 4 {
                return Err(invalid("PGM state predates the companion chip"));
            }
            asic.argument = u16::from_le_bytes(bytes.get()?);
            asic.key = u16::from_le_bytes(bytes.get()?);
            asic.response = bytes.word()?;
            [asic.slot] = bytes.get()?;
            for n in &mut asic.slots {
                *n = bytes.word()?;
            }
            if asic.key & 0xff != 0
                || asic.key == 0xff00
                || asic.response > 0xffffff
                || asic.slots.iter().any(|&n| n > 0xffffff)
            {
                return Err(invalid("invalid PGM companion chip"));
            }
        }
        bytes.bytes(&mut next.pixels)?;
        if !bytes.0.len().is_multiple_of(4) {
            return Err(invalid("incomplete PGM stereo frame"));
        }
        z.pcm.clear();
        z.pcm.extend(
            bytes
                .0
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| i16::from_le_bytes(*p)),
        );
        *self = next;
        Ok(())
    }
}
