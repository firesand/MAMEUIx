# Comparing a local Rust run with MAME 0.289

Run from the workspace root with a local 0.289 binary on PATH or an absolute path in `MAME`. Both programs read the same local ROM directories. Include the Neo Geo BIOS directory. The Rust frontend has no dependency on MAME. Only this development example starts a separate reference process.

```sh
export RMAME_ROMPATH="/path/to/roms;/path/to/bios"
cargo run --release --locked -p rmame-linux --example compare -- \
    --windows samsho4k samsho4 mslug ddonpach donpachi > comparison.tsv
cargo run --release --locked -p rmame-linux --example compare -- \
    --windows --frames 3240 mushisam ibara > cv1000.tsv
cargo test --locked -p rmame-linux --example compare
```

Use a registered Neo Geo, CAVE 68000 or CV1000 title. The harness expects one mono or stereo speaker device and one screen except for the three-screen Poka Poka Satan cabinet. It covers P1 controls, including the special schedules below. Linked play and unusual BIOS requirements are outside this test. It returns an error for an unknown set, missing required switch, missing speaker data, unexpected raster size or incomplete run. A printed row means measurements were collected. It does not certify gameplay or fidelity.

For PGM use the [dedicated device and full-board comparison](../../docs/cv1000-pgm.md#comparing-gameplay-and-devices). The full-board test runs Ketsui, Espgaluda and Dai-Ou-Jou independently and requires every image to match.

## Controls and timing

Each frame number is one-based. The Rust driver sets the same switches for both machines. The reference Lua script drives input fields through MAME’s [scripting API](https://docs.mamedev.org/luascript/ref-input.html) and waits one native screen period per input. It does not patch game memory. MAME uses a fresh private directory, no user NVRAM or game configuration, no frameskip, no audio device or window, and the `euro` BIOS for Neo Geo. The directory is removed on return.

* Default `--frames 3300 --coin 1240 --start 1305 --split 2460 --stride 3`. Coin and Start each last six frames. A repeats six frames out of eighteen starting no earlier than 65 frames after Start. From the split, B pulses every 117 frames and the joystick cycles right, up, left and down with pauses. The code in [controls.rs](../../crates/rmame-linux/examples/compare/controls.rs) defines the exact intervals. Override the frame arguments for long boot or selection screens.
* CV1000 uses its own schedule. Starting at frame 240, coin is held when frame modulo 180 is below six and Start when frame modulo 45 is 30–33. Starting at 330, fire is held for 15 of every 27 frames. Each 96-frame steering cycle holds left on 0–41 and right on 48–95. Use the default coin and Start options.
* Each engine runs twice from a fresh machine. The second run gets the same switches through the frame before the split, then releases all switches. This distinguishes reactions to input from background animation. `--single` omits the second pair. `--windows` adds boot, credit and start measurements, or boot, switches and setup on CV1000. The final window is called `play` even if the game remains in a menu or attract mode. A phase with fewer than two visual probes or two audio bins is skipped.
* Comparisons use the same frame numbers and elapsed audio time. No alignment search changes the reported levels or visual data. Clock drift over 1 ms is reported on stderr. Drift of 20 ms or more stops comparison. For example, the [measured CV1000 PCB timing](https://github.com/buffis/cv1k_research/tree/main/Video_Timings) of 60.01838 Hz and MAME 0.289’s 60.024 Hz differ by about 5 ms after 3,240 frames.

### Match the Neo Geo qualification controls

For joystick games, add `--qualification-pad` to match the steering pulses and 181-frame action test from [qualify.rs](../../crates/rmame-neogeo/examples/qualify.rs). Set the split to the checkpoint plus one. Use `--stride 1` for a visual probe every frame.

```sh
cargo run --release --locked -p rmame-linux --example compare -- \
    --windows --qualification-pad --stride 1 --split 2561 --frames 2741 samsho4k
cargo run --release --locked -p rmame-linux --example compare -- \
    --windows --qualification-pad --stride 1 --coin 1750 --start 1930 \
    --split 3851 --frames 4031 puzzledp puzzldpr
```

## Cabinet-specific schedules

These are selected by short name. Every branch still releases all controls at the split, including controls that would issue additional credits.

| Cabinet | What is exercised |
| --- | --- |
| Last Hope | A in place of Start and no coin. |
| V-Liner revisions | C exits setup, B places a bet, D starts. Repeated C operates stop. Use `--start 1340 --split 1650 --frames 2490`. |
| Bakatono, Janshin, Minasan | P1 Start on the mahjong controller, then all 14 tile switches in a rotating sequence. |
| Irritating Maze, Pop ’n Bounce | The same directional phases produce 8-bit trackball or dial counts on MAME and the corresponding arrow-key emulation in RMAME. These do not measure a physical device’s sensitivity. |
| Kizuna 4P | P1 only on the four-player splitter. |
| Namco medal boards | Two 450-frame firmware startup runs with a disposable NVRAM directory on each side. Then credit pulses, bet and board-specific select or action switches. No physical payout is requested. |
| Koro Koro Quest, Crusher Makochan | Credits at 750 and 1150 and repeated action taps after 1020. |
| Poka Poka Satan | Six Y positions on P1’s lower screen with X fixed at 32 on both sides. Comparison samples the three displays in the same 640 × 448 arrangement. |
| Cellage | Credit and photo-frame selection via the available MAME inputs. MAME’s raster is mirrored for this comparison. No camera or printing is tested. |
| `mmmbanc` | Coin-only probe. MAME 0.289 lacks an equivalent touch panel mapping. This cannot demonstrate mahjong gameplay. |

CAVE 68000 specialty cabinets have fixed frame schedules. Use `--windows` and no frame overrides. For `mmmbanc`, use the same `--frames 3240` as the other CV1000 sets.

On Poka Poka Satan, X and the contact switch share a port. [MAME 0.289’s analog override](https://github.com/mamedev/mame/blob/mame0289/src/emu/ioport.cpp#L3994-L4006) replaces the entire port, clearing the contact bit if the script sets X. The comparison therefore leaves X at its native rest position and checks the actual contact and coordinates on every tap. Earlier comparisons using a moving X did not exercise equivalent inputs. The Rust board still supports the full panel, exercised separately by the [cabinet test](../../crates/rmame-cave/tests/gameplay.rs).

## Reading the TSV

The prefix `r_` denotes RMAME and `m_` MAME. Differences in boot delay, input polling, RNG, game progress or UTC clock can change the scene and sound effects. A mismatch alone does not identify a rendering or audio chip defect. A phase label describes the schedule. Confirm game state before calling a run playable.

| Fields | Meaning |
| --- | --- |
| `first_frame`, `last_frame`, `probes`, `bins` | Inclusive frame range and counts of matched video probes and complete 20 ms audio bins. |
| `motion` | Percent of consecutive sampled playfield signatures that changed within one run. |
| `hud_match`, `field_match` | Percent of probes where the two engines have identical sampled RGB signatures for that region. |
| `hud_mae`, `field_mae` | Mean absolute difference in cell luminance, from 0 to 255. Smaller values imply similar brightness and layout. |
| `rms_db`, `peak_db` | Mean power and peak amplitude in dBFS, with silence floored to −120. |
| `rails` | Sample instants with either channel at magnitude 32767/32768 or above. The MAME float bus can exceed full scale. |
| `active`, `onset_ms` | Percentage of bins at or above −60 dBFS RMS and delay to the first active bin from the window’s first bin, or −1 for silence. |
| `env_corr`, `best_corr`, `lag_ms` | Pearson correlation of per-bin dB levels floored at −60, best correlation within ±200 ms and its lag. Positive lag means RMAME is later. Fewer than 50 bins use zero lag. Constant levels yield NA. |
| `pre_diff` | Count of different pre-split video probes in repeated starts of the same engine. If nonzero, treat that engine’s control result as inconclusive. |
| `input_field`, `input_audio` | Percentage of probes whose playfield changed and bins whose level changed by at least 1 dB relative to the idle branch, after flooring at −60. These fields appear only on the final window. |

Video uses the upright visible raster. A grid of 32 × 24 points is grouped into 8 × 6 cells. The outermost top and bottom cell rows are a proxy for HUD regions. Signatures can collide and miss unsampled pixels. The harness does not read text, identify sprites or compare full frames.

Audio compares 48 kHz interleaved RMAME output with MAME’s [emulated speaker hook](https://docs.mamedev.org/luascript/ref-devices.html), before host routing or hardware volume. Mono samples contribute equally to both channels. Bins use the mean squared channel levels. Partial trailing bins are discarded. The script writes only measurements in the temporary directory. No audio, screenshot, save state or game data is exported. An energy match does not establish correct pitch, timbre, channels or exact sound effects.
