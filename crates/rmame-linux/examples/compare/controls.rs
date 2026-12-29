//! The bit assignments form the reference script's wire format. Generate
//! switches once here so the two runs share exactly the same timing.
use super::{ArcadeInput, Plan};
use anyhow::{Result, ensure};

const COIN: u32 = 1;
const START: u32 = 2;
const A: u32 = 4;
const B: u32 = 8;
const RIGHT: u32 = 16;
const LEFT: u32 = 32;
const UP: u32 = 64;
const DOWN: u32 = 128;
const C: u32 = 256;
const D: u32 = 512;
const TILE: u32 = 1024;

fn switch(on: bool, mask: u32) -> u32 {
    if on { mask } else { 0 }
}

impl Plan {
    pub(super) fn for_set(mut self, name: &'static str, cv1000: bool) -> Result<Self> {
        self.cv1000 = cv1000;
        self.set = name;
        if self.qualification_pad {
            ensure!(
                !matches!(
                    name,
                    "lasthope" | "bakatono" | "janshin" | "minasan" | "irrmaze" | "popbounc"
                ) && !name.starts_with("vliner"),
                "{name} uses a dedicated input schedule"
            );
        }
        if let Some((credit, start, split, end)) = match name {
            "paceight" => Some((750, 800, 800, 2100)),
            "jumbogod" => Some((750, 825, 1750, 2400)),
            "ppsatan" => Some((750, 760, 1060, 2100)),
            "cellage" => Some((750, 800, 2100, 2475)),
            "korokoro" | "crusherm" | "tekkencw" | "tekkenbs" | "tjumpman" | "pacslot"
            | "paccarn" => Some((750, 825, 1000, 2100)),
            _ => None,
        } {
            ensure!(
                (self.coin, self.start, self.split, self.frames) == (1240, 1305, 2460, 3300),
                "{name} has a fixed cabinet-specific schedule"
            );
            self.coin = credit;
            self.start = start;
            self.split = split;
            self.frames = end;
        }
        Ok(self)
    }

    pub(super) fn requires_initialization(self) -> bool {
        matches!(
            self.set,
            "tekkencw" | "tekkenbs" | "tjumpman" | "pacslot" | "paceight" | "paccarn" | "jumbogod"
        )
    }

    pub(super) fn switches(self, n: usize, idle: bool) -> u32 {
        if idle && n >= self.split {
            return 0;
        }
        if self.cv1000 {
            let panel = switch(n >= 240 && n % 180 < 6, COIN)
                | switch(n >= 240 && (30..34).contains(&(n % 45)), START);
            if self.set == "mmmbanc" {
                // The MAME reference lacks comparable touch coordinates.
                // Its other switches include payout and service functions.
                return panel & COIN;
            }
            return panel
                | switch(n >= 330 && n % 27 < 15, A)
                | switch(n >= 330 && n % 96 < 42, LEFT)
                | switch(n >= 330 && n % 96 >= 48, RIGHT);
        }
        let coin = switch((self.coin..self.coin + 6).contains(&n), COIN);
        let start = (self.start..self.start + 6).contains(&n);
        if self.qualification_pad {
            // Match the Neo Geo qualification example's two pre-game
            // steering pulses and the action probe after its checkpoint.
            if n < self.split {
                return coin
                    | switch(start, START)
                    | switch(n >= self.start + 65 && n % 18 < 6, A)
                    | switch(
                        (1610..1640).contains(&n) || (2170..2230).contains(&n),
                        RIGHT,
                    );
            }
            let tick = n - self.split;
            return switch(tick < 95, RIGHT) | switch(tick % 18 < 6, A) | switch(tick % 37 < 6, B);
        }
        match self.set {
            "bakatono" | "janshin" | "minasan" => {
                return coin
                    | switch(start, START)
                    | switch(n >= self.start + 65 && n % 13 < 5, TILE << (n / 13 % 14));
            }
            "ppsatan" => {
                return switch(n == 750 || n == 1150, COIN) | switch(n > 760 && n % 13 < 7, A);
            }
            "korokoro" | "crusherm" => {
                return switch(n == 750 || n == 1150, COIN) | switch(n >= 1020 && n % 18 < 6, A);
            }
            "cellage" => {
                return switch([750, 1150, 1200, 1250, 1300].contains(&n), COIN)
                    | switch((150..160).contains(&n) || n >= 800 && n % 200 < 6, START)
                    | switch((1401..=2100).contains(&n) && n % 100 < 10, A)
                    | switch(n >= 2110 && n % 60 < 10, RIGHT);
            }
            _ if self.requires_initialization() => return self.medal(n),
            name if name.starts_with("vliner") => {
                return coin
                    | switch([780, 920, 1060].iter().any(|&t| (t..t + 6).contains(&n)), C)
                    | switch((self.coin + 40..self.coin + 46).contains(&n), B)
                    | switch(start, D)
                    | switch(n >= self.split && n % 22 < 6, C);
            }
            _ => {}
        }
        let mut bits = if self.set == "lasthope" {
            switch(start, A)
        } else {
            coin | switch(start, START)
        };
        bits |= switch(n >= self.start + 65 && n % 18 < 6, A);
        if n >= self.split {
            let tick = n - self.split;
            bits |= switch(tick % 117 < 6, B);
            bits |= match tick % 180 {
                0..=39 => RIGHT,
                54..=81 => UP,
                90..=129 => LEFT,
                144..=171 => DOWN,
                _ => 0,
            };
        }
        bits
    }

