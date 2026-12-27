//! V3021 serial clock. The board connects chip select to each byte strobe.
//! Both the four address bits and eight data bits travel least significant first.
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub(crate) struct Rtc {
    pub clock: [u8; 8],
    pub ram: [u8; 16],
    pub addr: u8,
    pub shifted: u8,
    pub input: u8,
    pub bits: u8,
    pub phase: u32,
}

fn bcd(x: u8) -> u8 {
    ((x / 10) << 4) | (x % 10)
}
fn number(x: u8) -> u8 {
    (x >> 4) * 10 + (x & 15)
}
fn month_length(year: u32, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Rtc {
    pub fn now() -> Self {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self::at(unix)
    }

    fn at(unix: u64) -> Self {
        let days = unix / 86400;
        let (mut year, mut month, mut day) = (1970, 1, days);
        while day >= month_length(year, month) as u64 {
            day -= month_length(year, month) as u64;
            month += 1;
            if month == 13 {
                year += 1;
                month = 1;
            }
        }
        let dow = (days + 4) % 7 + 1;
        let clock = [
            (unix % 60) as u8,
            (unix / 60 % 60) as u8,
            (unix / 3600 % 24) as u8,
            day as u8 + 1,
            month,
            (year % 100) as u8,
            dow as u8,
            (day / 7 + 1) as u8,
        ]
        .map(bcd);
        Self {
            clock,
            ram: [0; 16],
            addr: 0,
            shifted: 0,
            input: 0,
            bits: 0,
            phase: 0,
        }
    }

    pub fn advance(&mut self, pixel_clocks: u32) {
        self.phase += pixel_clocks;
        if self.phase < 10_000_000 {
            return;
        }
        self.phase -= 10_000_000;
        for (i, limit) in [60, 60, 24].into_iter().enumerate() {
            let n = number(self.clock[i]) + 1;
            if n < limit {
                self.clock[i] = bcd(n);
                return;
            }
            self.clock[i] = 0;
        }
        self.clock[6] = bcd(number(self.clock[6]) % 7 + 1);
        let mut day = number(self.clock[3]) + 1;
        let mut month = number(self.clock[4]);
        let mut year = number(self.clock[5]);
        if day > month_length(2000 + year as u32, month) {
            day = 1;
            month += 1;
            if month > 12 {
                month = 1;
                year = (year + 1) % 100;
            }
        }
        self.clock[3..6].copy_from_slice(&[bcd(day), bcd(month), bcd(year)]);
        self.clock[7] = bcd((day - 1) / 7 + 1);
    }

    pub fn reset_serial(&mut self) {
        self.bits = 0;
        self.addr = 0;
        self.shifted = 0;
        self.input = 0;
        self.ram[..2].fill(0);
    }

    pub fn write(&mut self, byte: u8) {
        self.input = byte & 1;
        self.pulse();
    }

    pub fn read(&mut self) -> u8 {
        let bit = self.shifted & 1;
        self.pulse();
        bit
    }

    fn pulse(&mut self) {
        if self.bits < 4 {
            self.addr = (self.addr >> 1) | (self.input << 3);
            self.bits += 1;
            if self.bits == 4 {
                match self.addr {
                    14 => {
                        if self.ram[0] & 0x10 == 0 {
                            self.clock.copy_from_slice(&self.ram[2..10]);
                            self.ram[1] = 0;
                        }
                        self.bits = 0;
                    }
                    15 => {
                        self.ram[1] = 0;
                        for (i, value) in self.clock.iter().enumerate() {
                            if self.ram[i + 2] != *value {
                                self.ram[1] |= 1 << i;
                            }
                            self.ram[i + 2] = *value;
                        }
                        self.bits = 0;
                    }
                    _ => self.shifted = self.ram[self.addr as usize],
                }
            }
        } else {
            self.shifted = (self.shifted >> 1) | (self.input << 7);
            self.bits += 1;
            if self.bits == 12 {
                if self.addr <= 9 && self.addr != 1 {
                    self.ram[self.addr as usize] = self.shifted;
                }
                self.bits = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(rtc: &mut Rtc, n: u8, bits: u8) {
        for i in 0..bits {
            rtc.write(n >> i);
        }
    }
    fn recv(rtc: &mut Rtc, addr: u8) -> u8 {
        send(rtc, addr, 4);
        (0..8).fold(0, |v, i| v | (rtc.read() << i))
    }
    #[test]
    fn leap_day_and_latched_serial_time() {
        let mut rtc = Rtc::at(1_709_164_799); // 2024-02-28 23:59:59 UTC
        send(&mut rtc, 15, 4);
        assert_eq!(recv(&mut rtc, 5), 0x28);
        rtc.advance(10_000_000);
        assert_eq!(recv(&mut rtc, 2), 0x59);
        send(&mut rtc, 15, 4);
        assert_eq!(recv(&mut rtc, 5), 0x29);
        assert_eq!(recv(&mut rtc, 2), 0);
        send(&mut rtc, 2, 4);
        send(&mut rtc, 0x53, 8);
        send(&mut rtc, 14, 4);
        assert_eq!(rtc.clock[0], 0x53);
    }
}
