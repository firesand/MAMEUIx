use super::peripherals::Hopper;
use super::*;
use peripherals::{Nand, Panel, Rtc};

fn bus(program: &[u16]) -> Bus {
    let mut rom = vec![0; 0x400000];
    for (p, word) in rom.as_chunks_mut::<2>().0.iter_mut().zip(program) {
        *p = word.to_be_bytes();
    }
    Bus::new(rom, 65536, vec![], vec![])
}
fn machine() -> Cv1000Machine {
    Cv1000Machine {
        meta: &CV1000_MACHINES[0],
        cpu: Sh3::new(0),
        bus: bus(&[0x001b]), // SLEEP
        rgba: vec![0; 320 * 240 * 4],
        pcm: vec![],
        timeline: 0,
        phase: 0,
        test_dip: false,
    }
}
#[test]
fn unique_rom_definitions() {
    assert_eq!(CV1000_MACHINES.len(), 29);
    for meta in CV1000_MACHINES {
        assert_eq!(
            CV1000_MACHINES
                .iter()
                .filter(|m| m.short_name == meta.short_name)
                .count(),
            1
        );
        if let Some(parent) = meta.clone_of {
            assert!(find_cv1000_machine(parent).is_some());
        }
        assert_eq!(meta.roms.len(), 4);
        assert_eq!(meta.roms[1].size, 2112 * 65536);
        assert_eq!(meta.roms[2].offset, 0);
        assert_eq!(meta.roms[3].offset, 0x400000);
        assert!(
            meta.roms
                .iter()
                .all(|r| r.crc32 != 0 && r.sha1.unwrap().len() == 40)
        );
    }
}

