use crate::{Bus68k, FLAG_C, FLAG_N, FLAG_V, FLAG_X, FLAG_Z, M68k};

struct FlatBus {
    mem: Vec<u8>,
    line: Option<u8>,
    ack: Vec<u8>,
}

impl FlatBus {
    fn new() -> Self {
        Self {
            mem: vec![0; 0x10000],
            line: None,
            ack: Vec::new(),
        }
    }

    fn write_words(&mut self, mut addr: usize, words: &[u16]) {
        for &w in words {
            self.mem[addr] = (w >> 8) as u8;
            self.mem[addr + 1] = w as u8;
            addr += 2;
        }
    }
}

impl Bus68k for FlatBus {
    fn current_ipl(&self) -> Option<u8> {
        self.line
    }

    fn acknowledge_interrupt(&mut self, level: u8) {
        self.ack.push(level);
        if self.line == Some(level) {
            self.line = Some(0);
        }
    }

    fn read_u8(&mut self, addr: u32) -> u8 {
        self.mem[(addr as usize) & 0xFFFF]
    }

    fn read_u16(&mut self, addr: u32) -> u16 {
        let a = (addr as usize) & 0xFFFF;
        u16::from_be_bytes([self.mem[a], self.mem[(a + 1) & 0xFFFF]])
    }

    fn write_u8(&mut self, addr: u32, val: u8) {
        self.mem[(addr as usize) & 0xFFFF] = val;
    }

    fn write_u16(&mut self, addr: u32, val: u16) {
        let a = (addr as usize) & 0xFFFF;
        let [hi, lo] = val.to_be_bytes();
        self.mem[a] = hi;
        self.mem[(a + 1) & 0xFFFF] = lo;
    }
}

fn boot_program(words: &[u16]) -> (M68k, FlatBus) {
    let mut bus = FlatBus::new();
    // SSP = 0x0000F000, PC = 0x00000400
    bus.write_words(0x0000, &[0x0000, 0xF000, 0x0000, 0x0400]);
    bus.write_words(0x0400, words);
    let mut cpu = M68k::new();
    cpu.reset(&mut bus);
    (cpu, bus)
}

#[test]
fn reset_loads_ssp_and_pc_in_supervisor_mode() {
    let (cpu, _) = boot_program(&[0x4E71]);
    assert_eq!(cpu.a[7], 0xF000);
    assert_eq!(cpu.pc, 0x0400);
    assert!(cpu.is_supervisor());
}

#[test]
fn dbra_loop_and_memory_fill() {
    // LEA $2000.W, A0     ; 41F8 2000
    // MOVEQ #4, D0        ; 7004
    // MOVEQ #$5A, D1      ; 725A
    // loop:
    // MOVE.B D1, (A0)+    ; 10C1
    // ADDQ.B #1, D1       ; 5201
    // DBRA D0, loop (-6)  ; 51C8 FFFA
    // NOP                 ; 4E71
    let (mut cpu, mut bus) = boot_program(&[
        0x41F8, 0x2000, 0x7004, 0x725A, 0x10C1, 0x5201, 0x51C8, 0xFFFA, 0x4E71,
    ]);
    while cpu.pc < 0x0410 {
        cpu.step(&mut bus);
    }
    assert_eq!(&bus.mem[0x2000..0x2005], &[0x5A, 0x5B, 0x5C, 0x5D, 0x5E]);
    assert_eq!(cpu.d[0] & 0xFFFF, 0xFFFF);
}

#[test]
fn a7_byte_postinc_and_predec_stay_word_aligned() {
    // MOVEQ #$77, D0     ; 7077
    // MOVE.B D0, -(A7)   ; 1F00
    // MOVE.B (A7)+, D1   ; 121F
    let (mut cpu, mut bus) = boot_program(&[0x7077, 0x1F00, 0x121F]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.a[7], 0xEFFE);
    assert_eq!(bus.mem[0xEFFE], 0x77);
    cpu.step(&mut bus);
    assert_eq!(cpu.a[7], 0xF000);
    assert_eq!(cpu.d[1] & 0xFF, 0x77);
}

