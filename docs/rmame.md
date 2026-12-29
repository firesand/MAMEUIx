# Rust arcade player on Linux

The `rmame` binary runs the arcade boards in this workspace. CPU execution, device scheduling, graphics, ROM mapping and sound synthesis run in Rust. The desktop player uses winit, wgpu, CPAL and gilrs with the host window system, graphics drivers, ALSA and udev. It can run independently or as an executable in MAMEUIx.

## Build and run

From the workspace root, install the Linux graphics, ALSA and udev development packages for your distribution, then run the following commands.

```sh
cargo build --locked --release -p rmame-linux
./target/release/rmame set roms '/path/to/roms;/path/to/bios-devices'
./target/release/rmame ketsui
```

For the fastest player, run `crates/rmame-linux/tuned-build` instead of `cargo build`. It builds the player, watches it run a few of your games without a window, and builds it again around what it saw. It needs an `llvm-profdata` at least as new as the LLVM in `rustc -vV`, and takes two to three minutes. A later `cargo build` puts the ordinary player back.

A folder can hold ZIP sets or extracted set directories. The listed games need no CHDs. For Neo Geo use the MVS `neogeo.zip` BIOS with `sp-s2.sp1`, `sfix.sfix`, `000-lo.lo` and `sm1.sm1`. Dedicated cabinets can require another BIOS from the same set. The loader checks each chip's size and all declared digests. A renamed chip can match by content.

In MAMEUIx, add the absolute path to the built `rmame` as a separate emulator. MAMEUIx recognizes it, reads its catalog in place of `-listxml`, and passes your folders, volume and full-screen choice.

## Commands

There are five commands. Anything else is the name of a game, or words from its title.

| Command | What it does |
|---|---|
| `rmame ketsui` | Plays a game by set name or by words from its title. |
| `rmame games cave 1995-2003` | Finds games. Narrow with words, years, `playable`, `ready`, `beyond-mame` or `parents`. Add `all` for sets that can't be played. |
| `rmame show mmmbanc` | Shows how well a set runs, its hardware, its files and the keys of an unusual cabinet. |
| `rmame check [GAME ...]` | Tests your files chip by chip. A game counts as not in your folders when all you have of it are the system ROMs or its parent's. |
| `rmame set [NAME VALUE]` | Shows or changes the settings. |

Seven settings replace MAME's several hundred. Each one also works for a single run, as in `rmame ketsui --picture sharp`.

| Setting | Values | Default |
|---|---|---|
| `roms` | Folders separated by `;`. The `RMAME_ROMPATH` variable takes precedence. | none |
| `picture` | `crt`, an arcade monitor, or `sharp`, plain pixels. F4 switches. | `crt` |
| `shape` | `monitor`, 4:3 like the cabinet, or `square` pixels | `monitor` |
| `fullscreen` | `yes` or `no`. F11 switches. | `no` |
| `volume` | 0–100 | 100 |
| `run-ahead` | 0–3 frames of the game's own input delay to hide | 0 |
| `saves` | The folder for quick saves | `~/.local/state/rmame` |

Settings are kept in `~/.config/rmame/settings`, a text file. An option typed the MAME way names its replacement instead of failing silently.

### The catalog for programs

`rmame games all --json` replaces `-listxml`. The first line names the format, its version and the number of games. Each following line is one complete game, so a reader can stream it, stop early or use line tools. Every entry says how far the set really runs: `playable`, `partial`, `system`, `boot-only`, `blocked` or `roms-only`. It also gives MAME's grade for the same set, and `beyond_mame` where a repeatable test shows this player doing something that fails in MAME. `ready` says whether your folders hold every chip. `rmame show GAME --json` adds the chip list. `rmame check --json` prints one result per line as it finishes. The [catalog crate](../crates/rmame-catalog/src/lib.rs) defines the format and reads it.

## Picture, sound and delay

**The picture looks like an arcade monitor by default.** Beam lines swell with brightness, phosphor stripes follow the way the tube stood in the cabinet, and bright areas glow slightly. It works in linear light and averages over whole window pixels, so no line looks thicker than its neighbor at any window size. Small windows show weaker stripes, because there are too few pixels to draw them. Press F4 for plain, even pixels. Neither look changes what the game draws. Snapshots, saves and tests use the board's own pixels.

The player shows each frame at the board's own rate, such as 59.19 Hz for Ketsui, and holds 32 ms of sound in the driver, where earlier builds left it at 100 ms. The whole path from the game to the sound card came to about 70 ms when PipeWire reported its own share. When it reported none, the queue and the driver buffer alone came to about 45 ms. The sound follows small clock differences by adjusting its rate by a fraction of a percent, too little to hear as a change in pitch.

