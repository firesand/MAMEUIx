use crate::{BusZ80, FLAG_C, FLAG_Z, Z80};

struct TestBus {
    ram: [u8; 65536],
    io: [u8; 256],
}

impl TestBus {
    fn new() -> Self {
        Self {
            ram: [0; 65536],
            io: [0; 256],
        }
    }
}

impl BusZ80 for TestBus {
    fn read_mem(&mut self, addr: u16) -> u8 {
        self.ram[addr as usize]
    }
    fn write_mem(&mut self, addr: u16, val: u8) {
        self.ram[addr as usize] = val;
    }
    fn read_io(&mut self, port: u16) -> u8 {
        self.io[(port & 0xFF) as usize]
    }
    fn write_io(&mut self, port: u16, val: u8) {
        self.io[(port & 0xFF) as usize] = val;
    }
}

#[test]
fn ldir_and_cpir_block_ops() {
    let mut cpu = Z80::new();
    let mut bus = TestBus::new();

    // Copy 5 bytes from 0x1000 to 0x2000 via LDIR, then search for 0xCC via CPIR
    bus.ram[0x1000..0x1005].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    let prog = [
        0x21, 0x00, 0x10, // LD HL, $1000
        0x11, 0x00, 0x20, // LD DE, $2000
        0x01, 0x05, 0x00, // LD BC, $0005
        0xED, 0xB0, // LDIR
        0x21, 0x00, 0x20, // LD HL, $2000
        0x01, 0x05, 0x00, // LD BC, $0005
        0x3E, 0xCC, // LD A, $CC
        0xED, 0xB1, // CPIR
        0x76, // HALT
    ];
    bus.ram[0..prog.len()].copy_from_slice(&prog);

    while !cpu.halted {
        cpu.step(&mut bus);
    }
    assert_eq!(&bus.ram[0x2000..0x2005], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE]);
    assert_eq!(cpu.hl(), 0x2003); // points one past 0x2002 match
    assert_eq!(cpu.bc(), 2);
    assert_ne!(cpu.f & FLAG_Z, 0);
}

#[test]
fn ix_indexed_and_ddcb_bit_ops() {
    let mut cpu = Z80::new();
    let mut bus = TestBus::new();

    bus.ram[0x3005] = 0x41;
    let prog = [
        0xDD, 0x21, 0x00, 0x30, // LD IX, $3000
        0xDD, 0xCB, 0x05, 0xF8, // SET 7, (IX+5), B (sets bit 7 at $3005 AND copies to B)
        0xDD, 0x7E, 0x05, // LD A, (IX+5)
        0x76, // HALT
    ];
    bus.ram[0..prog.len()].copy_from_slice(&prog);

    while !cpu.halted {
        cpu.step(&mut bus);
    }
    assert_eq!(bus.ram[0x3005], 0xC1);
    assert_eq!(cpu.b, 0xC1);
    assert_eq!(cpu.a, 0xC1);
}

#[test]
fn daa_bcd_addition() {
    let mut cpu = Z80::new();
    let mut bus = TestBus::new();
    let prog = [
        0x3E, 0x48, // LD A, $48
        0xC6, 0x57, // ADD A, $57 -> 105 BCD ($05 + C)
        0x27, // DAA
        0x76, // HALT
    ];
    bus.ram[0..prog.len()].copy_from_slice(&prog);
    while !cpu.halted {
        cpu.step(&mut bus);
    }
    assert_eq!(cpu.a, 0x05);
    assert_ne!(cpu.f & FLAG_C, 0);
}

