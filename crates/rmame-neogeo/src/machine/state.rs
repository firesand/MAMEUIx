//! MVS state at a frame boundary. The host supplies fresh switches on the
//! next frame. Store the raster separately because VRAM changes in vblank.
use super::{M68K_HZ, NeoGeoMachine, SCANLINES_PER_FRAME, rtc};
use rmame_core::{CoreError, crc32_ieee};

const MAGIC: &[u8] = b"RNEO0003";
const LEGACY_MAGIC: &[u8] = b"RNEO0002";

pub(super) fn invalid(reason: &str) -> CoreError {
    CoreError::InvalidState(format!("Neo Geo: {reason}"))
}

pub(super) fn read<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], CoreError> {
    let (bytes, rest) = data
        .split_first_chunk()
        .ok_or_else(|| invalid("truncated state"))?;
    *data = rest;
    Ok(*bytes)
}

pub(super) fn block(data: &mut &[u8], dst: &mut [u8]) -> Result<(), CoreError> {
    let (bytes, rest) = data
        .split_at_checked(dst.len())
        .ok_or_else(|| invalid("truncated RAM"))?;
    dst.copy_from_slice(bytes);
    *data = rest;
    Ok(())
}

impl NeoGeoMachine {
    pub(super) fn encode(&self) -> Vec<u8> {
        let b = &self.bus;
        let rtc = &b.rtc;
        let mut out = Vec::with_capacity(0x90000 + 2 * self.audio_buf.len());
        out.extend(MAGIC);
        out.extend(self.meta.short_name.as_bytes());
        out.push(0);
        for value in [
            self.frame_count,
            self.z80_div.remainder(),
            self.audio_div.remainder(),
            b.timer_counter,
            rtc.calendar,
            rtc.shift,
            rtc.elapsed,
            rtc.tp_phase,
        ] {
            out.extend(value.to_le_bytes());
        }
        for value in [
            self.main_debt,
            self.audio_debt,
            b.timer_reload,
            b.p2_bank_offset as u32,
            b.prefetch_addr,
            b.watchdog,
        ] {
            out.extend(value.to_le_bytes());
        }
        for value in [b.vram_addr, b.vram_mod, b.current_scanline] {
            out.extend(value.to_le_bytes());
        }
        out.extend([
            b.pal_bank as u8,
            b.use_bios_vectors as u8,
            b.use_bios_sfix as u8,
            b.sram_locked as u8,
            b.shadow as u8,
            b.auto_anim_disabled as u8,
            b.sound_pending as u8,
            b.z80_nmi_enabled as u8,
            b.z80_nmi_trigger as u8,
            rtc.tp as u8,
            rtc.held as u8,
        ]);
        out.extend([
            b.timer_control,
            b.irq_pending_mask,
            b.auto_anim_speed,
            b.auto_anim_frame_accum,
            b.auto_anim_counter,
            b.sound_cmd_latch,
            b.sound_reply_latch,
            rtc.lines,
            rtc.command,
            rtc.mode,
            rtc.tp_mode,
        ]);
        out.push(rtc.data as u8);
        out.extend(rtc.data_phase.unwrap_or(u64::MAX).to_le_bytes());
        out.extend(b.z80_banks.map(|bank| bank as u8));
        if b.panel != super::Panel::Stick {
            out.push(b.ctrl_select);
            out.extend(b.counters);
        }
        if let Some(chip) = &b.sealed {
            out.extend(chip.save());
        }
        if let Some(chip) = &b.chip {
            chip.save(&mut out);
        }
        self.m68k.save_state(&mut out);
        self.z80.save_state(&mut out);
        b.ym2610.save_state(&mut out);
        out.extend_from_slice(&b.work_ram);
        out.extend_from_slice(&b.backup_sram);
        out.extend_from_slice(&b.cart_ram);
        out.extend_from_slice(&b.z80_ram);
        for word in b.vram.iter().chain(b.palette_raw.as_flattened()) {
            out.extend(word.to_le_bytes());
        }
        out.extend_from_slice(&self.framebuffer);
        out.extend((self.audio_buf.len() as u64).to_le_bytes());
        for sample in &self.audio_buf {
            out.extend(sample.to_le_bytes());
        }
        out.extend(crc32_ieee(&out).to_le_bytes());
        out
    }