#[test]
fn movem_predecrement_and_postincrement_roundtrip() {
    // MOVEM.L D0-D2/A0-A1, -(A7)  ; 48E7 E0C0 (predec mask: D0=15,D1=14,D2=13 -> 0xE000; A0=7,A1=6 -> 0x00C0)
    // CLR.L D0                    ; 4280
    // CLR.L D2                    ; 4282
    // SUBA.L A0, A0               ; 91C8
    // MOVEM.L (A7)+, D0-D2/A0-A1  ; 4CDF 0307 (postinc mask: D0..D2=0x0007, A0..A1=0x0300)
    let (mut cpu, mut bus) =
        boot_program(&[0x48E7, 0xE0C0, 0x4280, 0x4282, 0x91C8, 0x4CDF, 0x0307]);
    cpu.d[0] = 0x1122_3344;
    cpu.d[1] = 0x5566_7788;
    cpu.d[2] = 0x99AA_BBCC;
    cpu.a[0] = 0x0012_3456;
    cpu.a[1] = 0x00AB_CDEF;

    for _ in 0..5 {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.a[7], 0xF000);
    assert_eq!(cpu.d[0], 0x1122_3344);
    assert_eq!(cpu.d[1], 0x5566_7788);
    assert_eq!(cpu.d[2], 0x99AA_BBCC);
    assert_eq!(cpu.a[0], 0x0012_3456);
    assert_eq!(cpu.a[1], 0x00AB_CDEF);
}

#[test]
fn mulu_muls_divu_divs_and_bcd() {
    // MULU.W D1, D0  ; C0C1
    // DIVU.W D2, D0  ; 80C2
    // ABCD D4, D3    ; C704
    let (mut cpu, mut bus) = boot_program(&[0xC0C1, 0x80C2, 0xC704]);
    cpu.d[0] = 300;
    cpu.d[1] = 400;
    cpu.d[2] = 7;
    cpu.d[3] = 0x49;
    cpu.d[4] = 0x58;
    cpu.set_flag(FLAG_X, false);
    cpu.set_flag(FLAG_Z, true);

    cpu.step(&mut bus);
    assert_eq!(cpu.d[0], 120_000);

    cpu.step(&mut bus);
    let quot = cpu.d[0] & 0xFFFF;
    let rem = cpu.d[0] >> 16;
    assert_eq!(quot, 120_000 / 7);
    assert_eq!(rem, 120_000 % 7);

    cpu.step(&mut bus);
    assert_eq!(cpu.d[3] & 0xFF, 0x07); // 49 + 58 = 107 BCD -> 0x07 + Carry!
    assert!(cpu.flag(FLAG_C));
    assert!(cpu.flag(FLAG_X));
    assert!(!cpu.flag(FLAG_Z));
}

#[test]
fn supervisor_to_user_stack_banking_and_autovector_irq_rte() {
    let (mut cpu, mut bus) = boot_program(&[
        0x027C, 0xD8FF, // ANDI #$D8FF, SR (drop S=0, mask=0 -> enters User mode!)
        0x702A, // MOVEQ #42, D0
        0x4E71, // NOP
    ]);
    // Level 2 Autovector at 0x0068 -> 0x0800
    bus.write_words(0x0068, &[0x0000, 0x0800]);
    // ISR at 0x0800: ADDQ.L #1, D7 (5287); RTE (4E73)
    bus.write_words(0x0800, &[0x5287, 0x4E73]);

    cpu.usp = 0xD000;
    cpu.step(&mut bus); // ANDI to SR -> User mode!
    assert!(!cpu.is_supervisor());
    assert_eq!(cpu.a[7], 0xD000);
    assert_eq!(cpu.ssp, 0xF000);

    // Fire Level 2 VBlank interrupt!
    let cyc = cpu.trigger_autovector(&mut bus, 2);
    assert_eq!(cyc, 44);
    assert!(cpu.is_supervisor());
    assert_eq!(cpu.pc, 0x0800);
    assert_eq!(cpu.a[7], 0xEFFA); // SSP pushed 6 bytes

    cpu.step(&mut bus); // ADDQ.L #1, D7
    cpu.step(&mut bus); // RTE -> back to User mode!
    assert_eq!(cpu.d[7], 1);
    assert!(!cpu.is_supervisor());
    assert_eq!(cpu.a[7], 0xD000);

    cpu.step(&mut bus); // MOVEQ #42, D0
    assert_eq!(cpu.d[0], 42);
    assert!(!cpu.flag(FLAG_N) && !cpu.flag(FLAG_Z) && !cpu.flag(FLAG_V) && !cpu.flag(FLAG_C));
}

#[test]
fn masked_interrupt_stays_pending_until_cpu_acknowledges_it() {
    let (mut cpu, mut bus) = boot_program(&[0x46fc, 0x2000, 0x4e71]);
    bus.write_words(0x68, &[0, 0x800]);
    bus.write_words(0x800, &[0x4e73]);
    bus.line = Some(2);
    cpu.step(&mut bus);
    assert!(bus.ack.is_empty());
    assert_eq!(cpu.step(&mut bus), 44);
    assert_eq!(cpu.pc, 0x800);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, 0x406);
    assert_eq!(bus.ack, [2]);
}

