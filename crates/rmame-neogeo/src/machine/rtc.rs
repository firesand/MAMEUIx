//! Serial uPD4990A clock. One emulated second is always 12 MHz worth of
//! main CPU clocks, regardless of host load, input polling or fast-forward.
use super::M68K_HZ;

const MASK: u64 = (1 << 48) - 1;
const TP_HZ: [u64; 4] = [64, 256, 2048, 4096];
const TP_SECONDS: [u64; 4] = [1, 10, 30, 60];

#[derive(Debug, Clone)]
pub(super) struct Upd4990aRtc {
    pub(super) lines: u8,
    pub(super) command: u8,
    pub(super) mode: u8,
    pub(super) tp_mode: u8,
    pub(super) shift: u64,
    pub(super) calendar: u64,
    pub(super) elapsed: u64,
    pub(super) tp_phase: u64,
    // Phase of the independently strobed DATA OUT oscillator. None while
    // output is static, including before the first serial command.
    pub(super) data_phase: Option<u64>,
    pub(super) data: bool,
    pub(super) tp: bool,
    pub(super) held: bool,
}

impl Default for Upd4990aRtc {
    fn default() -> Self {
        Self {
            lines: 0,
            command: 0,
            mode: 0,
            tp_mode: 0,
            shift: 0,
            // Deterministic power-on date, Saturday 1 January 2000.
            // year | month:weekday | day | hour | minute | second.
            calendar: 0x00_16_01_00_00_00,
            elapsed: 0,
            tp_phase: 0,
            data_phase: None,
            data: false,
            tp: false,
            held: false,
        }
    }
}

fn bcd(x: u8) -> u8 {
    (x / 10) * 16 + x % 10
}

fn number(x: u8) -> u8 {
    (x >> 4) * 10 + (x & 15)
}

fn days(month: u8, year: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) => 29,
        2 => 28,
        _ => 31,
    }
}

pub(super) fn valid_time(packed: u64) -> bool {
    let [s, m, h, d, mw, y, _, _] = packed.to_le_bytes();
    let month = mw >> 4;
    packed <= MASK
        && [s, m, h, d, y].iter().all(|&v| v <= 0x99 && v & 15 <= 9)
        && s < 0x60
        && m < 0x60
        && h < 0x24
        && mw & 15 < 7
        && (1..=12).contains(&month)
        && (1..=days(month, number(y))).contains(&number(d))
}

impl Upd4990aRtc {
    fn second(&mut self) {
        let mut bytes = self.calendar.to_le_bytes();
        for (digit, limit) in bytes.iter_mut().zip([60, 60, 24]) {
            let n = number(*digit) + 1;
            if n < limit {
                *digit = bcd(n);
                self.calendar = u64::from_le_bytes(bytes);
                return;
            }
            *digit = 0;
        }
        let mut month = bytes[4] >> 4;
        let weekday = ((bytes[4] & 15) + 1) % 7;
        let year = number(bytes[5]);
        let mut day = number(bytes[3]) + 1;
        if day > days(month, year) {
            day = 1;
            month += 1;
            if month > 12 {
                month = 1;
                bytes[5] = bcd((year + 1) % 100);
            }
        }
        bytes[3] = bcd(day);
        bytes[4] = (month << 4) | weekday;
        self.calendar = u64::from_le_bytes(bytes);
    }

    pub(super) fn write_ctrl(&mut self, val: u8) {
        let rising = val & !self.lines;
        self.lines = val & 7;
        if rising & 2 != 0 {
            // In serial mode the 4-bit command register feeds the 48-bit
            // shift register, so the final four clocks carry the next command.
            if self.mode == 1 {
                self.shift = (self.shift >> 1) | (u64::from(self.command & 1) << 47);
            }
            self.command = (self.command >> 1) | ((val & 1) << 3);
        }
        if rising & 4 != 0 {
            if matches!(self.mode, 1 | 2) {
                self.data = self.shift & 1 != 0;
            }
            self.mode = self.command;
            self.held = self.mode == 2;
            match self.mode {
                0 | 3 => {
                    if self.mode == 3 {
                        self.shift = self.calendar;
                    }
                    self.data_phase = Some(0);
                    self.data = !self.data;
                }
                1 | 2 => {
                    self.data_phase = None;
                    self.data = self.shift & 1 != 0;
                    if self.mode == 2 && valid_time(self.shift) {
                        self.calendar = self.shift;
                        self.elapsed = 0;
                    }
                }
                _ => {}
            }
            // HOLD selects 64 Hz. Selecting a TP rate generates the first
            // transition on the strobe, then toggles once per half period.
            // This edge determines how many transitions the BIOS observes.
            if matches!(self.mode, 0 | 4..=11) {
                self.tp_mode = if self.mode == 0 { 4 } else { self.mode };
                self.tp_phase = 0;
                self.tp = !self.tp;
            }
        }
    }