    pub(super) fn restore(&mut self, bytes: &[u8]) -> Result<(), CoreError> {
        let (body, crc) = bytes
            .split_last_chunk::<4>()
            .ok_or_else(|| invalid("truncated checksum"))?;
        let legacy = body.starts_with(LEGACY_MAGIC);
        let data = body
            .strip_prefix(if legacy { LEGACY_MAGIC } else { MAGIC })
            .and_then(|d| d.strip_prefix(self.meta.short_name.as_bytes()))
            .and_then(|d| d.strip_prefix(&[0]))
            .ok_or_else(|| invalid("incompatible format or cartridge"))?;
        if crc32_ieee(body) != u32::from_le_bytes(*crc) {
            return Err(invalid("checksum mismatch"));
        }
        // Only replace the live machine after every chip accepted the state.
        // Read-only memory is shared between the two instances.
        let mut candidate = self.clone();
        candidate.decode(data, legacy)?;
        *self = candidate;
        Ok(())
    }

    fn decode(&mut self, mut data: &[u8], legacy: bool) -> Result<(), CoreError> {
        let b = &mut self.bus;
        let rtc = &mut b.rtc;
        self.frame_count = u64::from_le_bytes(read(&mut data)?);
        self.z80_div
            .set_remainder(u64::from_le_bytes(read(&mut data)?))?;
        self.audio_div
            .set_remainder(u64::from_le_bytes(read(&mut data)?))?;
        b.timer_counter = u64::from_le_bytes(read(&mut data)?);
        rtc.calendar = u64::from_le_bytes(read(&mut data)?);
        rtc.shift = u64::from_le_bytes(read(&mut data)?);
        rtc.elapsed = u64::from_le_bytes(read(&mut data)?);
        rtc.tp_phase = u64::from_le_bytes(read(&mut data)?);
        self.main_debt = u32::from_le_bytes(read(&mut data)?);
        self.audio_debt = u32::from_le_bytes(read(&mut data)?);
        b.timer_reload = u32::from_le_bytes(read(&mut data)?);
        b.p2_bank_offset = u32::from_le_bytes(read(&mut data)?) as usize;
        b.prefetch_addr = u32::from_le_bytes(read(&mut data)?);
        b.watchdog = u32::from_le_bytes(read(&mut data)?);
        b.vram_addr = u16::from_le_bytes(read(&mut data)?);
        b.vram_mod = u16::from_le_bytes(read(&mut data)?);
        b.current_scanline = u16::from_le_bytes(read(&mut data)?);
        let [pal] = read(&mut data)?;
        let flags = read::<10>(&mut data)?;
        if pal > 1 || flags.iter().any(|&v| v > 1) {
            return Err(invalid("malformed latch"));
        }
        b.pal_bank = pal as usize;
        [
            b.use_bios_vectors,
            b.use_bios_sfix,
            b.sram_locked,
            b.shadow,
            b.auto_anim_disabled,
            b.sound_pending,
            b.z80_nmi_enabled,
            b.z80_nmi_trigger,
            rtc.tp,
            rtc.held,
        ] = flags.map(|v| v != 0);
        [
            b.timer_control,
            b.irq_pending_mask,
            b.auto_anim_speed,
            b.auto_anim_frame_accum,
            b.auto_anim_counter,
            b.sound_cmd_latch,
            b.sound_reply_latch,
            rtc.lines,
            rtc.command,
            rtc.mode,
            rtc.tp_mode,
        ] = read(&mut data)?;
        if legacy {
            // Version 2 derived DATA directly from wall-clock phase.
            rtc.data = rtc.status_bits() & 0x80 != 0;
            if matches!(rtc.mode, 1 | 2) {
                rtc.data_phase = None;
            } else {
                rtc.data = rtc.elapsed >= M68K_HZ / 2;
                rtc.data_phase = Some((rtc.elapsed % M68K_HZ) * 2 % M68K_HZ);
            }
        } else {
            rtc.data = match read::<1>(&mut data)?[0] {
                0 => false,
                1 => true,
                _ => return Err(invalid("invalid RTC data pin")),
            };
            rtc.data_phase = match u64::from_le_bytes(read(&mut data)?) {
                u64::MAX => None,
                t if t < M68K_HZ => Some(t),
                _ => return Err(invalid("invalid RTC output phase")),
            };
        }
        b.z80_banks = read(&mut data)?.map(usize::from);
        if b.panel != super::Panel::Stick {
            [b.ctrl_select] = read(&mut data)?;
            b.counters = read(&mut data)?;
        }
        if let Some(chip) = &mut b.sealed
            && !chip.load(read(&mut data)?)
        {
            return Err(invalid("malformed cartridge latch"));
        }
        if let Some(chip) = &mut b.chip {
            chip.load(&mut data)?;
        }
        if self.main_debt > 1024
            || self.audio_debt > 1024
            || (b.p2_bank_offset > 0 && b.p2_bank_offset >= b.bank_rom.len())
            || (b.chip.is_none() && b.p2_bank_offset & 0xfffff != 0)
            || b.watchdog >= super::WATCHDOG_CLOCKS
            || b.prefetch_addr & !0x00ff_fffe != 0
            || b.vram_addr > 0x87ff
            || b.current_scanline as usize >= SCANLINES_PER_FRAME
            || b.timer_counter > 1 << 33
            || b.timer_control & 15 != 0
            || b.irq_pending_mask > 7
            || rtc.lines > 7
            || rtc.command > 15
            || rtc.mode > 15
            || !matches!(rtc.tp_mode, 0 | 4..=11)
            || rtc.elapsed >= M68K_HZ
            || rtc.tp_phase >= rtc.tp_period()
            || !rtc::valid_time(rtc.calendar)
            || rtc.shift >> 48 != 0
        {
            return Err(invalid("invalid clocks, banking, or video registers"));
        }
        self.m68k.load_state(&mut data).map_err(invalid)?;
        self.z80.load_state(&mut data).map_err(invalid)?;
        b.ym2610.load_state(&mut data)?;
        block(&mut data, &mut b.work_ram)?;
        block(&mut data, &mut b.backup_sram)?;
        block(&mut data, &mut b.cart_ram)?;
        block(&mut data, &mut b.z80_ram)?;
        for word in b.vram.iter_mut().chain(b.palette_raw.as_flattened_mut()) {
            *word = u16::from_le_bytes(read(&mut data)?);
        }
        b.refresh_palette();
        block(&mut data, &mut self.framebuffer)?;
        let count = u64::from_le_bytes(read(&mut data)?);
        if !data.len().is_multiple_of(4) || count != (data.len() / 2) as u64 {
            return Err(invalid("invalid stereo sample count or trailing data"));
        }
        self.audio_buf = data
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::demo;
    use super::*;

    #[test]
    fn save_restores_rtc_pin_phase_independently_of_the_calendar() {
        let mut m = demo();
        m.bus.rtc.tick(M68K_HZ / 3);
        m.bus.rtc.write_ctrl(4); // HOLD
        m.bus.rtc.tick(M68K_HZ / 2 - 1);
        let saved = m.encode();
        let mut loaded = demo();
        loaded.restore(&saved).unwrap();
        assert_eq!(loaded.bus.rtc.status_bits() & 128, 128);
        loaded.bus.rtc.tick(1);
        assert_eq!(loaded.bus.rtc.status_bits() & 128, 0);
        m.bus.rtc.tick(1);
        assert!(loaded.encode() == m.encode());
    }

    #[test]
    fn version_two_states_keep_their_data_output_phase() {
        let mut m = demo();
        m.bus.rtc.tp_mode = 4;
        m.bus.rtc.tick(M68K_HZ / 2 + 3);
        let mut v2 = m.encode();
        // The new nine-byte field follows the fixed-size legacy register header.
        let start = MAGIC.len() + m.meta.short_name.len() + 1 + 8 * 8 + 6 * 4 + 3 * 2 + 11 + 11;
        v2.drain(start..start + 9);
        v2[..LEGACY_MAGIC.len()].copy_from_slice(LEGACY_MAGIC);
        v2.truncate(v2.len() - 4);
        v2.extend(crc32_ieee(&v2).to_le_bytes());
        let mut loaded = demo();
        loaded.restore(&v2).unwrap();
        assert_eq!(loaded.bus.rtc.status_bits() & 128, 128);
        loaded.bus.rtc.tick(M68K_HZ / 2 - 3);
        assert_eq!(loaded.bus.rtc.status_bits() & 128, 0);
    }
}