#[test]
fn control_and_movem_timings_follow_68000_table_8_10() {
    for (ea, lea, jump, movem) in [
        (0x10, 4, 8, 0),
        (0x28, 8, 10, 4),
        (0x30, 12, 14, 6),
        (0x38, 8, 10, 4),
        (0x39, 12, 12, 8),
        (0x3a, 8, 10, 4),
        (0x3b, 12, 14, 6),
    ] {
        for (op, expected) in [
            (0x41c0, lea),
            (0x4840, lea + 8),
            (0x4ec0, jump),
            (0x4e80, jump + 8),
            (0x4cc0, 12 + movem + 16),
        ] {
            let (mut cpu, mut bus) = boot_program(&[op | ea, 3, 0, 0]);
            assert_eq!(cpu.step(&mut bus), expected, "op={:04x}", op | ea);
        }
    }
}

#[test]
fn odd_word_aborts_before_device_access_and_builds_address_error_frame() {
    for (op, access) in [(0x3010, 0x15), (0x2080, 0x05)] {
        let (mut cpu, mut bus) = boot_program(&[op]); // MOVE.W (A0),D0 or MOVE.L D0,(A0)
        bus.write_u32(12, 0x800);
        cpu.a[0] = 0x2001;
        cpu.d[0] = 0x11223344;
        bus.write_u32(0x2000, 0xaabbccdd);
        assert_eq!(cpu.step(&mut bus), 50);
        assert_eq!(cpu.pc, 0x800);
        assert_eq!(cpu.d[0], 0x11223344);
        assert_eq!(bus.read_u32(0x2000), 0xaabbccdd);
        let sp = cpu.a[7];
        assert_eq!(sp, 0xf000 - 14);
        assert_eq!(bus.read_u16(sp) & 31, access);
        assert_eq!(bus.read_u32(sp + 2), 0x2001);
        assert_eq!(bus.read_u16(sp + 6), op);
        assert_eq!(bus.read_u16(sp + 8), 0x2700);
        assert_eq!(bus.read_u32(sp + 10), 0x402);
    }
}

#[test]
fn odd_byte_is_legal_and_an_odd_pc_uses_program_function_code() {
    let (mut cpu, mut bus) = boot_program(&[0x1010]);
    bus.write_u32(12, 0x800);
    cpu.a[0] = 0x2001;
    bus.write_u8(0x2001, 0x55);
    cpu.step(&mut bus);
    assert_eq!(cpu.d[0], 0x55);
    cpu.pc = 0x403;
    assert_eq!(cpu.step(&mut bus), 50);
    assert_eq!(cpu.pc, 0x800);
    assert_eq!(bus.read_u16(cpu.a[7]) & 31, 0x16);
}

#[test]
fn double_address_error_requires_reset() {
    let (mut cpu, mut bus) = boot_program(&[0x3010]);
    cpu.a[0] = 1;
    cpu.a[7] = 1;
    cpu.step(&mut bus);
    assert!(cpu.halted);
    cpu.set_ipl(7);
    assert_eq!(cpu.step(&mut bus), 4);
    cpu.reset(&mut bus);
    assert!(!cpu.halted);
}

