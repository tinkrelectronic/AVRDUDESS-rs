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

// ---------------------------------------------------------------------
// Preset Manager (FormPresetManager port)
// ---------------------------------------------------------------------
use super::{App, OPS};
use crate::avrdude::FILE_FORMATS;
use crate::config::{PresetData, Presets};

impl App {
    /// Start the "Save new preset..." flow: prompt for a name inline.
    fn pm_start_new(&mut self) {
        self.pm_prompt = Some(PmPrompt::NewName(String::new()));
    }

    /// Start the rename flow for the currently selected preset.
    fn pm_start_rename(&mut self) {
        let Some(idx) = self.pm_selected else {
            self.log.push_str("\nSelect a preset first.\n");
            return;
        };
        let name = self
            .presets
            .items()
            .get(idx)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        self.pm_prompt = Some(PmPrompt::Rename(idx, name));
    }

    /// Ask for confirmation before overwriting the selected preset with the
    /// current settings (FormPresetManager btnOverwrite_Click).
    fn pm_start_overwrite(&mut self) {
        let Some(idx) = self.pm_selected else {
            self.log.push_str("\nSelect a preset first.\n");
            return;
        };
        let name = self
            .presets
            .items()
            .get(idx)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        if name == "Default" {
            self.log.push_str("\nCan't overwrite 'Default'.\n");
            return;
        }
        self.pm_prompt = Some(PmPrompt::Confirm(
            format!("Overwrite '{}' with current settings?", name),
            PmConfirm::Overwrite(idx),
        ));
    }

    /// Ask for confirmation before deleting all checked presets (except
    /// "Default") from the export checklist.
    fn pm_start_delete(&mut self) {
        let to_delete: Vec<usize> = self
            .presets
            .items()
            .iter()
            .enumerate()
            .filter(|(_, p)| self.pm_checked.contains(p.name.as_str()) && p.name != "Default")
            .map(|(i, _)| i)
            .collect();
        if to_delete.is_empty() {
            self.log.push_str("\nNo presets selected for deletion.\n");
            return;
        }
        self.pm_prompt = Some(PmPrompt::Confirm(
            format!("Delete {} preset(s)?", to_delete.len()),
            PmConfirm::Delete(to_delete),
        ));
    }

    /// Execute a confirmed prompt action.
    fn pm_confirm(&mut self) {
        let Some(prompt) = self.pm_prompt.take() else {
            return;
        };
        match prompt {
            PmPrompt::NewName(name) => self.pm_do_new(name),
            PmPrompt::Rename(idx, name) => self.pm_do_rename(idx, name),
            PmPrompt::Confirm(_msg, action) => {
                // The message was already shown; act on Yes.
                match action {
                    PmConfirm::Overwrite(idx) => self.pm_do_overwrite(idx),
                    PmConfirm::Delete(indices) => self.pm_do_delete(indices),
                }
            }
        }
    }

    /// Cancel the current prompt without acting.
    fn pm_cancel(&mut self) {
        self.pm_prompt = None;
    }

    /// Create a new preset named `name` from the current settings (replacing
    /// any existing preset with the same name).
    fn pm_do_new(&mut self, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            self.log.push_str("\nName cannot be empty.\n");
            return;
        }
        if name == "Default" {
            self.log.push_str("\nCan't use name 'Default'.\n");
            return;
        }

        // Replace an existing preset with the same name.
        if let Some(idx) = self.presets.items().iter().position(|p| p.name == name) {
            self.presets.remove(idx);
        }

