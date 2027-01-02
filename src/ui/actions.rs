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
    /// Build `-p/-c/-P ... -U <mem>:<op>:"<file>":<fmt>` and launch avrdude.
    pub(super) fn run_file_op(
        &mut self,
        memory: &str,
        file: Option<String>,
        op_idx: usize,
        fmt_idx: usize,
    ) {
        let Some(file) = file else {
            self.log.push_str("\nNo file selected.\n");
            return;
        };
        // Map the filtered display indices back to actual IDs.
        let mcu_id = self
            .visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.id().to_string());
        let prog_id = self
            .visible_programmers()
            .get(self.programmer_idx.unwrap_or(0))
            .map(|p| p.id().to_string());
        let port = self.port_idx.and_then(|i| self.ports.get(i)).cloned();

        if mcu_id.is_none() || prog_id.is_none() {
            self.log.push_str("\nSelect a programmer and MCU first.\n");
            return;
        }
        let Some(port) = port else {
            self.log.push_str("\nSelect a port first.\n");
            return;
        };

        let op = OPS[op_idx].1;
        let fmt = FILE_FORMATS[fmt_idx].ext;
        let mut args = format!("-p {} -c {} -P {}", mcu_id.unwrap(), prog_id.unwrap(), port);
        self.push_speed_args(&mut args);
        self.push_option_flags(&mut args);
        args.push_str(&format!(" -U {}:{}:\"{}\":{}", memory, op, file, fmt));

        self.pending_file_op = Some((memory.to_string(), op_idx));
        self.loading = true;
        if !self.avrdude.launch(TaskKind::FileOp, &args) {
            self.loading = false;
            self.pending_file_op = None;
            self.log.push_str("\nFailed to start avrdude.\n");
        }
    }

    /// Append `-b` (baud rate) and `-B` (bit clock) to an avrdude argument
    /// string when they are set (original: CmdLine.generateMain adds these for
    /// every operation, including detect and fuse reads/writes).
    pub(super) fn push_speed_args(&self, args: &mut String) {
        let baud = self.baud.trim();
        if !baud.is_empty() {
            args.push_str(&format!(" -b {}", baud));
        }
        let bitclock = self.bitclock.trim();
        if !bitclock.is_empty() {
            args.push_str(&format!(" -B {}", bitclock));
        }
    }

    /// Append the live option flags (-F/-V/-D/-e/-n/-v) and any raw extra
    /// arguments to an avrdude argument string (original: CmdLine.generateMain
    /// appends chkForce/chkDisableVerify/... and txtAdditional). The extra
    /// args are appended verbatim; avrdude's arg splitter honours quotes.
    pub(super) fn push_option_flags(&self, args: &mut String) {
        if self.opt_force {
            args.push_str(" -F");
        }
        if self.opt_disable_verify {
            args.push_str(" -V");
        }
        if self.opt_disable_flash_erase {
            args.push_str(" -D");
        }
        if self.opt_erase_flash_and_eeprom {
            args.push_str(" -e");
        }
        if self.opt_do_not_write {
            args.push_str(" -n");
        }
        // Original: CmdLine adds one -v per verbosity level (0-4).
        for _ in 0..self.verbosity {
            args.push_str(" -v");
        }
        let extra = self.additional_args.trim();
        if !extra.is_empty() {
            args.push(' ');
            args.push_str(extra);
        }
    }

    /// Regenerate the command-line preview string from the current UI state
    /// (original: CmdLine.generate(), called on every control change and shown
    /// in the read-only txtCmdLine box). Options are only included when set,
    /// matching generateMain/generate().
    pub(super) fn update_cmd_line(&mut self) {
        let mcu_id = self
            .visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.id().to_string());
        let prog_id = self
            .visible_programmers()
            .get(self.programmer_idx.unwrap_or(0))
            .map(|p| p.id().to_string());
        let port = self.port_idx.and_then(|i| self.ports.get(i)).cloned();

        let mut parts: Vec<String> = Vec::new();
        if let Some(mcu) = &mcu_id {
            parts.push("-p".to_string());
            parts.push(mcu.clone());
        }
        if let Some(prog) = &prog_id {
            parts.push("-c".to_string());
            parts.push(prog.clone());
        }
        if let Some(port) = &port {
            parts.push("-P".to_string());
            parts.push(port.clone());
        }
        // Baud rate / bit clock (original: generateMain adds -b/-B when set).
        let baud = self.baud.trim();
        if !baud.is_empty() {
            parts.push("-b".to_string());
            parts.push(baud.to_string());
        }
        let bitclock = self.bitclock.trim();
        if !bitclock.is_empty() {
            parts.push("-B".to_string());
            parts.push(bitclock.to_string());
        }
        // Option flags + raw extra args (original: generateMain appends them).
        let mut opts = String::new();
        self.push_option_flags(&mut opts);
        for tok in opts.split_whitespace() {
            parts.push(tok.to_string());
        }
        if let Some(file) = &self.flash_file {
            parts.push(format!(
                "-U flash:{}:\"{}\":{}",
                OPS[self.flash_op_idx].1, file, FILE_FORMATS[self.flash_fmt_idx].ext
            ));
        }
        if let Some(file) = &self.eeprom_file {
            parts.push(format!(
                "-U eeprom:{}:\"{}\":{}",
                OPS[self.eeprom_op_idx].1, file, FILE_FORMATS[self.eeprom_fmt_idx].ext
            ));
        }
        if self.opt_set_fuses {
            let sig = self.selected_mcu_signature();
            let mcu_name = self
                .visible_mcus()
                .get(self.mcu_idx.unwrap_or(0))
                .map(|m| m.part.desc.as_str())
                .unwrap_or_default();

            if let Some(named_regs) = crate::fuse_calc::mcu_named_registers(mcu_name, &sig) {
                for reg in named_regs {
                    if let Some(hex_str) = self.named_fuses.get(&reg.avrdude_name) {
                        let raw = hex_str
                            .trim()
                            .trim_start_matches("0x")
                            .trim_start_matches("0X");
                        if !raw.is_empty() {
                            // avrdude memory name comes straight from the fuse DB (e.g. `wdtcfg`, `fuse0`).
                            parts.push(format!("-U {}:w:0x{}:m", reg.avrdude_name, raw));
                        }
                    }
                }
            } else {
                let has_efuse = crate::fuse_calc::mcu_has_extended_fuse(mcu_name, &sig);
                let fuse_names = ["lfuse", "hfuse", "efuse"];
                for (i, mem_name) in fuse_names.iter().enumerate() {
                    if i == 2 && !has_efuse {
                        continue;
                    }
                    let raw = self.fuse_hex[i]
                        .trim()
                        .trim_start_matches("0x")
                        .trim_start_matches("0X");
                    if !raw.is_empty() {
                        parts.push(format!("-U {}:w:0x{}:m", mem_name, raw));
                    }
                }
            }
        }

        if self.opt_set_lock {
            let sig = self.selected_mcu_signature();
            let mcu_name = self
                .visible_mcus()
                .get(self.mcu_idx.unwrap_or(0))
                .map(|m| m.part.desc.as_str())
                .unwrap_or_default();

            if let Some(lock_reg) = crate::fuse_calc::mcu_lockbit(mcu_name, &sig) {
                let raw = self.fuse_hex[3]
                    .trim()
                    .trim_start_matches("0x")
                    .trim_start_matches("0X");
                if !raw.is_empty() {
                    parts.push(format!("-U {}:w:0x{}:m", lock_reg.avrdude_name, raw));
                }
            }
        }

        self.cmd_line = parts.join(" ");
    }

    // ---------------------------------------------------------------------
    // Part filtering (hidden lists from Options)
    // ---------------------------------------------------------------------

    /// Programmers shown in the main list: not deprecated and not hidden by
    /// the user in the Options window.
    pub(super) fn visible_programmers(&self) -> Vec<&crate::avrdude::Programmer> {
        self.avrdude
            .programmers
            .iter()
            .filter(|p| !p.part.ignore && !self.config.data.hidden_programmers.contains(p.id()))
            .collect()
    }

    /// MCUs shown in the main list: not deprecated and not hidden by the user
    /// in the Options window.
    pub(super) fn visible_mcus(&self) -> Vec<&crate::avrdude::Mcu> {
        self.avrdude
            .mcus
            .iter()
            .filter(|m| !m.part.ignore && !self.config.data.hidden_mcus.contains(m.id()))
            .collect()
    }

    // ---------------------------------------------------------------------
    // Fuse bits (FormFuseSelector port)
    // ---------------------------------------------------------------------

    /// Signature of the currently selected MCU (empty string if none).
    pub(super) fn selected_mcu_signature(&self) -> String {
        self.visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.signature(&self.avrdude.mcus))
            .unwrap_or_default()
    }

    /// Build the `-p <mcu> -c <prog> -P <port>` prefix for fuse operations.
    /// Returns `None` if a selection is missing.
    pub(super) fn fuse_base_args(&self) -> Option<String> {
        let mcu_id = self
            .avrdude
            .mcus
            .iter()
            .filter(|m| !m.part.ignore)
            .nth(self.mcu_idx.unwrap_or(0))
            .map(|m| m.id().to_string())?;
        let prog_id = self
            .avrdude
            .programmers
            .iter()
            .filter(|p| !p.part.ignore)
            .nth(self.programmer_idx.unwrap_or(0))
            .map(|p| p.id().to_string())?;
        let port = self.port_idx.and_then(|i| self.ports.get(i))?.clone();
        let mut args = format!("-p {} -c {} -P {}", mcu_id, prog_id, port);
        self.push_speed_args(&mut args);
        self.push_option_flags(&mut args);
        Some(args)
    }

    /// The four fuse/lock types in display order (lfuse, hfuse, efuse, lock).
    pub(super) const FUSE_TYPES: [FuseLockType; 4] = [
        FuseLockType::Lfuse,
        FuseLockType::Hfuse,
        FuseLockType::Efuse,
        FuseLockType::Lock,
    ];

    /// Read the fuse/lock values from the device (non-blocking; results are
    /// applied in `handle_task_finished` when the process completes).
    pub(super) fn read_fuses(&mut self) {
        let Some(mut args) = self.fuse_base_args() else {
            self.log
                .push_str("\nSelect a programmer, MCU and port first.\n");
            return;
        };

        let sig = self.selected_mcu_signature();
        let mcu_name = self
            .visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.part.desc.as_str())
            .unwrap_or_default();

        if let Some(named_regs) = crate::fuse_calc::mcu_named_registers(mcu_name, &sig) {
            for reg in named_regs {
                args.push_str(&format!(" -U {}:r:-:h", reg.avrdude_name));
            }
            // UPDI lock bits (key8/key32): read them alongside the fuses.
            if let Some(lock_reg) = crate::fuse_calc::mcu_lockbit(mcu_name, &sig) {
                args.push_str(&format!(" -U {}:r:-:h", lock_reg.avrdude_name));
            }
        } else {
            for t in Self::FUSE_TYPES {
                args.push_str(&format!(" -U {}", t.read_arg()));
            }
        }

        self.launch_task(TaskKind::FuseRead, &args);
    }

    /// Write the current hex fuse/lock values to the device.
    pub(super) fn write_fuses(&mut self) {
        let Some(mut args) = self.fuse_base_args() else {
            self.log
                .push_str("\nSelect a programmer, MCU and port first.\n");
            return;
        };

        let sig = self.selected_mcu_signature();
        let mcu_name = self
            .visible_mcus()
            .get(self.mcu_idx.unwrap_or(0))
            .map(|m| m.part.desc.as_str())
            .unwrap_or_default();

        if let Some(named_regs) = crate::fuse_calc::mcu_named_registers(mcu_name, &sig) {
            for reg in named_regs {
                let raw = self
                    .named_fuses
                    .get(&reg.avrdude_name)
                    .map(|s| s.trim())
                    .unwrap_or_default();
                let digits = if raw.len() >= 2 && raw[..2].eq_ignore_ascii_case("0x") {
                    &raw[2..]
                } else {
                    raw
                };
                let Ok(val) = u32::from_str_radix(digits, 16) else {
                    self.log
                        .push_str(&format!("\nInvalid hex value for {}.\n", reg.name));
                    return;
                };
                args.push_str(&format!(
                    " -U {}:w:0x{:0width$X}:m",
                    reg.avrdude_name,
                    val,
                    width = crate::fuse_calc::reg_hex_digits(reg.size)
                ));
            }
            // UPDI lock bits (key8/key32): write the LB row value.
            if let Some(lock_reg) = crate::fuse_calc::mcu_lockbit(mcu_name, &sig) {
                let raw = self.fuse_hex[3].trim();
                let digits = if raw.len() >= 2 && raw[..2].eq_ignore_ascii_case("0x") {
                    &raw[2..]
                } else {
                    raw
                };
                if !digits.is_empty() {
                    let Ok(val) = u32::from_str_radix(digits, 16) else {
                        self.log
                            .push_str("\nInvalid hex value for lock bits.\n");
                        return;
                    };
                    args.push_str(&format!(
                        " -U {}:w:0x{:0width$X}:m",
                        lock_reg.avrdude_name,
                        val,
                        width = crate::fuse_calc::reg_hex_digits(lock_reg.size)
                    ));
                }
            }
        } else {
            // Check how many classic fuse bytes this MCU actually has (1 for ATtiny4/20, 2 for ATtiny85/ATmega8, 3 for ATmega328)
             let fuse_count = crate::fuse_calc::FuseCalcModal::find_mcu(mcu_name, &sig)
    .map(|def| def.registers.len().max(1))
    .unwrap_or(Self::FUSE_TYPES.len());

                        // Build one -U per supported type with the edited hex value.
            for (i, t) in Self::FUSE_TYPES.iter().enumerate().take(fuse_count) {
                let v = self.fuse_hex[i].trim().to_uppercase();
                // Strip a leading 0x/0X prefix case-insensitively before parsing.
                let digits = if v.len() >= 2 && v[..2].eq_ignore_ascii_case("0x") {
                    &v[2..]
                } else {
                    &v
                };
                let Ok(val) = u8::from_str_radix(digits, 16) else {
                    self.log
                        .push_str(&format!("\nInvalid hex value for {}.\n", t.description()));
                    return;
                };

                if i == 0 && fuse_count == 1 {
                    args.push_str(&format!(" -U fuse:w:0x{:02X}:m", val));
                } else {
                    // Normalize to two uppercase digits so write_arg always emits e.g. 0xE1.
                    args.push_str(&format!(" -U {}", t.write_arg(&format!("{:02X}", val))));
                }
            }
        }

        self.launch_task(TaskKind::FuseWrite, &args);
    }

    /// Launch a non-blocking avrdude task of the given kind. Shared by the
    /// Detect button and the fuse window's Read button so both stream output
    /// into the log without freezing the UI (original: Avrdude.runAsync).
    pub(super) fn launch_task(&mut self, kind: TaskKind, args: &str) {
        self.loading = true;
        if !self.avrdude.launch(kind, args) {
            self.loading = false;
            self.log.push_str("\nFailed to start avrdude.\n");
        }
    }

    // ---------------------------------------------------------------------
    // Memory usage (avr-size + usage bars, Form1.memoryUsageBar port)
    // ---------------------------------------------------------------------

    /// Run avr-size on the selected flash/EEPROM files and update their sizes.
    /// Logs a usage line for each valid file, mirroring the console output of
    /// memoryUsageBar() in the original: "<name>: <size> / <avail> Bytes
    /// (<perc>%)[!]".
    /// `log_usage` controls whether the usage line is appended to the log.
    /// The original passes onlyRedraw=true when Options closes, so no logging there.
    pub(super) fn update_file_sizes(&mut self, log_usage: bool) {
        // Selected MCU provides the available space (with parent fallback).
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

        // Flash file.
        if let Some(file) = self.flash_file.clone() {
            self.flash_size = payload_size(&file);
            if log_usage && self.flash_size > 0 {
                Self::log_usage(
                    &mut self.log,
                    &file_name(&file),
                    self.flash_size,
                    avail_flash,
                );
            }
        } else {
            self.flash_size = 0;
        }

        // EEPROM file.
        if let Some(file) = self.eeprom_file.clone() {
            self.eeprom_size = payload_size(&file);
            if log_usage && self.eeprom_size > 0 {
                Self::log_usage(
                    &mut self.log,
                    &file_name(&file),
                    self.eeprom_size,
                    avail_eeprom,
                );
            }
        } else {
            self.eeprom_size = 0;
        }
    }

    /// Append the usage line for one file to the log (memoryUsageBar's info).
    pub(super) fn log_usage(log: &mut String, name: &str, size: u64, available: i32) {
        let perc = if available > 0 {
            size as f32 / available as f32 * 100.0
        } else {
            0.0
        };
        let out_of_space = size as i64 > available as i64;
        let flag = if out_of_space { " [!]" } else { "" };
        log.push_str(&format!(
            "\n{}: {} / {} Bytes ({:.2}%){}\n",
            name,
            format_thousands(size as i32),
            format_thousands(available),
            perc,
            flag
        ));
    }

    /// Handle files dropped onto the window (original: event_DragDrop on the
    /// Flash/EEPROM group boxes). Each dropped file is routed to the row under
    /// the pointer; otherwise the file extension decides (.hex -> Flash,
    /// .eep -> EEPROM). Files with an unknown extension are ignored.
    pub(super) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }

        let pointer_pos = ctx.input(|i| i.pointer.latest_pos());
        for path in &dropped {
            let name = path.to_string_lossy().into_owned();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            // Route by pointer position over the rows (original behavior).
            let target = if let Some(pos) = pointer_pos {
                if self.flash_row_rect.map_or(false, |r| r.contains(pos)) {
                    "flash"
                } else if self.eeprom_row_rect.map_or(false, |r| r.contains(pos)) {
                    "eeprom"
                } else {
                    // Fallback: decide by extension.
                    match ext.as_str() {
                        "hex" => "flash",
                        "eep" => "eeprom",
                        _ => "",
                    }
                }
            } else {
                match ext.as_str() {
                    "hex" => "flash",
                    "eep" => "eeprom",
                    _ => "",
                }
            };

            match target {
                "flash" => {
                    self.flash_file = Some(name.clone());
                    self.update_file_sizes(true);
                    self.log
                        .push_str(&format!("Dropped {} into Flash.\n", name));
                }
                "eeprom" => {
                    self.eeprom_file = Some(name.clone());
                    self.update_file_sizes(true);
                    self.log
                        .push_str(&format!("Dropped {} into EEPROM.\n", name));
                }
                _ => {
                    self.log.push_str(&format!(
                        "Ignored dropped file (unsupported type): {}\n",
                        name
                    ));
                }
            }
        }
    }

    /// Detect the MCU connected to the selected programmer/port by reading
    /// its signature (btnDetect_Click + Avrdude.detectMCU). Uses `-p m8` as
    /// a placeholder since avrdude requires a part name; the real part is
    /// identified from the returned signature. Non-blocking: the signature
    /// is parsed in `handle_task_finished` when the process completes, so an
    /// unresponsive port can never freeze the UI.
    pub(super) fn detect_mcu(&mut self) {
        let prog_id = self
            .visible_programmers()
            .get(self.programmer_idx.unwrap_or(0))
            .map(|p| p.id().to_string());
        let port = self.port_idx.and_then(|i| self.ports.get(i)).cloned();

        let Some(prog_id) = prog_id else {
            self.log.push_str("\nSelect a programmer first.\n");
            return;
        };
        let Some(port) = port else {
            self.log.push_str("\nSelect a port first.\n");
            return;
        };

        self.log.push_str("\nDetecting MCU...\n");
        // avrdude needs -p to work, so use m8 as a placeholder (genReadSig).
        let mut args = format!("-c {} -P {} -p m8", prog_id, port);
        self.push_speed_args(&mut args);
        self.push_option_flags(&mut args);
        self.launch_task(TaskKind::DetectMcu, &args);
    }

    /// Apply the result of a completed task: parse the signature for
    /// DetectMcu or the fuse values for FuseRead (the original does this in
    /// its async completion callbacks). Called from the poll loop when a
    /// `Finished` event arrives.
    pub(super) fn handle_task_finished(
        &mut self,
        kind: TaskKind,
        out: &crate::avrdude::ProcessOutput,
    ) {
        match kind {
            TaskKind::DetectMcu => {
                let signature = crate::avrdude::Avrdude::parse_signature(out);
                if signature.is_empty() {
                    self.log.push_str("Unable to detect MCU.\n");
                    return;
                }

                // Match the signature against known MCUs, skipping combo chips
                // that share a signature with their standalone part.
                let matched = self.avrdude.mcus.iter().find(|m| {
                    m.signature(&self.avrdude.mcus) == signature && !m.ignore_on_detect()
                });

                match matched {
                    Some(m) => {
                        self.log
                            .push_str(&format!("Detected {} = {}\n", signature, m.part.desc));
                        // Select the detected MCU in the filtered combo list.
                        let visible: Vec<&crate::avrdude::Mcu> = self.visible_mcus();
                        self.mcu_idx = visible.iter().position(|v| v.id() == m.id());
                    }
                    None => {
                        self.log
                            .push_str(&format!("Unknown signature {}\n", signature));
                    }
                }
            }
            TaskKind::FuseRead => {
                let sig = self.selected_mcu_signature();
                let mcu_name = self
                    .visible_mcus()
                    .get(self.mcu_idx.unwrap_or(0))
                    .map(|m| m.part.desc.as_str())
                    .unwrap_or_default();

                // Named-fuse parts (ATxmega/TPI/UPDI): read_fuses issued one -U
                // per register plus the lock bit, so map the values back by
                // avrdude_name instead of positionally indexing FUSE_TYPES.
                if let Some(def) = crate::fuse_calc::FuseCalcModal::find_mcu(&mcu_name, &sig) {
                    if !crate::fuse_calc::uses_lhe_fuses(def) {
                        // Expected read order: registers (sorted by offset), then lock.
                        let mut expected: Vec<(&str, bool)> = def
                            .registers
                            .iter()
                            .map(|r| (r.avrdude_name.as_str(), false))
                            .collect();
                        if let Some(lock_reg) = crate::fuse_calc::mcu_lockbit(&mcu_name, &sig) {
                            expected.push((lock_reg.avrdude_name.as_str(), true));
                        }

                        let log = out.clean_log();
                        if log.contains("error") || log.contains("fail") {
                            self.log.push_str("\nFailed to read fuse/lock values.\n");
                            return;
                        }

                        // avrdude prints one hex value per line on stdout, in the
                        // order of the -U options, skipping memory types the part
                        // doesn't define.
                        let values: Vec<String> = out
                            .stdout
                            .lines()
                            .map(|l| l.trim().to_string())
                            .filter(|l| {
                                let h = l.strip_prefix("0x").unwrap_or(l);
                                !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
                            })
                            .collect();

                        // Drop names avrdude warned it skipped so the remaining
                        // values stay aligned with their registers.
                        let stderr = out.stderr.to_lowercase();
                        let expected: Vec<(&str, bool)> = expected
                            .into_iter()
                            .filter(|(name, _)| {
                                !stderr.contains(&format!("skipping -u {}", name))
                            })
                            .collect();

                        let mut read_any = false;
                        for ((name, is_lock), v) in expected.into_iter().zip(values) {
                            // avrdude prints e.g. "0x2f"; normalize to "0x" +
                            // uppercase digits (original: Form1.Avrdude_OnReadFuseLock).
                            let hex = v
                                .trim()
                                .strip_prefix("0x")
                                .unwrap_or(v.trim())
                                .to_uppercase();
                            if u32::from_str_radix(&hex, 16).is_err() {
                                continue;
                            }
                            read_any = true;
                            let formatted = format!("0x{}", hex);
                            if is_lock {
                                self.fuse_hex[3] = formatted;
                            } else {
                                self.named_fuses.insert(name.to_string(), formatted);
                            }
                        }

                        if !read_any {
                            self.log.push_str("\nFailed to read fuse/lock values.\n");
                            return;
                        }
                        self.log.push_str("\nRead fuse/lock values.\n");
                        return;
                    }
                }

                let values = crate::avrdude::Avrdude::parse_fuse_values(out, &Self::FUSE_TYPES);
                if values.is_empty() {
                    self.log.push_str("\nFailed to read fuse/lock values.\n");
                    return;
                }
                for (i, (_, v)) in values.into_iter().enumerate() {
                    // avrdude prints e.g. "0x2f"; normalize to "0x" + 2 uppercase
                    // digits (original: Form1.Avrdude_OnReadFuseLock).
                    let hex = v
                        .trim()
                        .strip_prefix("0x")
                        .unwrap_or(v.trim())
                        .to_uppercase();
                    self.fuse_hex[i] = if u8::from_str_radix(&hex, 16).is_ok() {
                        format!("0x{}", hex)
                    } else {
                        "0xFF".to_string()
                    };
                }
                self.log.push_str("\nRead fuse/lock values.\n");
            }
            TaskKind::FileOp => {
                // After a successful Read, the target file now exists on disk
                // with the chip's contents; refresh sizes and log usage
                // (original: memoryUsageBar after read completion).
                if let Some((_, op_idx)) = self.pending_file_op.take() {
                    if out.success() && op_idx == 1 {
                        self.update_file_sizes(true);
                    }
                }
            }
            TaskKind::FuseWrite => {}
        }
    }
}
