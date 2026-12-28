# CAVE 68000 on Linux

The `rmame-cave` driver runs local game ROMs through the Rust 68000 core, a CAVE memory map, sprite and tile rendering, serial EEPROM, and board-specific audio. Air Gallet, Hotdog Storm and Metamoqester also run a Z80 sound CPU. The Linux executable uses winit, wgpu and CPAL for the desktop. No external MAME executable is needed for play.

## Build and play

Run from the workspace root. The Linux build needs the ALSA and udev development libraries in addition to the normal graphics and window-system packages.

```sh
cargo build --locked --release -p rmame-linux
./target/release/rmame set roms '/path/to/roms'
./target/release/rmame check ddonpach
./target/release/rmame ddonpach
```

Use `--roms` for a single run from another folder. The tested sets use ROM chips and, where present, the initial EEPROM image. No separate BIOS or disk image is required. Clones can resolve chips from the parent ZIP. The loader verifies chip sizes and declared CRC and SHA-1 digests.

## Cabinet controls

Wait through the regional notice before inserting a credit. The player rotates vertical games upright. The catalog describes the raster size and its rotation separately.

| Action | Player 1 | Player 2 |
|---|---|---|
| Coin | 5 | 6 |
| Start | 1 | 2 |
| Move | Arrow keys | W A S D |
| Buttons 1–3 | Z X C | G H J |

P pauses. F3 resets the board. F5 and F7 save and load a single slot for this set. Esc exits the window. See [the player guide](rmame.md) for gamepads and save locations.

- **Uo Poko** uses the down direction and release to launch.
- **Poka Poka Satan** combines the upper display with two lower touch panels. Use a click or a touch on a lower screen after inserting credit. Player one is on the right. The player maps touches through the same viewport used to draw the cabinet.
- **Namco medal cabinets** use 5 for a medal, Z to bet and N to pay out. The other keys differ, so `rmame show` lists them for each cabinet. Jumbo Godzilla has no payout button. On first creation the game firmware runs two 450-frame power cycles to initialize blank EEPROM and battery RAM. F3 retains these settings.
- **Takumi medal cabinets** use 5, 6 and 7 for medals, Z to choose and X to pay out.
- **Cellage** supports only the photo frame selection interface. Use 1 to advance startup, insert three credits, then use 1 and the left and right keys at the selection screen. The display is mirrored for readability. Camera capture and printing are unavailable.

## Supported sets

| Game | MAME 0.289 short names |
|---|---|
| DonPachi | `donpachi`, `donpachij`, `donpachijs`, `donpachikr`, `donpachihk` |
| DoDonPachi | `ddonpach`, `ddonpachj`, `ddonpacha` (Arrange hack) |
| ESP Ra.De. | `esprade`, `espradej`, `espradejo` |
| Guwange | `guwange`, `guwanges` |
| Fever SOS / Dangun Feveron | `feversos`, `dfeveron` |
| Air Gallet | `agallet`, `agalleta`, `agalletah`, `agalletaj`, `agalletak`, `agalletat`, `agalletau`, `agalleth`, `agalletj`, `agalletk`, `agallett`, `agalletu` |
| Gaia Crusaders and Thunder Heroes | `gaia`, `theroes`, `theroesa` |
| Hotdog Storm | `hotdogst` |
| Metamoqester and Ninja Master | `metmqstr`, `nmaster` |
| Uo Poko | `uopoko`, `uopokoj` |
| Takumi medal boards | `korokoro`, `crusherm` |
| Namco medal boards | `tekkencw`, `tekkenbs`, `tjumpman`, `pacslot`, `paceight`, `paccarn`, `jumbogod` |
| Poka Poka Satan | `ppsatan` |
| Cellage, partial | `cellage` |

These are 46 of the 72 entries in MAME 0.289’s `atlus/cave.cpp`. The other 26 entries belong to the Mazinger Z, Power Instinct 2, Gogetsuji Legends and Sailor Moon families. These 26 sets support chip verification only. The [inventory](rmame-coverage.tsv) also covers later board families. Guwange and several medal sets report **best available** when board PLDs are undumped.

## Checks

```sh
# CI checks with generated fixtures
cargo test --locked -p rmame-core -p rmame-cave -p rmame-linux

# Real game check for one set, with RMAME_ROMPATH set
cargo test --release --locked -p rmame-cave --test gameplay -- ddonpach --exact --ignored --nocapture

# All 46, including the partial photo booth and the extended replay checks
export RMAME_SOAK_FRAMES=7200
cargo test --release --locked -p rmame-cave -- --include-ignored --nocapture --test-threads=4

# Capture the current frame after a headless run with no player input
./target/release/rmame esprade --frames 1500 --snapshot esprade.png
```

Game-specific scripts compare an idle branch with an active branch, change a control at a checkpoint and restore a saved state. Checks include frame CRCs, 48 kHz PCM, the final image and the serialized machine. This detects input and replay regressions. The tests do not establish complete playthroughs, correct physical payouts or sound quality.

## Sound levels

The mixer preserves the summed board gain up to 7/8 of signed 16-bit full scale. It compresses larger peaks smoothly at the final PCM conversion. This replaces the fixed reduction on every sample, so these games can be noticeably louder with the same desktop volume.

In 46 paired input windows, including the Cellage selector, median absolute RMS error fell from 6.07 to 0.24 dB against MAME 0.289. Median envelope correlation changed from 0.504 to 0.489. Peak control affected 0.177% of the measured sample instants. The 7,200-frame replay checks reached no 16-bit rails. These results measure output level and repeatability. Event timing and timbre still differ.

## Implementation boundaries

- The board clocks are 14 or 16 MHz. See the separate [CV1000 and PGM drivers](cv1000-pgm.md) for later boards.
- The core tracks CPU overrun and audio phase across 17.376 ms frames. Sprite state is captured at the board-specific VBlank edge. EEPROM settings survive a reset and are included in each quick save. They are otherwise local to the session.
- Audio accuracy varies by board. Hotdog Storm runs its YM2203 on the [exact YM2610 core](../crates/rmame-sound/src/ym2610.rs) at the levels of its own board. The lowest FM bit, the coarser converter and the separate pitches of channel 3 are still missing. The YMZ280B uses linear interpolation, and its external DSP controls are unimplemented. The MSM6295s use sample hold. Output requires a 48 kHz stereo device. The Linux player tries the PipeWire PCM on an active PipeWire desktop and falls back to the default device. If neither can open, the game continues muted.
- The player has its own [commands and settings](rmame.md#commands). MAME options that have a counterpart here name it.

The board maps and timings follow [MAME’s CAVE driver](https://github.com/mamedev/mame/blob/master/src/mame/atlus/cave.cpp). See also the [013 sprite generator](https://github.com/mamedev/mame/blob/master/src/mame/atlus/sprite013.cpp), [038 tilemap](https://github.com/mamedev/mame/blob/master/src/devices/video/tmap038.cpp), [YMZ280B](https://github.com/mamedev/mame/blob/master/src/devices/sound/ymz280b.cpp) and [NMK112](https://github.com/mamedev/mame/blob/master/src/devices/machine/nmk112.cpp) references.
