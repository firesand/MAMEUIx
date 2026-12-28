# CAVE CV1000

The driver uses the Rust SH7709S interpreter, a big-endian board bus, a NAND reader, the RTC-9701 serial clock and settings memory, a command-list blitter and the YMZ770C. It takes verified game archives through `rmame_core::RomSetLoader`. This crate has no native emulator dependency.

## Running a board

`instantiate_cv1000_machine(name, &loader)` creates a machine with a blank EEPROM and a reproducible clock. A first boot can spend tens of seconds loading NAND data and initializing the EEPROM. Let the game complete this step. A reset within the same instance preserves the EEPROM and clock. Save states include both.

The framebuffer is 240 × 320 for the vertical cabinets and 320 × 240 otherwise. The board runs at 102.4 MHz with a 6.4 MHz pixel clock and 407 × 262 pixels including blanking. This gives about 60.01838 Hz. MAME 0.289 reports 60.024 Hz. Each frame advances through the next 48 kHz sample deadlines and the display interrupt without discarding cycles from a multi-cycle instruction.

Use the ordinary coin, start, joystick and button inputs. For Medal Mahjong Moukari Bancho (`mmmbanc`), insert a coin and touch the red start control. The physical start line is wired for payout. It runs a modelled hopper that drops one medal every eight frames past a light barrier. The first entry of `ArcadeInput.touch` carries the pointer in 320 × 240 screen coordinates. A released pointer is `None`.

## Verification

Synthetic tests run without game files.

```sh
cargo test -p rmame-cv1000 --lib
```

With `RMAME_ROMPATH` set to a local archive directory, the ignored tests run scripted play, replay a saved interval and branch on changed controls. A set name can select a single test. The optional `RMAME_EVIDENCE` directory receives diagnostic PNGs and one row of metrics per set. Use an optimized build for these longer runs.

```sh
cargo test --release -p rmame-cv1000 --test gameplay -- --ignored --exact mushisam
cargo test --release -p rmame-cv1000 --test gameplay -- --ignored --test-threads=2
```

The replay compares the final image, the full interleaved sample stream for the interval and the serialized post-interval board state byte for byte. Alternative controls must change visible pixels. This covers early gameplay. It does not certify every stage, the accuracy of hardware slowdown or sample-perfect sound.

## Hardware scope

The CPU implements the integer instruction paths used by these sets with address translation off. Cache effects and bus contention are approximate. DMA moves a block on enable. Flash reads include the spare bytes on each page. The driver leaves the supplied NAND dump unchanged. The serial panel models polled FIFO operation and the 9600-baud command protocol. The medal hopper follows the motor and barrier signals the game uses. Its real speed was not measured.

Board references include the [SH7709S manual](https://world-of-arcades.net/Cave/Hardware_SH3/sh7709s.pdf), [CV1000 timing measurements](https://github.com/buffis/cv1k_research/tree/main/Video_Timings), [MAME's board documentation](https://github.com/mamedev/mame/blob/master/src/mame/cave/cv1k.cpp) and [the MAME serial panel notes](https://github.com/mamedev/mame/blob/master/src/mame/cave/cv1k_touch.cpp). Cartridge labels and verification hashes follow MAME 0.289.
