//! Physical devices on the CV1000 8-bit expansion bus.

/// K9F1G08U0M. The redundant 64 bytes belong to each page, not to
/// the end of the whole dump. Addresses are two column then two row bytes.
#[derive(Default, Clone)]
pub(crate) struct Nand {
    pub command: u8,
    pub addr: u32,
    pub bytes: u8,
    pub column: u16,
    pub row: u16,
    pub ready: u64,
    pub reads: u64,
    pub pages: u64,
}

impl Nand {
    pub fn command(&mut self, value: u8, now: u64) {
        match value {
            0x00 | 0x05 | 0x90 => {
                self.addr = 0;
                self.bytes = 0
            }
            0x30 => {
                self.column = self.addr as u16;
                self.row = (self.addr >> 16) as u16;
                self.ready = now + 2560;
                self.pages += 1;
            }
            0xe0 => self.column = self.addr as u16,
            0xff => {
                self.ready = now;
                self.addr = 0;
                self.bytes = 0;
                self.column = 0;
                self.row = 0;
            }
            _ => {}
        }
        self.command = value;
    }
    pub fn address(&mut self, v: u8) {
        if self.bytes < 4 {
            self.addr |= (v as u32) << (self.bytes * 8);
            self.bytes += 1;
        }
        if self.command == 0x90 {
            self.column = v as u16;
        }
    }
    pub fn read(&mut self, nand: &[u8], now: u64) -> u8 {
        if self.command == 0x70 {
            return if now >= self.ready { 0xc0 } else { 0x80 };
        }
        let col = self.column as usize;
        self.column = self.column.saturating_add(1);
        if self.command == 0x90 {
            return [0xec, 0xf1, 0, 0x15].get(col).copied().unwrap_or(0xff);
        }
        self.reads += 1;
        if col >= 2112 {
            return 0xff;
        }
        nand.get(self.row as usize * 2112 + col)
            .copied()
            .unwrap_or(0xff)
    }
}

/// RTC-9701, sharing the serial interface with 256 EEPROM words.
/// The timebase is emulated CPU cycles so playback is deterministic.
#[derive(Clone)]
pub(crate) struct Rtc {
    pub settings: [u16; 256],
    pub time: [u8; 8],
    pub last: u64,
    pub pins: u8,
    pub count: u8,
    pub input: u32,
    pub output: u16,
}
impl Default for Rtc {
    fn default() -> Self {
        Self {
            settings: [0xffff; 256],
            time: [0, 0, 0, 6, 1, 1, 0, 0x20],
            last: 0,
            pins: 0,
            count: 0,
            input: 0,
            output: 0,
        }
    }
}
impl Rtc {
    fn second(&mut self) {
        fn inc(v: &mut u8, limit: u8) -> bool {
            let x = (*v >> 4) * 10 + (*v & 15) + 1;
            *v = if x >= limit {
                0
            } else {
                ((x / 10) << 4) | (x % 10)
            };
            x >= limit
        }
        for (index, limit) in [60, 60, 24].into_iter().enumerate() {
            if !inc(&mut self.time[index], limit) {
                return;
            }
        }
        self.time[3] = (self.time[3] % 7 + 1) % 7;
        let days = match self.time[5] {
            2 => 28 + u8::from(((self.time[6] >> 4) * 10 + (self.time[6] & 15)).is_multiple_of(4)),
            4 | 6 | 9 | 0x11 => 30,
            _ => 31,
        };
        if inc(&mut self.time[4], days + 1) {
            self.time[4] = 1;
            if inc(&mut self.time[5], 13) {
                self.time[5] = 1;
                inc(&mut self.time[6], 100);
            }
        }
    }
    pub fn tick(&mut self, now: u64) {
        while now >= self.last + crate::CLOCK {
            self.second();
            self.last += crate::CLOCK;
        }
    }
    pub fn serial(&mut self, value: u8) {
        let prev = self.pins;
        self.pins = value;
        if value & 4 == 0 {
            self.input = 0;
            self.output = 0;
            self.count = 0;
            return;
        }
        if value & 2 == 0 || prev & 2 != 0 || self.count >= 32 {
            return;
        }
        self.count += 1;
        self.input = (self.input << 1) | u32::from(value & 1);
        self.output <<= 1;
        match self.count {
            8 if self.input >> 4 == 8 => {
                self.output = u16::from(self.time[(self.input & 7) as usize]) << 8
            }
            16 => match self.input >> 12 {
                0 => self.time[((self.input >> 8) & 7) as usize] = self.input as u8,
                10 => self.output = self.settings[((self.input >> 1) & 255) as usize],
                _ => {}
            },
            32 if self.input >> 28 == 2 => {
                self.settings[((self.input >> 17) & 255) as usize] = self.input as u16
            }
            _ => {}
        }
    }
}