        let mut preset = self.current_preset_data(&name);
        preset.name = name.clone();
        self.presets.add(preset);
        match self.presets.save() {
            Ok(()) => self
                .log
                .push_str(&format!("\nSaved new preset '{}'.\n", name)),
            Err(e) => self
                .log
                .push_str(&format!("\nFailed to save presets: {}\n", e)),
        }
        self.pm_selected = self.presets.items().iter().position(|p| p.name == name);
    }

    /// Rename the preset at `idx` to `name` (replacing any existing preset
    /// with the same name). The target is re-located by its old name after
    /// any removal so indices stay valid.
    fn pm_do_rename(&mut self, idx: usize, name: String) {
        let name = name.trim().to_string();
        if name.is_empty() {
            self.log.push_str("\nName cannot be empty.\n");
            return;
        }
        if name == "Default" {
            self.log.push_str("\nCan't use name 'Default'.\n");
            return;
        }

        let Some(old_name) = self.presets.items().get(idx).map(|p| p.name.clone()) else {
            return;
        };
        if name == old_name {
            // No change (FormPresetManager returns silently in this case).
            return;
        }

        // Replace an existing preset with the same name.
        if let Some(existing) = self.presets.items().iter().position(|p| p.name == name) {
            self.presets.remove(existing);
        }

        // Re-locate the target by its old name (indices may have shifted).
        if let Some(pos) = self.presets.items().iter().position(|p| p.name == old_name) {
            if let Some(p) = self.presets.get_mut(pos) {
                p.name = name.clone();
            }
        }
        match self.presets.save() {
            Ok(()) => self
                .log
                .push_str(&format!("\nRenamed preset '{}' to '{}'.\n", old_name, name)),
            Err(e) => self
                .log
                .push_str(&format!("\nFailed to save presets: {}\n", e)),
        }
    }

    /// Overwrite the preset at `idx` with the current settings (keeping its name).
    fn pm_do_overwrite(&mut self, idx: usize) {
        let Some(stored) = self.presets.items().get(idx) else {
            return;
        };
        let name = stored.name.clone();

        // Capture current settings under the preset's own name.
        let preset = self.current_preset_data(&name);
        if let Some(p) = self.presets.get_mut(idx) {
            *p = preset;
        }
        match self.presets.save() {
            Ok(()) => self
                .log
                .push_str(&format!("\nOverwrote preset '{}'.\n", name)),
            Err(e) => self
                .log
                .push_str(&format!("\nFailed to save presets: {}\n", e)),
        }
    }

    /// Delete the presets at the given indices and save.
    fn pm_do_delete(&mut self, indices: Vec<usize>) {
        // Remove in reverse order so earlier indices stay valid.
        let mut sorted = indices;
        sorted.sort_unstable();
        let count = sorted.len();
        for &idx in sorted.iter().rev() {
            self.presets.remove(idx);
        }
        match self.presets.save() {
            Ok(()) => self
                .log
                .push_str(&format!("\nDeleted {} preset(s).\n", count)),
            Err(e) => self
                .log
                .push_str(&format!("\nFailed to save presets: {}\n", e)),
        }
        // Drop checked names that no longer exist.
        let names: std::collections::HashSet<String> = self
            .presets
            .items()
            .iter()
            .map(|p| p.name.clone())
            .collect();
        self.pm_checked.retain(|name| names.contains(name));
        self.pm_selected = if self.presets.items().is_empty() {
            None
        } else {
            Some(0)
        };
    }

    /// Export only the checked presets to a user-chosen file.
    fn pm_export_checked(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("XML files", &["xml"])
            .set_file_name("presets.xml")
            .save_file()
        else {
            return;
        };

        let selected: Vec<PresetData> = self
            .presets
            .items()
            .iter()
            .filter(|p| self.pm_checked.contains(p.name.as_str()))
            .cloned()
            .collect();
        let count = selected.len();

        let mut exporter = Presets::from_file(path.clone());
        exporter.set_items(selected);
        match exporter.save() {
            Ok(()) => self.log.push_str(&format!(
                "\nExported {} preset(s) to {}.\n",
                count,
                path.display()
            )),
            Err(e) => self.log.push_str(&format!("\nExport failed: {}\n", e)),
        }
    }

    /// Import presets from a user-chosen file (same logic as the main window's
    /// Import button, with hex-timestamp collision renaming).
    fn pm_import(&mut self) {
        self.import_presets();
    }

    // Preset Manager window (FormPresetManager port). The window holds a
    // mutable borrow of `preset_manager_open`, so actions are deferred
    // until after it is shown.
    pub(super) fn show_preset_manager_window(&mut self, ctx: &egui::Context) {
        if self.preset_manager_open {
            let mut action: Option<PmWindowAction> = None;

            egui::Window::new("Preset Manager")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut self.preset_manager_open)
                .default_size([420.0, 420.0])
                .show(ctx, |ui| {
                    // Preset selector (target for Rename/Overwrite). Blank until a
                    // preset is picked, like the original's SelectedIndex = -1.
                    let preset_names: Vec<String> = self
                        .presets
                        .items()
                        .iter()
                        .map(|p| p.name.clone())
                        .collect();
                    egui::ComboBox::from_id_salt("pm_preset")
                        .selected_text(
                            self.pm_selected
                                .and_then(|i| preset_names.get(i))
                                .cloned()
                                .unwrap_or_default(),
                        )
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (idx, item) in preset_names.iter().enumerate() {
                                if ui
                                    .selectable_label(self.pm_selected == Some(idx), item)
                                    .clicked()
                                {
                                    self.pm_selected = Some(idx);
                                }
                            }
                        });

                    // Rename/Overwrite on the left, Save new preset... on the right.
                    ui.horizontal(|ui| {
                        if ui.button("Rename").clicked() {
                            action = Some(PmWindowAction::StartRename);
                        }
                        if ui.button("Overwrite").clicked() {
                            action = Some(PmWindowAction::StartOverwrite);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Save new preset...").clicked() {
                                action = Some(PmWindowAction::StartNew);
                            }
                        });
                    });

                    // Inline prompt (text input for New/Rename, or confirmation).
                    // Bind the text edit to the stored prompt itself; cloning it
                    // would discard typed characters on every repaint.
                    if let Some(prompt) = &mut self.pm_prompt {
                        match prompt {
                            PmPrompt::NewName(name) | PmPrompt::Rename(_, name) => {
                                ui.horizontal(|ui| {
                                    ui.label("Name:");
                                    ui.add(egui::TextEdit::singleline(name));
                                    if ui.button("OK").clicked() {
                                        action = Some(PmWindowAction::SubmitPrompt(name.clone()));
                                    }
                                    if ui.button("Cancel").clicked() {
                                        action = Some(PmWindowAction::CancelPrompt);
                                    }
                                });
                            }
                            PmPrompt::Confirm(msg, _) => {
                                ui.horizontal(|ui| {
                                    ui.label(msg.as_str());
                                    if ui.button("Yes").clicked() {
                                        action = Some(PmWindowAction::ConfirmYes);
                                    }
                                    if ui.button("No").clicked() {
                                        action = Some(PmWindowAction::CancelPrompt);
                                    }
                                });
                            }
                        }
                    }

                    // Export/Import/Delete group box (original groupBox1): the
                    // checklist with its buttons inside the group frame, stretched
                    // to the full dialog width.
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(egui::RichText::new("Export/Import/Delete").strong());

                        // Export checklist (checked names are stored in pm_checked).
                        // auto_shrink([false, false]) keeps it at the full group
                        // width instead of shrink-wrapping to the checkbox rows.
                        egui::ScrollArea::vertical()
                            .id_salt("pm_export_scroll")
                            .auto_shrink([false, false])
                            .max_height(200.0)
                            .show(ui, |ui| {
                                for p in self.presets.items() {
                                    let mut checked = self.pm_checked.contains(p.name.as_str());
                                    if ui.checkbox(&mut checked, &p.name).changed() {
                                        if checked {
                                            self.pm_checked.insert(p.name.clone());
                                        } else {
                                            self.pm_checked.remove(&p.name);
                                        }
                                    }
                                }
                            });

                        ui.horizontal(|ui| {
                            if ui.button("Export").clicked() {
                                action = Some(PmWindowAction::DoExport);
                            }
                            if ui.button("Import").clicked() {
                                action = Some(PmWindowAction::DoImport);
                            }
                            if ui.button("Delete").clicked() {
                                action = Some(PmWindowAction::StartDelete);
                            }
                        });
                    });

                    // Full-width Close button at the bottom.
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Close"),
                        )
                        .clicked()
                    {
                        action = Some(PmWindowAction::Close);
                    }
                });

            // Execute deferred actions.
            match action {
                Some(PmWindowAction::StartNew) => self.pm_start_new(),
                Some(PmWindowAction::StartRename) => self.pm_start_rename(),
                Some(PmWindowAction::StartOverwrite) => self.pm_start_overwrite(),
                Some(PmWindowAction::StartDelete) => self.pm_start_delete(),
                Some(PmWindowAction::SubmitPrompt(name)) => match self.pm_prompt.take() {
                    Some(PmPrompt::NewName(_)) => self.pm_do_new(name),
                    Some(PmPrompt::Rename(idx, _)) => self.pm_do_rename(idx, name),
                    _ => {}
                },
                Some(PmWindowAction::ConfirmYes) => self.pm_confirm(),
                Some(PmWindowAction::CancelPrompt) => self.pm_cancel(),
                Some(PmWindowAction::DoImport) => self.pm_import(),
                Some(PmWindowAction::DoExport) => self.pm_export_checked(),
                Some(PmWindowAction::Close) => self.preset_manager_open = false,
                None => {}
            }
        }
    }
    /// Build a `PresetData` capturing the current UI state under `name`.
    /// Selections are mapped back from filtered display indices to real IDs.
    pub(super) fn current_preset_data(&self, name: &str) -> PresetData {
        let mcu_id = self
            .visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.id().to_string())
            .unwrap_or_default();
        let prog_id = self
            .visible_programmers()
            .get(self.programmer_idx.unwrap_or(0))
            .map(|p| p.id().to_string())
            .unwrap_or_default();
        let port = self
            .port_idx
            .and_then(|i| self.ports.get(i))
            .cloned()
            .unwrap_or_default();

        let mut preset = PresetData::new(name);
        preset.programmer = prog_id;
        preset.mcu = mcu_id;
        preset.port = port;
        preset.baud = self.baud.clone();
        preset.bitclock = self.bitclock.clone();
        preset.flash_file = self.flash_file.clone().unwrap_or_default();
        preset.eeprom_file = self.eeprom_file.clone().unwrap_or_default();
        preset.flash_op = OPS[self.flash_op_idx].1.to_string();
        preset.eeprom_op = OPS[self.eeprom_op_idx].1.to_string();
        preset.flash_format = FILE_FORMATS[self.flash_fmt_idx].ext.to_string();
        preset.eeprom_format = FILE_FORMATS[self.eeprom_fmt_idx].ext.to_string();
        preset.force = self.opt_force;
        preset.disable_verify = self.opt_disable_verify;
        preset.disable_flash_erase = self.opt_disable_flash_erase;
        preset.erase_flash_and_eeprom = self.opt_erase_flash_and_eeprom;
        preset.do_not_write = self.opt_do_not_write;
        preset.additional = self.additional_args.clone();
        // Fuses / lock bits / verbosity (original: makePresetData captures
        // txtLFuse/txtHFuse/txtEFuse/txtLock, cbSetFuses/cbSetLock, cmdVerbose).
        preset.lfuse = self.fuse_hex[0].clone();
        preset.hfuse = self.fuse_hex[1].clone();
        preset.efuse = self.fuse_hex[2].clone();
        preset.lock_bits = self.fuse_hex[3].clone();
        preset.set_fuses = self.opt_set_fuses;
        preset.set_lock = self.opt_set_lock;
        preset.verbosity = self.verbosity;
        preset
    }

    /// Apply the selected preset to the current UI state.
    pub(super) fn load_preset(&mut self) {
        let Some(idx) = self.preset_idx else {
            self.log.push_str("\nSelect a preset first.\n");
            return;
        };
        // Start from a fresh default and copy the preset's fields in, so any
        // fields added later keep their defaults instead of stale values.
        let Some(stored) = self.presets.items().get(idx) else {
            return;
        };
        let mut preset = PresetData::default();
        preset.copy_from(stored);

        // Programmer / MCU by ID (indices refer to the filtered lists).
        if !preset.programmer.is_empty() {
            self.programmer_idx = self
                .visible_programmers()
                .iter()
                .position(|p| p.id() == preset.programmer);
        }
        if !preset.mcu.is_empty() {
            self.mcu_idx = self
                .visible_mcus()
                .iter()
                .position(|m| m.id() == preset.mcu);
        }
        if !preset.port.is_empty() {
            self.port_idx = self.ports.iter().position(|p| *p == preset.port);
        }

        // Baud rate / bit clock (original: loadPresetData).
        self.baud = preset.baud.clone();
        self.bitclock = preset.bitclock.clone();

        // File paths and operations/formats.
        self.flash_file = if preset.flash_file.is_empty() {
            None
        } else {
            Some(preset.flash_file)
        };
        self.eeprom_file = if preset.eeprom_file.is_empty() {
            None
        } else {
            Some(preset.eeprom_file)
        };
        self.flash_op_idx = OPS
            .iter()
            .position(|&(_, f)| f == preset.flash_op)
            .unwrap_or(0);
        self.eeprom_op_idx = OPS
            .iter()
            .position(|&(_, f)| f == preset.eeprom_op)
            .unwrap_or(0);
        self.flash_fmt_idx = FILE_FORMATS
            .iter()
            .position(|f| f.ext == preset.flash_format)
            .unwrap_or(0);
        self.eeprom_fmt_idx = FILE_FORMATS
            .iter()
            .position(|f| f.ext == preset.eeprom_format)
            .unwrap_or(0);

        // Option flags + extra args (original: loadPresetData restores them).
        self.opt_force = preset.force;
        self.opt_disable_verify = preset.disable_verify;
        self.opt_disable_flash_erase = preset.disable_flash_erase;
        self.opt_erase_flash_and_eeprom = preset.erase_flash_and_eeprom;
        self.opt_do_not_write = preset.do_not_write;
        self.additional_args = preset.additional.clone();

        self.log
            .push_str(&format!("\nLoaded preset '{}'.\n", preset.name));
    }

    /// Import presets from a user-chosen file (FormPresetManager import).
    pub(super) fn import_presets(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("XML files", &["xml"])
            .pick_file()
        else {
            return;
        };

        let mut imported = Presets::from_file(path.clone());
        if let Err(e) = imported.load() {
            self.log.push_str(&format!("\nImport failed: {}\n", e));
            return;
        }

        // If an imported preset name already exists, append a hex timestamp
        // suffix to avoid clobbering (FormPresetManager.cs btnImport_Click).
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);

        let mut renamed = Vec::new();
        for mut p in imported.items().to_vec() {
            if self.presets.items().iter().any(|x| x.name == p.name) {
                let old_name = p.name.clone();
                p.name = format!("{} {:X}", old_name, stamp);
                self.log.push_str(&format!(
                    "\nImporting preset '{}' already exists; renaming to '{}'.\n",
                    old_name, p.name
                ));
            }
            renamed.push(p);
        }
        self.presets.extend(renamed);

        match self.presets.save() {
            Ok(()) => self.log.push_str("\nImport complete.\n"),
            Err(e) => self
                .log
                .push_str(&format!("\nFailed to save presets: {}\n", e)),
        }
    }

    /// Copy the current UI state into `config.data.previous_settings` so it
    /// can be restored on the next launch (Form1.cs SaveSettings behavior).
    /// When "use previous settings" is off, store an empty preset instead
    /// (original: Form1_FormClosing saves makePresetData("") only when
    /// usePreviousSettings is on, otherwise a fresh PresetData).
    pub(super) fn sync_previous_settings(&mut self) {
        if self.config.data.use_previous_settings {
            let preset = self.current_preset_data("previous");
            self.config.data.previous_settings = preset;
        } else {
            self.config.data.previous_settings = PresetData::default();
        }
    }
}

/// Inline prompt shown inside the preset manager window, replacing the
/// original modal text-input and confirmation dialogs.
#[derive(Clone)]
pub enum PmPrompt {
    /// "Save new preset..." — waiting for a name.
    NewName(String),
    /// "Rename" of the preset at this index — waiting for a new name.
    Rename(usize, String),
    /// Confirmation before a destructive action: message + what to do on Yes.
    Confirm(String, PmConfirm),
}

/// The destructive action confirmed by `PmPrompt::Confirm`.
#[derive(Clone)]
pub enum PmConfirm {
    /// Overwrite the preset at this index with the current settings.
    Overwrite(usize),
    /// Delete these preset indices (from the export checklist).
    Delete(Vec<usize>),
}

/// Deferred actions from the Preset Manager window, executed after the window
/// builder releases its borrow of `preset_manager_open`.
enum PmWindowAction {
    StartNew,
    StartRename,
    StartOverwrite,
    StartDelete,
    SubmitPrompt(String),
    ConfirmYes,
    CancelPrompt,
    DoImport,
    DoExport,
    Close,
}
