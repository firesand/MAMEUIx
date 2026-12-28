//! When an instruction settles whether an interrupt follows it.
//!
//! The processor fetches one word ahead. As the last fetch of an instruction
//! begins, it also decides if the next one runs or an interrupt is taken. A
//! request that comes later waits for one more instruction. These are the
//! figures of MAME 0.289, whose 68000 runs the original microcode but looks
//! at its interrupt lines only between bus cycles: a request that comes while
//! an instruction calculates counts as one after it.

/// `TRAP #0`. An interrupt ends in the same way.
pub(super) const TRAP: u16 = 0x4e40;

/// Clocks from the last moment a request is seen to the end of `op`, which
/// took `clocks` in all.
pub(super) fn after_decision(op: u16, clocks: u32) -> u32 {
    let mode = op >> 3 & 7;
    let register = op & 7;
    let immediate = op & 63 == 0x3c;
    let in_register = mode < 2;
    // Instructions which end in a calculation, after their last bus cycle.
    match (op >> 12, op >> 6 & 7) {
        // A bit of a data register, numbered by a register or a constant.
        (0, 4..=7) if mode == 0 => clocks - 4,
        (0, 0..=3) if op >> 8 == 8 && mode == 0 => clocks - 8,
        (0, 4) if immediate => 2,
        // A constant and a long data register. A comparison takes 14 clocks.
        (0, 2) if mode == 0 => clocks - 12,
        // NEGX, CLR, NEG and NOT of a long register, MOVE from SR and NBCD.
        (4, 2) if mode == 0 && op & 0x900 == 0 && op < 0x4800 => 2,
        (4, 3) if op & 0xfff8 == 0x40c0 => 2,
        (4, 0) if op & 0xfff8 == 0x4800 => 2,
        // LEA with an index, TRAP and other exceptions, and CHK.
        (4, 7) if mode == 6 || op & 63 == 0x3b => 6,
        (4, 1) if op & 0xfff0 == TRAP => 6,
        (4, 6) => {
            if clocks == operand(mode, register) + 10 {
                10
            } else {
                6
            }
        }
        // ADDQ and SUBQ, then Scc when true.
        (5, 1 | 5) if mode == 1 => 4,
        (5, 2 | 6) if in_register => 4,
        (5, 3 | 7) if mode == 0 && clocks == 6 => 2,
        // A short branch not taken fetches nothing before the decision.
        (6, _) if op & 0xff != 0 && clocks == 8 => 8,
        // Divide after the operand, and multiply after a fetch as well.
        (8, 3 | 7) => clocks - operand(mode, register),
        (0xc, 3 | 7) => clocks - operand(mode, register) - 4,
        // Decimal arithmetic and EXG.
        (8 | 0xc, 4) if mode == 0 => 2,
        (0xc, 5) if in_register => 2,
        (0xc, 6) if mode == 1 => 2,
        // Compare longs, and anything with an address register.
        (0xb, 2 | 3 | 7) => 2,
        (0xb, 6) if mode == 0 => 4,
        // Arithmetic on a long operand from memory.
        (8 | 9 | 0xc | 0xd, 2) if !in_register && !immediate => 2,
        (9 | 0xd, 7) if !in_register && !immediate => 2,
        // Shift a register.
        (0xe, _) if op >> 6 & 3 != 3 => clocks - 4,
        _ => 4,
    }
}

/// Clocks to fetch a word operand.
fn operand(mode: u16, register: u16) -> u32 {
    match (mode, register) {
        (0 | 1, _) => 0,
        (2 | 3, _) | (7, 4) => 4,
        (4, _) => 6,
        (5, _) | (7, 0 | 2) => 8,
        (6, _) | (7, 3) => 10,
        _ => 12,
    }
}
