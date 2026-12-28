use crate::models::{ChipInfo, DisplayInfo, Game, VerificationStatus};
use crate::ui::components::rom_verify::{VerificationResult, VerifyStatus};
use eframe::egui;

pub struct RomInfoDialog;

impl RomInfoDialog {
    pub fn show(ctx: &egui::Context, game: &Game, open: &mut bool) {
        Self::show_with_verification(ctx, game, None, open);
    }

    pub fn show_with_verification(
        ctx: &egui::Context,
        game: &Game,
        verification: Option<&VerificationResult>,
        open: &mut bool,
    ) {
        let mut close = false;

        egui::Window::new(&game.description)
            .default_size([460.0, 520.0])
            .min_size([360.0, 360.0])
            .resizable(true)
            .open(open)
            .show(ctx, |ui| {
                // Reserve what the Close row really takes with the theme's
                // spacing: with less, the window grows a little every frame.
                let spacing = ui.spacing();
                let button =
                    ui.text_style_height(&egui::TextStyle::Button) + 2.0 * spacing.button_padding.y;
                let separator = 6.0;
                let footer =
                    button.max(spacing.interact_size.y) + separator + 2.0 * spacing.item_spacing.y;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - footer).max(160.0))
                    .show(ui, |ui| {
                        ui.heading("About this ROM");

                        Self::kv_row(ui, "Set Name:", &game.name);
                        Self::kv_row(ui, "Year:", &game.year);
                        Self::kv_row(ui, "Manufacturer:", &game.manufacturer);
                        if !game.category.is_empty() {
                            Self::kv_row(ui, "Category:", &game.category);
                        }
                        if !game.driver.is_empty() {
                            let (_, status_label) = game.get_driver_status_display();
                            Self::kv_row(
                                ui,
                                "Driver:",
                                &format!("{} ({})", game.driver, status_label),
                            );
                        }
                        if let Some(parent) = &game.parent {
                            Self::kv_row(ui, "Parent Set:", parent);
                        }
                        if let Some(rom_of) = &game.rom_of
                            && game.parent.as_deref() != Some(rom_of.as_str())
                        {
                            Self::kv_row(ui, "ROM Of:", rom_of);
                        }

                        ui.separator();
                        ui.heading("Technical Details");

                        Self::kv_row(ui, "CPU:", &Self::format_cpus(game));
                        Self::kv_row(ui, "Sound:", &Self::format_audio_chips(game));

                        ui.separator();
                        ui.heading("Screen Details");

                        Self::kv_row(ui, "Display:", &Self::format_displays(game));

                        if !game.required_disks.is_empty()
                            || !game.optional_disks.is_empty()
                            || !game.software_lists.is_empty()
                        {
                            ui.separator();
                            ui.heading("Storage & Software");

                            if !game.required_disks.is_empty() || !game.optional_disks.is_empty() {
                                Self::kv_row(ui, "Disks / CHDs:", &Self::format_disks(game));
                            }
                            if !game.software_lists.is_empty() {
                                Self::kv_row(
                                    ui,
                                    "Software Lists:",
                                    &Self::format_software_lists(game),
                                );
                            }
                        }

                        ui.separator();
                        ui.heading("Audit Details");

                        let (rom_check, disk_check, details) =
                            Self::format_verification_summary(game, verification);
                        Self::kv_row(ui, "ROM Check:", &rom_check);
                        Self::kv_row(ui, "CHD / Disk Check:", &disk_check);

                        ui.group(|ui| {
                            ui.label("Details");
                            ui.label(details);
                        });
                    });

                ui.separator();

                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });

        if close {
            *open = false;
        }
    }

    fn kv_row(ui: &mut egui::Ui, label: &str, value: &str) {
        ui.horizontal_top(|ui| {
            ui.label(egui::RichText::new(label).strong());
            ui.add(egui::Label::new(value).wrap());
        });
    }

    fn format_chip_list(chips: &[ChipInfo], empty_label: &str) -> String {
        if chips.is_empty() {
            return empty_label.to_string();
        }

        chips
            .iter()
            .map(|chip| {
                let label = if !chip.name.is_empty() {
                    chip.name.as_str()
                } else if !chip.tag.is_empty() {
                    chip.tag.as_str()
                } else {
                    "Unknown"
                };

                if let Some(clock_hz) = chip.clock {
                    format!("{} ({:.6} MHz)", label, clock_hz as f64 / 1_000_000.0)
                } else {
                    label.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn format_cpus(game: &Game) -> String {
        Self::format_chip_list(&game.cpus, "None reported")
    }

    pub fn format_audio_chips(game: &Game) -> String {
        Self::format_chip_list(&game.audio_chips, "None")
    }

    pub fn format_displays(game: &Game) -> String {
        if game.displays.is_empty() {
            return "None (headless / no display)".to_string();
        }

        game.displays
            .iter()
            .map(Self::format_single_display)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn format_single_display(display: &DisplayInfo) -> String {
        let dims = match (display.width, display.height) {
            (Some(w), Some(h)) => format!("{} × {}", w, h),
            _ => "Variable resolution".to_string(),
        };
        let orientation = match display.rotate {
            90 | 270 => format!("Vertical ({}°)", display.rotate),
            180 => "Horizontal (180°)".to_string(),
            0 => "Horizontal".to_string(),
            other => format!("Rotated ({}°)", other),
        };
        let mut parts = vec![dims, orientation];
        if let Some(refresh) = display.refresh {
            parts.push(format!("{:.2} Hz", refresh));
        }
        if !display.display_type.is_empty() {
            parts.push(display.display_type.clone());
        }
        parts.join(" · ")
    }

    pub fn format_disks(game: &Game) -> String {
        let mut lines = Vec::new();
        if !game.required_disks.is_empty() {
            lines.push(format!("Required: {}", game.required_disks.join(", ")));
        }
        if !game.optional_disks.is_empty() {
            lines.push(format!("Optional: {}", game.optional_disks.join(", ")));
        }
        if lines.is_empty() && game.requires_chd {
            lines.push(format!(
                "Required: {}",
                game.chd_name.as_deref().unwrap_or("CHD image")
            ));
        }
        if lines.is_empty() {
            "None".to_string()
        } else {
            lines.join("\n")
        }
    }

    pub fn format_software_lists(game: &Game) -> String {
        if game.software_lists.is_empty() {
            "None".to_string()
        } else {
            game.software_lists.join(", ")
        }
    }

    pub fn format_verification_summary(
        game: &Game,
        verification: Option<&VerificationResult>,
    ) -> (String, String, String) {
        if let Some(res) = verification {
            let rom_check = match res.status {
                VerifyStatus::Passed => "Verified (OK)".to_string(),
                VerifyStatus::Failed => "Failed".to_string(),
                VerifyStatus::Warning => "Warning".to_string(),
                VerifyStatus::NotFound => "Not Found".to_string(),
            };

            let disk_check = res.chd_status.clone().unwrap_or_else(|| {
                if !game.required_disks.is_empty() || game.requires_chd {
                    "Required".to_string()
                } else if !game.optional_disks.is_empty() {
                    "Optional only".to_string()
                } else {
                    "None required".to_string()
                }
            });

            let mut detail_parts = Vec::new();
            if !res.missing_files.is_empty() {
                detail_parts.push(format!("Missing files: {}", res.missing_files.join(", ")));
            }
            if !res.incorrect_files.is_empty() {
                detail_parts.push(format!(
                    "Incorrect files: {}",
                    res.incorrect_files.join(", ")
                ));
            }
            if !res.extra_files.is_empty() {
                detail_parts.push(format!("Notes: {}", res.extra_files.join("; ")));
            }
            if detail_parts.is_empty() {
                detail_parts.push(match res.status {
                    VerifyStatus::Passed => format!("ROM set '{}' verified cleanly.", game.name),
                    VerifyStatus::NotFound => format!("ROM set '{}' was not found.", game.name),
                    VerifyStatus::Warning => {
                        format!("ROM set '{}' verified with warnings.", game.name)
                    }
                    VerifyStatus::Failed => format!("ROM set '{}' failed verification.", game.name),
                });
            }

            return (rom_check, disk_check, detail_parts.join("\n"));
        }

        let verif_status = game
            .verification_status
            .unwrap_or(VerificationStatus::NotVerified);
        let rom_check = if verif_status != VerificationStatus::NotVerified {
            verif_status.description().to_string()
        } else {
            game.status.description().to_string()
        };

        let disk_check = if !game.required_disks.is_empty() {
            format!("Required ({})", game.required_disks.join(", "))
        } else if game.requires_chd {
            format!("Required ({})", game.chd_name.as_deref().unwrap_or("CHD"))
        } else if !game.optional_disks.is_empty() {
            format!("Optional ({})", game.optional_disks.join(", "))
        } else {
            "None required".to_string()
        };

        let details = format!(
            "ROM status: {} · Verification: {}",
            game.status.description(),
            verif_status.description()
        );

        (rom_check, disk_check, details)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RomStatus;
    use crate::ui::components::steam_ui::SteamUi;

    #[test]
    fn rom_info_keeps_its_size_and_shows_the_close_button() {
        let ctx = egui::Context::default();
        SteamUi::apply(&ctx);
        let game = Game {
            name: "pacman".to_string(),
            description: "Pac-Man".to_string(),
            ..Default::default()
        };
        let mut heights = Vec::new();
        for _ in 0..40 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let mut open = true;
            let _ = ctx.run(input, |ctx| RomInfoDialog::show(ctx, &game, &mut open));
            let window = ctx.memory(|m| m.area_rect(egui::Id::new("Pac-Man")));
            heights.push(window.map_or(0.0, |rect| rect.height()));
        }
        let (settled, last) = (heights[5], heights[39]);
        assert!(settled > 300.0 && settled < 700.0, "{heights:?}");
        assert!((settled - last).abs() < 1.0, "{heights:?}");
    }

    #[test]
    fn rom_info_formats_real_hardware_disks_software_and_verification() {
        let game = Game {
            name: "sfiii3".to_string(),
            description: "Street Fighter III 3rd Strike".to_string(),
            manufacturer: "Capcom".to_string(),
            year: "1999".to_string(),
            driver: "cps3.cpp".to_string(),
            driver_status: "good".to_string(),
            status: RomStatus::Incorrect,
            verification_status: Some(VerificationStatus::Failed),
            cpus: vec![ChipInfo {
                chip_type: "cpu".to_string(),
                tag: "maincpu".to_string(),
                name: "Hitachi SH-2".to_string(),
                clock: Some(25_000_000),
            }],
            audio_chips: vec![ChipInfo {
                chip_type: "audio".to_string(),
                tag: "ymz".to_string(),
                name: "CPS3 Sound".to_string(),
                clock: Some(12_000_000),
            }],
            displays: vec![DisplayInfo {
                tag: "screen".to_string(),
                display_type: "raster".to_string(),
                rotate: 0,
                width: Some(384),
                height: Some(224),
                refresh: Some(59.59),
            }],
            required_disks: vec!["cap-33s-2".to_string()],
            optional_disks: vec!["bonus-disc".to_string()],
            software_lists: vec!["cps3_cd".to_string()],
            ..Default::default()
        };

        let cpus = RomInfoDialog::format_cpus(&game);
        let audio = RomInfoDialog::format_audio_chips(&game);
        let displays = RomInfoDialog::format_displays(&game);
        let disks = RomInfoDialog::format_disks(&game);
        let sw = RomInfoDialog::format_software_lists(&game);

        assert!(cpus.contains("Hitachi SH-2"));
        assert!(cpus.contains("25.000000 MHz"));
        assert!(!cpus.contains("68000"));

        assert!(audio.contains("CPS3 Sound"));
        assert!(audio.contains("12.000000 MHz"));
        assert!(!audio.contains("YM2610"));

        assert!(displays.contains("384 × 224"));
        assert!(displays.contains("Horizontal"));
        assert!(displays.contains("59.59 Hz"));
        assert!(!displays.contains("224 × 320"));

        assert!(disks.contains("Required: cap-33s-2"));
        assert!(disks.contains("Optional: bonus-disc"));
        assert_eq!(sw, "cps3_cd");

        let verif = VerificationResult {
            game_name: "sfiii3".to_string(),
            description: game.description.clone(),
            status: VerifyStatus::Failed,
            missing_files: vec!["sfiii3_bios.bin".to_string()],
            incorrect_files: vec!["simm1.0".to_string()],
            extra_files: vec![],
            chd_status: Some("Missing CHD".to_string()),
        };

        let (rom_check, disk_check, details) =
            RomInfoDialog::format_verification_summary(&game, Some(&verif));
        assert_eq!(rom_check, "Failed");
        assert_eq!(disk_check, "Missing CHD");
        assert!(details.contains("sfiii3_bios.bin"));
        assert!(details.contains("simm1.0"));
        assert!(!details.contains("1 romsets found"));
    }
}