`run-ahead` shows the picture the game would draw a few frames later with the buttons you hold now. It removes delay that the original program has, so it is off by default. Each frame of it costs about one more frame of work. It turns itself off on a game too heavy for it. That happened with `ddpdfk` on CV1000.

### Speed against MAME

Every tested game has several times the speed it needs. The table shows how many times faster than the arcade board each player ran the first 30 seconds of a game, on two hardware threads of a Core i9-14900K, best of three alternating runs. MAME 0.289 ran with `-bench 30` and was compiled for that processor. The `rmame` builds run on any 64-bit PC. The tuned build had seen `sf2`, `mslug`, `ket`, `ddonpach` and `ibara` before, and none of the others.

| Game | rmame | rmame, tuned | MAME | | Game | rmame | rmame, tuned | MAME |
|---|---:|---:|---:|---|---|---:|---:|---:|
| `sf2` | 31 | 36 | **43** | | `esprade` | 27 | **37** | 35 |
| `ffight` | 41 | **55** | 51 | | `mslug` | 26 | **30** | 26 |
| `ghouls` | 46 | **57** | 48 | | `kof97` | 32 | **35** | 26 |
| `ket` | 20 | **23** | 17 | | `samsho2` | 32 | **35** | 27 |
| `espgal` | 18 | **20** | 16 | | `ibara` | 6.8 | **9.5** | 8.2 |
| `ddpdoj` | 24 | **27** | 18 | | `mushisam` | 6.7 | **8.9** | 8.0 |
| `ddonpach` | 32 | 43 | **48** | | `ddpdfk` | 7.0 | 9.0 | **11** |
| `guwange` | 31 | 38 | **42** | | `deathsml` | 7.8 | 10 | **11** |

## Beyond MAME

These sets do not work properly in MAME 0.289 and do here. `rmame games beyond-mame` lists them. A set only gets this grade when a test that anyone with the files can repeat shows the difference.

- **Medal Mahjong Moukari Bancho (`mmmbanc`).** MAME 0.289 has no touch panel for this cabinet, so it can take medals but not play. It has no medal hopper either. Asked to pay out one medal, it stopped with “Call Attendant”. Both are modelled here. Newer MAME source has gained the touch panel but still no hopper. Press 5 to insert medals, touch or click the screen to play, and press 1 to pay out. The test inserts medals, plays, pays every medal out and plays on. A full match was also played through. No round in it was won, so the credit for a winning hand has not been seen.
- **Super Bubble Pop (`sbp`).** Its cartridge carries a protection chip that MAME does not emulate. MAME patches the program instead, and its notes say the token lights stick after level 1. The chip is modelled here from the way the program uses it, so the original program runs without patches. The game's own leftover chip test passes. The recorded test clears three levels and compares the token lights with the game's count. In one scripted game two players took turns, each with their own joystick. MAME was not run through the same three levels. Nobody has compared this with a real cartridge, and later levels are untested.

## Compatibility

`rmame games playable` lists the **378 playable sets**, including four CPS-1 games. `rmame games` adds two sets that run in part and two motherboards. `rmame games all` adds everything else with its grade. The same grades are in the [442-set inventory](rmame-coverage.tsv), which the player reads at build time. Counts include revisions and clones.

