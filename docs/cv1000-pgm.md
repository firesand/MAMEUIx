# CAVE CV1000 and IGS PGM

These are separate Rust drivers. The player loads local files directly. MAME 0.289 provided the catalog metadata and ran separately for reference measurements.

## CV1000

All 29 sets in the local MAME 0.289 CV1000 catalog reached a selection or gameplay screen with a visible response to alternate controls and nonzero audio. The result covers the opening minutes only. The [inventory](rmame-coverage.tsv) includes regional versions and revisions.

```sh
cargo build --locked --release -p rmame-linux --bin rmame
./target/release/rmame set roms '/path/to/roms;/path/to/bios-devices'
./target/release/rmame check ibara mushisam deathsml ddpdfk
./target/release/rmame ibara
```

Allow first-boot initialization to finish. Use 5 to insert a credit, 1 to start, the arrow keys to move and Z, X and C for the first three buttons. On `mmmbanc`, 5 inserts medals. Click or touch the start panel and the tiles, and press 1 to pay out. The touch controller uses the full 320 × 240 game area, excluding the black borders of the window. The MAME 0.289 comparison for this cabinet exercises coins alone because it lacks corresponding touch fields.

The payout runs a modelled medal hopper. The game turns its motor through a latch in the FPGA at `0x18000028` and counts medals through a light barrier on port C. The hopper drops one medal every eight frames, and a medal already in the barrier falls out after the motor stops. The game accepts this timing. The speed of the real hopper was not measured. MAME models neither part, so the game stops there with “Call Attendant”.

The SH7709S interpreter runs the program ROM at 102.4 MHz. The board models NAND reads, interrupts, DMA, timers, a serial clock and I/O. A fast path skips repeated polls of unchanged work RAM up to the next event. Blitter lists upload or draw pixels in shared 8192 × 4096 video memory. The renderer handles scrolling, two-axis flips, clipping, transparency, tint and blending. The blitter updates memory synchronously and estimates a busy interval. FPGA configuration traffic is counted. Exact FPGA behavior, bus contention and hardware slowdown remain unverified.

The Yamaha YMZ770C model handles eight sequencers, eight voices and the mono AMM streams used here. It routes the right DAC to both player channels at 48 kHz. The output holds the last sample between chip ticks. Exact filtering and phrase transitions remain approximate. States include sequence position, decoded samples and synthesis history.