// Opcode and clock count measured on the 68000 in MAME 0.289, one sample per
// operand kind of every instruction whose timing does not depend on data. All
// extension words are 0x7010, which is valid for each addressing mode.
const FIXED_CLOCKS: &str = "
    0000:8 0018:16 0030:22 0039:24 0040:8 0058:16 0070:22 0079:24 0080:16 0098:28 00b0:34
    00b9:36 0100:6 0820:14 0139:16 013c:10 0108:16 0188:16 0148:24 01c8:24 0150:12 0860:18
    0170:18 0879:24 0190:12 08a0:18 01b0:18 08b9:24 01d0:12 08e0:18 01f0:18 08f9:24 0200:8
    0218:16 0230:22 0239:24 0240:8 0258:16 0270:22 0279:24 0280:16 0298:28 02b0:34 02b9:36
    0400:8 0418:16 0430:22 0439:24 0440:8 0458:16 0470:22 0479:24 0480:16 0498:28 04b0:34
    04b9:36 0600:8 0618:16 0630:22 0639:24 0640:8 0658:16 0670:22 0679:24 0680:16 0698:28
    06b0:34 06b9:36 0a00:8 0a18:16 0a30:22 0a39:24 0a40:8 0a58:16 0a70:22 0a79:24 0a80:16
    0a98:28 0ab0:34 0ab9:36 0c00:8 0c18:12 0c30:18 0c39:20 0c40:8 0c58:12 0c70:18 0c79:20
    0c80:14 0c98:20 0cb0:26 0cb9:28 1000:4 10e0:14 11b8:22 13fb:26 2000:4 20d8:20 21b0:32
    23fa:32 2040:4 3000:4 30d8:12 31b0:24 33fa:24 3040:4 4000:4 4018:12 4030:18 4039:20
    4040:4 4058:12 4070:18 4079:20 4080:6 4098:20 40b0:26 40b9:28 41d0:4 4200:4 4218:12
    4230:18 4239:20 4240:4 4258:12 4270:18 4279:20 4280:6 4298:20 42b0:26 42b9:28 4400:4
    4418:12 4430:18 4439:20 4440:4 4458:12 4470:18 4479:20 4480:6 4498:20 44b0:26 44b9:28
    4600:4 4618:12 4630:18 4639:20 4640:4 4658:12 4670:18 4679:20 4680:6 4698:20 46b0:26
    46b9:28 4800:6 4818:12 4830:18 4839:20 4840:4 4850:12 4870:20 4879:20 487b:20 4880:4
    48c0:4 4a00:4 4a18:8 4a30:14 4a39:16 4a40:4 4a58:8 4a70:14 4a79:16 4a80:4 4a98:12
    4ab0:18 4ab9:20 4ac0:4 4ad8:14 4af0:20 4af9:22 4e71:4 5000:4 5018:12 5030:18 5039:20
    5040:4 5058:12 5068:16 5079:20 5080:8 5098:20 50a8:24 50b9:28 50c0:6 50d8:12 50f0:18
    50f9:20 5100:4 5118:12 5130:18 5139:20 5140:4 5158:12 5168:16 5179:20 5180:8 5198:20
    51a8:24 51b9:28 51c0:4 51d8:12 51f0:18 51f9:20 52d0:12 52e0:14 52f0:18 52f9:20 53d0:12
    53e0:14 53f0:18 53f9:20 54d0:12 54e0:14 54f0:18 54f9:20 55d0:12 55e0:14 55f0:18 55f9:20
    56d0:12 56e0:14 56f0:18 56f9:20 57d0:12 57e0:14 57f0:18 57f9:20 58d0:12 58e0:14 58f0:18
    58f9:20 59d0:12 59e0:14 59f0:18 59f9:20 5ad0:12 5ae0:14 5af0:18 5af9:20 5bd0:12 5be0:14
    5bf0:18 5bf9:20 5cd0:12 5ce0:14 5cf0:18 5cf9:20 5dd0:12 5de0:14 5df0:18 5df9:20 5ed0:12
    5ee0:14 5ef0:18 5ef9:20 5fd0:12 5fe0:14 5ff0:18 5ff9:20 703f:4 8000:4 8118:12 8130:18
    8139:20 8040:4 8158:12 8170:18 8179:20 8080:8 8198:20 81b0:26 81b9:28 8100:6 8108:18
    9000:4 9118:12 9130:18 9139:20 9040:4 9158:12 9170:18 9179:20 9080:8 9198:20 91b0:26
    91b9:28 90c0:8 9100:4 9108:18 9140:4 9148:18 9180:8 9188:30 91c0:8 b000:4 b040:4
    b080:6 b0c0:6 b100:4 b118:12 b130:18 b139:20 b108:12 b140:4 b158:12 b170:18 b179:20
    b148:12 b180:8 b198:20 b1b0:26 b1b9:28 b188:20 b1c0:6 c000:4 c118:12 c130:18 c139:20
    c040:4 c158:12 c170:18 c179:20 c080:8 c198:20 c1b0:26 c1b9:28 c100:6 c108:18 c140:6
    c188:6 d000:4 d118:12 d130:18 d139:20 d040:4 d158:12 d170:18 d179:20 d080:8 d198:20
    d1b0:26 d1b9:28 d0c0:8 d100:4 d108:18 d140:4 d148:18 d180:8 d188:30 d1c0:8 e0d0:12
    e0e0:14 e0f0:18 e0f9:20 e1d0:12 e1e0:14 e1f0:18 e1f9:20 e2d0:12 e2e0:14 e2f0:18 e2f9:20
    e3d0:12 e3e0:14 e3f0:18 e3f9:20 e4d0:12 e4e0:14 e4f0:18 e4f9:20 e5d0:12 e5e0:14 e5f0:18
    e5f9:20 e6d0:12 e6e0:14 e6f0:18 e6f9:20 e7d0:12 e7e0:14 e7f0:18 e7f9:20
