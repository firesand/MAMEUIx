//! The fixture consists entirely of hand-written CPU instructions, a PCM
//! test ramp and empty graphics. It does not load any external files.
use super::*;
use rmame_core::PlatformKind;

static FIXTURE: MachineMetadata = MachineMetadata {
    short_name: "test_cps2",
    description: "CPS-2 board test fixture",
    year: "",
    manufacturer: "",
    platform: PlatformKind::Cps2,
    clone_of: None,
    rom_of: None,
    screen_width: 384,
    screen_height: 224,
    refresh_hz: PIXEL_HZ as f64 / FRAME_TICKS as f64,
    is_bios: false,
    is_synthetic_demo: true,
    roms: &[],
};

fn fixture() -> CpsMachine {
    // Standalone 68000 main loop. Each IPL handler increments a separate
    // counter in work RAM before returning to the interrupted instruction.
    let mut main = vec![0; 0x400];
    main[0..4].copy_from_slice(&0xff8000u32.to_be_bytes());
    main[4..8].copy_from_slice(&0x100u32.to_be_bytes());
    for level in [2, 4, 6] {
        let vector = (24 + level) * 4;
        let address = 0x200 + level * 16;
        main[vector..vector + 4].copy_from_slice(&(address as u32).to_be_bytes());
        main[address..address + 8].copy_from_slice(&[
            0x52,
            0x79,
            0x00,
            0xff,
            0x00,
            level as u8, // ADDQ.W #1,$ff0000+level
            0x4e,
            0x73, // RTE
        ]);
    }
    main[0x100..0x10e].copy_from_slice(&[
        0x33, 0xfc, 0x00, 0xa5, 0x00, 0x61, 0x80, 0x40, // MOVE.W #$a5,$618040
        0x46, 0xfc, 0x20, 0x00, // MOVE #$2000,SR
        0x60, 0xfe, // BRA.S *
    ]);
    // Z80 receives one held interrupt every 32000 T-states. Use the second
    // 4 KiB window for stack and scratch space and the first as a mailbox.
    let mut sound = vec![0; 0x1_0000];
    sound[..14].copy_from_slice(&[
        0x31, 0xff, 0xff, // LD SP,$ffff
        0x21, 0x20, 0xf0, // LD HL,$f020
        0x36, 0, // LD (HL),0
        0xed, 0x56, // IM 1
        0xfb, 0x76, // EI / HALT
        0x18, 0xfd, // JR back to HALT
    ]);
    sound[0x38..0x3c].copy_from_slice(&[0x34, 0xfb, 0xed, 0x4d]); // INC (HL) / EI / RETI
    sound[0x8000] = 0xa3;
    sound[0xc000] = 0xb7;
    let sample = (0..=255).collect();
    CpsMachine::new(
        &FIXTURE,
        CpsBoardConfig::cps_b_21(GfxMapperKind::Linear, 16_000_000, true),
        main.clone(),
        main,
        Vec::new(),
        sound,
        sample,
    )
}

#[test]
fn object_windows_mirror_and_latch_only_on_vblank() {
    let mut m = fixture();
    m.bus.write_u16(0x700000, 0x1111);
    m.bus.write_u16(0x708000, 0x2222);
    m.bus.write_u8(0x70e001, 0x33);
    assert_eq!(m.bus.read_u16(0x70a000), 0x2233);
    m.bus.write_u8(0x8040e0, 1); // unconnected upper lane
    assert_eq!(m.bus.cps2_obj_bank, 0);
    m.bus.write_u8(0x8040e1, 1);
    assert_eq!(m.bus.read_u16(0x708000), 0x1111);
    assert_eq!(&m.bus.cps2_displayed_obj[..2], &[0, 0]);
    m.run_frame(&ArcadeInput::default());
    assert_eq!(&m.bus.cps2_displayed_obj[..2], &[0x22, 0x33]);
    m.bus.write_u16(0x8040e0, 0);
    m.bus.write_u16(0x708000, 0xabcd);
    assert_eq!(&m.bus.cps2_displayed_obj[..2], &[0x22, 0x33]);
    m.run_frame(&ArcadeInput::default());
    assert_eq!(&m.bus.cps2_displayed_obj[..2], &[0x11, 0x11]);
}

#[test]
fn mapped_registers_inputs_and_qsound_mailbox() {
    let mut m = fixture();
    let b = &mut m.bus;
    b.write_u16(0x804100, 0x9020);
    b.write_u8(0x800101, 0x40);
    b.write_u16(0x804140, 0x88aa);
    b.write_u16(0x400000, 0x1357);
    b.write_u8(0x400001, 0x7f);
    assert_eq!(b.cps_a_regs[0], 0x9040);
    assert_eq!(b.read_u16(0x800140), 0x88aa);
    assert_eq!(b.read_u16(0x400000), 0x137f);
    b.input.p1.coin = true;
    b.input.p2.start = true;
    b.input.p1.right = true;
    b.input.p2.buttons[0] = true;
    b.input.service = true;
    assert_eq!(b.read_u16(0x804020), !0x1204);
    assert_eq!(b.read_u16(0x804000), !0x1001);

    b.write_u16(0x618124, 0xabcd);
    b.write_u8(0x618124, 0x55);
    b.write_mem(0xf092, 0x33);
    assert_eq!(b.read_mem(0xc092), 0xcd);
    assert_eq!(b.read_mem(0xf092), 0x33);
    b.write_mem(0xc092, 0x7e);
    assert_eq!(b.read_u16(0x618124), 0xff7e);
    assert_eq!(b.read_mem(0xd007), 0x80);
    assert_eq!(b.read_mem(0x8000), 0xa3);
    b.write_mem(0xd003, 1);
    assert_eq!(b.read_mem(0x8000), 0xb7);
}

