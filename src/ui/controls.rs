// Based on AVRDUDESS - A GUI for AVRDUDE
// Original Copyright (C) 2013-2025, Zak Kemble
// https://github.com/ZakKemble/AVRDUDESS
// https://blog.zakkemble.net/avrdudess-a-gui-for-avrdude/
//
// Rust / egui port Copyright (C) 2026, tinkrelectonic
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.

use super::*;

impl App {
    pub(super) fn render_controls_panel(&mut self, ctx: &egui::Context) {
        let tips_on = self.config.data.tool_tips;
        let task_active = self.avrdude.is_running();
        /*  egui::Window::new("Debug").show(ctx, |ui| {
            ctx.inspection_ui(ui);
            ctx.set_debug_on_hover(true);
        });*/
        egui::TopBottomPanel::top("controls_panel").show(ctx, |ui| {
            /*let avail = ui.available_width();
            let left_w = (avail * 0.60).max(200.0);
            let right_w = (avail - left_w - 8.0).max(140.0);*/
            let avail = ui.available_width();
            let right_w = 235.0;
            let left_w = (avail - right_w - 8.0).max(200.0);

            // Allocate the two columns side-by-side, top-aligned so the panels
            // line up evenly (AVRDUDESS 2.5 style).
            ui.horizontal_top(|ui| {
                // ---- Left column: Programmer, Flash, EEPROM, Options, actions, command preview ----
                let left_resp = ui.allocate_ui_with_layout(
                    egui::vec2(left_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        // Programmer group (compact: full-width combo + one row of Port/Baud/Bit clock).
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Programmer").strong());

                            // Programmer selector (skips deprecated/hidden parts),
                            // stretched across the full inner width of the panel.
                            // Shows "desc (id)" when a description exists; falls
                            // back to just the id when desc == id (no description
                            // in avrdude.conf).
                            let prog_items: Vec<String> = self
                                .visible_programmers()
                                .iter()
                                .map(|p| {
                                    let desc = p.desc(&self.avrdude.programmers);
                                    if desc != p.id() {
                                        format!("{} ({})", desc, p.id())
                                    } else {
                                        p.id().to_string()
                                    }
                                })
                                .collect();
                            let prog_text = self
                                .programmer_idx
                                .and_then(|i| prog_items.get(i))
                                .cloned()
                                .unwrap_or_else(|| "none".to_string());
                            let prog_nav_id = egui::Id::new("prog_nav");
                            let prog_popup_id = ui
                                .make_persistent_id(egui::Id::new("programmer"))
                                .with("popup");
                            tip(
                                egui::ComboBox::from_id_salt("programmer")
                                    .selected_text(prog_text)
                                    .width(ui.available_width())
                                    .show_ui(ui, |ui| {
                                        let (commit, arrow_moved) = self.combo_popup_nav(
                                            ctx,
                                            prog_nav_id,
                                            prog_items.len(),
                                            self.programmer_idx,
                                        );
                                        if let Some(chosen) = commit {
                                            self.programmer_idx = Some(chosen);
                                        }
                                        let nav =
                                            ctx.data_mut(|d| d.get_temp::<usize>(prog_nav_id));
                                        let mut scroll_resp = None;
                                        for (idx, item) in prog_items.iter().enumerate() {
                                            // Highlighted row is drawn like the selected one so
                                            // arrow-key movement is visible before Enter commits.
                                            let highlighted = nav == Some(idx)
                                                || self.programmer_idx == Some(idx);
                                            let resp = ui.selectable_label(highlighted, item);
                                            if nav == Some(idx) && arrow_moved {
                                                scroll_resp = Some(resp.clone());
                                            }
                                            if resp.clicked() {
                                                self.programmer_idx = Some(idx);
                                            }
                                        }
                                        if let Some(resp) = scroll_resp {
                                            resp.scroll_to_me(Some(egui::Align::Center));
                                        }
                                    })
                                    .response,
                                tips_on,
                                "Programmer",
                            );
                            // Clear stale highlight state whenever the popup is closed
                            // (Escape, outside click, item click or Enter) so reopening
                            // always starts at the currently selected item.
                            if !ui.memory(|m| m.is_popup_open(prog_popup_id)) {
                                ctx.data_mut(|d| d.remove::<usize>(prog_nav_id));
                            }

                            // Port (with Refresh), Baud, and Bit clock side-by-side.
                            ui.horizontal(|ui| {
                                tip(
                                    combo_row(ui, "Port:", "port", &self.ports, &mut self.port_idx),
                                    tips_on,
                                    "Set serial port",
                                );
                                if ui.button("Refresh").clicked() {
                                    // Remember the currently selected port before re-scanning.
                                    let saved =
                                        self.port_idx.and_then(|i| self.ports.get(i)).cloned();
                                    self.ports = list_ports();
                                    // Keep the selection if the port is still present,
                                    // otherwise fall back to the first entry (or none).
                                    self.port_idx = match saved {
                                        Some(p) => self.ports.iter().position(|x| *x == p),
                                        None => {
                                            if self.ports.is_empty() {
                                                None
                                            } else {
                                                Some(0)
                                            }
                                        }
                                    };
                                }

                                // Baud rate: editable box + compact preset dropdown
                                // (original: txtBaudRate + cmbBaudRate).
                                ui.label("Baud:");
                                let mut baud = self.baud.clone();
                                if tip(
                                    ui.add(
                                        egui::TextEdit::singleline(&mut baud)
                                            .desired_width(60.0)
                                            .hint_text("bps"),
                                    ),
                                    tips_on,
                                    "Serial baud rate (-b)",
                                )
                                .changed()
                                {
                                    self.baud = baud;
                                }
                                let baud_presets = [
                                    "9600", "19200", "38400", "57600", "115200", "230400",
                                    "250000", "500000", "1000000",
                                ];
                                egui::ComboBox::from_id_salt("baud_presets")
                                    .width(24.0)
                                    .selected_text("")
                                    .show_ui(ui, |ui| {
                                        for preset in baud_presets {
                                            // Show the unit in the dropdown but store
                                            // the bare numeric value (avrdude -b).
                                            if ui
                                                .selectable_label(false, format!("{} bps", preset))
                                                .clicked()
                                            {
                                                self.baud = preset.to_string();
                                            }
                                        }
                                    });

                                // Bit clock: editable box + compact preset dropdown
                                // (original: txtBitClock + cmbBitClock; values are -B in µs).
                                ui.label("Bit clock:");
                                let mut bitclock = self.bitclock.clone();
                                if tip(
                                    ui.add(
                                        egui::TextEdit::singleline(&mut bitclock)
                                            .desired_width(60.0)
                                            .hint_text("µs"),
                                    ),
                                    tips_on,
                                    "USB programmer bit clock (-B)",
                                )
                                .changed()
                                {
                                    self.bitclock = bitclock;
                                }
                                let bitclock_presets = [
                                    ("1.5 MHz (0.5 µs)", "0.5"),
                                    ("750 kHz (1 µs)", "1"),
                                    ("375 kHz (2 µs)", "2"),
                                    ("187.5 kHz (4 µs)", "4"),
                                    ("125 kHz (8 µs)", "8"),
                                    ("62.5 kHz (16 µs)", "16"),
                                    ("32 kHz (32 µs)", "32"),
                                    ("16 kHz (64 µs)", "64"),
                                    ("8 kHz (125 µs)", "125"),
                                    ("4 kHz (250 µs)", "250"),
                                    ("2 kHz (500 µs)", "500"),
                                    ("1 kHz (1000 µs)", "1000"),
                                    ("500 Hz (2000 µs)", "2000"),
                                ];
                                egui::ComboBox::from_id_salt("bitclock_presets")
                                    .width(24.0)
                                    .selected_text("")
                                    .show_ui(ui, |ui| {
                                        for (label, value) in bitclock_presets {
                                            // Show the classic AVRDUDESS frequency label
                                            // but store the µs (-B) value.
                                            if ui.selectable_label(false, label).clicked() {
                                                self.bitclock = value.to_string();
                                            }
                                        }
                                    });
                            });
                        });

                        // Available memory of the selected MCU (for the usage bars).
                        let avail_flash = self
                            .visible_mcus()
                            .get(self.mcu_idx.unwrap_or(0))
                            .map(|m| m.flash(&self.avrdude.mcus))
                            .unwrap_or(0);
                        let avail_eeprom = self
                            .visible_mcus()
                            .get(self.mcu_idx.unwrap_or(0))
                            .map(|m| m.eeprom(&self.avrdude.mcus))
                            .unwrap_or(0);

                        // Flash group. The response rect is captured as a
                        // drag-and-drop target (see handle_dropped_files).
                        let flash_resp = egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Flash").strong());

                            // Thin storage usage bar (AVRDUDESS 2.5 style):
                            // payload size vs. the selected MCU's flash capacity.
                            storage_bar(ui, self.flash_size, avail_flash);

                            // File path input + browse.
                            ui.horizontal(|ui| {
                                let mut path_text = self.flash_file.clone().unwrap_or_default();
                                if tip(
                                    ui.add(
                                        egui::TextEdit::singleline(&mut path_text)
                                            .desired_width((ui.available_width() - 75.0).max(100.0))
                                            .hint_text("file path"),
                                    ),
                                    tips_on,
                                    "Hex file (.hex)\nYou can also drag and drop files here",
                                )
                                .changed()
                                {
                                    self.flash_file = if path_text.is_empty() {
                                        None
                                    } else {
                                        Some(path_text)
                                    };
                                    self.update_file_sizes(true);
                                }
                                if ui.button("Browse...").clicked() {
                                    let dialog = rfd::FileDialog::new()
                                        .add_filter(
                                            "Firmware files",
                                            &["hex", "ihex", "bin", "elf", "srec", "mot", "s19"],
                                        )
                                        .add_filter("Intel Hex", &["hex", "ihex"])
                                        .add_filter("Raw binary", &["bin"])
                                        .add_filter("ELF", &["elf"])
                                        .add_filter("Motorola S-record", &["srec", "mot", "s19"])
                                        .add_filter("All files", &["*"]);
                                    self.flash_file = if self.flash_op_idx == 1 {
                                        // Read: save chip contents to a file.
                                        dialog.set_file_name("flash.hex").save_file()
                                    } else {
                                        // Write/Verify: pick an existing file.
                                        dialog.pick_file()
                                    }
                                    .map(|p| p.to_string_lossy().into_owned());
                                    self.update_file_sizes(true);
                                }
                            });

                            // Write / Read / Verify radios + Go.
                            ui.horizontal(|ui| {
                                let mut op_idx = self.flash_op_idx;
                                ui.radio_value(&mut op_idx, 0, "Write");
                                ui.radio_value(&mut op_idx, 1, "Read");
                                ui.radio_value(&mut op_idx, 2, "Verify");

                                if op_idx != self.flash_op_idx {
                                    self.flash_op_idx = op_idx;
                                }

                                let go_btn = ui.add_enabled(!task_active, egui::Button::new("Go"));
                                if tip(go_btn, tips_on, "Only write/read/verify flash").clicked() {
                                    self.run_file_op(
                                        "flash",
                                        self.flash_file.clone(),
                                        self.flash_op_idx,
                                        self.flash_fmt_idx,
                                    );
                                }
                                ui.add_space(12.0);
                                fmt_combo(ui, "flash", &mut self.flash_fmt_idx);
                            });
                        });
                        self.flash_row_rect = Some(flash_resp.response.rect);

                        // EEPROM group. The response rect is captured as a
                        // drag-and-drop target (see handle_dropped_files).
                        let eeprom_resp = egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("EEPROM").strong());

                            // Thin storage usage bar (AVRDUDESS 2.5 style):
                            // payload size vs. the selected MCU's EEPROM capacity.
                            storage_bar(ui, self.eeprom_size, avail_eeprom);

                            // File path input + browse.
                            ui.horizontal(|ui| {
                                let mut path_text = self.eeprom_file.clone().unwrap_or_default();
                                if tip(
                                    ui.add(
                                        egui::TextEdit::singleline(&mut path_text)
                                            .desired_width((ui.available_width() - 75.0).max(100.0))
                                            .hint_text("file path"),
                                    ),
                                    tips_on,
                                    "EEPROM file (.eep)\nYou can also drag and drop files here",
                                )
                                .changed()
                                {
                                    self.eeprom_file = if path_text.is_empty() {
                                        None
                                    } else {
                                        Some(path_text)
                                    };
                                    self.update_file_sizes(true);
                                }
                                if ui.button("Browse...").clicked() {
                                    let dialog = rfd::FileDialog::new()
                                        .add_filter(
                                            "EEPROM / Firmware files",
                                            &[
                                                "eep", "hex", "ihex", "bin", "elf", "srec", "mot",
                                                "s19",
                                            ],
                                        )
                                        .add_filter("EEPROM / Intel Hex", &["eep", "hex", "ihex"])
                                        .add_filter("Raw binary", &["bin"])
                                        .add_filter("ELF", &["elf"])
                                        .add_filter("Motorola S-record", &["srec", "mot", "s19"])
                                        .add_filter("All files", &["*"]);
                                    self.eeprom_file = if self.eeprom_op_idx == 1 {
                                        // Read: save chip contents to a file.
                                        dialog.set_file_name("eeprom.hex").save_file()
                                    } else {
                                        // Write/Verify: pick an existing file.
                                        dialog.pick_file()
                                    }
                                    .map(|p| p.to_string_lossy().into_owned());
                                    self.update_file_sizes(true);
                                }
                            });

                            // Write / Read / Verify radios + Go.
                            ui.horizontal(|ui| {
                                let mut op_idx = self.eeprom_op_idx;
                                ui.radio_value(&mut op_idx, 0, "Write");
                                ui.radio_value(&mut op_idx, 1, "Read");
                                ui.radio_value(&mut op_idx, 2, "Verify");
                                if op_idx != self.eeprom_op_idx {
                                    self.eeprom_op_idx = op_idx;
                                }

                                let go_btn = ui.add_enabled(!task_active, egui::Button::new("Go"));
                                if tip(go_btn, tips_on, "Only write/read/verify EEPROM").clicked() {
                                    self.run_file_op(
                                        "eeprom",
                                        self.eeprom_file.clone(),
                                        self.eeprom_op_idx,
                                        self.eeprom_fmt_idx,
                                    );
                                }
                                ui.add_space(12.0);
                                fmt_combo(ui, "eeprom", &mut self.eeprom_fmt_idx);
                            });
                        });
                        self.eeprom_row_rect = Some(eeprom_resp.response.rect);

