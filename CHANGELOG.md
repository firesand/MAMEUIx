# MAMEUIx Changelog

Notable changes are recorded here. Dates for tagged releases follow the Git tag dates.

## [Unreleased]

### Added

- rmame, an arcade player written in Rust, with 378 playable sets on CPS-1, Neo Geo, CAVE 68000, CV1000 and PGM boards. See [the player guide](docs/rmame.md).
- rmame plays the 81 Neo Geo sets with protected cartridges, among them The King of Fighters '98 to 2003, Metal Slug X to 5 and Garou.
- Medal Mahjong Moukari Bancho pays out its medals and Super Bubble Pop runs its original program. MAME 0.289 does neither.
- rmame shows games as an arcade monitor would. F4 switches to plain pixels and F11 to full screen. The driver holds 32 ms of sound instead of 100 ms, and `run-ahead` can hide a game's own input delay.
- MAMEUIx recognizes rmame and reads its catalog, one JSON line per game, in place of `-listxml`.
- Artwork and icons are read straight from the packs of the MAME EXTRAs: `snap.zip`, `titles.zip`, `cabinets.zip`, `flyers.zip`, `marquees.zip`, `pcb.zip`, and `icons.zip`. A location may be the pack itself, the folder that holds it, or the folder it would be extracted to. A folder of per-game files still works as before.
- Categories are also read from a folder-format file such as the `category.ini` of the MAME EXTRAs, in addition to `catver.ini`.
- An interface size setting makes all text, lists and pictures larger, from Normal (100%) to Maximum (200%). It is in the redesign's Appearance settings, and a size chosen with Ctrl + or Ctrl − in any shell is now remembered.
- The redesign's search box matches the title, set name, manufacturer and year. Every word must be found, so "cave 1997" lists what Cave released in 1997. The legacy shells keep their explicit search modes.

### Changed

- Artwork is read and decoded on a background thread, so a slow drive no longer freezes the window; the panel shows that an image is loading. Large images are scaled down, and the memory held by loaded artwork is bounded.
- Artwork that was missing is looked for again when its location is changed.
- The redesign library table no longer redraws continuously for machines without an icon, and falls back to a snapshot only once the icon is known to be missing.
- Updated the locked dependency graph for advisories published since v0.1.8: `zip` 9.7 (the newest series that supports Rust 1.88), `zstd`, `url`, `rustix`, `serde_json`, and `zbus`, and replaced five yanked releases.
- Full-text search runs in memory and no longer needs Tantivy, which had to be taken from an unreleased revision.
- Replaced the unmaintained `chrono` dependency with `time`; last-played timestamps are now stored in UTC.
- Recorded three maintenance-only advisory exceptions for the `zvariant` crates merged into `zbus` 6; see `docs/DEPENDENCY_REVIEW.md`.
- A theme picked in Preferences shows at once in the main window and is kept with OK, so the Apply buttons are gone.

### Fixed

- A launch that MAME rejects is no longer silent: MAMEUIx shows MAME's exit code and its own explanation, such as an unknown option or missing files. These failures are shown even when toast notifications are turned off.
- A run that does not exit successfully is no longer counted as a play.
- Play time is measured until MAME exits instead of until the window next redraws, and the window is woken when a game ends.
- A configuration file that this version cannot read in full no longer costs the rest of the settings. Settings missing from an older file take their defaults, an unreadable value resets only itself, and a damaged file keeps everything stored before the damage. Previously only paths and MAME executables survived.
- Before a file that could not be used exactly as written can be replaced, a copy is kept beside it as `config.toml.backup-<date>-<time>`, and a notice names the copy and the settings affected. This includes files written by another version with settings this one does not know.
- The configuration is written to a temporary file and renamed into place, so an interrupted save can no longer leave a partial file. A symbolic link and the file's permissions are preserved.
- A configuration file that cannot be read is moved aside instead of being silently replaced by default settings.
- Three Advanced MAME Settings options now pass the names MAME accepts: `-exit_after_playback`, `-artwork_crop`, and `-filter` replace `-exit_after`, `-crop`, and `-bilinear`, which MAME rejected as unknown. The artwork crop and filter rows moved to the Artwork and Video Options pages.
- A ROM check that breaks off now says so and leaves the games it never reached unmarked. It used to report completion and mark them as not found.
- The tests pass in source archives without Git metadata, as distributions build them.
- The Debian and RPM packages ask for `libxkbcommon-x11`, and the install guide names it. MAMEUIx stopped at once on an X11 desktop that lacked it.

## [0.1.8] - 2026-09-05

### Added

- Added **Hide systems that don't require ROMs**, enabled by default and saved between sessions. Required media in BIOS/device dependencies is considered; ROM-free parents do not hide variants that require media.
- Added dependency advisory checks and isolated installer regression checks to CI.

### Changed

- Unified Classic and Dock main windows with Settings/Preferences through the **Modern Spacious** theme, including typography, colors, toolbar controls, filters, tables, and game cards.
- Improved narrow-panel scrolling, card text layout, and theme switching while preserving the Classic menu render guard from v0.1.7.
- Updated the locked dependency graph and declared Rust 1.88 as the minimum. Tantivy uses an immutable upstream revision for its transitive `lru` fix; two maintenance-only advisory exceptions are documented in `docs/DEPENDENCY_REVIEW.md`.

### Fixed

