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

// Main application window UI
// Port of Form1.cs layout: toolbar with programmer/MCU/port selectors,
// file operation buttons, and a log output area.

mod helpers;
mod preset_manager;
use helpers::*;
mod actions;
mod controls;

pub use preset_manager::PmPrompt;

use crate::avrdude::{list_ports, Avrdude, FuseLockType, ProcessEvent, TaskKind, FILE_FORMATS};
use crate::config::{Config, ConfigData, Presets, FILEOP_READ, FILEOP_VERIFY, FILEOP_WRITE};
use crate::fuse_calc::FuseCalcModal;
use crate::fuses::fuses_list;
use crate::update::{app_version, check_for_update, UpdateData};

/// File operation modes (label, avrdude flag), from Form1.cs.
pub(super) const OPS: &[(&str, &str)] = &[
    ("Write", FILEOP_WRITE),
    ("Read", FILEOP_READ),
    ("Verify", FILEOP_VERIFY),
];

//lock bit row check
fn lock_bit_row(ui: &mut egui::Ui, bit_names: &[String; 8], value: &mut u8) {
    ui.horizontal(|ui| {
        for j in 0..8usize {
            let bit_pos = 7 - j;
            let name = &bit_names[bit_pos];
            ui.vertical(|col| {
                col.set_width(64.0);
                col.label(name);
                // Checked = 0 (lock enabled / programmed), Unchecked = 1 (unlocked / unprogrammed).
                let mut locked = ((*value >> bit_pos) & 1) == 0;
                if col
                    .add_enabled(!name.is_empty(), egui::Checkbox::without_text(&mut locked))
                    .changed()
                {
                    if locked {
                        *value &= !(1 << bit_pos); // set bit to 0
                    } else {
                        *value |= 1 << bit_pos; // set bit to 1
                    }
                }
            });
        }
    });
}

/// Render one fuse/lock byte as a horizontal row of 8 bit buttons, matching the
/// original FormFuseSelector layout: bit 7 leftmost down to bit 0 rightmost,
/// each button showing "1"/"0" with its bit name above it. A bit whose name is
/// empty is disabled (original: `Enabled = (bitNames.lfd[i] != "")`). Toggling a
/// button flips the corresponding bit of `value` in place.
fn fuse_bit_row(ui: &mut egui::Ui, bit_names: &[String; 8], value: &mut u8) {
    ui.horizontal(|ui| {
        for j in 0..8usize {
            let bit_pos = 7 - j;
            let name = &bit_names[bit_pos];
            ui.vertical(|col| {
                col.set_width(68.0);
                // Bit name above the button (left-aligned with the button below).
                col.label(name);
                let bit_set = (*value >> bit_pos) & 1 == 1;
                if col
                    .add_enabled(
                        !name.is_empty(),
                        egui::Button::new(if bit_set { "1" } else { "0" }),
                    )
                    .clicked()
                {
                    *value ^= 1 << bit_pos;
                }
            });
        }
    });
}

/// Format a memory size for display in the MCU group: whole multiples of
/// 1024 show as plain KB (e.g. "8 KB"), other sizes >= 1024 with one decimal
/// (e.g. "1.5 KB"), and anything smaller as plain bytes (e.g. "512 B").
fn format_size_kb(size: i32) -> String {
    if size >= 1024 {
        if size % 1024 == 0 {
            format!("{} KB", size / 1024)
        } else {
            format!("{:.1} KB", size as f64 / 1024.0)
        }
    } else {
        format!("{} B", size)
    }
}