#[test]
fn raster_vblank_and_qsound_interrupts_follow_board_clocks() {
    let mut m = fixture();
    m.bus.write_u16(0x804150, 40);
    m.bus.write_u16(0x804152, 130);
    m.run_frame(&ArcadeInput::default());
    assert_eq!(m.bus.read_u16(0xff0002), 1);
    assert_eq!(m.bus.read_u16(0xff0004), 2);
    assert_eq!(m.bus.read_u16(0xff0006), 0);
    assert_eq!(m.bus.read_mem(0xc020), 0xa5);
    assert_eq!(m.bus.read_mem(0xf020), 4);
    assert_eq!(
        m.m68k.total_cycles - u64::from(m.main_debt),
        2 * FRAME_TICKS
    );
    assert_eq!(m.z80.total_cycles - u64::from(m.sound_debt), FRAME_TICKS);
    m.bus.write_u16(0x804152, 240);
    m.run_frame(&ArcadeInput::default());
    assert_eq!(m.bus.read_u16(0xff0002), 1);
    assert_eq!(m.bus.read_u16(0xff0004), 3);
    assert_eq!(m.bus.read_u16(0xff0006), 1);
    assert_eq!(m.bus.read_mem(0xf020), 8);
    assert_eq!(m.bus.current_ipl(), Some(0));
}

#[test]
fn qsound_state_replays_voice_irq_and_both_object_banks() {
    let mut m = fixture();
    let cold = m.save_state().unwrap();
    m.bus.write_u16(0x708000, 0x0077);
    m.bus.write_u16(0x8040e0, 1);
    m.bus.write_u16(0x708000, 0x0088);
    m.bus.write_u16(0x804150, 37);
    m.bus.write_mem(0xd003, 1);
    for (cmd, word) in [
        (2, 0x1023u16),
        (4, 192),
        (5, 224),
        (6, 0x400),
        (0x80, 0x110),
        (1, 4),
    ] {
        let [hi, lo] = word.to_be_bytes();
        m.bus.write_mem(0xd000, hi);
        m.bus.write_mem(0xd001, lo);
        m.bus.write_mem(0xd002, cmd);
    }
    m.run_frame(&ArcadeInput::default());
    m.bus.write_u16(0x700000, 0x0099); // differs from display latch
    let mid = m.save_state().unwrap();
    let run = |m: &mut CpsMachine| {
        for _ in 0..8 {
            m.run_frame(&ArcadeInput::default());
        }
        let mut samples = Vec::new();
        m.take_audio_samples(&mut samples);
        (samples, m.save_state().unwrap())
    };
    let expected = run(&mut m);
    assert!(
        expected
            .0
            .as_chunks::<2>()
            .0
            .iter()
            .any(|&[l, r]| l != 0 && r == 0)
    );
    assert_eq!(expected.0.len() / 2, 9 * 100_608 / 125);
    m.reset();
    assert!(m.save_state().unwrap() == cold);
    m.load_state(&mid).unwrap();
    assert!(m.save_state().unwrap() == mid);
    assert_eq!(m.bus.cps2_obj_bank, 1);
    assert_eq!(m.bus.cps2_displayed_obj[1], 0x77);
    assert_eq!(m.bus.read_mem(0x8000), 0xb7);
    assert!(run(&mut m) == expected);
    assert!(m.load_state(&mid[..mid.len() - 1]).is_err());
    assert!(m.save_state().unwrap() == expected.1);
}

fn send_serial(m: &mut CpsMachine, value: u16, count: u8) {
    for bit in (0..count).rev() {
        let pins = 0x4000 | (((value >> bit) & 1) << 12);
        m.bus.write_u16(0x804040, pins | 8);
        m.bus.write_u8(0x804040, (pins >> 8) as u8 | 0x20);
    }
}

fn serial_data(m: &mut CpsMachine) -> u16 {
    let mut word = 0;
    for _ in 0..16 {
        send_serial(m, 0, 1);
        word = (word << 1) | (m.bus.read_u16(0x804020) & 1);
    }
    m.bus.write_u8(0x804040, 0);
    word
}

#[test]
fn serial_eeprom_pin_wiring_reset_and_mid_command_snapshot() {
    let mut m = fixture();
    assert_eq!(m.bus.read_u8(0x804021) & 1, 1);
    send_serial(&mut m, 0x18d, 9); // READ address 13
    assert_eq!(m.bus.read_u8(0x804021) & 1, 0); // dummy bit
    m.bus.write_u8(0x804041, 8); // lower byte must not drive serial pins
    assert_eq!(m.bus.read_u8(0x804021) & 1, 0);
    assert_eq!(serial_data(&mut m), 0xffff);
    send_serial(&mut m, 0x130, 9); // EWEN
    m.bus.write_u8(0x804040, 0);
    send_serial(&mut m, 0x14d, 9); // WRITE address 13
    send_serial(&mut m, 0x37, 8);
    let partial = m.save_state().unwrap();
    send_serial(&mut m, 0x26, 8);
    m.reset();
    send_serial(&mut m, 0x18d, 9);
    assert_eq!(serial_data(&mut m), 0x3726);
    m.load_state(&partial).unwrap();
    send_serial(&mut m, 0x8f, 8);
    m.reset();
    send_serial(&mut m, 0x18d, 9);
    let pending = m.save_state().unwrap();
    assert_eq!(serial_data(&mut m), 0x378f);
    m.load_state(&pending).unwrap();
    assert_eq!(serial_data(&mut m), 0x378f);
    send_serial(&mut m, 0x1cd, 9); // ERASE blocked after reset
    m.bus.write_u8(0x804040, 0);
    send_serial(&mut m, 0x18d, 9);
    assert_eq!(serial_data(&mut m), 0x378f);
}
