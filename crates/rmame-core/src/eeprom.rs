//! 93C46 in 64 × 16 Microwire mode. Settings are private to this machine.
use crate::CoreError;

fn invalid(reason: &str) -> CoreError {
    CoreError::InvalidState(reason.into())
}

fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], CoreError> {
    let (bytes, rest) = input
        .split_first_chunk()
        .ok_or_else(|| invalid("truncated 93C46 state"))?;
    *input = rest;
    Ok(*bytes)
}

#[derive(Clone)]
pub struct Eeprom {
    words: [u16; 64],
    pins: u8,
    enabled: bool,
    command: u16,
    bits: u8,
    value: u16,
    data_out: bool,
    clock_hz: u32,
    busy: u32,
}

impl Default for Eeprom {
    /// An erased chip, with write enable cleared and CS deasserted.
    fn default() -> Self {
        Self {
            words: [0xffff; 64],
            pins: 0,
            enabled: false,
            command: 0,
            bits: 0,
            value: 0,
            data_out: true,
            clock_hz: 0,
            busy: 0,
        }
    }
}

impl Eeprom {
    /// Initialize from a 128-byte image in big-endian word order.
    pub fn new(image: &[u8]) -> Result<Self, CoreError> {
        if image.len() != 128 {
            return Err(invalid("expected a 128-byte 93C46 image"));
        }
        Ok(Self {
            words: std::array::from_fn(|i| u16::from_be_bytes([image[i * 2], image[i * 2 + 1]])),
            ..Self::default()
        })
    }

    /// Enable the DO ready/busy signal for boards that poll after programming.
    /// Advance this device with `clock` at the supplied master clock frequency.
    /// Restore its state with `load_timed` at the same frequency.
    pub fn timed(mut self, clock_hz: u32) -> Self {
        self.clock_hz = clock_hz;
        self
    }

    pub fn clock(&mut self, ticks: u32) {
        self.busy = self.busy.saturating_sub(ticks);
    }

    // Nominal write times in microseconds from the reference EEPROM device.
    fn programming_time(&self) -> u32 {
        if !self.enabled || self.clock_hz == 0 {
            return 0;
        }
        let micros: u64 = match ((self.command >> 6) & 3, self.bits) {
            (1, 25) => 1_750,
            (3, 9) => 1_000,
            (0, 25) if self.command & 0x30 == 0x10 => 8_000,
            (0, 9) if self.command & 0x30 == 0x20 => 8_000,
            _ => 0,
        };
        (micros * u64::from(self.clock_hz)).div_ceil(1_000_000) as u32
    }

    pub fn reset(&mut self) {
        self.busy = 0;
        self.enabled = false;
        self.set_pins(0);
    }

    pub fn output(&self) -> bool {
        self.data_out && (self.busy == 0 || self.pins & 1 == 0)
    }

    /// Bits 0..2 are CS, CLK and DI. The receiver samples DI at each rising CLK.
    pub fn set_pins(&mut self, pins: u8) {
        let rising = self.pins & 2 == 0 && pins & 2 != 0;
        // The falling edge of CS starts the internal programming interval.
        if self.pins & 1 != 0 && pins & 1 == 0 && self.busy == 0 {
            self.busy = self.programming_time();
        }
        self.pins = pins & 7;
        if pins & 1 == 0 {
            self.command = 0;
            self.bits = 0;
            self.value = 0;
            self.data_out = true;
            return;
        }
        if !rising || self.busy != 0 {
            return;
        }

        let bit = u16::from(pins & 4 != 0);
        if self.bits < 9 {
            if self.bits == 0 && bit == 0 {
                return;
            }
            self.command = (self.command << 1) | bit;
            self.bits += 1;
            if self.bits == 9 {
                let address = (self.command & 63) as usize;
                match self.command >> 6 & 3 {
                    0 => match address >> 4 {
                        0 => self.enabled = false,
                        2 if self.enabled => self.words.fill(0xffff),
                        3 => self.enabled = true,
                        _ => {}
                    },
                    2 => self.data_out = false, // dummy zero before the first data bit
                    3 if self.enabled => self.words[address] = 0xffff,
                    _ => {}
                }
            }
            return;
        }

        let address = (self.command & 63) as usize;
        let op = self.command >> 6 & 3;
        if op == 2 {
            self.data_out = (self.words[address] >> (24 - self.bits)) & 1 != 0;
            self.bits += 1;
            if self.bits == 25 {
                self.bits = 9;
                self.command = (self.command & !63) | ((self.command + 1) & 63);
            }
        } else if self.bits < 25 && (op == 1 || (op == 0 && address >> 4 == 1)) {
            self.value = (self.value << 1) | bit;
            self.bits += 1;
            if self.bits == 25 && self.enabled {
                if op == 1 {
                    self.words[address] = self.value;
                } else {
                    self.words.fill(self.value);
                }
            }
        }
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        for word in self.words {
            out.extend_from_slice(&word.to_be_bytes());
        }
        out.extend([
            self.pins,
            self.enabled as u8,
            self.bits,
            self.data_out as u8,
        ]);
        out.extend(self.command.to_le_bytes());
        out.extend(self.value.to_le_bytes());
        // Preserve the original on-disk representation for untimed boards.
        if self.clock_hz != 0 {
            out.extend(self.busy.to_le_bytes());
        }
    }

