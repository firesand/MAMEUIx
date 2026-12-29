//! Frame-boundary state for the CPS-1 and CPS-2 boards.
//! The displayed raster, latched sprites and palette can all differ from
//! the live video RAM by the time the CPU leaves vertical blank.
use super::{CpsMachine, QSOUND_IRQ_CYCLES};
use crate::video::cps_color_to_rgba;
use rmame_core::{CoreError, crc32_ieee, eeprom::Eeprom};

const CPS1: &[u8; 8] = b"RCPS1002";
const CPS2: &[u8; 8] = b"RCPS2003";

fn invalid(reason: &str) -> CoreError {
    CoreError::InvalidState(format!("CPS: {reason}"))
}

fn take<'a>(data: &mut &'a [u8], len: usize) -> Result<&'a [u8], CoreError> {
    let (bytes, rest) = data
        .split_at_checked(len)
        .ok_or_else(|| invalid("truncated state"))?;
    *data = rest;
    Ok(bytes)
}

fn read<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], CoreError> {
    let (bytes, rest) = data
        .split_first_chunk()
        .ok_or_else(|| invalid("truncated state"))?;
    *data = rest;
    Ok(*bytes)
}

impl CpsMachine {
    pub(super) fn snapshot(&self) -> Vec<u8> {
        let b = &self.bus;
        let mut out = Vec::with_capacity(0xa0000 + self.audio_buf.len() * 2);
        out.extend_from_slice(if b.board.is_cps2 { CPS2 } else { CPS1 });
        out.extend_from_slice(self.meta.short_name.as_bytes());
        out.push(0);
        out.extend_from_slice(&self.frame_count.to_le_bytes());
        for div in [self.m68k_div, self.z80_div, self.audio_div] {
            out.extend_from_slice(&div.remainder().to_le_bytes());
        }
        out.extend_from_slice(&self.main_debt.to_le_bytes());
        out.extend_from_slice(&self.sound_debt.to_le_bytes());
        out.extend([
            u8::from(b.vblank_pending),
            b.z80_bank as u8,
            b.sound_latch1,
            b.sound_latch2,
        ]);
        self.m68k.save_state(&mut out);
        self.z80.save_state(&mut out);
        if b.board.has_qsound {
            b.qsound.save_state(&mut out);
            out.extend_from_slice(&self.qsound_z80_irq_accum.to_le_bytes());
            out.extend_from_slice(&b.qsound_shared_ram);
        } else {
            b.ym2151.save_state(&mut out);
            b.oki6295.save_state(&mut out);
        }
        if b.board.is_cps2 {
            out.extend([b.cps2_obj_bank as u8, u8::from(b.raster_pending)]);
            b.eeprom.save(&mut out);
            for word in b
                .raster_counter
                .into_iter()
                .chain(b.cps2_output)
                .chain([b.mult_a, b.mult_b])
            {
                out.extend_from_slice(&word.to_le_bytes());
            }
            out.extend_from_slice(&b.cps2_obj_ram[0]);
            out.extend_from_slice(&b.cps2_obj_ram[1]);
            out.extend_from_slice(&b.cps2_displayed_obj);
        }
        out.extend_from_slice(&b.gfx_ram);
        out.extend_from_slice(&b.work_ram);
        out.extend_from_slice(&b.z80_ram);
        out.extend_from_slice(&b.sprite_latch);
        for words in [&b.cps_a_regs[..], &b.cps_b_regs[..], &b.palette_raw[..]] {
            for word in words {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.framebuffer);
        out.extend_from_slice(&(self.audio_buf.len() as u64).to_le_bytes());
        for sample in &self.audio_buf {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out.extend_from_slice(&crc32_ieee(&out).to_le_bytes());
        out
    }

    pub(super) fn restore(&mut self, data: &[u8]) -> Result<(), CoreError> {
        let (mut data, checksum) = data
            .split_last_chunk::<4>()
            .ok_or_else(|| invalid("truncated state"))?;
        if crc32_ieee(data) != u32::from_le_bytes(*checksum) {
            return Err(invalid("checksum mismatch"));
        }
        let magic = if self.bus.board.is_cps2 { CPS2 } else { CPS1 };
        if take(&mut data, magic.len())? != magic {
            return Err(invalid("unsupported state version"));
        }
        let name = self.meta.short_name.as_bytes();
        if take(&mut data, name.len())? != name || read::<1>(&mut data)? != [0] {
            return Err(invalid("wrong game"));
        }
        // Decode into a temporary copy so even a failure in a nested chip
        // cannot leave the current game partially restored. ROMs are shared.
        let mut next = self.clone();
        next.read_body(data)?;
        *self = next;
        Ok(())
    }

    fn read_body(&mut self, mut data: &[u8]) -> Result<(), CoreError> {
        self.frame_count = u64::from_le_bytes(read(&mut data)?);
        for div in [&mut self.m68k_div, &mut self.z80_div, &mut self.audio_div] {
            div.set_remainder(u64::from_le_bytes(read(&mut data)?))?;
        }
        self.main_debt = u32::from_le_bytes(read(&mut data)?);
        self.sound_debt = u32::from_le_bytes(read(&mut data)?);
        let [irq, bank, cmd, fade] = read(&mut data)?;
        let max_bank = if self.bus.board.has_qsound { 15 } else { 1 };
        if irq > 1 || bank > max_bank || self.main_debt > 1024 || self.sound_debt > 1024 {
            return Err(invalid("invalid interrupt, bank or cycle carry"));
        }
        let b = &mut self.bus;
        b.vblank_pending = irq != 0;
        b.z80_bank = usize::from(bank);
        b.sound_latch1 = cmd;
        b.sound_latch2 = fade;
        self.m68k.load_state(&mut data).map_err(invalid)?;
        self.z80.load_state(&mut data).map_err(invalid)?;
        if self.m68k.pending_ipl > 7 || self.z80.im > 2 {
            return Err(invalid("invalid CPU interrupt state"));
        }
        if b.board.has_qsound {
            b.qsound.load_state(&mut data)?;
            self.qsound_z80_irq_accum = u32::from_le_bytes(read(&mut data)?);
            if self.qsound_z80_irq_accum >= QSOUND_IRQ_CYCLES {
                return Err(invalid("invalid QSound interrupt phase"));
            }
            let window = take(&mut data, b.qsound_shared_ram.len())?;
            b.qsound_shared_ram.copy_from_slice(window);
        } else {
            b.ym2151.load_state(&mut data)?;
            b.oki6295.load_state(&mut data)?;
        }
        if b.board.is_cps2 {
            let [bank, raster] = read(&mut data)?;
            if bank > 1 || raster > 1 {
                return Err(invalid("invalid object bank or line state"));
            }
            b.cps2_obj_bank = usize::from(bank);
            b.raster_pending = raster != 0;
            b.eeprom = Eeprom::load(&mut data)?;
            for word in b
                .raster_counter
                .iter_mut()
                .chain(&mut b.cps2_output)
                .chain([&mut b.mult_a, &mut b.mult_b])
            {
                *word = u16::from_le_bytes(read(&mut data)?);
            }
            if b.raster_counter.iter().any(|&counter| counter > 0x1ff) {
                return Err(invalid("invalid raster counter"));
            }
            for objects in b.cps2_obj_ram.iter_mut().chain([&mut b.cps2_displayed_obj]) {
                let bytes = take(&mut data, objects.len())?;
                objects.copy_from_slice(bytes);
            }
        }
        for target in [
            &mut b.gfx_ram[..],
            &mut b.work_ram[..],
            &mut b.z80_ram[..],
            &mut b.sprite_latch[..],
        ] {
            target.copy_from_slice(take(&mut data, target.len())?);
        }
        for words in [
            &mut b.cps_a_regs[..],
            &mut b.cps_b_regs[..],
            &mut b.palette_raw[..],
        ] {
            for word in words {
                *word = u16::from_le_bytes(read(&mut data)?);
            }
        }
        for (color, raw) in b.palette_rgba.iter_mut().zip(b.palette_raw.iter()) {
            *color = cps_color_to_rgba(*raw);
        }
        let raster = take(&mut data, self.framebuffer.len())?;
        self.framebuffer.copy_from_slice(raster);
        let sample_count = u64::from_le_bytes(read(&mut data)?);
        if !data.len().is_multiple_of(4) || sample_count != (data.len() / 2) as u64 {
            return Err(invalid("inconsistent stereo queue length"));
        }
        self.audio_buf.clear();
        self.audio_buf.extend(
            data.as_chunks::<2>()
                .0
                .iter()
                .map(|bytes| i16::from_le_bytes(*bytes)),
        );
        Ok(())
    }
}