pub struct App {
    pub fuse_calc: FuseCalcModal,
    /// Named fuse hex values for UPDI / XMEGA MCUs (e.g. "WDTCFG" -> "0x00").
    pub named_fuses: std::collections::BTreeMap<String, String>,
    /// Tracks which MCU `named_fuses` was populated for so switching MCUs refreshes defaults.
    pub named_fuses_mcu: String,
    pub avrdude: Avrdude,
    pub config: Config,
    pub presets: Presets,
    pub loading: bool,
    pub log: String,
    /// Available serial ports (from `list_ports`).
    pub ports: Vec<String>,
    /// Selected programmer index into the filtered programmer list.
    pub programmer_idx: Option<usize>,
    /// Selected MCU index into the filtered MCU list.
    pub mcu_idx: Option<usize>,
    /// Previous frame's `mcu_idx`, used to detect selection changes (the
    /// available-space bars depend on the selected MCU).
    pub prev_mcu_idx: Option<usize>,
    /// Selected port index into `ports`.
    pub port_idx: Option<usize>,
    /// Baud rate text (original: txtBaudRate; saved via previous_settings).
    pub baud: String,
    /// Bit clock text (original: txtBitClock; saved via previous_settings).
    pub bitclock: String,
    /// Selected flash file path (from the file dialog).
    pub flash_file: Option<String>,
    /// Selected EEPROM file path.
    pub eeprom_file: Option<String>,
    /// Index into `OPS` for the flash operation.
    pub flash_op_idx: usize,
    /// Index into `OPS` for the EEPROM operation.
    pub eeprom_op_idx: usize,
    /// Index into `FILE_FORMATS` for the flash file format.
    pub flash_fmt_idx: usize,
    /// Index into `FILE_FORMATS` for the EEPROM file format.
    pub eeprom_fmt_idx: usize,
    /// Selected preset index into `presets.items()`.
    pub preset_idx: Option<usize>,
    /// Previous frame's `preset_idx`, used to detect selection changes.
    pub prev_preset_idx: Option<usize>,
    /// Whether the fuse bits window is open.
    pub fuse_window_open: bool,
    /// Whether the options window is open.
    pub options_window_open: bool,
    /// State snapshotted when the options window opens; Cancel restores it so
    /// uncommitted edits (and the selected programmer/MCU) are discarded
    /// (original: FormOptions is modal - only OK applies changes).
    pub options_snapshot: Option<OptionsSnapshot>,
    /// Current fuse/lock values as hex strings ("FF", "2F", ...), in the
    /// order lfuse, hfuse, efuse, lock.
    pub fuse_hex: [String; 4],
    /// Fuse/lock values snapshotted when the fuse window opens; the window
    /// edits this copy so Cancel can discard changes (original: FormFuseSelector
    /// returns null on cancel and only OK applies the edited values).
    pub fuse_snapshot: [String; 4],
    /// Whether the preset manager window is open.
    pub preset_manager_open: bool,
    /// Preset selected in the manager's combo (index into `presets.items()`).
    pub pm_selected: Option<usize>,
    /// Names checked in the manager's export checklist.
    pub pm_checked: std::collections::HashSet<String>,
    /// Inline prompt state for New/Rename/confirmations (replaces modal dialogs).
    pub pm_prompt: Option<PmPrompt>,
    /// Whether the About window is open.
    pub about_window_open: bool,
    /// Size of the selected flash file's binary payload in bytes (0 = no
    /// valid file selected or the file could not be parsed).
    pub flash_size: u64,
    /// Size of the selected EEPROM file's binary payload in bytes
    /// (0 = no valid file selected or the file could not be parsed).
    pub eeprom_size: u64,
    /// Generated command-line preview (original: read-only txtCmdLine box,
    /// regenerated by CmdLine.generate() on every control change).
    pub cmd_line: String,
    /// Live option flags (original: chkForce etc. in Form1; stored per-preset
    /// in PresetData and applied to every avrdude invocation).
    pub opt_force: bool,
    pub opt_disable_verify: bool,
    pub opt_disable_flash_erase: bool,
    pub opt_erase_flash_and_eeprom: bool,
    pub opt_do_not_write: bool,
    /// Verbosity level 0-4 (original: cmdVerbose; each level adds one -v).
    pub verbosity: u8,
    /// "Set fuses" checkbox state (original: cbSetFuses; saved via previous_settings).
    pub opt_set_fuses: bool,
    /// "Set lock" checkbox state (original: cbSetLock; saved via previous_settings).
    pub opt_set_lock: bool,
    /// Raw extra avrdude arguments (original: txtAdditional).
    pub additional_args: String,
    /// Screen rect of the Flash file row, used as a drag-and-drop target.
    pub flash_row_rect: Option<egui::Rect>,
    /// Screen rect of the EEPROM file row, used as a drag-and-drop target.
    pub eeprom_row_rect: Option<egui::Rect>,
    /// Context of the last launched file operation (memory, op index), kept so
    /// handle_task_finished can refresh file sizes after a successful Read.
    pub pending_file_op: Option<(String, usize)>,
    /// Receiver for the background update-check result (None = not started).
    pub update_rx: Option<std::sync::mpsc::Receiver<UpdateResult>>,
    /// Whether the startup update check has already been kicked off.
    pub update_check_started: bool,
    /// Whether the "Update available" window is open.
    pub update_window_open: bool,
    /// Feed data shown in the update window (set when an update is found).
    pub update_data: Option<UpdateData>,
    /// Character offsets of the log selection captured before egui's TextEdit
    /// collapses the range on a right-click press, so the context menu can
    /// restore it (see [`App::log_selection_backup`]).
    pub log_selection_backup: Option<(usize, usize)>,
    /// Last window title sent to the viewport, so the title command is only
    /// re-sent when it actually changes (see [`App::refresh_window_title`]).
    last_title: Option<String>,
}

/// State snapshotted when the options window opens, so Cancel can discard
/// uncommitted edits (original: FormOptions is modal - only OK applies them).
pub struct OptionsSnapshot {
    /// Config data as it was when the window opened.
    pub data: ConfigData,
    /// Selected programmer index into the filtered list at that time.
    pub programmer_idx: Option<usize>,
    /// Selected MCU index into the filtered list at that time.
    pub mcu_idx: Option<usize>,
}

/// Result of the background update check (original: UpdateCheckState events).
pub enum UpdateResult {
    /// The fetch is starting (original logs "Checking for updates...").
    Begin,
    /// Feed fetched and parsed successfully.
    Ok(UpdateData),
    /// Fetch/parse failed with an error message.
    Err(String),
}