    pub fn load_timed(input: &mut &[u8], clock_hz: u32) -> Result<Self, CoreError> {
        let mut e = Self::load(input)?.timed(clock_hz);
        if clock_hz != 0 {
            e.busy = u32::from_le_bytes(take(input)?);
            if e.busy > clock_hz.div_ceil(125) {
                return Err(invalid("invalid 93C46 busy interval"));
            }
        }
        Ok(e)
    }

    pub fn load(input: &mut &[u8]) -> Result<Self, CoreError> {
        let mut eeprom = Self::new(&take::<128>(input)?)?;
        let [pins, enabled, bits, output] = take(input)?;
        let command = u16::from_le_bytes(take(input)?);
        if pins > 7
            || enabled > 1
            || output > 1
            || bits > 25
            || command > 0x1ff
            || (bits == 25 && command >> 6 & 3 == 2)
        {
            return Err(invalid("invalid 93C46 state"));
        }
        eeprom.pins = pins;
        eeprom.enabled = enabled != 0;
        eeprom.bits = bits;
        eeprom.data_out = output != 0;
        eeprom.command = command;
        eeprom.value = u16::from_le_bytes(take(input)?);
        Ok(eeprom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(e: &mut Eeprom, value: u16, bits: u8) {
        for i in (0..bits).rev() {
            let pin = 1 | (((value >> i) & 1) as u8) << 2;
            e.set_pins(pin);
            e.set_pins(pin | 2);
        }
    }

    fn read_word(e: &mut Eeprom) -> u16 {
        (0..16).fold(0, |value, _| {
            send(e, 0, 1);
            value << 1 | u16::from(e.output())
        })
    }

    #[test]
    fn serial_reads_wrap_and_resume_in_the_middle_of_a_command() {
        let mut image = [0; 128];
        image[..2].copy_from_slice(&0x30a7u16.to_be_bytes());
        image[126..].copy_from_slice(&0xbac1u16.to_be_bytes());
        let mut e = Eeprom::new(&image).unwrap();
        send(&mut e, 0x1bf, 9);
        assert!(!e.output());
        let mut data = Vec::new();
        e.save(&mut data);
        let mut restored = Eeprom::load(&mut &data[..]).unwrap();
        assert_eq!(read_word(&mut restored), 0xbac1);
        assert_eq!(read_word(&mut restored), 0x30a7);
    }

    #[test]
    fn timed_write_holds_do_low_only_when_selected_and_resumes_after_restore() {
        let hz = 14_000_000;
        let mut e = Eeprom::default().timed(hz);
        send(&mut e, 0x130, 9);
        e.set_pins(0);
        send(&mut e, 0x141, 9);
        send(&mut e, 0x1234, 16);
        e.set_pins(0);
        assert!(e.output());
        e.set_pins(1);
        assert!(!e.output());
        e.clock(14 * 1750 - 1);
        let mut data = Vec::new();
        e.save(&mut data);
        let mut restored = Eeprom::load_timed(&mut &data[..], hz).unwrap();
        assert!(!restored.output());
        restored.clock(1);
        assert!(restored.output());
        send(&mut restored, 0x181, 9);
        assert_eq!(read_word(&mut restored), 0x1234);
    }

    #[test]
    fn writes_require_enable_and_survive_reset() {
        let mut e = Eeprom::new(&[0; 128]).unwrap();
        for enabled in [false, true] {
            if enabled {
                send(&mut e, 0x130, 9);
                e.set_pins(0);
            }
            send(&mut e, 0x141, 9);
            send(&mut e, 0x1234, 16);
            e.reset();
            send(&mut e, 0x181, 9);
            assert_eq!(read_word(&mut e), if enabled { 0x1234 } else { 0 });
            e.set_pins(0);
        }
    }
}