    pub(super) fn tp_period(&self) -> u64 {
        if self.tp_mode < 8 {
            M68K_HZ
        } else {
            M68K_HZ * TP_SECONDS[(self.tp_mode & 3) as usize]
        }
    }

    #[inline]
    pub(super) fn tick(&mut self, clocks: u64) {
        if !self.held {
            self.elapsed += clocks;
            while self.elapsed >= M68K_HZ {
                self.elapsed -= M68K_HZ;
                self.second();
            }
        }
        if let Some(phase) = &mut self.data_phase {
            *phase += clocks * 2;
            self.data ^= (*phase / M68K_HZ) & 1 != 0;
            *phase %= M68K_HZ;
        }
        if self.tp_mode == 0 {
            return;
        }
        let rate = if self.tp_mode < 8 {
            TP_HZ[(self.tp_mode & 3) as usize]
        } else {
            1
        };
        self.tp_phase += clocks * 2 * rate;
        let period = self.tp_period();
        if self.tp_phase >= period {
            self.tp ^= (self.tp_phase / period) & 1 != 0;
            self.tp_phase %= period;
        }
    }

    #[inline]
    pub(super) fn status_bits(&self) -> u8 {
        let data = match self.mode {
            1 | 2 => self.shift & 1 != 0,
            _ => self.data,
        };
        u8::from(self.tp) << 6 | u8::from(data) << 7
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shift(rtc: &mut Upd4990aRtc, bits: u64, count: usize) {
        for i in 0..count {
            let bit = ((bits >> i) & 1) as u8;
            rtc.write_ctrl(bit);
            rtc.write_ctrl(bit | 2);
        }
    }

    fn send(rtc: &mut Upd4990aRtc, cmd: u8) {
        shift(rtc, cmd as u64, 4);
        rtc.write_ctrl(4);
        rtc.write_ctrl(0);
    }

    #[test]
    fn serial_set_and_read_across_leap_day() {
        let mut rtc = Upd4990aRtc::default();
        send(&mut rtc, 1);
        shift(&mut rtc, 0x24_23_28_23_59_59, 48);
        send(&mut rtc, 2);
        assert_eq!(rtc.calendar, 0x24_23_28_23_59_59);
        send(&mut rtc, 0);
        rtc.tick(M68K_HZ);
        send(&mut rtc, 3);
        send(&mut rtc, 1);
        let mut got = 0;
        for i in 0..48 {
            got |= u64::from(rtc.status_bits() >> 7) << i;
            shift(&mut rtc, 0, 1);
        }
        assert_eq!(got, 0x24_24_29_00_00_00);
    }

    #[test]
    fn tp_starts_with_a_transition_and_runs_independently_of_data() {
        let mut rtc = Upd4990aRtc::default();
        rtc.tick(M68K_HZ * 2 + M68K_HZ * 3 / 4);
        assert_eq!(rtc.status_bits(), 0);
        send(&mut rtc, 8);
        for expected in [64, 0, 64, 0, 64] {
            assert_eq!(rtc.status_bits(), expected);
            rtc.tick(M68K_HZ / 2);
        }
        send(&mut rtc, 3);
        assert_eq!(rtc.status_bits(), 128);
        rtc.tick(M68K_HZ / 4);
        send(&mut rtc, 7);
        assert_eq!(rtc.status_bits(), 192);
        rtc.tick(M68K_HZ / 4);
        assert_eq!(rtc.status_bits(), 64);
        send(&mut rtc, 0);
        assert_eq!(rtc.tp_mode, 4);
        assert_eq!(rtc.status_bits(), 128);
        rtc.tick(M68K_HZ / 128);
        assert_eq!(rtc.status_bits(), 192);
    }

    #[test]
    fn pulse_depends_on_clock_and_not_poll_count() {
        let mut rtc = Upd4990aRtc::default();
        send(&mut rtc, 8);
        rtc.tick(M68K_HZ / 2 - 1);
        for _ in 0..1000 {
            assert_eq!(rtc.status_bits() & 64, 64);
        }
        rtc.tick(1);
        assert_eq!(rtc.status_bits() & 64, 0);
        send(&mut rtc, 7);
        rtc.tick(M68K_HZ);
        assert_eq!(rtc.tp_phase, 0);
    }
}