impl Default for App {
    fn default() -> Self {
        let mut app = Self {
            fuse_calc: FuseCalcModal::default(),
            named_fuses: Default::default(),
            named_fuses_mcu: String::new(),
            avrdude: Avrdude::new(),
            config: Config::new(),
            presets: Presets::new(),
            loading: true,
            log: String::new(),
            ports: Vec::new(),
            programmer_idx: None,
            mcu_idx: None,
            prev_mcu_idx: None,
            port_idx: None,
            baud: String::new(),
            bitclock: String::new(),
            flash_file: None,
            eeprom_file: None,
            flash_op_idx: 0,
            eeprom_op_idx: 0,
            // Default to Intel HEX for both files.
            flash_fmt_idx: FILE_FORMATS.iter().position(|f| f.ext == "i").unwrap_or(0),
            eeprom_fmt_idx: FILE_FORMATS.iter().position(|f| f.ext == "i").unwrap_or(0),
            preset_idx: None,
            prev_preset_idx: None,
            fuse_window_open: false,
            options_window_open: false,
            options_snapshot: None,
            fuse_hex: std::array::from_fn(|_| "0xFF".to_string()),
            fuse_snapshot: std::array::from_fn(|_| "0xFF".to_string()),
            preset_manager_open: false,
            pm_selected: None,
            pm_checked: std::collections::HashSet::new(),
            pm_prompt: None,
            about_window_open: false,
            flash_size: 0,
            eeprom_size: 0,
            cmd_line: String::new(),
            opt_force: false,
            opt_disable_verify: false,
            opt_disable_flash_erase: false,
            opt_erase_flash_and_eeprom: false,
            opt_do_not_write: false,
            verbosity: 0,
            opt_set_fuses: false,
            opt_set_lock: false,
            additional_args: String::new(),
            flash_row_rect: None,
            eeprom_row_rect: None,
            pending_file_op: None,
            update_rx: None,
            update_check_started: false,
            update_window_open: false,
            update_data: None,
            log_selection_backup: None,
            last_title: None,
        };

        // Load saved configuration and presets (fall back to defaults).
        let _ = app.config.load();
        let _ = app.presets.load();

        // Preselect the first preset (the "Default" one is bumped to the top).
        // Mark it as already seen so launch does not load it; a preset is only
        // applied when the selection changes.
        if !app.presets.items().is_empty() {
            app.preset_idx = Some(0);
            app.prev_preset_idx = Some(0);
        }

        // Apply the saved avrdude binary location.
        if !app.config.data.avrdude_loc.is_empty() {
            app.avrdude.binary = app.config.data.avrdude_loc.clone();
        }

        // Apply the saved avrdude.conf location (empty = auto-detect).
        app.avrdude.conf_loc = app.config.data.avrdude_conf_loc.clone();

        // Load avrdude version + config file (programmers/MCUs). This runs
        // avrdude and parses avrdude.conf synchronously; it is fast enough
        // for startup, matching the original AVRDUDESS behavior. The loaded
        // parts summary goes to the log (original: loadConfig console output).
        let msg = app.avrdude.load();
        if !msg.is_empty() {
            app.log.push_str(&format!("{}\n", msg));
        }

        // Preselect the first non-ignored entry in each list.
        if app.avrdude.programmers.iter().any(|p| !p.part.ignore) {
            app.programmer_idx = Some(0);
        }
        if app.avrdude.mcus.iter().any(|m| !m.part.ignore) {
            app.mcu_idx = Some(0);
        }

        // Enumerate serial ports; preselect the first one as a fallback.
        app.ports = list_ports();
        if !app.ports.is_empty() {
            app.port_idx = Some(0);
        }

        // Restore the previous session's settings (original: Form1_Shown calls
        // loadPresetData(Config.Prop.previousSettings), which restores every
        // field). Saved IDs are mapped back to display indices; anything not
        // found (e.g. a now-unplugged port or hidden MCU) keeps its default.
        if app.config.data.use_previous_settings {
            let ps = app.config.data.previous_settings.clone();

            if !ps.programmer.is_empty() {
                if let Some(pos) = app
                    .visible_programmers()
                    .iter()
                    .position(|p| p.id() == ps.programmer)
                {
                    app.programmer_idx = Some(pos);
                }
            }
            if !ps.mcu.is_empty() {
                if let Some(pos) = app.visible_mcus().iter().position(|m| m.id() == ps.mcu) {
                    app.mcu_idx = Some(pos);
                }
            }
            if !ps.port.is_empty() {
                if let Some(pos) = app.ports.iter().position(|p| p == &ps.port) {
                    app.port_idx = Some(pos);
                }
            }

            app.baud = ps.baud.clone();
            app.bitclock = ps.bitclock.clone();

            if !ps.flash_file.is_empty() {
                app.flash_file = Some(ps.flash_file.clone());
            }
            if !ps.eeprom_file.is_empty() {
                app.eeprom_file = Some(ps.eeprom_file.clone());
            }
            if let Some(pos) = FILE_FORMATS.iter().position(|f| f.ext == ps.flash_format) {
                app.flash_fmt_idx = pos;
            }
            if let Some(pos) = FILE_FORMATS.iter().position(|f| f.ext == ps.eeprom_format) {
                app.eeprom_fmt_idx = pos;
            }
            if let Some(pos) = OPS.iter().position(|o| o.1 == ps.flash_op) {
                app.flash_op_idx = pos;
            }
            if let Some(pos) = OPS.iter().position(|o| o.1 == ps.eeprom_op) {
                app.eeprom_op_idx = pos;
            }

            app.opt_force = ps.force;
            app.opt_disable_verify = ps.disable_verify;
            app.opt_disable_flash_erase = ps.disable_flash_erase;
            app.opt_erase_flash_and_eeprom = ps.erase_flash_and_eeprom;
            app.opt_do_not_write = ps.do_not_write;
            app.verbosity = ps.verbosity.min(4);
            app.opt_set_fuses = ps.set_fuses;
            app.opt_set_lock = ps.set_lock;

            // Normalize stored values to the display form ("0x2F"); empty or
            // legacy prefix-less entries become "0xFF" (original fallback).
            app.fuse_hex = [
                with_hex_prefix(&ps.lfuse),
                with_hex_prefix(&ps.hfuse),
                with_hex_prefix(&ps.efuse),
                with_hex_prefix(&ps.lock_bits),
            ];

            app.additional_args = ps.additional.clone();
        }

        app
    }
}