#[test]
fn sh3_branches_commit_the_delay_slot_before_the_target() {
    // MOV #-2,R1 / BSR subroutine / ADD #1,R1 / SLEEP / RTS / ADD #4,R1
    let mut b = bus(&[0xe1fe, 0xb001, 0x7101, 0x001b, 0x000b, 0x7104]);
    let mut c = Sh3::new(0);
    c.run(&mut b, 3);
    assert_eq!(c.r[1], u32::MAX - 1);
    assert_eq!(c.delay, Some(0xa0000008));
    c.run(&mut b, 12);
    assert!(c.sleep);
    assert_eq!(c.r[1], 3);
    assert_eq!(c.pr, 0xa0000006);
}
#[test]
fn sh3_carry_borrow_and_signed_overflow() {
    // ADDC R2,R1 / SUBC R2,R1 / ADDV R2,R3 / SUBV R2,R3
    let mut b = bus(&[0x312e, 0x312a, 0x332f, 0x332b]);
    let mut c = Sh3::new(0);
    c.r[1] = u32::MAX;
    c.r[2] = 1;
    c.r[3] = i32::MAX as u32;
    c.run(&mut b, 1);
    assert_eq!((c.r[1], c.sr & 1), (0, 1));
    c.run(&mut b, 2);
    assert_eq!((c.r[1], c.sr & 1), (u32::MAX - 1, 1));
    c.run(&mut b, 3);
    assert_eq!((c.r[3], c.sr & 1), (1 << 31, 1));
    c.run(&mut b, 4);
    assert_eq!((c.r[3], c.sr & 1), (0x7fffffff, 1));
}
#[test]
fn sh3_irq_changes_register_banks_and_rte_restores_them() {
    let mut b = bus(&[0x001b]);
    // MOV #42,R0 / RTE / MOV #9,R1
    b.rom[0x600..0x606].copy_from_slice(&[0xe0, 42, 0x00, 0x2b, 0xe1, 9]);
    let mut c = Sh3::new(0);
    c.sr = 1 << 30;
    c.r[0] = 99;
    c.r[1] = 13;
    b.w16(0x04000016, 0x0800);
    b.vsync();
    c.run(&mut b, 20);
    assert_eq!(b.r32(0x04000000), 0x640);
    assert_eq!(c.interrupts, 1);
    assert!(!b.irq2);
    assert_eq!(c.bank[0], 42);
    assert_eq!(c.r[0], 99);
    assert_eq!(c.r[1], 9);
    assert_eq!(c.spc, 0xa0000000);
    assert!(c.sleep);
}
#[test]
fn tmu_interrupt_latches_until_software_clears_underflow() {
    let mut b = bus(&[]);
    b.w16(0xfffffee2, 0xa000);
    b.w32(0xfffffe94, 1);
    b.w32(0xfffffe98, 3);
    b.w16(0xfffffe9c, 0x20);
    b.w8(0xfffffe92, 1);
    b.cycles = 63;
    assert!(!b.interrupt(0));
    assert_eq!(b.r32(0xfffffe98), 0);
    b.cycles = 64;
    assert!(!b.interrupt(10));
    assert!(b.interrupt(9));
    assert_eq!(b.r32(0x04000000), 0x400);
    assert_eq!(b.r32(0xfffffe98), 1);
    b.w16(0xfffffe9c, 0x20);
    assert!(!b.interrupt(0));
    b.cycles = 96;
    assert!(b.interrupt(0));
}
#[test]
fn dmac_uses_big_endian_ram_aliases_and_completes() {
    let mut b = bus(&[]);
    b.w32(0x8c000000, 0x12345678);
    b.w32(0xac000004, 0x87654321);
    b.w32(0x04000020, 0x0c000000);
    b.w32(0x04000024, 0x0c000100);
    b.w32(0x04000028, 2);
    b.w32(0x0400002c, 0x5411);
    assert_eq!(b.r32(0x0c000100), 0);
    b.w16(0x04000060, 1);
    assert_eq!(b.r8(0xac000100), 0x12);
    assert_eq!(b.r16(0x8c000102), 0x5678);
    assert_eq!(b.r32(0x0c000104), 0x87654321);
    assert_eq!(b.r32(0x04000028), 0);
    assert_eq!(b.r32(0x0400002c) & 2, 2);
}
#[test]
fn nand_extra_bytes_and_random_output() {
    let mut flash = vec![0; 4224];
    flash[2112 + 2048] = 0x68;
    flash[2112 + 2111] = 0xa7;
    let mut n = Nand::default();
    n.command(0, 0);
    for b in [0, 8, 1, 0] {
        n.address(b);
    }
    n.command(0x30, 50);
    assert_eq!(n.ready, 2610);
    assert_eq!(n.read(&flash, 2610), 0x68);
    n.command(5, 2620);
    n.address(63);
    n.address(8);
    n.command(0xe0, 2620);
    assert_eq!(n.read(&flash, 2620), 0xa7);
    assert_eq!(n.read(&flash, 2620), 0xff);
}
#[test]
fn rtc_eeprom_and_leap_day_are_clocked() {
    fn shift(r: &mut Rtc, value: u32, count: u32) {
        for i in (0..count).rev() {
            let pins = ((value >> i) as u8 & 1) | 4;
            r.serial(pins);
            r.serial(pins | 2);
        }
    }
    let mut rtc = Rtc {
        time: [0x59, 0x59, 0x23, 1, 0x28, 2, 0x24, 0x20],
        ..Rtc::default()
    };
    rtc.tick(CLOCK);
    assert_eq!(rtc.time, [0, 0, 0, 2, 0x29, 2, 0x24, 0x20]);
    shift(&mut rtc, 0x2052a55a, 32);
    rtc.serial(0);
    shift(&mut rtc, 0xa052, 16);
    let mut read = 0;
    for _ in 0..16 {
        read = (read << 1) | (rtc.output >> 15);
        shift(&mut rtc, 0, 1);
    }
    assert_eq!(read, 0xa55a);
}
#[test]
fn scif_command_timing_and_touch_packet() {
    let mut p = Panel::default();
    p.command(0x55, 0);
    assert_eq!(p.available(200_000), 0);
    assert_eq!(p.read(230_000), 6);
    p.command(5, 240_000);
    p.command(0x45, 480_000);
    assert_eq!(p.read(850_000), 6);
    p.command(0x21, 900_000);
    p.sample(Some([319, 239]), 1_100_000);
    let bytes: [u8; 5] = std::array::from_fn(|_| p.read(2_000_000));
    assert_eq!(bytes, [0x11, 3, 0x9b, 3, 0x97]);
    p.sample(None, 2_000_000);
    assert_eq!(p.available(3_000_000), 8);
}
#[test]
fn snapshots_retain_pending_audio_and_reject_bad_data_atomically() {
    let mut m = machine();
    m.bus.rtc.settings[11] = 0x1234;
    m.bus.panel.command(0x15, 0);
    m.run_frame(&ArcadeInput::default());
    let saved = m.save_state().unwrap();
    m.run_frame(&ArcadeInput::default());
    let future = m.save_state().unwrap();
    assert!(m.load_state(&saved[..saved.len() - 1]).is_err());
    assert_eq!(m.timeline, 2 * FRAME);
    assert!(m.save_state().unwrap() == future);
    m.reset();
    assert_eq!(m.bus.rtc.settings[11], 0x1234);
    m.load_state(&saved).unwrap();
    m.run_frame(&ArcadeInput::default());
    assert!(m.save_state().unwrap() == future);
    assert_eq!(m.pcm.len(), (FRAME * 2 * SAMPLE_RATE / CLOCK * 2) as usize);
}