The clock follows the [measured 407 × 262 raster](https://github.com/buffis/cv1k_research/tree/main/Video_Timings) at 6.4 MHz, about 60.01838 Hz. This differs from 60.024 Hz reported by the installed MAME 0.289. The timing difference is about 5 ms over 3,240 frames. Treat differences in gameplay as possible consequences of input timing, scheduling, rendering or sound emulation. The comparison does not identify the cause by itself.

Hardware references include the [CAVE CV1000 board](https://github.com/mamedev/mame/blob/master/src/mame/cave/cv1k.cpp), [blitter](https://github.com/mamedev/mame/blob/master/src/mame/cave/cv1k_v.cpp), [YMZ770](https://github.com/mamedev/mame/blob/master/src/devices/sound/ymz770.cpp) and [AMM format](https://github.com/mamedev/mame/blob/master/src/devices/sound/mpeg_audio.cpp) in MAME. The synthesis window uses ISO/IEC 11172-3 Table B.3. No host codec, MAME subprocess or external emulator core is used for gameplay.

## PGM

**Ketsui (`ket`), Espgaluda (`espgal`) and DoDonPachi Dai-Ou-Jou (`ddp3`, `ddpdoj`, Black Label `ddpdojblk`) are playable.** So are their clones and the `ddpdojp` location test, 21 sets in total. The Rust driver runs both CPUs from the local archives and renders the portrait display at 224 × 448. The window shows it at 3:4 like the cabinet monitor.

```sh
./target/release/rmame check ket espgal ddpdoj ddpdojblk
./target/release/rmame ket
./target/release/rmame espgal
```

Press 5 to insert a coin and 1 to start. Use the arrows and Z to choose a ship. Tap Z for normal shots, hold it for the lock shot or laser, and use X for a bomb. C is rapid fire. On Espgaluda X transforms, C raises the barrier and V is rapid fire. F5 saves and F7 restores. Esc exits.

### The companion chip

The 20 retail sets use CAVE's own boards. An IGS027A chip (55857G) on each board holds the key to the encrypted 68000 program and answers six arithmetic commands. **Its 16 KiB internal ROM has never been dumped.** The driver decrypts the program at load time and models the commands in [protection.rs](../crates/rmame-pgm/src/protection.rs). The cipher tables and command behavior are ported from MAME 0.289, which takes the same approach. The [BSD-3-Clause license](../crates/rmame-pgm/LICENSE-MAME) of that code applies. `rmame show` names it as simulated. No extra BIOS or CHD is needed.

Of the 42 PGM entries, 21 run gameplay, 19 run a separate BIOS only and 2 bootlegs (`ketbl`, `espgalbl`) support ROM verification only. The sets without gameplay use other ARM chips. Those are dumped, but the Rust driver does not run them yet. This includes DoDonPachi II. The BIOS stops at cartridge handoff on 18 entries. The remaining `ddpdojblkbl` stayed in the BIOS during the check.

CAVE's boards have two joysticks and two coin lines. Most sets wire three buttons per player. `espgal`, `ketikd`, `ketarr`, `ketarr10`, `ketarr15` and `ketarr151` wire a fourth.

### Motherboard and timing

Run `rmame pgm` for the standalone motherboard. Hold F2 and press F3 to reset into service. Use the directions and first button to explore the hardware menu. The driver models the calendar, switches, 68000, Z80 sound upload, ICS2115, tile layers and sprites. The mixer advances the DAC and timers to each 48 kHz output boundary. It preserves the oscillator scan phase when the sound CPU restarts, and holds the DAC and speaker values until their respective clock edges. PGM save format v4 stores those two values, the four interpolation samples, the companion chip and the position of the sound CPU relative to the 68000. It loads v1 to v3 states of `pgm` and `ddpdojp`.

The 68000 runs in slices of a quarter scan line. Each access to the sound mailbox or sound RAM first brings the Z80 and the ICS2115 up to the same instant. Without this, a sound command could land on the wrong side of a music tick and shift the score by a whole tick.

```sh
./target/release/rmame show ddp2
./target/release/rmame check pgm ddp2 ddp3 ddpdojp espgal ket
./target/release/rmame pgm --frames 500 --snapshot pgm.png
./target/release/rmame ddp2 --frames 12
```

### Comparing gameplay and devices

The opt-in [reference test](../crates/rmame-pgm/src/reference/mod.rs) starts a separate MAME 0.289 in a fresh directory for each branch. Its [Lua probe](../crates/rmame-pgm/src/reference/observe.lua) uses the [memory tap API](https://docs.mamedev.org/luascript/ref-mem.html) and [screen timing API](https://docs.mamedev.org/luascript/ref-core.html). A single joystick schedule drives both systems. The MAME Lua field changes take effect at the next input poll. The test models that delay when passing inputs to the Rust machine. The desktop player has no artificial delay.

- **BOARD** compares independent Rust gameplay with native MAME. Each machine runs its own program from the original archives. The test requires every image to be identical, an RMS level within 0.1 dB and a 20 ms envelope correlation above 0.99.
- **PGM** isolates IGS023 graphics and ICS2115 sound. MAME controls the game. The Rust devices receive display RAM, registers and timestamped chip I/O through a temporary stream. They use their own graphics and sample ROMs. Across 42 sets the comparison matched every pixel of 7,168 sampled frames. These results do not establish Rust cartridge execution, CPU behavior or identical sound.
- **BRANCH** counts differing image checksums before and after a switch change. Controls match through frame 1,600 and diverge for 800 frames. Black Label uses a 3,300-frame common start for the version selector. The output samples every 30th image, with per-channel error calculated before hashing. Audio uses complete 20 ms stereo energy windows and mean level relative to full scale.

The extended test compares all 7,200 frames per branch, about 122 seconds, including Game Over and the return to attract mode. For `ket`, `espgal`, `ddp3` and `ddpdojp`, **every frame of both branches matched, 57,600 in total**. The lowest envelope correlation was 0.99999. The 17 other companion-chip sets were compared over 1,800 consecutive frames, or 4,100 for Black Label. Every image matched there too.

One difference is deliberate. MAME mixes the ICS2115 in batches, so it raises a voice-finished interrupt only at the next register access or 50 Hz stream update, up to 20 ms late. The Rust chip raises it on the exact sample. The BOARD test delays the interrupt like MAME to compare the rest of the board. The player does not. Without that delay every image of `ket` and `espgal` still matched in the same runs, and the lowest envelope correlation was 0.96.

Agreement with MAME does not prove agreement with the original hardware. Both use a simulated companion chip. Slowdown on a real board, stages beyond the first and two-player games remain unverified.

### Ketsui and Espgaluda Stage 1

The [single-credit regression](../crates/rmame-pgm/src/reference/actions.rs) exercises the two original sets. It checks them twice: as an independent Rust board next to MAME, and as separate video and sound devices driven by MAME. No MAME program or captured media is installed in the player. The same checksums are used without MAME by the [ordinary ROM tests](../crates/rmame-pgm/src/tests.rs), which also restore a save for every control. The comparison is compiled only for tests with `mame-reference`.

A single Coin pulse at frame 480 and Start at 640 are followed by default selections. All controls are released before the action at 1,300. Each run lasts 1,800 frames. Reference checksums cover one credit, selection, the start of play, the action in progress and its result. Separate runs press only A, B, C, D where present, or Right. This catches short effects such as Espgaluda D, where the action and idle images match again by frame 1,400.

| Original set | Held A score at 1,800 | Separate actions observed | Exact images, board and devices | Matching sound register reads |
|---|---:|---|---:|---:|
| `ket` | 28,300 | Bomb stock fell from 3 to 2, spread fire, movement | 9,000 / 9,000 | 32,688 / 32,688 |
| `espgal` | 9,770 | Transformation, barrier, paired shots, movement | 10,800 / 10,800 | 38,021 / 38,021 |

Both idle runs earned no points. All four input port words matched on every frame. The two-player panel leaves unused player lines open. Ketsui has three buttons per player. Espgaluda adds a fourth, and Test is independent of the service DIP on both boards.

The test compares the 48 kHz mono speaker with each signed 16-bit Rust output channel without compensating for latency or gain. The probe uses [MAME clock ticks](https://docs.mamedev.org/luascript/ref-core.html) to preserve the side of the DAC boundary on which the sound CPU issued each event. For held A the signal-to-error ratio is 75.31 dB on Ketsui and 75.71 dB on Espgaluda. A higher ratio means smaller sample errors. The reported 1 ms effect error compares each change in RMS level against the idle run. The waveform still differs slightly from MAME. No physical cabinet or speaker was measured.

## Reproduction

With the original local archives and `RMAME_ROMPATH` set, run the following commands. The first two use the Rust cores alone. The [comparison example](../tools/rmame-compare/README.md) and PGM reference tests also require a separate MAME 0.289 binary. The PGM reference probe expects a little-endian host.

```sh
cargo test --release --locked -p rmame-cv1000 -- --include-ignored --test-threads=4
cargo test --release --locked -p rmame-pgm -- --include-ignored
cargo run --release --locked -p rmame-linux --example compare -- --windows --frames 3240 ibara

# One-credit Stage 1 in MAME, checking Rust controls, graphics and sound
cargo test --release --locked -p rmame-pgm --lib --features mame-reference reference::actions:: -- --ignored --nocapture

# The 20 sets with a companion chip, every frame
cargo test --release --locked -p rmame-pgm --lib --features mame-reference reference::actions::clones -- --ignored --nocapture

# Two branches each of ket, espgal and ddpdojp
cargo test --release --locked -p rmame-pgm --lib --features mame-reference reference::compare_devices -- --ignored --nocapture

# Every frame for the same three titles, including the post-game sequence
RMAME_PGM_LONG=1 cargo test --release --locked -p rmame-pgm --lib --features mame-reference reference::compare_devices -- --ignored --nocapture

# All 42 PGM entries. A space-separated list of set names also works.
RMAME_PGM_SETS=all cargo test --release --locked -p rmame-pgm --lib --features mame-reference reference::compare_devices -- --ignored --nocapture
```

The CV1000 game tests vary controls after a saved checkpoint and restore it twice. They compare every PCM value over the repeated interval, the final image and the serialized state. The branch runs for 48 or 360 frames depending on the cabinet. Exact replay establishes repeatability within this implementation. The independent MAME comparison measures activity, sound level and timing on both engines.