/// Medal hopper of Medal Mahjong. While its motor runs, a disc pushes one medal
/// after another through a light barrier and out to the player. The game counts
/// them there and switches the motor off at the last one. A barrier that stays
/// free for two seconds means a jam to it.
#[derive(Clone, Default)]
pub(crate) struct Hopper {
    pub motor: bool,
    /// Position of the disc between two medals, in frames.
    pub turn: u8,
    pub medals: u32,
}
impl Hopper {
    /// Seven and a half medals a second, each in the barrier for 50 ms.
    pub const MEDAL: u8 = 8;
    const BARRIER: u8 = 3;
    /// Turn for one frame. True while a medal interrupts the light.
    pub fn turn(&mut self) -> bool {
        let blocked = |turn| turn >= Self::MEDAL - Self::BARRIER;
        // A medal that has reached the barrier falls out by itself.
        if self.motor || blocked(self.turn) {
            let before = blocked(self.turn);
            self.turn = (self.turn + 1) % Self::MEDAL;
            self.medals += u32::from(!before && blocked(self.turn));
        }
        blocked(self.turn)
    }
}

/// SH7709S SCIF2 attached to the 9600 baud P5 touchscreen on Medal Mahjong.
/// Protocol and factory-calibrated digitizer range from buffi's measurements
/// in MAME cv1k_touch.cpp. The cabinet polls the FIFO without serial IRQs.
#[derive(Clone, Default)]
pub(crate) struct Panel {
    pub streaming: bool,
    pub enquiry: bool,
    pub down: Option<[u16; 2]>,
    pub report: u64,
    pub tx_until: u64,
    pub rx_until: u64,
    pub fifo: [u8; 16],
    pub len: u8,
}
impl Panel {
    const CHAR: u64 = (crate::CLOCK * 10).div_ceil(9600);
    fn receive(&mut self, bytes: &[u8], now: u64) {
        let start = self.len as usize;
        let end = start + bytes.len();
        if end > 16 {
            return;
        }
        self.fifo[start..end].copy_from_slice(bytes);
        self.len = end as u8;
        self.rx_until = self.rx_until.max(now) + Self::CHAR * bytes.len() as u64;
    }
    pub fn command(&mut self, v: u8, now: u64) {
        self.tx_until = self.tx_until.max(now) + Self::CHAR;
        let enq = self.enquiry;
        self.enquiry = v == 0x05;
        match v {
            0x55 => {
                self.streaming = false;
                self.len = 0;
                self.rx_until = 0;
                self.receive(&[6], self.tx_until);
            }
            0x45 if enq => self.receive(&[6], self.tx_until),
            0x15 => self.receive(&[1, 0], self.tx_until),
            0x21 => {
                self.streaming = true;
                self.report = 0;
            }
            _ => {}
        }
    }
    pub fn sample(&mut self, xy: Option<[u16; 2]>, now: u64) {
        if !self.streaming || self.len > 8 || (self.down == xy && now < self.report) {
            return;
        }
        self.report = now + crate::CLOCK / 10;
        self.down = xy;
        match xy {
            None => self.receive(&[0x10; 8], now),
            Some([x, y]) => {
                let dx = 110 + (x.min(319) as u32 * 813 + 159) / 319;
                let dy = 105 + (y.min(239) as u32 * 814 + 119) / 239;
                self.receive(
                    &[0x11, (dx >> 8) as u8, dx as u8, (dy >> 8) as u8, dy as u8],
                    now,
                );
            }
        }
    }
    pub fn available(&self, now: u64) -> u8 {
        let pending = self.rx_until.saturating_sub(now).div_ceil(Self::CHAR);
        u64::from(self.len).saturating_sub(pending) as u8
    }
    pub fn status(&self, now: u64, config: u8) -> u8 {
        let rx = self.available(now);
        let trigger = [1, 4, 8, 14][(config >> 6) as usize];
        let tx = if now >= self.tx_until { 0x60 } else { 0x20 };
        if rx >= trigger {
            tx | 2
        } else if rx != 0 && now >= self.rx_until.saturating_add(Self::CHAR * 3 / 2) {
            tx | 1
        } else {
            tx
        }
    }
    pub fn read(&mut self, now: u64) -> u8 {
        if self.available(now) == 0 {
            return 0;
        }
        self.len -= 1;
        let byte = self.fifo[0];
        self.fifo.copy_within(1.., 0);
        byte
    }
}
