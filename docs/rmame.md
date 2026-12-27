# Rust arcade player on Linux

The `rmame` binary runs the arcade boards in this workspace. CPU execution, device scheduling, graphics, ROM mapping and sound synthesis run in Rust. The desktop player uses winit, wgpu, CPAL and gilrs with the host window system, graphics drivers, ALSA and udev. It can run independently or as an executable in MAMEUIx.

## Build and run

From the workspace root, install the Linux graphics, ALSA and udev development packages for your distribution, then run the following commands.

```sh
cargo build --locked --release -p rmame-linux
export RMAME_ROMPATH='/path/to/roms;/path/to/bios-devices'
./target/release/rmame -listgames
./target/release/rmame -liststatus samsho4k ddpdfk pgm ket
./target/release/rmame -verifyroms sf2 mslug ddonpach ibara pgm
./target/release/rmame sf2
```

The ROM directories can contain ZIP sets or extracted set directories. Use `-rompath` to override the environment for one run. The listed games need no CHDs. For Neo Geo use the MVS `neogeo.zip` BIOS with `sp-s2.sp1`, `sfix.sfix`, `000-lo.lo` and `sm1.sm1`. Dedicated cabinets can require another BIOS from the same set. The loader checks each chip's size and all declared digests. A renamed chip can match by content.

In MAMEUIx, add the absolute path to the built `rmame` as a separate emulator. The command-line interface accepts common launcher flags, `-listfull`, `-listxml`, `-verifyroms`, and the directory options supplied by MAMEUIx. The catalog includes BIOS, demo and experimental entries. ROM verification checks the chip manifest only.

## Compatibility

Use `rmame -listgames` for the **296 regular launch entries**, including four CPS-1 games. Use `rmame -liststatus [SET ...]` to see the distinction between a game, a BIOS, a test and an audit-only entry. `-listfull` and `-listxml` include incomplete drivers. The native MAME 0.289 rating appears separately in the [435-set inventory](rmame-coverage.tsv). Counts include revisions and clones.

| Board | What was exercised | Limits |
|---|---|---|
| CPS-1 | `sf2`, `ffight`, `ghouls`, `1941` | Ghouls ’n Ghosts can spend about 24 seconds in startup tests. |
| Neo Geo MVS | 196 sets responded to coin, Start and action. Last Hope accepts A to start. `neogeo` alone shows the empty-slot test grid. | 197 regular games out of 282 cartridges. 82 more support chip checks only, including `kof98`. The separate `kof98h` cartridge runs. The remaining three are development boards. |
| [CAVE 68000](cave.md) | 45 sets including nine medal sets and three-screen Poka Poka Satan | Cellage reached frame selection. The 26 other variants support chip checks only. |
| [CAVE CV1000](cv1000-pgm.md) | All 29 sets responded to controls in opening play or selection. All produced audio and passed snapshot replay. | The `mmmbanc` touch test is specific to Rust. The reference comparison uses coin input alone. Later stages and exact slowdown remain unverified. |
| [IGS PGM](cv1000-pgm.md#pgm) | 21 sets of Ketsui, Espgaluda and Dai-Ou-Jou reached stage one. Every compared frame matched MAME 0.289. `pgm` runs the motherboard BIOS and service menu. | The [companion chip is simulated](cv1000-pgm.md#the-companion-chip) because its ROM is undumped. Later stages remain unverified. 19 sets, including DoDonPachi II, run the separate BIOS only. Two bootlegs support chip verification only. |
| CPS-2 | Synthetic tests only | Commercial play remains unverified. Progear has no game driver. |

The inventory covers 282 Neo Geo sets, 72 CAVE 68000 sets, 29 CV1000 sets, 42 PGM releases and ten titles on other boards. The PGM total includes variants of DoDonPachi II, DoDonPachi III, Ketsui and Espgaluda even when the manufacturer field omits CAVE. The ten remaining entries are on CPS-2, PGM2, Sega ST-V and PC hardware.

These checks compare input branches, video output, audio timing and save restoration. A response may occur in a menu. Full playthroughs, MVS linked cabinets, physical payout devices and complete audio fidelity remain unverified. The Rust player never launches native MAME as a fallback. Use the [independent comparison harness](../tools/rmame-compare/README.md) to repeat the MAME 0.289 comparisons.

The MVS real-time clock now starts its timing pulse on the serial command strobe. This corrected a 30-frame early boot on the tested Europe BIOS. Audio scheduling stops at each 48 kHz boundary. On `samsho4k` both engines first produced an active 20 ms audio window at 8.60 s. Combat still diverges with the same input script. The 68000 core matches MAME 0.289 on the clocks, registers, flags and memory writes of 43,258 test instructions. The CAVE 68000 and Neo Geo boards around it do not match MAME exactly. With the corrected clocks, `pacslot` and `samsho4` reach a different scene from MAME under scripted input, where the old clocks reached the same one. Neo Geo saves use RNEO0003 and accept RNEO0002.

### Linux audio and window diagnostics

The player needs 48 kHz stereo. Set `RMAME_AUDIO_DEVICE=default` for the ALSA default, or specify an ALSA PCM name such as `pipewire`. The optional [play script](../crates/rmame-linux/play) runs the adjacent binary and reads an optional one-line `rompath` file beside it. `RMAME_ROMPATH` and `-rompath` take precedence.

On a lib64 Linux desktop with an active PipeWire socket, the native PipeWire ALSA plugin and no Pulse plugin, the script selects the included [ALSA profile](../crates/rmame-linux/pipewire.conf) for that process only. Explicit device and ALSA settings take precedence. To install this alongside a local build, keep the three files in one directory.

```sh
mkdir -p target/arcade
install -m755 target/release/rmame crates/rmame-linux/play target/arcade/
install -m644 crates/rmame-linux/pipewire.conf target/arcade/
./target/arcade/play samsho4k --window-frames 180
```

`--window-frames N` exercises graphics, audio, input and window shutdown. `--frames N` runs headlessly. On Wayland the player drops the graphics surface and backend before the window and display connection so EGL can finish its shutdown requests.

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

P pauses or resumes. F3 resets the board. F2 and 9 request test and service inputs where implemented. Esc exits.

### Cabinet-specific controls

| Set | Controls |
|---|---|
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

F5 replaces one slot per set. F7 loads that slot. The title bar reports the result. The default is `$XDG_STATE_HOME/rmame/SET.rms` or `~/.local/state/rmame/SET.rms`. With `-state_directory DIR`, the slot is `DIR/rmame/SET.rms`. A failed load leaves the running board intact. Save files use the Rust core's own format. Older incomplete `RCPS0001` and `RNEO0001` snapshots are incompatible.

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