#[test]
fn passive_loop_execution_agrees_with_single_steps() {
    // MOV.B @R1,R0 / TST R0,R0 / BT -4 / SLEEP
    for end in [3, 4, 5, 16, 90, 91, 128, 999, 1000] {
        let program = [0x6010, 0x2008, 0x89fc, 0x001b];
        let mut fast = bus(&program);
        let mut slow = bus(&program);
        let mut a = Sh3::new(0);
        a.r[1] = 0x0c000000;
        let mut b = a.clone();
        a.run(&mut fast, end);
        while slow.cycles < end {
            let one = slow.cycles + 1;
            b.run(&mut slow, one);
        }
        assert!(a == b);
        assert_eq!(fast.cycles, slow.cycles);
        fast.w8(0x0c000000, 1);
        a.run(&mut fast, end + 50);
        assert!(a.sleep);
    }
}
#[test]
fn polling_mmio_performs_every_read() {
    // The same guest loop must never elide reads from an emulated device.
    let mut b = bus(&[0x6010, 0x2008, 0x8bfc, 0x001b]);
    let mut c = Sh3::new(0);
    c.r[1] = 0x04000124;
    c.run(&mut b, 500);
    assert_eq!(b.polls, 100);
}
#[test]
fn polling_stops_at_the_exact_timer_deadline() {
    let mut b = bus(&[0x6010, 0x2008, 0x89fc]);
    b.rom[0x600..0x602].copy_from_slice(&0x001bu16.to_be_bytes());
    let mut c = Sh3::new(0);
    c.sr = 1 << 30;
    c.r[1] = 0x0c000000;
    b.w16(0xfffffee2, 0xa000);
    b.w32(0xfffffe94, 15);
    b.w32(0xfffffe98, 15);
    b.w16(0xfffffe9c, 0x20);
    b.w8(0xfffffe92, 1);
    c.run(&mut b, 100);
    c.run(&mut b, 500);
    assert_eq!(c.interrupts, 1);
    assert_eq!(c.spc, 0xa0000002);
    assert!(c.sleep);
}

#[test]
fn divided_integer_sequence_returns_the_quotient() {
    // DIV0U / DIV1 R2,R1 (16 times) / ROTCL R1. The divisor starts
    // in the high half of R2. Only the low half holds a quotient.
    let mut program = vec![0x0019];
    program.extend([0x3124; 16]);
    program.extend([0x4124, 0x001b]);
    let mut b = bus(&program);
    for (dividend, divisor) in [(0, 1), (1000, 3), (65535, 1), (123456, 321), (42000, 220)] {
        let mut c = Sh3::new(0);
        c.r[1] = dividend;
        c.r[2] = divisor << 16;
        let until = b.cycles + 20;
        c.run(&mut b, until);
        assert_eq!(c.r[1] & 0xffff, dividend / divisor);
        assert!(c.sleep);
    }
}