- Required explicit successful MAME verification results; missing, corrupt, and failed sets no longer appear as passed, and CHD requirements follow mandatory disk metadata.
- Aligned launch and verification paths with effective per-game settings and preserved custom launch arguments.
- Kept full-text, fuzzy, and regex search working within filtered candidates, including the default ROM requirement filter.
- Corrected context-menu game targets, loading retries, executable selection after removal, and search-mode changes.
- Moved icon decoding off the UI frame with bounded work and stale-result rejection.
- Corrected installer checkout names and Rust detection, avoided partial Arch upgrades, and made local Arch build recipes follow the source version.

### Packaging

- Synchronized the repository's Arch packaging with the tested AUR `0.1.6-1` recipe and documented standard AUR installation; Debian and RPM recipes remain pending clean-distribution validation.

## [0.1.7] - 2026-07-17

### Fixed

- Prevented the Classic shell from rendering duplicate legacy toolbars, which made the File, Game, Options, Tools, and Help menus unresponsive; existing Classic preferences now work without deleting user configuration.

## [0.1.6] - 2026-07-11

### Added

- Opt-in experimental redesigned UI shell, available from Preferences or with `--redesign`, with responsive Library, game detail, verification, and settings views. The dock-panel UI remains the default.
- Public Sans regular, medium, semibold, and bold font roles for the redesign.
- Redesign artwork loading for marquee, title, snapshot, flyer, cabinet, and PCB images, including parent fallback for clones.
- Software Lists preview for parsing and searching MAME hash XML, filtering by list, and checking best-effort media-path presence from configured software ROM roots. Archive and CHD contents are not audited.
- Experimental FreeBSD readiness: `/usr/local/bin/mame` file-picker defaults and `/usr/local/share/mame/bgfx/chains` discovery. FreeBSD remains unverified and is not yet an officially supported platform.

### Changed

- Simplified the About dialog to the application name and two stable description lines; removed the stale hard-coded version and feature inventory.
- Moved public installation, folder-layout, and graphics guides into `docs/`; internal memory, implementation journals, generated design handoff, and old standalone release notes are now local-only.
- Made redesign filters, typography, table layout, hover states, path truncation, and settings more consistent and responsive.
- Removed misleading shader preset Apply controls; the redesign Shaders page now reports BGFX status read-only and explains that bundled GLSL effect names are not MAME BGFX chain names.

### Fixed

- Built release AppImages on Ubuntu 22.04 to avoid requiring a newer host glibc.
- Detected Debian/Ubuntu MAME installations under `/usr/games/mame`.
- Prevented repeated artwork filesystem probes for known cache misses.
- Allowed invalid UTF-8 in MAME information files to fall back to lossy decoding instead of aborting the load.
- Corrected redesign search/filter cache invalidation and inclusive decade filtering.
- Made `Ctrl`/`Cmd`+`F` focus the redesign search field.
- Made the redesign Missing collection match only missing ROM sets, while Issues covers incorrect ROMs, CHD problems, and non-working or preliminary drivers.
- Made redesign Settings content scroll when it is taller than the window.
- Kept legacy theme selection from replacing the redesign token palette.

## [0.1.5] - 2026-07-05

### Added

- Dockable panels powered by `egui_dock`.
- CPU, device, sound-chip, and manufacturer filters.
- Toast notifications for loading, launch, and configuration feedback.
- Steam-inspired Preferences, Directories, and Advanced MAME Settings dialogs.
- ROM scan progress callbacks and baseline unit tests for scanning and INI/category loading.

### Changed

- Replaced the manual MAME XML parser with `quick-xml`.
- Isolated icon loading in a per-manager Rayon thread pool.
- Improved table/list keyboard navigation and scrolling.
- Updated Debian, RPM, and Arch packaging metadata and build scripts.
- Removed obsolete example binaries from the default build gate.

## [0.1.4] - 2025-08-03

### Added

- CLRMamePro Lite ROM verification with live progress and status indicators.
- Pause, resume, and stop controls for verification jobs.
- Text, CSV, and HTML verification reports.
- Missing-ROM lookup integration and detailed verification statistics.

### Fixed

- Verification state persistence and background UI responsiveness.
- Report generation and error handling during failed verification.

## [0.1.3] - 2025-07-22

### Added

- Parallel icon loading with adaptive work rates for large libraries.
- Performance monitoring and window size/position persistence.
- BGFX/GLSL configuration, integer scaling, and core performance controls.

### Changed

- Improved game-history layout, resizable dialogs, caching, and error recovery.
- Updated the application to egui 0.32.

## [0.1.2] - 2025-07-20

### Added

- Resizable game-list columns with persisted widths.
- Initial Debian, RPM, and Arch packaging support.

## [0.1.1] - 2025-07-13

### Added

- Ten UI themes and preference-based theme selection.
- Desktop integration assets and Linux installer scripts.

## 0.1.0 - Initial development

- Initial MAME executable integration, game list, filtering, ROM detection, CHD support, artwork, and egui interface.

[Unreleased]: https://github.com/firesand/MAMEUIx/compare/v0.1.8...HEAD
[0.1.8]: https://github.com/firesand/MAMEUIx/compare/v0.1.7...v0.1.8
[0.1.7]: https://github.com/firesand/MAMEUIx/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/firesand/MAMEUIx/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/firesand/MAMEUIx/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/firesand/MAMEUIx/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/firesand/MAMEUIx/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/firesand/MAMEUIx/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/firesand/MAMEUIx/releases/tag/v0.1.1