    fn medal(self, n: usize) -> u32 {
        let common = switch(
            [750, 1050, 1100, 1150, 1200, 1250, 1300, 1350].contains(&n),
            COIN,
        ) | switch(n >= 1020 && n % 18 < 6, A);
        let start = (825..831).contains(&n) || n >= 1000 && n % 100 < 6;
        let action = n >= 1050 && n % 40 < 8;
        let go = n >= 1050 && n % 60 < 10;
        common
            | match self.set {
                "tekkencw" => switch(action, B),
                "tekkenbs" => switch(action || start, B),
                "tjumpman" => switch(action, B) | switch(start || go, C),
                "pacslot" => switch(start, START),
                "paceight" => {
                    switch(n >= 825 && n % 80 < 10, START) | switch(n >= 825 && n % 35 < 8, LEFT)
                }
                "jumbogod" => switch(action, B) | switch(go, C),
                _ => switch(start, START) | switch(action, B) | switch(go, C),
            }
    }

    pub(super) fn input(self, n: usize, idle: bool) -> ArcadeInput {
        let bits = self.switches(n, idle);
        let mut pad = ArcadeInput::default();
        pad.p1.coin = bits & COIN != 0;
        pad.p1.start = bits & START != 0;
        pad.p1.buttons[0] = bits & A != 0;
        pad.p1.buttons[1] = bits & B != 0;
        pad.p1.buttons[2] = bits & C != 0;
        pad.p1.buttons[3] = bits & D != 0;
        pad.p1.right = bits & RIGHT != 0;
        pad.p1.left = bits & LEFT != 0;
        pad.p1.up = bits & UP != 0;
        pad.p1.down = bits & DOWN != 0;
        pad.mahjong[0] = ((bits / TILE) & 127) as u8;
        pad.mahjong[1] = ((bits / TILE) >> 7) as u8;
        if self.set == "ppsatan" && pad.p1.buttons[0] {
            // MAME 0.289 can't override X without masking the contact bit.
            // Use the native rest position in both runs and exercise Y.
            pad.touch[0] = Some([32, ((n % 6) * 27 + 11) as u16]);
        }
        pad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualification_pad_uses_checkpoint_relative_pulses() {
        let p = Plan {
            qualification_pad: true,
            split: 3201,
            ..Plan::default()
        };
        assert_eq!(p.switches(1610, false) & RIGHT, RIGHT);
        assert_eq!(p.switches(3201, false), RIGHT | A | B);
        assert_eq!(p.switches(3201, true), 0);
        assert_eq!(p.switches(3296, false) & RIGHT, 0);
        assert!(p.for_set("janshin", false).is_err());
    }

    #[test]
    fn poka_exercises_six_rows_without_overriding_the_shared_x_port() {
        let p = Plan::default().for_set("ppsatan", false).unwrap();
        let mut y = Vec::new();
        for n in 1..=p.frames {
            if let Some([x, row]) = p.input(n, false).touch[0] {
                assert_eq!(x, 32);
                y.push(row);
            }
        }
        assert_eq!(y.len(), 721);
        y.sort_unstable();
        y.dedup();
        assert_eq!(y, [11, 38, 65, 92, 119, 146]);
    }

    #[test]
    fn cabinet_plans_never_operate_service_or_payout_switches() {
        for name in [
            "tekkencw", "tekkenbs", "tjumpman", "pacslot", "paceight", "paccarn", "jumbogod",
            "ppsatan", "cellage", "korokoro", "crusherm", "mmmbanc",
        ] {
            let p = Plan::default().for_set(name, name == "mmmbanc").unwrap();
            for n in 1..=p.frames {
                let input = p.input(n, false);
                assert!(!input.service && !input.test && !input.p1.buttons[5]);
                if name == "mmmbanc" {
                    assert_eq!(p.switches(n, false) & !COIN, 0);
                }
                if n >= p.split {
                    assert_eq!(p.switches(n, true), 0);
                } else {
                    assert_eq!(p.switches(n, true), p.switches(n, false));
                }
                if let Some([x, y]) = input.touch[0] {
                    assert!(x < 320 && y < 224);
                }
            }
        }
    }

    #[test]
    fn mahjong_schedule_reaches_all_fourteen_tiles() {
        let p = Plan::default().for_set("bakatono", false).unwrap();
        let mut rows = [0; 3];
        for n in p.split..=p.frames {
            for (row, bits) in rows.iter_mut().zip(p.input(n, false).mahjong) {
                *row |= bits;
            }
        }
        assert_eq!(rows, [127, 127, 0]);
    }
}