impl App {
    /// Programmatically select all text in the log TextEdit (the original's
    /// "Select all" menu item). The selection lives in egui's persisted state
    /// for the widget id, so it takes effect on the next pass.
    fn select_all_log(&self, ctx: &egui::Context) {
        use egui::text::{CCursor, CCursorRange};
        let id = egui::Id::new("log_text");
        let mut state = egui::widgets::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(self.log.chars().count()),
        )));
        state.store(ctx, id);
    }

    /// The text currently selected in the log TextEdit (the original copies
    /// only a non-empty selection). Returns `None` when nothing is selected.
    fn selected_log_text(&self, ctx: &egui::Context) -> Option<String> {
        let id = egui::Id::new("log_text");
        let state = egui::widgets::text_edit::TextEditState::load(ctx, id)?;
        let range = state.cursor.char_range()?;
        if range.primary == range.secondary {
            return None;
        }
        // CCursor indices are character offsets, not byte offsets.
        let [min, max] = range.sorted();
        let start = self.log.chars().take(min.index).count();
        let end = self.log.chars().take(max.index).count();
        Some(self.log[start..end].to_string())
    }

    /// Restore a selection in the log TextEdit from saved character offsets.
    /// Used by the context menu: egui collapses the selection when the
    /// right-click is handled, so the range captured before the click is
    /// written back here (takes effect on the next pass).
    fn restore_log_selection(&self, ctx: &egui::Context, start: usize, end: usize) {
        use egui::text::{CCursor, CCursorRange};
        let id = egui::Id::new("log_text");
        let mut state = egui::widgets::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(start),
            CCursor::new(end),
        )));
        state.store(ctx, id);
    }

    /// The character offsets of the current log selection, or `None` when
    /// nothing is selected. Captured every frame *before* egui's TextEdit
    /// collapses the range on a right-click press, so the context menu can
    /// restore it (see [`Self::restore_log_selection`]).
    fn log_selection_offsets(&self, ctx: &egui::Context) -> Option<(usize, usize)> {
        let id = egui::Id::new("log_text");
        let state = egui::widgets::text_edit::TextEditState::load(ctx, id)?;
        let range = state.cursor.char_range()?;
        if range.primary == range.secondary {
            return None;
        }
        let [min, max] = range.sorted();
        Some((min.index, max.index))
    }

    /// Keyboard navigation for an open ComboBox popup. egui's ComboBox has no
    /// built-in arrow-key support, so this tracks the highlighted row in
    /// egui's memory (keyed by `nav_id`) so it survives frames while the
    /// popup is open; ArrowDown/ArrowUp move it (wrapping), Enter commits it
    /// and closes the popup. Returns `(Some(chosen), true)` when Enter
    /// committed a row, `(None, arrow_moved)` otherwise — `arrow_moved` lets
    /// callers scroll the highlighted row into view only on frames where an
    /// arrow key was pressed (so manual mouse-wheel scrolling isn't fought).
    fn combo_popup_nav(
        &self,
        ctx: &egui::Context,
        nav_id: egui::Id,
        len: usize,
        current: Option<usize>,
    ) -> (Option<usize>, bool) {
        use egui::Key;
        if len == 0 {
            return (None, false);
        }
        let mut nav = ctx
            .data_mut(|d| d.get_temp::<usize>(nav_id))
            .unwrap_or_else(|| current.unwrap_or(0).min(len - 1));
        let mut arrow_moved = false;
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            nav = (nav + 1) % len;
            arrow_moved = true;
        } else if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            nav = (nav + len - 1) % len;
            arrow_moved = true;
        }
        ctx.data_mut(|d| d.insert_temp(nav_id, nav));
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            ctx.memory_mut(|m| m.close_popup());
            return (Some(nav), arrow_moved);
        }
        (None, arrow_moved)
    }

    /// Kick off the startup update check (original: UpdateCheck.Run(), called
    /// from Form1_Shown). Runs at most once per day when enabled in Options;
    /// the fetch happens on a background thread after a 5-second delay.
    fn start_update_check(&mut self) {
        if self.update_check_started {
            return;
        }
        self.update_check_started = true;

        let now = UpdateData::now();
        let one_day = 86_400; // seconds (original: TimeSpan.FromDays(1))
        if !self.config.data.check_for_updates || now - self.config.data.update_check <= one_day {
            // No check will run this session, so the startup "Loading..." state
            // is over — drop it so the status bar shows "Ready" right away.
            self.loading = false;
            return;
        }

        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        std::thread::spawn(move || {
            // Original: Thread.Sleep(5000) before starting the check.
            std::thread::sleep(std::time::Duration::from_secs(5));

            let _ = tx.send(UpdateResult::Begin);
            match check_for_update() {
                Ok(data) => {
                    let _ = tx.send(UpdateResult::Ok(data));
                }
                Err(e) => {
                    let _ = tx.send(UpdateResult::Err(e));
                }
            }
        });
    }

    /// Handle results from the background update-check thread (original:
    /// Checker_OnUpdateCheck). Called every frame; processes one message per
    /// frame (there are at most two: Begin, then the final result).
    fn poll_update_check(&mut self) {
        // Take the receiver out so `self` can be mutated in the match arms;
        // it is put back when no message has arrived yet.
        let Some(rx) = self.update_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(UpdateResult::Begin) => {
                self.log.push_str("Checking for updates...\n");
                // Still waiting for the final result.
                self.update_rx = Some(rx);
            }
            Ok(UpdateResult::Ok(data)) => {
                // The update check is done; clear the startup "Loading..."
                // state so the status bar returns to "Ready".
                self.loading = false;
                // Record the check time so it runs at most once per day
                // (original: Config.Prop.updateCheck = Util.UnixTimeStamp()).
                self.config.data.update_check = UpdateData::now();

                if !data.update_available() {
                    self.log.push_str("You have the latest version :)\n");
                    return;
                }

                let latest = data.latest().unwrap();
                let skipped = self.config.data.skip_version;
                if (skipped.major, skipped.minor) == (latest.major, latest.minor) {
                    self.log.push_str(&format!(
                        "You've chosen to skip version {}\n",
                        latest.version()
                    ));
                    return;
                }

                self.log
                    .push_str(&format!("Update available: {}\n", latest.version()));
                self.update_data = Some(data);
                self.update_window_open = true;
            }
            Ok(UpdateResult::Err(e)) => {
                // The check finished (with an error); startup is over.
                self.loading = false;
                self.log.push_str(&format!("Update check failed: {}\n", e));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                // No message yet; keep polling next frame.
                self.update_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                // Thread died without sending a result; treat the check as
                // finished so the status bar doesn't stay stuck on "Loading...".
                self.loading = false;
            }
        }
    }

    /// Keep the window title in sync with the avrdude version (original:
    /// setWindowTitle(), re-run whenever avrdude is reloaded). Shows UNKNOWN
    /// until/unless the version could be read. The viewport command is only
    /// sent when the title actually changes, not every frame.
    fn refresh_window_title(&mut self, ctx: &egui::Context) {
        let avrdude_version = if self.avrdude.version.is_empty() {
            "UNKNOWN"
        } else {
            &self.avrdude.version
        };
        let title = format!(
            "AVRDUDESS Unofficial Port {}.{} (avrdude version {})",
            app_version().0,
            app_version().1,
            avrdude_version
        );
        if self.last_title.as_deref() != Some(title.as_str()) {
            self.last_title = Some(title.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Keep the window title in sync with the avrdude version (original:
        // setWindowTitle()). The version is fetched synchronously at startup
        // and whenever Options re-runs avrdude.load(), so this picks up any
        // change on the next frame.
        self.refresh_window_title(ctx);

        // Drain any events from a background avrdude process. Every event
        // (streamed output or completion) requests a repaint so the log and
        // status update immediately without waiting for the next input.
        let mut got_event = false;
        while let Some(event) = self.avrdude.poll() {
            got_event = true;
            match event {
                ProcessEvent::Output(line) => self.log.push_str(&line),
                ProcessEvent::Finished(kind, out) => {
                    self.loading = false;
                    if out.success() {
                        self.log.push_str("\nDone.\n");
                    } else {
                        self.log
                            .push_str(&format!("\nFailed (exit {}).\n", out.exit_code));
                    }
                    // Task-specific post-processing (signature/fuse parsing).
                    self.handle_task_finished(kind, &out);
                }
            }
        }
        // Add this so egui keeps polling while avrdude runs even if the mouse is still:
        if got_event || self.loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if got_event {
            ctx.request_repaint();
        }
        self.show_preset_manager_window(ctx);

        // Handle files dropped onto the window (drag-and-drop from a file
        // manager; original: event_DragDrop on the Flash/EEPROM group boxes).
        self.handle_dropped_files(ctx);

        // Startup update check (original: UpdateCheck.Run() in Form1_Shown,
        // results handled by Checker_OnUpdateCheck).
        self.start_update_check();
        self.poll_update_check();

        // While an avrdude task is running, conflicting action buttons are
        // disabled and Stop becomes available (original: btnStop enables on
        // runAsync, main action buttons disable while busy).
        let task_active = self.avrdude.is_running();

        // ---- Bottom status bar: status text + progress bar (rendered first) ----
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (text, fraction) = if self.loading {
                    ("Loading...", 0.0)
                } else if task_active {
                    match self.avrdude.task_kind() {
                        Some(TaskKind::FileOp) => ("Programming...", 0.5),
                        Some(TaskKind::FuseRead) => ("Reading fuses...", 0.5),
                        Some(TaskKind::FuseWrite) => ("Writing fuses...", 0.5),
                        Some(TaskKind::DetectMcu) => ("Detecting MCU...", 0.5),
                        None => ("Running...", 0.5),
                    }
                } else {
                    ("Ready", 0.0)
                };
                ui.label(text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fraction <= 0.0 && !task_active && !self.loading {
                        // Ready: show an empty dark track instead of a full
                        // blue pill on the left.
                        ui.add(
                            egui::ProgressBar::new(0.0)
                                .desired_width(140.0)
                                .fill(egui::Color32::TRANSPARENT),
                        );
                    } else {
                        ui.add(egui::ProgressBar::new(fraction).desired_width(150.0));
                    }
                });
            });
            if let Some(updated) = self.fuse_calc.show(ctx) {
                if let Some(named_regs) = crate::fuse_calc::mcu_named_registers(
                    &self.fuse_calc.mcu_name,
                    &self.fuse_calc.mcu_signature,
                ) {
                    // 1. UPDI chips: update `self.named_fuses` by register name
                    for reg in named_regs {
                        if let Some(&val) = updated.get(&reg.offset) {
                            let use_prefix = self
                                .named_fuses
                                .get(&reg.name)
                                .map(|s| s.trim().starts_with("0x") || s.trim().starts_with("0X"))
                                .unwrap_or(false);

                            let formatted = if use_prefix {
                                format!("0x{:02X}", val)
                            } else {
                                format!("{:02X}", val)
                            };
                            self.named_fuses.insert(reg.name.clone(), formatted);
                        }
                    }
                } else {
                    // 2. Classic AVRs: update `self.fuse_hex` (Low, High, Ext, Lock)
                    let use_prefix = self
                        .fuse_hex
                        .first()
                        .map(|s| s.trim().starts_with("0x") || s.trim().starts_with("0X"))
                        .unwrap_or(false);

                    let keys = [0u8, 1u8, 2u8, crate::fuse_calc::LOCKBIT_KEY];
                    for (i, &key) in keys.iter().enumerate() {
                        if i < self.fuse_hex.len() {
                            self.fuse_hex[i] = match updated.get(&key) {
                                Some(&val) if use_prefix => format!("0x{:02X}", val),
                                Some(&val) => format!("{:02X}", val),
                                None => String::new(),
                            };
                        }
                    }
                }

                self.update_cmd_line();
            }
        });

        //linked
        self.render_controls_panel(ctx);

        // ---- Central area: full-width console log ----
        egui::CentralPanel::default().show(ctx, |ui| {
            // Snapshot the current selection *before* the TextEdit is added:
            // egui collapses the range on a right-click press (any button),
            // so this is what the context menu restores below. Only update
            // when something is selected, otherwise the snapshot taken on the
            // release frame (after the collapse) would erase it.
            if let Some(offsets) = self.log_selection_offsets(ctx) {
                self.log_selection_backup = Some(offsets);
            }

            // Full-width black monospace scrollable console log filling the
            // remaining vertical height (original: read-only RichTextBox).
            let log_size = ui.available_size();
            egui::ScrollArea::vertical()
                .max_height(log_size.y)
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let response = egui::Frame::dark_canvas(ui.style()).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(ui.available_height());
                        // Read-only multiline text edit so the log supports mouse
                        // selection and Ctrl+C (the original console is a read-only
                        // RichTextBox). Passing `&mut &str` makes the buffer
                        // immutable — egui still allows selecting but not editing.
                        // Monospace font matches the original's Consolas.
                        let mut log_view: &str = &self.log;
                        ui.add(
                            egui::TextEdit::multiline(&mut log_view)
                                .frame(false)
                                .id(egui::Id::new("log_text"))
                                .font(egui::FontId::monospace(12.0))
                                .text_color(egui::Color32::WHITE)
                                .desired_width(f32::INFINITY),
                        )
                    });

                    // Context menu (original: Select all / Copy / Clear). The
                    // right-click press collapsed the selection inside the
                    // TextEdit, so restore the snapshot taken before the click
                    // first; "Copy" then sees it (or falls back to the whole
                    // log when nothing was selected).
                    response.inner.context_menu(|ui| {
                        if let Some((start, end)) = self.log_selection_backup {
                            self.restore_log_selection(ctx, start, end);
                        }
                        let mut item_clicked = false;
                        if ui.button("Select all").clicked() {
                            self.select_all_log(ctx);
                            item_clicked = true;
                        }
                        if ui.button("Copy").clicked() {
                            let text = self
                                .selected_log_text(ctx)
                                .unwrap_or_else(|| self.log.clone());
                            ctx.copy_text(text);
                            item_clicked = true;
                        }
                        if ui.button("Clear").clicked() {
                            self.log.clear();
                            self.log_selection_backup = None;
                            item_clicked = true;
                        }
                        // egui popups only close on outside clicks, so close
                        // the menu explicitly once an item has been chosen.
                        if item_clicked {
                            ui.close_menu();
                        }
                    });
                });
        });

        // Fuse bits window (FormFuseSelector port). Layout matches the original:
        // a "Lock Bits" group on top, a "Fuse Bits" group below it, each byte laid out as
        // a horizontal row of 8 bit buttons (bit 7 leftmost) with the bit name above each
        // button and a live hex readout on the right. Edits go into `fuse_snapshot`;
        // OK commits them to `fuse_hex`, Cancel discards them (original: editFuseAndLocks).
        if self.fuse_window_open {
            let sig = self.selected_mcu_signature();
            let names = fuses_list().bit_names(&sig);
            let supported = fuses_list().is_supported(&sig);
            // Deferred button action, applied after the window is shown (the
            // window holds a mutable borrow of `fuse_window_open`).
            let mut action: Option<&'static str> = None;
            // MCU description for the caption (original: mcu.desc in the title).
            let desc = self
                .visible_mcus()
                .get(self.mcu_idx.unwrap_or(0))
                .map(|m| m.part.desc.clone())
                .unwrap_or_default();

            egui::Window::new(format!(
                "Fuse & lock bits: {} ({})",
                desc,
                sig.to_uppercase()
            ))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut self.fuse_window_open)
            .fixed_size([665.0, 332.0])
            .resizable(false)
            .show(ctx, |ui| {
                // Lock bits group (original: groupBox1, on top).
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(560.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new("Lock Bits").strong());
                            let mut lock_val = parse_fuse_hex(&self.fuse_snapshot[3]);
                            lock_bit_row(ui, &names.lbd, &mut lock_val);
                            self.fuse_snapshot[3] = with_hex_prefix(&format!("{:02X}", lock_val));
                        });
                        // Right-side readout: header above the live value.
                        ui.add_space(48.0);
                        ui.vertical(|ui| {
                            ui.set_min_width(70.0);
                            ui.label("LOCK BITS");
                            ui.label(format!("0x{:02X}", parse_fuse_hex(&self.fuse_snapshot[3])));
                        });
                    });
                });

                ui.add_space(6.0);

                // Fuse bits group (original: grpFuses): LFuse / HFuse / EFuse rows.
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(560.0);
                    ui.label(egui::RichText::new("Fuse Bits").strong());
                    let fuse_rows = [
                        ("LFUSE", &names.lfd, 0usize),
                        ("HFUSE", &names.hfd, 1),
                        ("EFUSE", &names.efd, 2),
                    ];
                    for (header, bit_names, idx) in fuse_rows {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(egui::RichText::new(header).strong());
                                let mut val = parse_fuse_hex(&self.fuse_snapshot[idx]);
                                fuse_bit_row(ui, bit_names, &mut val);
                                self.fuse_snapshot[idx] = with_hex_prefix(&format!("{:02X}", val));
                            });
                            ui.add_space(16.0);
                            ui.vertical(|ui| {
                                ui.set_min_width(70.0);
                                ui.label(header);
                                ui.label(format!(
                                    "0x{:02X}",
                                    parse_fuse_hex(&self.fuse_snapshot[idx])
                                ));
                            });
                        });
                    }
                });

                ui.add_space(6.0);

                // Bottom row: unsupported-MCU warning (original: lblCarefulNow)
                // and OK / Cancel buttons.
                ui.horizontal(|ui| {
                    if !supported {
                        // Original: lblCarefulNow, bold red 12pt.
                        ui.label(
                            egui::RichText::new("Warning: Unsupported MCU")
                                .color(egui::Color32::RED)
                                .strong(),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            action = Some("cancel");
                        }
                        if ui.button("OK").clicked() {
                            action = Some("ok");
                        }
                    });
                });
            });

            match action {
                // OK applies the edited snapshot (original: btnFuseSelector_Click
                // writes the returned values back into the fuse text boxes).
                Some("ok") => {
                    self.fuse_hex = self.fuse_snapshot.clone();
                    self.fuse_window_open = false;
                }
                // Cancel discards the edits.
                Some("cancel") => self.fuse_window_open = false,
                _ => {}
            }
        }

        // Options window (FormOptions port). Edits apply live to config.data,
        // but OK/Cancel decide whether they stick: Cancel restores the snapshot
        // taken when the window opened (original: FormOptions is modal - only
        // OK applies changes). The window holds a mutable borrow of
        // `options_window_open`, so button actions are deferred via `action`
        // and applied after `.show()`.
        if self.options_window_open {
            // Deferred button action, applied after the window is shown.
            let mut action: Option<&'static str> = None;

            egui::Window::new("Options")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut self.options_window_open)
                // Fixed size so the window always fits cleanly inside the main
                // window instead of expanding past its edges.
                .fixed_size([520.0, 440.0])
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.checkbox(&mut self.config.data.tool_tips, "Show tool tips");
                    ui.checkbox(
                        &mut self.config.data.use_previous_settings,
                        "Use previous settings",
                    );
                    ui.checkbox(
                        &mut self.config.data.check_for_updates,
                        "Check for updates on startup",
                    );
                    ui.separator();

                    // Binary / config file locations.
                    location_row(ui, "avrdude:", &mut self.config.data.avrdude_loc);
                    location_row(ui, "avrdude.conf:", &mut self.config.data.avrdude_conf_loc);
                    location_row(ui, "avr-size:", &mut self.config.data.avr_size_loc);
                    ui.separator();

                    // Hidden programmers / MCUs side by side (checked = hidden).
                    let prog_ids: Vec<String> = self
                        .avrdude
                        .programmers
                        .iter()
                        .map(|p| p.id().to_string())
                        .collect();
                    let prog_descs: Vec<String> = self
                        .avrdude
                        .programmers
                        .iter()
                        .map(|p| p.part.desc.clone())
                        .collect();
                    let mcu_ids: Vec<String> = self
                        .avrdude
                        .mcus
                        .iter()
                        .map(|m| m.id().to_string())
                        .collect();
                    let mcu_descs: Vec<String> = self
                        .avrdude
                        .mcus
                        .iter()
                        .map(|m| m.part.desc.clone())
                        .collect();

                    ui.columns(2, |cols| {
                        hidden_parts_section(
                            &mut cols[0],
                            "Hidden programmers:",
                            "hidden_prog",
                            &prog_ids,
                            &prog_descs,
                            &mut self.config.data.hidden_programmers,
                        );
                        hidden_parts_section(
                            &mut cols[1],
                            "Hidden MCUs:",
                            "hidden_mcu",
                            &mcu_ids,
                            &mcu_descs,
                            &mut self.config.data.hidden_mcus,
                        );
                    });

                    // Bottom row: OK / Cancel buttons (original: btnOK/btnCancel,
                    // right-aligned; OK is the accept button, Cancel the cancel).
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            action = Some("cancel");
                        }
                        if ui.button("OK").clicked() {
                            action = Some("ok");
                        }
                    });
                });

            match action {
                // OK applies the edits (original: btnOptions_Click on
                // DialogResult.OK). A changed avrdude or avrdude.conf location
                // re-runs avrdude so the programmer/MCU lists update; a changed
                // avr-size location or hidden MCU list refreshes the usage bars.
                Some("ok") => {
                    self.options_window_open = false;
                    if let Some(snap) = self.options_snapshot.take() {
                        // Keep the avrdude binary and conf location in sync with
                        // the fields, so new runs pass `-C <conf>` and find_conf()
                        // honors it.
                        let loc = self.config.data.avrdude_loc.trim().to_string();
                        self.avrdude.binary = if loc.is_empty() {
                            "avrdude".to_string()
                        } else {
                            loc
                        };
                        self.avrdude.conf_loc =
                            self.config.data.avrdude_conf_loc.trim().to_string();

                        if self.config.data.avrdude_loc != snap.data.avrdude_loc
                            || self.config.data.avrdude_conf_loc != snap.data.avrdude_conf_loc
                        {
                            let msg = self.avrdude.load();

                            if !msg.is_empty() {
                                self.log.push_str(&format!("{}\n", msg));
                            }
                        }
                        if self.config.data.avr_size_loc != snap.data.avr_size_loc
                            || self.config.data.hidden_mcus != snap.data.hidden_mcus
                        {
                            self.update_file_sizes(false);
                        }
                    }
                }
                // Cancel button, or the window was closed via its X (egui sets
                // options_window_open = false during .show()): discard the
                // edits and restore the snapshot. While the window is still
                // open with no button clicked, leave it alone.
                _ => {
                    if matches!(action, Some("cancel")) || !self.options_window_open {
                        if let Some(snap) = self.options_snapshot.take() {
                            self.config.data = snap.data;
                            self.programmer_idx = snap.programmer_idx;
                            self.mcu_idx = snap.mcu_idx;
                            // Undo the live sync of the avrdude binary/conf location.
                            let loc = self.config.data.avrdude_loc.trim().to_string();
                            self.avrdude.binary = if loc.is_empty() {
                                "avrdude".to_string()
                            } else {
                                loc
                            };
                            self.avrdude.conf_loc =
                                self.config.data.avrdude_conf_loc.trim().to_string();
                        }
                        self.options_window_open = false;
                    }
                }
            }
        }

        // About window (FormAbout port). The window holds a mutable borrow of
        // `about_window_open`, so the OK button uses a deferred flag. URLs are
        // opened via egui's OpenUrl output (handled by egui-winit/webbrowser,
        // i.e. xdg-open on Linux — the native equivalent of Process.Start).
        if self.about_window_open {
            let mut ok_clicked = false;
            egui::Window::new("About")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut self.about_window_open)
                .resizable(false)
                .default_size([320.0, 280.0])
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading("AVRDUDESS Unofficial Port");
                        ui.label("A GUI for AVRDUDE Ported by TinkRelectronic");
                        ui.add_space(8.0);
                        ui.label(format!("Version {}.{}", app_version().0, app_version().1));
                        ui.label("Copyright © 2025 Zak Kemble");
                        ui.label("TinkRElectronic (Rust port)");
                        ui.label("Unofficial Port");
                        ui.label("GPL-3.0");
                        ui.add_space(12.0);

                        // Links (lnkHome / linkLabel1 in the original).

                        if ui
                            .add(
                                egui::Button::new(
                                    "https://github.com/tinkrelectronic/AVRDUDESS-rs",
                                )
                                .frame(false)
                                .small(),
                            )
                            .clicked()
                        {
                            ui.ctx().open_url(egui::OpenUrl::same_tab(
                                "https://github.com/tinkrelectronic/AVRDUDESS-rs",
                            ));
                        }
                        ui.add_space(8.0);

                        // Donate button (pbDonate in the original).
                        if ui.button("Donate to Original Author").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::same_tab(
                                "https://donate.zakkemble.net/avrdudess/",
                            ));
                        }
                        ui.add_space(8.0);

                        if ui.button("OK").clicked() {
                            ok_clicked = true;
                        }
                    });
                });
            if ok_clicked {
                self.about_window_open = false;
            }
        }

        // "Update available" window (original: FormUpdate, shown when the
        // startup check finds a newer release that isn't being skipped).
        if self.update_window_open {
            let mut close_window = false;
            let mut skip_version = false;
            egui::Window::new("Update available")
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .open(&mut self.update_window_open)
                .resizable(false)
                .default_size([584.0, 316.0])
                .show(ctx, |ui| {
                    if let Some(data) = &self.update_data {
                        let latest = data.latest();

                        ui.horizontal(|ui| {
                            ui.label("Current version:");
                            ui.label(format!("{}.{}", app_version().0, app_version().1));
                        });
                        if let Some(latest) = latest {
                            ui.horizontal(|ui| {
                                ui.label("New version:");
                                ui.label(format!(
                                    "{} ({})",
                                    latest.version(),
                                    latest.date_string()
                                ));
                            });
                        }
                        ui.add_space(6.0);

                        // Changelog for all releases (original: txtUpdateInfo).
                        let mut info = String::new();
                        for release in data.releases.items() {
                            info.push_str(&format!(
                                "{} ({})\n{}\n\n",
                                release.version(),
                                release.date_string(),
                                release.info,
                            ));
                        }
                        egui::ScrollArea::vertical()
                            .id_salt("update_info")
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(info).monospace()).wrap(),
                                );
                            });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Update").clicked() {
                                // Original: Util.openURL(updateData.updateAddr).
                                let addr = data.update_addr.clone();
                                if !addr.is_empty() {
                                    ui.ctx().open_url(egui::OpenUrl::same_tab(&addr));
                                }
                                close_window = true;
                            }
                            ui.add_space(4.0);
                            if ui.button("Skip version").clicked() {
                                skip_version = true;
                            }
                            ui.add_space(4.0);
                            if ui.button("Later").clicked() {
                                close_window = true;
                            }
                        });
                    }
                });

            if skip_version {
                if let Some(data) = &self.update_data {
                    if let Some(latest) = data.latest() {
                        self.log.push_str(&format!(
                            "You've chosen to skip version {}\n",
                            latest.version()
                        ));
                        self.config.data.skip_version = crate::config::SkipVersion {
                            major: latest.major,
                            minor: latest.minor,
                        };
                    }
                }
            }
            if close_window {
                self.update_window_open = false;
            }
        }
    }

    /// Persist settings to config.xml when the window closes: copy the
    /// current state into previous_settings, then write the file. Any running
    /// avrdude process is killed first so no child survives the app.
    fn on_exit(&mut self, _gl: Option<&glow::Context>) {
        self.avrdude.cleanup();
        self.sync_previous_settings();
        if let Err(e) = self.config.save() {
            eprintln!("failed to save config: {}", e);
        }
    }
}