| Board | What was exercised | Limits |
|---|---|---|
| CPS-1 | `sf2`, `ffight`, `ghouls`, `1941` | Ghouls ’n Ghosts can spend about 24 seconds in startup tests. |
| Neo Geo MVS | 278 sets responded to coin, Start and action. Last Hope accepts A to start, and Jockey Grand Prix takes a bet with A. `neogeo` alone shows the empty-slot test grid. | 279 regular games out of 282 cartridges, including the 81 sets with [protected cartridges](#protected-neo-geo-cartridges). The remaining three are development boards. |
| [CAVE 68000](cave.md) | 45 sets including nine medal sets and three-screen Poka Poka Satan | Cellage reached frame selection. The 26 other variants support chip checks only. |
| [CAVE CV1000](cv1000-pgm.md) | All 29 sets responded to controls in opening play or selection. All produced audio and passed snapshot replay. | The `mmmbanc` touch and payout tests are specific to Rust. The reference comparison uses coin input alone. Later stages and exact slowdown remain unverified. |
| [IGS PGM](cv1000-pgm.md#pgm) | 21 sets of Ketsui, Espgaluda and Dai-Ou-Jou reached stage one. `ket` and `espgal` were played through [stages 1 and 2 with their bosses](cv1000-pgm.md#whole-stages-and-bosses), with the ship kept alive. Every compared frame matched MAME 0.289. `pgm` runs the motherboard BIOS and service menu. | The [companion chip is simulated](cv1000-pgm.md#the-companion-chip) because its ROM is undumped. Stage 3 onwards in those two sets, everything after stage 1 in the others, two-player games and real boards remain unverified. 19 sets, including DoDonPachi II, run the separate BIOS only. Two bootlegs support chip checks only. |
| CPS-2 | Synthetic tests only | Commercial play remains unverified. Progear has no game driver. |

The inventory covers 282 Neo Geo sets and its BIOS, 72 CAVE 68000 sets, 29 CV1000 sets, 42 PGM releases and its BIOS, four CPS-1 games and eleven titles on other boards. The PGM total includes variants of DoDonPachi II, DoDonPachi III, Ketsui and Espgaluda even when the manufacturer field omits CAVE. The eleven remaining entries are on CPS-2, PGM2, Sega ST-V and PC hardware.

### Protected Neo Geo cartridges

Later Neo Geo cartridges, and the copies made of them, scramble their ROMs. Some also carry a chip that takes part while the game runs. The keys, patterns and chips are ported from MAME 0.289, whose authors are named in the [license note](../crates/rmame-neogeo/LICENSE-MAME). After unscrambling, the program, text, sprites, sound program and samples of all 81 sets have the same checksums as in MAME.

Each set took the same inputs in both players for 3,600 frames, about one minute. Title and menu screens showed the same picture, apart from a few animated details. The sound had the same tones and nearly the same loudness, within 3 dB. Fights look right but take another course, as they do with unprotected games, because the exact timing differs slightly. Some games restart once during their power-on test. After that their introduction can run up to half a second earlier or later than in MAME, because the BIOS waits for the clock chip. Nobody has compared these sets with real cartridges, and later stages are untested.

These checks compare input branches, video output, audio timing and save restoration. A response may occur in a menu. Full playthroughs, MVS linked cabinets, the timing of real payout devices and complete audio fidelity remain unverified. The Rust player never launches native MAME as a fallback. Use the [independent comparison harness](../tools/rmame-compare/README.md) to repeat the MAME 0.289 comparisons.

The MVS real-time clock now starts its timing pulse on the serial command strobe. This corrected a 30-frame early boot on the tested Europe BIOS. Audio scheduling stops at each 48 kHz boundary. On `samsho4k` both engines first produced an active 20 ms audio window at 8.60 s. Combat still diverges with the same input script. The 68000 core matches MAME 0.289 on the clocks, registers, flags and memory writes of 43,258 test instructions. The CAVE 68000 and Neo Geo boards around it do not match MAME exactly. With the corrected clocks, `pacslot` and `samsho4` reach a different scene from MAME under scripted input, where the old clocks reached the same one. Neo Geo saves use RNEO0003 and accept RNEO0002.

### Linux audio and window diagnostics

The player needs 48 kHz stereo. Set `RMAME_AUDIO_DEVICE=default` for the ALSA default, or specify an ALSA PCM name such as `pipewire`. The optional [play script](../crates/rmame-linux/play) runs the adjacent binary and reads an optional one-line `rompath` file beside it. `RMAME_ROMPATH` and `--roms` take precedence.

On a lib64 Linux desktop with an active PipeWire socket, the native PipeWire ALSA plugin and no Pulse plugin, the script selects the included [ALSA profile](../crates/rmame-linux/pipewire.conf) for that process only. Explicit device and ALSA settings take precedence. To install this alongside a local build, keep the three files in one directory.

```sh
mkdir -p target/arcade
install -m755 target/release/rmame crates/rmame-linux/play target/arcade/
install -m644 crates/rmame-linux/pipewire.conf target/arcade/
./target/arcade/play samsho4k --window-frames 180
```

`--window-frames N` exercises graphics, audio, input and window shutdown, then prints the frame rate, late pictures, sound gaps and sound delay it measured. `--frames N` runs headlessly. On Wayland the player drops the graphics surface and backend before the window and display connection so EGL can finish its shutdown requests.

## Controls

| Action | Player 1 | Player 2 | Gamepad |
|---|---|---|---|
| Insert credit | 5 | 6 | Select / Back |
| Start | 1 | 2 | Start |
| MVS select | 3 | 4 | Keyboard |
| Move | Arrow keys | W A S D | D-pad or left stick |
| Buttons 1–3 | Z X C or keypad 4 5 6 | G H J | A B X |
| Buttons 4–6 | V B N or keypad 1 2 3 | K L and the semicolon key | Y LB RB |

Neo Geo uses the first four buttons in A, B, C, D order. Street Fighter II uses the first three for punches and the last three for kicks. Use `--no-gamepad` for keyboard only. Use `--mute` to skip opening a sound device while keeping the sound chips running.

P pauses or resumes. F4 changes the picture and F11 the full screen. F3 resets the board. F2 and 9 request test and service inputs where implemented. Keys you hold count through a reset, so hold F2 and press F3 for boards that enter service mode at startup. Esc exits.

### Cabinet-specific controls

`rmame show GAME` prints these for one cabinet, including the medal machines.

| Set | Controls |
|---|---|
| `mmmbanc` | 5 inserts medals. Touch or click the screen to play. 1 pays out. |
| `lasthope` | Press Z on Start Game. This AES conversion has no credit switch. |
| `minasan`, `janshin`, `bakatono` | A through N select tiles. Z is Pon, X is Chi, T is Kan, V is Ron and Space is Reach. |
| `kizuna4p` | Use the third and fourth gamepads for the extra players. Credit switches remain shared. |
| `irrmaze` | Mouse movement or arrows control the trackball. Z and X operate the two buttons. |
| `popbounc` | Move the first dial with the mouse or left and right. Use A and D for the second player. |
| `vliner` and revisions | C leaves setup. Insert credit, press X to bet, V or 1 to start and C to stop. 9 opens the operator menu. |

Wait through the startup checks before inserting credits. Metal Slug 2 and KOF ’97 reset once during startup. Zintrick can need several seconds between the coin and the Start press. See [the CAVE control guide](cave.md#cabinet-controls) for special levers, touch panels and medal buttons.

### Development hardware

For `dragonsh`, wait for TOOL/GAME, press Down twice to select FIGHT and press Z. Use Z and G for player one and two on character select. The development image has no audio program and the sample SRAM is undumped. The fixed-layer image carries a bad-dump flag. `mvstemp` shows a black screen in both players. `stakwindev` returns to the BIOS. Use the released `stakwin` to play.

### Quick saves

F5 replaces one slot per set. F7 loads that slot. The title bar reports the result. The default is `$XDG_STATE_HOME/rmame/SET.rms` or `~/.local/state/rmame/SET.rms`. With `--saves DIR` or the `saves` setting, the slot is `DIR/rmame/SET.rms`. A failed load leaves the running board intact. Save files use the Rust core's own format. Older incomplete `RCPS0001` and `RNEO0001` snapshots are incompatible.

CV1000 snapshots can exceed 16 MiB because the blitter stores both graphics and the display in large video RAM. The player allows up to 84 MiB on CV1000 only.

The MVS calendar starts at 1 January 2000 for repeatable cold starts and advances with emulated time. SRAM and EEPROM are retained across reset and in snapshots. There is no automatic write to a MAME NVRAM directory.

## Reproduce the checks

```sh
# Synthetic fixtures on a machine without ROMs
cargo test --locked -p 'rmame-*'

# All tests, including local game runs. Set RMAME_ROMPATH first.
export RMAME_EVIDENCE="$PWD/target/rmame-frames"
cargo test --release --locked -p 'rmame-*' -- --include-ignored --nocapture --test-threads=4

# MVS action sweep including stakwindev. Dragon’s Heaven has its own test.
export RMAME_SOAK_FRAMES=7200
RMAME_JOBS=4 cargo run --release --locked -p rmame-neogeo --example qualify > target/mvs.tsv

# Optional single-set replay and headless attract-mode snapshot
cargo test --release --locked -p rmame-neogeo --test mvs -- mslug2 --exact --ignored --nocapture
./target/release/rmame mslug2 --frames 1500 --snapshot target/mslug2.png
```

The MVS sweep accepts optional short names. It compares a six-frame coin pulse and then a start pulse against independent control runs. It branches again for 181 frames, tests action against neutral, and compares video CRCs, PCM and serialized state after restoration. An unexpected `CHECK` or any `ERROR` makes the sweep fail. Last Hope uses a separate `COINLESS` result. The `soak_changes` field counts changes at 30-frame intervals after the action branch. The optional longer run measures continued execution and sample timing, including after a game over. `--frames` on the player itself always supplies neutral input.

### Hardware references

The CPU timing tests use [Motorola’s MC68000 manual, table 8-10](https://www.nxp.com/docs/en/reference-manual/MC68000UM.pdf#page=124). The board implementation uses the [MAME MVS device configuration](https://github.com/mamedev/mame/blob/master/src/mame/snk/neogeo.cpp), [video registers](https://github.com/mamedev/mame/blob/master/src/mame/snk/neogeo_v.cpp) and [uPD4990A serial clock](https://github.com/mamedev/mame/blob/master/src/devices/machine/upd1990a.cpp) as behavioral references. The [controller devices](https://github.com/mamedev/mame/tree/master/src/devices/bus/neogeo_ctrl) and [Z80 interrupt handling](https://github.com/mamedev/mame/blob/master/src/devices/cpu/z80/z80.lst#L854-L866) are additional references. The manifests target MAME 0.289. The build and gameplay tests do not require a native MAME executable.