                        // Options group: 2-column checkbox grid wired to the
                        // live option flags (original: chkForce etc.).
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Options").strong());
                            ui.columns(2, |cols| {
                                cols[0].checkbox(&mut self.opt_force, "Force (-F)");
                                cols[0]
                                    .checkbox(&mut self.opt_disable_verify, "Disable verify (-V)");
                                cols[0].checkbox(
                                    &mut self.opt_disable_flash_erase,
                                    "Disable flash erase (-D)",
                                );
                                cols[1].checkbox(
                                    &mut self.opt_erase_flash_and_eeprom,
                                    "Erase flash and EEPROM (-e)",
                                );

                                cols[1].checkbox(&mut self.opt_do_not_write, "Do not write (-n)");
                                // Verbosity combo (original: cmdVerbose, 0-4).
                                cols[1].horizontal(|ui| {
                                    ui.label("Verbose:");
                                    egui::ComboBox::from_id_salt("verbosity")
                                        .width(45.0)
                                        .selected_text(self.verbosity.to_string())
                                        .show_ui(ui, |ui| {
                                            for v in 0u8..=4 {
                                                if ui
                                                    .selectable_label(
                                                        self.verbosity == v,
                                                        v.to_string(),
                                                    )
                                                    .clicked()
                                                {
                                                    self.verbosity = v;
                                                }
                                            }
                                        });
                                });
                            });
                        });

                        // Main action row: Program! / Stop / Options / About.
                        ui.horizontal(|ui| {
                            let program_btn = ui.add_enabled(
                                !task_active,
                                egui::Button::new(egui::RichText::new("Program!").strong()),
                            );
                            if tip(
                                program_btn,
                                tips_on,
                                "Run the active Flash/EEPROM operations",
                            )
                            .clicked()
                            {
                                self.run_file_op(
                                    "flash",
                                    self.flash_file.clone(),
                                    self.flash_op_idx,
                                    self.flash_fmt_idx,
                                );
                                self.run_file_op(
                                    "eeprom",
                                    self.eeprom_file.clone(),
                                    self.eeprom_op_idx,
                                    self.eeprom_fmt_idx,
                                );
                            }

                            let stop_btn = ui.add_enabled(
                                task_active,
                                egui::Button::new("Stop").min_size(egui::vec2(60.0, 0.0)),
                            );
                            if stop_btn.clicked() {
                                self.avrdude.stop_process();
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("About").clicked() {
                                        self.about_window_open = true;
                                    }
                                    if ui.button("Options").clicked() {
                                        // Snapshot the current state so Cancel can discard
                                        // edits (original: FormOptions is modal; only OK
                                        // applies changes).
                                        self.options_snapshot = Some(OptionsSnapshot {
                                            data: self.config.data.clone(),
                                            programmer_idx: self.programmer_idx,
                                            mcu_idx: self.mcu_idx,
                                        });
                                        self.options_window_open = true;
                                    }
                                },
                            );
                        });
                    },
                );
                let _left_resp = left_resp;

                // ---- Right column: MCU, Presets, Fuses & lock bits, additional args ----
                let right_resp = ui.allocate_ui_with_layout(
                    egui::vec2(right_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        // MCU group.
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("MCU").strong());

                            // MCU selector (skips deprecated/hidden parts), stretched
                            // across the full inner width of the panel.
                            let mcu_items: Vec<String> = self
                                .visible_mcus()
                                .iter()
                                .map(|m| m.part.desc.clone())
                                .collect();
                            let mcu_text = self
                                .mcu_idx
                                .and_then(|i| mcu_items.get(i))
                                .cloned()
                                .unwrap_or_else(|| "none".to_string());
                            let mcu_nav_id = egui::Id::new("mcu_nav");
                            let mcu_popup_id =
                                ui.make_persistent_id(egui::Id::new("mcu")).with("popup");
                            tip(
                                egui::ComboBox::from_id_salt("mcu")
                                    .selected_text(mcu_text)
                                    .width(ui.available_width())
                                    .show_ui(ui, |ui| {
                                        let (commit, arrow_moved) = self.combo_popup_nav(
                                            ctx,
                                            mcu_nav_id,
                                            mcu_items.len(),
                                            self.mcu_idx,
                                        );
                                        if let Some(chosen) = commit {
                                            // The prev_mcu_idx check below runs after the
                                            // ComboBox in this same frame, so setting mcu_idx
                                            // here triggers update_file_sizes just like a click.
                                            self.mcu_idx = Some(chosen);
                                        }
                                        let nav = ctx.data_mut(|d| d.get_temp::<usize>(mcu_nav_id));
                                        let mut scroll_resp = None;
                                        for (idx, item) in mcu_items.iter().enumerate() {
                                            // Highlighted row is drawn like the selected one so
                                            // arrow-key movement is visible before Enter commits.
                                            let highlighted =
                                                nav == Some(idx) || self.mcu_idx == Some(idx);
                                            let resp = ui.selectable_label(highlighted, item);
                                            if nav == Some(idx) && arrow_moved {
                                                scroll_resp = Some(resp.clone());
                                            }
                                            if resp.clicked() {
                                                self.mcu_idx = Some(idx);
                                            }
                                        }
                                        if let Some(resp) = scroll_resp {
                                            resp.scroll_to_me(Some(egui::Align::Center));
                                        }
                                    })
                                    .response,
                                tips_on,
                                "MCU to program",
                            );
                            // Clear stale highlight state whenever the popup is closed
                            // (Escape, outside click, item click or Enter) so reopening
                            // always starts at the currently selected item.
                            if !ui.memory(|m| m.is_popup_open(mcu_popup_id)) {
                                ctx.data_mut(|d| d.remove::<usize>(mcu_nav_id));
                            }

                            // When the MCU selection changes, refresh the memory usage
                            // bars (the available space depends on the selected MCU).
                            if self.mcu_idx != self.prev_mcu_idx {
                                self.prev_mcu_idx = self.mcu_idx;
                                self.update_file_sizes(true);
                            }

                            // Flash / EEPROM sizes of the selected MCU, shown in KB
                            // (or B when under 1024 bytes).
                            let flash_label = self
                                .visible_mcus()
                                .get(self.mcu_idx.unwrap_or(0))
                                .map(|m| {
                                    format!(
                                        "Flash: {}",
                                        format_size_kb(m.flash(&self.avrdude.mcus))
                                    )
                                })
                                .unwrap_or_else(|| "Flash: Unknown".to_string());
                            let eeprom_label = self
                                .visible_mcus()
                                .get(self.mcu_idx.unwrap_or(0))
                                .map(|m| {
                                    format!(
                                        "EEPROM: {}",
                                        format_size_kb(m.eeprom(&self.avrdude.mcus))
                                    )
                                })
                                .unwrap_or_else(|| "EEPROM: Unknown".to_string());

                            // Sizes stacked on the left, Detect aligned to the right.
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(flash_label);
                                    ui.label(eeprom_label);
                                });

                                // Detect is disabled while a task runs (Stop must be used).
                                let detect_btn =
                                    ui.add_enabled(!task_active, egui::Button::new("Detect"));
                                if detect_btn.clicked() {
                                    self.detect_mcu();
                                }
                            });
                        });

                        // Presets group (original Form1 groupBox1: dropdown +
                        // Manager button only, both stretched to the column width).
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Presets").strong());

                            let preset_names: Vec<String> = self
                                .presets
                                .items()
                                .iter()
                                .map(|p| p.name.clone())
                                .collect();
                            // Preset selector stretched across the full inner width.
                            egui::ComboBox::from_id_salt("preset")
                                .selected_text(
                                    self.preset_idx
                                        .and_then(|i| preset_names.get(i))
                                        .cloned()
                                        .unwrap_or_else(|| "none".to_string()),
                                )
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for (idx, item) in preset_names.iter().enumerate() {
                                        if ui
                                            .selectable_label(self.preset_idx == Some(idx), item)
                                            .clicked()
                                        {
                                            self.preset_idx = Some(idx);
                                        }
                                    }
                                });

                            // Applying the selection immediately matches the original
                            // cmbPresets_SelectedIndexChanged (loadPresetData).
                            if self.preset_idx != self.prev_preset_idx {
                                self.prev_preset_idx = self.preset_idx;
                                if self.preset_idx.is_some() {
                                    self.load_preset();
                                }
                            }

                            // Manager button opens the preset manager dialog.
                            ui.vertical_centered(|ui| {
                                let btn_width = ui.available_width() * 0.75;
                                if ui
                                    .add_sized(
                                        [btn_width, 24.0],
                                        egui::Button::new("Preset Manager"),
                                    )
                                    .clicked()
                                {
                                    self.pm_selected = None;
                                    self.preset_manager_open = true;
                                }
                            });
                        });

                        // Fuses & lock bits group: L/H/E/LB rows on classic AVRs, or a compact
                        // 2-column grid of named registers (WDTCFG, SYSCFG0, etc.) on UPDI/XMEGA.
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Fuses & lock bits").strong());

                            let sig = self.selected_mcu_signature();
                            let mcu_name = self
                                .visible_mcus()
                                .get(self.mcu_idx.unwrap_or(0))
                                .map(|m| m.part.desc.clone())
                                .unwrap_or_default();

                            if let Some(named_regs) =
                                crate::fuse_calc::mcu_named_registers(&mcu_name, &sig)
                            {
                                // Seed factory defaults whenever the user selects a new named-fuse MCU
                                if self.named_fuses_mcu != mcu_name {
                                    self.named_fuses.clear();
                                    let use_prefix = self.fuse_hex[0].trim().starts_with("0x");
                                    for reg in named_regs {
                                        let formatted = if use_prefix {
                                            crate::fuse_calc::format_reg_hex(reg.size, reg.default)
                                        } else {
                                            format!(
                                                "{:0width$X}",
                                                reg.default,
                                                width = crate::fuse_calc::reg_hex_digits(reg.size)
                                            )
                                        };
                                        self.named_fuses.insert(reg.avrdude_name.clone(), formatted);
                                    }
                                    self.named_fuses_mcu = mcu_name.clone();
                                }

                                // Top bar for UPDI/XMEGA: Read, Write, and Set fuses
                                ui.horizontal(|ui| {
                                    let read_btn =
                                        ui.add_enabled(!task_active, egui::Button::new("Read"));
                                    if tip(read_btn, tips_on, "Read fuses now").clicked() {
                                        self.read_fuses();
                                    }
                                    let write_btn =
                                        ui.add_enabled(!task_active, egui::Button::new("Write"));
                                    if tip(write_btn, tips_on, "Write fuses now").clicked() {
                                        self.write_fuses();
                                    }
                                    ui.checkbox(&mut self.opt_set_fuses, "Set fuses");
                                });

                                // Compact 2-column grid of named registers
                                egui::Grid::new("updi_named_fuses_grid")
                                    .num_columns(2)
                                    .spacing([10.0, 4.0])
                                    .show(ui, |ui| {
                                        for (idx, reg) in named_regs.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                ui.add_sized(
                                                    [52.0, 18.0],
                                                    egui::Label::new(
                                                        egui::RichText::new(&reg.name).small(),
                                                    ),
                                                );
                                                let mut hex_text = self
                                                    .named_fuses
                                                    .get(&reg.avrdude_name)
                                                    .cloned()
                                                    .unwrap_or_else(|| {
                                                        crate::fuse_calc::format_reg_hex(
                                                            reg.size, reg.default,
                                                        )
                                                    });
                                                
                                                if ui
                                                    .add(
                                                        egui::TextEdit::singleline(&mut hex_text)
                                                            .desired_width(45.0),
                                                    )
                                                    .changed()
                                                {
                                                    self.named_fuses
                                                        .insert(reg.avrdude_name.clone(), hex_text);
                                                    self.update_cmd_line();
                                                }
                                            });
                                            if idx % 2 == 1 {
                                                ui.end_row();
                                            }
                                        }
                                    });
                            } else {
                                // --- CLASSIC AVR: L / H / E rows ---
                                // L row: input + Read/Write buttons side-by-side.
                                ui.horizontal(|ui| {
                                    ui.add_sized([20.0, 18.0], egui::Label::new("L"));
                                    let mut hex_text = self.fuse_hex[0].clone();
                                    if tip(
                                        ui.add(
                                            egui::TextEdit::singleline(&mut hex_text)
                                                .desired_width(55.0),
                                        ),
                                        tips_on,
                                        Self::FUSE_TYPES[0].description(),
                                    )
                                    .changed()
                                    {
                                        self.fuse_hex[0] = hex_text;
                                    }

                                    let read_btn =
                                        ui.add_enabled(!task_active, egui::Button::new("Read"));
                                    if tip(read_btn, tips_on, "Read fuses now").clicked() {
                                        self.read_fuses();
                                    }
                                    let write_btn =
                                        ui.add_enabled(!task_active, egui::Button::new("Write"));
                                    if tip(write_btn, tips_on, "Write fuses now").clicked() {
                                        self.write_fuses();
                                    }
                                });

                                // H row: input + Set fuses checkbox.
                                ui.horizontal(|ui| {
                                    ui.add_sized([20.0, 18.0], egui::Label::new("H"));
                                    let mut hex_text = self.fuse_hex[1].clone();
                                    if tip(
                                        ui.add(
                                            egui::TextEdit::singleline(&mut hex_text)
                                                .desired_width(55.0),
                                        ),
                                        tips_on,
                                        Self::FUSE_TYPES[1].description(),
                                    )
                                    .changed()
                                    {
                                        self.fuse_hex[1] = hex_text;
                                    }

                                    ui.checkbox(&mut self.opt_set_fuses, "Set fuses");
                                });

                                // E row: input (disabled/greyed out on 2-fuse MCUs like ATmega8)
                                let has_efuse =
                                    crate::fuse_calc::mcu_has_extended_fuse(&mcu_name, &sig);

                                ui.horizontal(|ui| {
                                    ui.add_sized([20.0, 18.0], egui::Label::new("E"));
                                    let mut hex_text = if has_efuse {
                                        self.fuse_hex[2].clone()
                                    } else {
                                        String::new()
                                    };
                                    if tip(
                                        ui.add_enabled(
                                            has_efuse,
                                            egui::TextEdit::singleline(&mut hex_text)
                                                .desired_width(55.0),
                                        ),
                                        tips_on,
                                        Self::FUSE_TYPES[2].description(),
                                    )
                                    .changed()
                                    {
                                        self.fuse_hex[2] = hex_text;
                                        self.update_cmd_line();
                                    }
                                });
                            }

                            // Lock bits exist for every mode except "none" (classic
                            // bitfields plus UPDI key8/key32 alike).
                            let has_lockbit = crate::fuse_calc::mcu_lockbit(&mcu_name, &sig).is_some();
                            if !has_lockbit {
                                self.opt_set_lock = false;
                            }

                            // LB row: input + Read/Write buttons side-by-side (MCUs with lock bits only).
                            ui.horizontal(|ui| {
                                ui.add_sized([20.0, 18.0], egui::Label::new("LB"));
                                let mut hex_text = if has_lockbit {
                                    self.fuse_hex[3].clone()
                                } else {
                                    String::new()
                                };
                                if tip(
                                    ui.add_enabled(
                                        has_lockbit,
                                        egui::TextEdit::singleline(&mut hex_text)
                                            .desired_width(75.0),
                                    ),
                                    tips_on,
                                    Self::FUSE_TYPES[3].description(),
                                )
                                .changed()
                                {
                                    self.fuse_hex[3] = hex_text;
                                }

                                let read_btn = ui.add_enabled(
                                    !task_active && has_lockbit,
                                    egui::Button::new("Read"),
                                );
                                if tip(read_btn, tips_on, "Read lock bits now").clicked() {
                                    self.read_fuses();
                                }
                                let write_btn = ui.add_enabled(
                                    !task_active && has_lockbit,
                                    egui::Button::new("Write"),
                                );
                                if tip(write_btn, tips_on, "Write lock bits now").clicked() {
                                    self.write_fuses();
                                }
                            });

                            // Set lock indented to align under the Read button above.
                            ui.horizontal(|ui| {
                                ui.add_space(24.0);
                                ui.add_enabled(
                                    has_lockbit,
                                    egui::Checkbox::new(&mut self.opt_set_lock, "Set lock"),
                                );
                            });

                            // Full-width Bit Selector button at the bottom of the panel.
                            ui.vertical_centered(|ui| {
                                if ui
                                    .add_sized(
                                        [ui.available_width() * 0.75, ui.spacing().interact_size.y],
                                        egui::Button::new("Bit Selector"),
                                    )
                                    .clicked()
                                {
                                    let mut current = std::collections::HashMap::new();
                                    if let Some(named_regs) =
                                        crate::fuse_calc::mcu_named_registers(&mcu_name, &sig)
                                    {
                                        for reg in named_regs {
                                            if let Some(hex_str) = self.named_fuses.get(&reg.avrdude_name) {
                                                let clean = hex_str
                                                    .trim()
                                                    .trim_start_matches("0x")
                                                    .trim_start_matches("0X");
                                                if let Ok(val) = u32::from_str_radix(clean, 16) {
                                                    current.insert(reg.offset, val);
                                                }
                                            }
                                        }
                                        // UPDI lock bits (key8/key32): seed from the LB row.
                                        if crate::fuse_calc::mcu_lockbit(&mcu_name, &sig).is_some() {
                                            let clean = self.fuse_hex[3]
                                                .trim()
                                                .trim_start_matches("0x")
                                                .trim_start_matches("0X");
                                            if let Ok(val) = u32::from_str_radix(clean, 16) {
                                                current.insert(crate::fuse_calc::LOCKBIT_KEY, val);
                                            }
                                        }
                                    } else {
                                        let keys = [0u8, 1u8, 2u8, crate::fuse_calc::LOCKBIT_KEY];
                                        for (i, &key) in keys.iter().enumerate() {
                                            if let Some(hex_str) = self.fuse_hex.get(i) {
                                                let clean = hex_str
                                                    .trim()
                                                    .trim_start_matches("0x")
                                                    .trim_start_matches("0X");
                                                if let Ok(val) = u32::from_str_radix(clean, 16) {
                                                    current.insert(key, val);
                                                }
                                            }
                                        }
                                    }
                                    self.fuse_calc.open_for_mcu(&mcu_name, &sig, &current);
                                }
                            });
                        });

                        // Additional command line args group.
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new("Additional command line args").strong());
                            let mut extra = self.additional_args.clone();
                            if tip(
                                ui.add(
                                    egui::TextEdit::singleline(&mut extra)
                                        .hint_text("raw avrdude arguments"),
                                ),
                                tips_on,
                                "Extra arguments passed verbatim to avrdude",
                            )
                            .changed()
                            {
                                self.additional_args = extra;
                            }
                        });
                    },
                );
                let _right_resp = right_resp;
            });

            // Read-only command preview showing the live assembled avrdude flags
            // (original: read-only txtCmdLine box). Full-width like the console
            // log, one line tall, horizontally scrollable when it overflows so
            // the whole line stays selectable/copyable.
            let full_w = ui.available_width();
            self.update_cmd_line();
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_max_width(full_w - ui.spacing().item_spacing.x * 2.0);
                let mut cmd_view: &str = &self.cmd_line;
                tip(
                    egui::ScrollArea::horizontal()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut cmd_view)
                                    .id(egui::Id::new("cmdline_preview"))
                                    .desired_width(ui.available_width())
                                    .font(egui::FontId::monospace(12.0))
                                    // singleline defaults to clip_text(true), which
                                    // caps the widget at the available width; false
                                    // expands it to the full text so the ScrollArea
                                    // can scroll/select the whole command line.
                                    .clip_text(false),
                            )
                        })
                        .inner,
                    tips_on,
                    &self.cmd_line,
                );
            });
        });
    }
}