#[test]
fn ei_delays_irq_by_one_instruction_and_nmi_jumps_to_0066() {
    let mut cpu = Z80::new();
    let mut bus = TestBus::new();

    // Main program at 0x0000:
    // LD SP, $FF00; IM 1; EI; LD A, $11; HALT
    let prog = [
        0x31, 0x00, 0xFF, // LD SP, $FF00
        0xED, 0x56, // IM 1
        0xFB, // EI
        0x3E, 0x11, // LD A, $11 (MUST execute BEFORE IRQ at $0038!)
        0x76, // HALT
    ];
    bus.ram[0..prog.len()].copy_from_slice(&prog);

    // IM 1 ISR at 0x0038: INC A; EI; RETI
    bus.ram[0x0038..0x003D].copy_from_slice(&[0x3C, 0xFB, 0xED, 0x4D, 0x00]);
    // NMI ISR at 0x0066: LD B, $99; RETN
    bus.ram[0x0066..0x006A].copy_from_slice(&[0x06, 0x99, 0xED, 0x45]);

    cpu.set_irq_line(true);
    cpu.step(&mut bus); // LD SP
    cpu.step(&mut bus); // IM 1
    cpu.step(&mut bus); // EI (ei_delay = true)
    assert_eq!(cpu.pc, 0x0006);
    assert!(!cpu.will_accept_irq());

    cpu.step(&mut bus); // LD A, $11 executes before IRQ!
    assert_eq!(cpu.a, 0x11);
    assert!(cpu.will_accept_irq());

    cpu.step(&mut bus); // Now IRQ is taken -> PC = $0038!
    assert_eq!(cpu.pc, 0x0038);
    cpu.set_irq_line(false);

    cpu.step(&mut bus); // INC A -> $12
    cpu.step(&mut bus); // EI
    cpu.step(&mut bus); // RETI
    assert_eq!(cpu.a, 0x12);

    cpu.trigger_nmi();
    cpu.step(&mut bus); // NMI -> $0066
    assert_eq!(cpu.pc, 0x0066);
    cpu.step(&mut bus); // LD B, $99
    cpu.step(&mut bus); // RETN
    assert_eq!(cpu.b, 0x99);
}

#[test]
fn nested_nmi_preserves_iff2_and_allows_the_next_timer_irq() {
    let mut cpu = Z80::new();
    let mut bus = TestBus::new();
    bus.ram[..2].copy_from_slice(&[0xfb, 0x00]); // EI, NOP
    bus.ram[0x66..0x68].copy_from_slice(&[0xed, 0x45]); // RETN
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    let stack = cpu.sp;
    // A second command arrives while servicing the first one.
    for _ in 0..2 {
        cpu.trigger_nmi();
        assert_eq!(cpu.step(&mut bus), 11);
        assert_eq!(cpu.pc, 0x66);
        assert!(!cpu.iff1 && cpu.iff2);
    }
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    assert_eq!((cpu.pc, cpu.sp), (2, stack));
    cpu.set_irq_line(true);
    assert!(cpu.will_accept_irq());
    assert_eq!(cpu.step(&mut bus), 13);
    assert_eq!(cpu.pc, 0x38);
}

#[test]
fn port_access_names_the_clock_of_every_port_instruction() {
    struct Clocked(TestBus, u32);
    impl BusZ80 for Clocked {
        fn read_mem(&mut self, addr: u16) -> u8 {
            self.0.read_mem(addr)
        }
        fn write_mem(&mut self, addr: u16, val: u8) {
            self.0.write_mem(addr, val);
        }
        fn read_io(&mut self, port: u16) -> u8 {
            self.1 += 1;
            self.0.read_io(port)
        }
        fn write_io(&mut self, port: u16, val: u8) {
            self.1 += 1;
            self.0.write_io(port, val);
        }
    }
    // Whatever touches a port must be announced, and nothing else may be.
    let prefixes = [None, Some(0xed), Some(0xcb), Some(0xdd), Some(0xfd)];
    for prefix in prefixes {
        for op in 0..=255 {
            if prefix.is_none() && matches!(op, 0xcb | 0xdd | 0xed | 0xfd) {
                continue;
            }
            let mut bus = Clocked(TestBus::new(), 0);
            let at = usize::from(prefix.is_some());
            bus.0.ram[0] = prefix.unwrap_or(op);
            bus.0.ram[at] = op;
            let mut cpu = Z80::new();
            cpu.reset();
            let clock = cpu.port_access(&mut bus);
            let clocks = cpu.execute(&mut bus);
            assert_eq!(clock.is_some(), bus.1 == 1, "{prefix:02x?} {op:02x}");
            if let Some(clock) = clock {
                // The port cycle takes four clocks and starts at least that
                // long before the end.
                assert!(clock + 4 <= clocks, "{prefix:02x?} {op:02x}");
            }
        }
    }
    let mut bus = TestBus::new();
    let mut cpu = Z80::new();
    cpu.reset();
    for (op, clock) in [
        (&[0xd3, 0][..], 7),
        (&[0xdb, 0], 7),
        (&[0xed, 0x78], 8),
        (&[0xed, 0x79], 8),
        (&[0xed, 0xb2], 9),
        (&[0xed, 0xb3], 12),
    ] {
        bus.ram[..op.len()].copy_from_slice(op);
        assert_eq!(cpu.port_access(&mut bus), Some(clock), "{op:02x?}");
    }
    // An interrupt or HALT comes first.
    cpu.nmi_pending = true;
    assert_eq!(cpu.port_access(&mut bus), None);
    cpu.nmi_pending = false;
    cpu.halted = true;
    assert_eq!(cpu.port_access(&mut bus), None);
}