#[test]
fn active_low_inputs_separate_players_and_dips() {
    let mut b = bus(&[]);
    let mut input = ArcadeInput::default();
    input.p1.buttons[0] = true;
    input.p2.buttons[3] = true;
    input.p2.right = true;
    input.p1.start = true;
    input.p2.coin = true;
    input.test = true;
    input.dip_switches[0] = 0x42;
    b.sample_input(&input, true);
    assert_eq!(b.r8(0xa4000124), !0x18);
    assert_eq!(b.r8(0xa4000126), !0x10);
    assert_eq!(b.r8(0xa4000134), !0x88);
    assert_eq!(b.r8(0xa400012a), !2);
    assert_eq!(b.r32(0xb8000050), 3);
    b.sample_input(&input, false);
    assert_eq!(b.r8(0xb8000053), 2);
}

#[test]
fn dmac_interrupt_uses_ipre_not_the_external_irq_register() {
    let mut b = bus(&[]);
    b.w32(0x0400002c, 0x5415);
    b.w32(0x04000020, 0x0c000000);
    b.w32(0x04000024, 0x0c000080);
    b.w32(0x04000028, 1);
    b.w16(0x04000060, 1);
    b.w16(0x04000018, 0xc000);
    assert!(!b.interrupt(0));
    b.w16(0x0400001a, 0x6000);
    assert!(!b.interrupt(6));
    assert!(b.interrupt(5));
    assert_eq!(b.r32(0x04000000), 0x800);
}

#[test]
fn sh3_trap_preserves_saved_pc_and_records_the_software_vector() {
    let mut b = bus(&[0xc32d]); // TRAPA #45
    b.rom[0x100..0x102].copy_from_slice(&0x001bu16.to_be_bytes());
    let mut c = Sh3::new(0);
    c.sr = 0x40000001;
    c.run(&mut b, 20);
    assert_eq!(b.r32(0xffffffd0), 45 << 2);
    assert_eq!(b.r32(0xffffffd4), 0x160);
    assert_eq!(c.spc, 0xa0000002);
    assert_eq!(c.ssr, 0x40000001);
    assert!(c.sleep);
}

#[test]
fn the_hopper_follows_its_motor_and_lets_the_last_medal_fall() {
    let mut h = Hopper::default();
    assert!((0..50).all(|_| !h.turn()));
    h.motor = true;
    let line: Vec<bool> = (0..80).map(|_| h.turn()).collect();
    let edges = line.windows(2).filter(|w| !w[0] && w[1]).count();
    assert_eq!((h.medals, edges), (10, 10));
    // Stop as soon as the next medal is in the barrier, as the game does.
    while !h.turn() {}
    h.motor = false;
    assert_eq!((0..50).filter(|_| h.turn()).count(), 2);
    assert_eq!(h.medals, 11);
}

#[test]
fn the_output_latch_drives_the_hopper_and_survives_a_snapshot() {
    let mut m = machine();
    for (value, motor) in [(2, false), (7, true), (4, false), (5, true)] {
        m.bus.w32(0x18000028, value);
        assert_eq!((m.bus.outputs, m.bus.hopper.motor), (value as u8, motor));
    }
    m.meta = find_cv1000_machine("mmmbanc").unwrap();
    for _ in 0..13 {
        m.bus.hopper.turn();
    }
    let saved = m.snapshot();
    let (turn, medals) = (m.bus.hopper.turn, m.bus.hopper.medals);
    m.bus.reset();
    assert!(!m.bus.hopper.motor);
    m.restore(&saved).unwrap();
    assert!(m.bus.hopper.motor);
    assert_eq!((m.bus.hopper.turn, m.bus.hopper.medals), (turn, medals));
    // States from before the hopper end six bytes earlier and still load.
    m.restore(&saved[..saved.len() - 6]).unwrap();
    assert!(!m.bus.hopper.motor);
    let mut bad = saved.clone();
    let at = bad.len() - 5;
    bad[at] = 200;
    assert!(m.restore(&bad).is_err());
}