";

#[test]
fn fixed_instruction_clocks_match_mame() {
    let mut wrong = Vec::new();
    for sample in FIXED_CLOCKS.split_whitespace() {
        let (op, clocks) = sample.split_once(':').unwrap();
        let op = u16::from_str_radix(op, 16).unwrap();
        let (mut cpu, mut bus) = boot_program(&[op, 0x7010, 0x7010, 0x7010, 0x7010]);
        for (n, a) in cpu.a.iter_mut().take(7).enumerate() {
            *a = 0x2000 + 0x400 * n as u32;
        }
        cpu.d[7] = 2;
        let got = cpu.step(&mut bus);
        if got != clocks.parse().unwrap() {
            wrong.push(format!("{op:04x} takes {got}, not {clocks}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

// Opcode, D0, D1, condition codes, then the clocks, D0 and condition codes
// after the instruction in MAME 0.289. Includes invalid decimal digits.
type Measured = (u16, u32, u32, u16, u32, u32, u16);
#[rustfmt::skip]
const DATA_DEPENDENT: &[Measured] = &[
    (0xc101, 0x99, 0x1, 0x0, 6, 0x0, 0x11),
    (0xc101, 0xf, 0xf, 0x10, 6, 0x25, 0x0),
    (0xc101, 0x45, 0x38, 0x4, 6, 0x83, 0xa),
    (0xc101, 0xff, 0xfa, 0x14, 6, 0x60, 0x11),
    (0xc101, 0x0, 0x0, 0x4, 6, 0x0, 0x4),
    (0x8101, 0x0, 0x1, 0x0, 6, 0x99, 0x19),
    (0x8101, 0xf, 0x1f, 0x10, 6, 0x89, 0x19),
    (0x8101, 0x45, 0x38, 0x4, 6, 0x7, 0x0),
    (0x8101, 0xfa, 0xff, 0x14, 6, 0x94, 0x19),
    (0x4800, 0x0, 0x0, 0x4, 6, 0x0, 0x4),
    (0x4800, 0xa, 0x0, 0x10, 6, 0x8f, 0x19),
    (0x4800, 0x9b, 0x0, 0x0, 6, 0xff, 0x19),
    (0x4800, 0x1, 0x0, 0x4, 6, 0x99, 0x19),
    (0x4181, 0x7fff, 0x7fff, 0x1f, 10, 0x7fff, 0x10),
    (0x4181, 0x0, 0x0, 0x0, 10, 0x0, 0x4),
    (0xc0c1, 0xffff, 0xffff, 0x1f, 70, 0xfffe0001, 0x18),
    (0xc0c1, 0x1234, 0x0, 0x0, 38, 0x0, 0x4),
    (0xc0c1, 0x8001, 0x5555, 0x0, 54, 0x2aaad555, 0x0),
    (0xc0c1, 0x3, 0x8000, 0x10, 40, 0x18000, 0x10),
    (0xc1c1, 0xffff, 0xffff, 0x0, 40, 0x1, 0x0),
    (0xc1c1, 0x1234, 0x5555, 0x13, 70, 0x6114f44, 0x10),
    (0xc1c1, 0x7fff, 0x8000, 0x0, 40, 0xc0008000, 0x8),
    (0xc1c1, 0x5, 0x0, 0x1f, 38, 0x0, 0x14),
    (0x80c1, 0x64, 0x7, 0x0, 130, 0x2000e, 0x0),
    (0x80c1, 0xffffffff, 0xffff, 0x0, 10, 0xffffffff, 0xa),
    (0x80c1, 0x12345678, 0xabcd, 0x10, 122, 0x3dd81b20, 0x10),
    (0x80c1, 0x10000, 0x1, 0x0, 10, 0x10000, 0xa),
    (0x80c1, 0x5, 0x9, 0x1f, 136, 0x50000, 0x14),
    (0x81c1, 0x64, 0xfff9, 0x0, 146, 0x2fff2, 0x8),
    (0x81c1, 0xffffff9c, 0x7, 0x0, 150, 0xfffefff2, 0x8),
    (0x81c1, 0xffffff9c, 0xfff9, 0x10, 148, 0xfffe000e, 0x10),
    (0x81c1, 0x80000000, 0xffff, 0x0, 18, 0x80000000, 0xa),
    (0x81c1, 0x3fffffff, 0x7fff, 0x0, 148, 0x3fffffff, 0xa),
    (0x81c1, 0x10000, 0x2, 0x0, 148, 0x10000, 0xa),
    (0x57c0, 0x55, 0x0, 0x4, 6, 0xff, 0x4),
    (0x57c0, 0x55, 0x0, 0x0, 4, 0x0, 0x0),
    (0x0340, 0x0, 0x3, 0x0, 6, 0x8, 0x4),
    (0x0340, 0x0, 0x14, 0x0, 8, 0x100000, 0x4),
    (0x0380, 0xffffffff, 0x3, 0x0, 8, 0xfffffff7, 0x0),
    (0x0380, 0xffffffff, 0x14, 0x0, 10, 0xffefffff, 0x0),
    (0x03c0, 0x0, 0x3, 0x0, 6, 0x8, 0x4),
    (0x03c0, 0x0, 0x14, 0x0, 8, 0x100000, 0x4),
    (0xe3a8, 0x80000001, 0x0, 0x11, 8, 0x80000001, 0x18),
    (0xe3a8, 0x80000001, 0x21, 0x0, 74, 0x0, 0x4),
    (0xe3a8, 0x80000001, 0x1, 0x0, 10, 0x2, 0x11),
    (0xe370, 0x8001, 0x11, 0x10, 40, 0x8001, 0x19),
    (0xe370, 0x8001, 0x0, 0x10, 6, 0x8001, 0x19),
    (0xe360, 0x4001, 0x1, 0x0, 8, 0x8002, 0xa),
    (0xe360, 0x4001, 0x10, 0x0, 38, 0x0, 0x17),
];

#[test]
fn data_dependent_clocks_results_and_flags_match_mame() {
    for &(op, d0, d1, ccr, clocks, result, flags) in DATA_DEPENDENT {
        let (mut cpu, mut bus) = boot_program(&[op]);
        (cpu.d[0], cpu.d[1]) = (d0, d1);
        cpu.sr = cpu.sr & !0x1f | ccr;
        let got = cpu.step(&mut bus);
        assert_eq!(
            (got, cpu.d[0], cpu.sr & 0x1f),
            (clocks, result, flags),
            "{op:04x} D0={d0:x} D1={d1:x} CCR={ccr:x}"
        );
    }
}

/// RAM that only the processor writes, except for one device port.
struct Board {
    ram: FlatBus,
    clocks: u64,
    fetches: u32,
    /// A timer on the bus interrupts between two instructions of a slice.
    timer: u64,
    every: u64,
}

impl Bus68k for Board {
    fn read_u8(&mut self, addr: u32) -> u8 {
        self.ram.read_u8(addr)
    }
    fn read_u16(&mut self, addr: u32) -> u16 {
        self.ram.read_u16(addr)
    }
    fn write_u8(&mut self, addr: u32, val: u8) {
        self.ram.write_u8(addr, val);
    }
    fn write_u16(&mut self, addr: u32, val: u16) {
        self.ram.write_u16(addr, val);
    }
    fn fetch_u16(&mut self, addr: u32) -> u16 {
        self.fetches += 1;
        self.ram.read_u16(addr)
    }
    fn current_ipl(&self) -> Option<u8> {
        self.ram.line
    }
    fn acknowledge_interrupt(&mut self, level: u8) {
        self.ram.acknowledge_interrupt(level);
    }
    fn steady(&self, addr: u32) -> bool {
        addr & 0xffff < 0x8000
    }
    fn may_wait(&self, clocks: u32) -> bool {
        self.every == 0 || self.clocks + u64::from(clocks) + 256 < self.timer
    }
    fn instruction_done(&mut self, clocks: u32) -> u32 {
        self.clocks += u64::from(clocks);
        if self.every != 0 && self.clocks >= self.timer {
            self.timer += self.every;
            self.ram.line = Some(2);
        }
        0
    }
}

/// Run a main loop at $400 with an interrupt handler that sets the flag at
/// $2000, both as one instruction after another and through `run`. An
/// interrupt arrives every `period` slices of `slice` clocks and, unless it
/// is zero, after each `timer` clocks. Returns the
/// instruction words fetched each way.
fn compare_with_stepping(main: &[u16], slice: u32, period: u32, timer: u64) -> (u32, u32) {
    let machine = || {
        let (mut cpu, mut ram) = boot_program(main);
        ram.write_words(4 * 26, &[0, 0x600]);
        // ADDQ.W #1,$2000.W / RTE
        ram.write_words(0x600, &[0x5278, 0x2000, 0x4e73]);
        cpu.set_sr(0x2000);
        let board = Board {
            ram,
            clocks: 0,
            fetches: 0,
            timer,
            every: timer,
        };
        (cpu, board, 0)
    };
    let (mut a, mut slow, mut debt_a) = machine();
    let (mut b, mut fast, mut debt_b) = machine();
    for n in 1..2000 {
        if n % period == 0 {
            slow.ram.line = Some(2);
            fast.ram.line = Some(2);
        }
        while debt_a < slice {
            let spent = a.step(&mut slow);
            debt_a += spent + slow.instruction_done(spent);
        }
        debt_a -= slice;
        b.run(&mut fast, &mut debt_b, slice);
        // Look at the processor now and then, as a frame boundary does.
        if n % 37 == 0 {
            b.settle(&mut fast, &mut debt_b);
            assert_eq!(a.registers(), b.registers(), "slice {n}");
            assert_eq!((debt_a, a.total_cycles), (debt_b, b.total_cycles));
            assert_eq!(slow.clocks, fast.clocks);
            assert!(slow.ram.mem == fast.ram.mem, "RAM in slice {n}");
            assert_eq!(slow.ram.ack, fast.ram.ack);
        }
    }
    (slow.fetches, fast.fetches)
}

#[test]
fn waiting_for_an_interrupt_is_skipped_without_a_trace() {
    // loop: TST.W $2000.W / BEQ loop / CLR.W $2000.W / ADDQ.W #1,$2002.W / BRA loop
    let game = [
        0x4a78, 0x2000, 0x67fa, 0x4278, 0x2000, 0x5278, 0x2002, 0x60f0,
    ];
    for (slice, period) in [(7, 50), (208, 11), (209, 160), (768, 3), (5000, 1)] {
        let (slow, fast) = compare_with_stepping(&game, slice, period, 0);
        assert!(slice < 200 || fast < slow, "{slice}: {fast} of {slow}");
    }
    let (slow, fast) = compare_with_stepping(&game, 208, 160, 0);
    assert!(fast * 5 < slow, "{fast} of {slow}");
    for (slice, timer) in [(192, 1000), (192, 3001), (768, 1537), (5000, 1299)] {
        let (slow, fast) = compare_with_stepping(&game, slice, 90, timer);
        assert!(fast <= slow, "{slice}, {timer}: {fast} of {slow}");
    }
    // STOP #$2000 / BRA back
    let (slow, fast) = compare_with_stepping(&[0x4e72, 0x2000, 0x60fa], 208, 100, 0);
    assert!(fast <= slow);
}

#[test]
fn loops_that_do_anything_run_in_full() {
    // Each differs from a wait by one instruction: counting in RAM, counting
    // in a register, and polling a device register at $9000.
    let count_ram = [0x5278, 0x2004, 0x4a78, 0x2000, 0x67f6, 0x60f4];
    let count_register = [0x5240, 0x4a78, 0x2000, 0x67f8, 0x60f6];
    let device = [0x4a78, 0x9000, 0x67fa, 0x60f8];
    for game in [&count_ram[..], &count_register, &device] {
        let (slow, fast) = compare_with_stepping(game, 208, 40, 0);
        assert_eq!(slow, fast);
    }
}

/// A board that answers interrupts with VPA.
struct VpaBus(FlatBus);

impl Bus68k for VpaBus {
    const AUTOVECTORS_WAIT_FOR_E: bool = true;

    fn current_ipl(&self) -> Option<u8> {
        self.0.current_ipl()
    }
    fn acknowledge_interrupt(&mut self, level: u8) {
        self.0.acknowledge_interrupt(level);
    }
    fn read_u8(&mut self, addr: u32) -> u8 {
        self.0.read_u8(addr)
    }
    fn read_u16(&mut self, addr: u32) -> u16 {
        self.0.read_u16(addr)
    }
    fn write_u8(&mut self, addr: u32, val: u8) {
        self.0.write_u8(addr, val);
    }
    fn write_u16(&mut self, addr: u32, val: u16) {
        self.0.write_u16(addr, val);
    }
}

#[test]
fn autovectors_wait_for_the_e_clock_where_the_board_uses_it() {
    // Clocks for each position in the ten clocks of E, from MAME 0.289.
    let expected = [55, 54, 53, 52, 51, 50, 49, 58, 57, 56];
    for (phase, clocks) in expected.into_iter().enumerate() {
        let start = || {
            let (mut cpu, mut bus) = boot_program(&[0x4e71]);
            bus.write_words(0x70, &[0, 0x800]);
            cpu.sr = 0x2000;
            cpu.total_cycles = 1230 + phase as u64;
            bus.line = Some(4);
            (cpu, bus)
        };
        let (mut cpu, bus) = start();
        let mut bus = VpaBus(bus);
        assert_eq!(cpu.step(&mut bus), clocks, "phase {phase}");
        assert_eq!((cpu.pc, &bus.0.ack[..]), (0x800, &[4][..]));
        // Other boards keep the plain figure.
        let (mut cpu, mut bus) = start();
        assert_eq!(cpu.step(&mut bus), 44);
    }
}

#[test]
fn an_interrupt_after_the_decision_waits_for_one_more_instruction() {
    // MULU D1,D0 with two bits set: 42 clocks, 38 of them after the fetch.
    for (left, entered) in [(39, true), (38, true), (37, false), (0, false)] {
        let (mut cpu, mut bus) = boot_program(&[0xc0c1, 0x7001, 0x7002]);
        bus.write_words(0x70, &[0, 0x800]);
        cpu.sr = 0x2000;
        cpu.d[1] = 3;
        assert_eq!(cpu.step(&mut bus), 42);
        bus.line = Some(4);
        cpu.interrupt_requested(left);
        // A state saved in between must remember that the request was late.
        let mut saved = Vec::new();
        cpu.save_state(&mut saved);
        let mut restored = M68k::new();
        restored.load_state(&mut &saved[..]).unwrap();
        for mut cpu in [cpu, restored] {
            bus.line = Some(4);
            cpu.step(&mut bus);
            assert_eq!(cpu.pc, if entered { 0x800 } else { 0x404 }, "{left}");
            if !entered {
                // It waits for that instruction only.
                cpu.step(&mut bus);
                assert_eq!((cpu.pc, cpu.d[0]), (0x800, 1));
            }
        }
    }
}

#[test]
fn a_stopped_processor_takes_every_interrupt_at_once() {
    let (mut cpu, mut bus) = boot_program(&[0x4e72, 0x2000]);
    bus.write_words(0x70, &[0, 0x800]);
    cpu.step(&mut bus);
    bus.line = Some(4);
    cpu.interrupt_requested(0);
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, 0x800);
}

#[test]
fn interrupts_are_decided_where_the_microcode_of_mame_decides() {
    // Instruction, its clocks here, and the clocks left after its last bus
    // cycle begins, taken from the microcode listing of MAME 0.289.
    for (op, clocks, after) in [
        (0x4e71, 4, 4),   // NOP
        (0x4840, 4, 4),   // SWAP D0
        (0x3210, 8, 4),   // MOVE.W (A0),D1
        (0x4e75, 16, 4),  // RTS
        (0x6702, 10, 4),  // BEQ taken
        (0x6602, 8, 8),   // BNE not taken
        (0x41f0, 12, 6),  // LEA 0(A0,D0),A0
        (0x4e40, 34, 6),  // TRAP #0
        (0x4280, 6, 2),   // CLR.L D0
        (0x40c0, 6, 2),   // MOVE SR,D0
        (0x50c0, 6, 2),   // ST D0
        (0x51c0, 4, 4),   // SF D0
        (0x5282, 8, 4),   // ADDQ.L #1,D2
        (0xb280, 6, 2),   // CMP.L D0,D1
        (0xd080, 8, 4),   // ADD.L D0,D0
        (0xd090, 14, 2),  // ADD.L (A0),D0
        (0xc141, 6, 2),   // EXG D0,D1
        (0x0800, 10, 2),  // BTST #0,D0
        (0x0100, 6, 2),   // BTST D0,D0
        (0x0280, 16, 4),  // ANDI.L #0,D0
        (0x0c80, 14, 2),  // CMPI.L #0,D0
        (0xe188, 24, 20), // LSL.L #8,D0
        (0xc0c1, 38, 34), // MULU D1,D0
        (0xc0d0, 42, 34), // MULU (A0),D0
    ] {
        let (mut cpu, mut bus) = boot_program(&[op, 0, 0]);
        cpu.a[0] = 0x2000;
        // BEQ is taken and the products are zero.
        cpu.sr |= FLAG_Z;
        assert_eq!(cpu.step(&mut bus), clocks, "{op:04x}");
        assert_eq!(
            crate::decision::after_decision(op, clocks),
            after,
            "{op:04x}"
        );
    }
}
