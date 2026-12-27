//! Namco electromechanical boards and Takumi medal controls. The ticket
//! dispenser is a motor driving a sensor, not an instant payout button.
use crate::{
    Board,
    machine::{invalid, take},
};
use rmame_core::{ArcadeInput, CoreError};

#[derive(Default)]
pub(super) struct Medal {
    leds: u16,
    motor: bool,
    sensor: bool,
    phase: u32,
    coin3: u8,
    held3: bool,
}

impl Medal {
    pub fn output(&mut self, board: Board, value: u16, mask: u16) {
        self.leds = (self.leds & !mask) | (value & mask);
        if board.namco() && board != Board::Jumbogod {
            self.motor(value & 0x40 != 0);
        }
    }

    pub fn motor(&mut self, on: bool) {
        if on && !self.motor {
            self.phase = 0;
            self.sensor = false;
        }
        self.motor = on;
    }

    pub fn clock(&mut self, ticks: u32, hz: u32) {
        if self.motor {
            self.phase += ticks;
            if self.phase >= hz / 5 {
                self.phase -= hz / 5;
                self.sensor = !self.sensor;
            }
        }
    }

    pub fn sample_inputs(&mut self, input: &ArcadeInput) {
        self.coin3 = if input.p3.coin && !self.held3 {
            10
        } else {
            self.coin3.saturating_sub(1)
        };
        self.held3 = input.p3.coin;
    }

    /// Active-low switches. The serial output and sensor are read live.
    pub fn ports(board: Board, input: &ArcadeInput, c1: u16, c2: u16) -> [u16; 2] {
        let p = input.p1;
        let [a, b, c, d, e, payout] = p.buttons.map(u16::from);
        let test = u16::from(input.test);
        let service = u16::from(input.service);
        let start = u16::from(p.start);
        if board.takumi() {
            return [
                !(c1 | c2 << 1 | a << 3 | b << 4 | c << 12 | test << 13 | service << 14),
                0xffff,
            ];
        }
        // Use left/right for the two dedicated Yes / No selection buttons.
        let left = u16::from(p.left);
        let right = u16::from(p.right);
        let first = test | c2 << 1 | left << 4 | payout << 5 | a << 6;
        let second = service << 3 | right << 4 | c1 << 6;
        let (in0, in1) = match board {
            Board::Tekkencw => (first, second | (input.p2.start as u16) << 4 | b << 5),
            Board::Tekkenbs => (first, second | (start | b) << 5),
            Board::Tjumpman => (first & !2, second | (start | c) << 5 | b << 7),
            Board::Pacslot => (first, second | start << 5),
            Board::Paceight => (first, second | start << 5 | b << 7),
            Board::Paccarn => (
                test | c2 << 1 | (c | e) << 4 | a << 5 | start << 6,
                service << 3 | (d | e) << 4 | b << 5 | c1 << 6 | payout << 7,
            ),
            Board::Jumbogod => (
                c1 << 1 | a << 4 | c << 5,
                test | service << 3 | b << 4 | d << 5,
            ),
            Board::Cellage => {
                // The frame selector reads a separate switch on each port.
                // 0x20 in IN0 advances it and 0x20 in IN1 moves it back.
                let p4 = input.p4.buttons.map(u16::from);
                (
                    test | start << 1
                        | (a | p4[2]) << 2
                        | (b | p4[4]) << 4
                        | (c | p4[5] | right) << 5
                        | c1 << 6
                        | d << 7,
                    left << 5,
                )
            }
            _ => unreachable!(),
        };
        [0xff ^ in0, 0xff ^ in1]
    }

    pub fn read(&self, board: Board, mut ports: [u16; 2], eeprom: bool, index: usize) -> u16 {
        if board.takumi() {
            ports[0] &= !(u16::from(self.coin3 != 0) << 2 | (self.sensor as u16) << 15);
            ports[1] &= !((!eeprom as u16) << 12);
        } else {
            ports[0] &= !((!eeprom as u16) << 3);
            if !matches!(board, Board::Jumbogod | Board::Cellage) {
                ports[0] &= !((self.sensor as u16) << 7);
            }
        }
        ports[index]
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        out.extend(self.leds.to_le_bytes());
        out.extend(self.phase.to_le_bytes());
        out.extend([
            self.motor as u8,
            self.sensor as u8,
            self.coin3,
            self.held3 as u8,
        ]);
    }

    pub fn load(data: &mut &[u8], hz: u32) -> Result<Self, CoreError> {
        let leds = u16::from_le_bytes(take(data)?);
        let phase = u32::from_le_bytes(take(data)?);
        let [motor, sensor, coin3, held3] = take(data)?;
        if phase >= hz / 5 || motor > 1 || sensor > 1 || coin3 > 10 || held3 > 1 {
            return Err(invalid("invalid CAVE medal dispenser state"));
        }
        Ok(Self {
            leds,
            phase,
            motor: motor != 0,
            sensor: sensor != 0,
            coin3,
            held3: held3 != 0,
        })
    }
}
