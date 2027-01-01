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

// avrdude process handling and avrdude.conf parsing
// Port of Avrdude.cs / CmdLine.cs / Programmer.cs / MCU.cs / Part.cs

// This module is ported ahead of its consumer (ui.rs); its public API is not
// yet called, so the compiler reports "never used" warnings. These clear once
// the UI wires the entry points up.
#![allow(dead_code)]

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
/// The kind of avrdude task a background process is running. Sent with the
/// `Finished` event so the UI can react to each task type (e.g. parse the
/// signature after DetectMcu) without blocking the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// A flash/EEPROM file operation (`-U <mem>:<op>:"<file>":<fmt>`).
    FileOp,
    /// Writing fuse/lock values (`-U <type>:w:<val>:m`).
    FuseWrite,
    /// MCU detection (signature read with `-p m8` placeholder).
    DetectMcu,
    /// Reading fuse/lock values (`-U <type>:r:-:h`).
    FuseRead,
}

/// A fuse or lock that can be read/written via avrdude's `-U` option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuseLockType {
    None,
    Hfuse,
    Lfuse,
    Efuse,
    Fuse,
    Lock,
}

impl FuseLockType {
    /// The description used in the `-U` argument ("" for None).
    pub fn description(self) -> &'static str {
        match self {
            FuseLockType::None => "",
            FuseLockType::Hfuse => "hfuse",
            FuseLockType::Lfuse => "lfuse",
            FuseLockType::Efuse => "efuse",
            FuseLockType::Fuse => "fuse",
            FuseLockType::Lock => "lock",
        }
    }

    /// Format a read operation: `<type>:r:-:h`
    pub fn read_arg(self) -> String {
        format!("{}:r:-:h", self.description())
    }

    /// Format a write operation: `<type>:w:<value>:m`. Immediate mode (`:m`)
    /// requires the `0x` hex prefix, so one is added when missing (never
    /// double-prefixed if the value already starts with `0x`/`0X`).
    pub fn write_arg(self, value: &str) -> String {
        let prefixed = if value.len() >= 2 && value[..2].eq_ignore_ascii_case("0x") {
            value.to_string()
        } else {
            format!("0x{}", value)
        };
        format!("{}:w:{}:m", self.description(), prefixed)
    }
}

/// A file format accepted by avrdude's `-U` option.
pub struct FileFormat {
    pub ext: &'static str,
    pub name: &'static str,
}

pub const FILE_FORMATS: &[FileFormat] = &[
    FileFormat {
        ext: "a",
        name: "_FILEFMT_AUTO",
    },
    FileFormat {
        ext: "i",
        name: "_FILEFMT_HEX",
    },
    FileFormat {
        ext: "s",
        name: "_FILEFMT_SREC",
    },
    FileFormat {
        ext: "r",
        name: "_FILEFMT_BIN",
    },
    FileFormat {
        ext: "d",
        name: "_FILEFMT_DECR",
    },
    FileFormat {
        ext: "h",
        name: "_FILEFMT_HEXR",
    },
    FileFormat {
        ext: "b",
        name: "_FILEFMT_BINR",
    },
];

/// A selectable USBasp bit clock. `bit_clock` is the `-B` value in
/// microseconds; `None` means use avrdude's default (375 kHz).
pub struct UsbAspFreq {
    pub name: &'static str,
    pub bit_clock: Option<&'static str>,
    pub freq: u32,
}

/// USBasp frequencies, in order from highest to lowest.
pub const USBASP_FREQS: &[UsbAspFreq] = &[
    UsbAspFreq {
        name: "Default (375 KHz)",
        bit_clock: None,
        freq: 375_000,
    },
    UsbAspFreq {
        name: "1.5 MHz (0.66)",
        bit_clock: Some("0.66"),
        freq: 1_500_000,
    },
    UsbAspFreq {
        name: "750 KHz (1.33)",
        bit_clock: Some("1.33"),
        freq: 750_000,
    },
    UsbAspFreq {
        name: "375 KHz (2.66)",
        bit_clock: Some("2.66"),
        freq: 375_000,
    },
    UsbAspFreq {
        name: "187.5 KHz (5.33)",
        bit_clock: Some("5.33"),
        freq: 187_500,
    },
    UsbAspFreq {
        name: "93.75 KHz (10.66)",
        bit_clock: Some("10.66"),
        freq: 93_750,
    },
    UsbAspFreq {
        name: "32 KHz (31.25)",
        bit_clock: Some("31.25"),
        freq: 32_000,
    },
    UsbAspFreq {
        name: "16 KHz (62.5)",
        bit_clock: Some("62.5"),
        freq: 16_000,
    },
    UsbAspFreq {
        name: "8 KHz (125)",
        bit_clock: Some("125"),
        freq: 8_000,
    },
    UsbAspFreq {
        name: "4 KHz (250)",
        bit_clock: Some("250"),
        freq: 4_000,
    },
    UsbAspFreq {
        name: "2 KHz (500)",
        bit_clock: Some("500"),
        freq: 2_000,
    },
    UsbAspFreq {
        name: "1 KHz (1000)",
        bit_clock: Some("1000"),
        freq: 1_000,
    },
    UsbAspFreq {
        name: "500 Hz (2000)",
        bit_clock: Some("2000"),
        freq: 500,
    },
];

/// Enumerate selectable avrdude ports for the current platform, sorted
/// alphabetically, followed by a fixed `usb` entry for libusb/HID programmers
/// (usbasp, pickit — they enumerate the device themselves and ignore `-P`).
///
/// - Linux: `/dev/ttyUSB*`, `/dev/ttyACM*`, and real (backed) `/dev/ttyS*`.
/// - macOS: USB-to-serial adapters under `/dev/cu.*` (usbserial, usbmodem,
///   wchusbserial, SLAB/FTDI chips).
/// - Windows: `COM*` ports registered under the serial-comm device map.
pub fn list_ports() -> Vec<String> {
    let mut ports: Vec<String> = platform_ports();
    ports.sort();
    // The fixed `usb` entry is appended after the real serial ports so it
    // doesn't disturb the default selection when nothing was saved before.
    ports.push("usb".to_string());
    ports
}

/// Platform-specific serial port enumeration (see [`list_ports`]).
#[cfg(target_os = "linux")]
fn platform_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("ttyUSB") || name.starts_with("ttyACM") {
                ports.push(format!("/dev/{}", name));
            } else if name.starts_with("ttyS") && tty_is_backed(&name) {
                ports.push(format!("/dev/{}", name));
            }
        }
    }
    ports
}

/// True if a `/dev/ttyS*` device node is backed by real hardware, checked via
/// the sysfs `device` symlink under `/sys/class/tty/<name>/`. Legacy
/// motherboard UARTs exist as device nodes even when no hardware backs them;
/// opening one blocks forever. USB serial ports are always kept.
#[cfg(target_os = "linux")]
fn tty_is_backed(name: &str) -> bool {
    let path = format!("/sys/class/tty/{}/device", name);
    std::path::Path::new(&path).exists()
}

/// macOS: USB-to-serial adapters appear as `/dev/cu.<vendor>...` call-out
/// ports (usbserial, usbmodem, wchusbserial for CH340, SLAB/FTDI chips).
/// Bluetooth (`cu.bluetooth-*`) and other non-serial devices are skipped.
#[cfg(target_os = "macos")]
fn platform_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("cu.") && is_usb_serial(&name.to_lowercase()) {
                ports.push(format!("/dev/{}", name));
            }
        }
    }
    ports
}

/// True if a `/dev/cu.*` name looks like a USB-to-serial adapter (and not,
/// e.g., a Bluetooth serial proxy).
#[cfg(target_os = "macos")]
fn is_usb_serial(name: &str) -> bool {
    !name.contains("bluetooth")
        && (name.contains("usb")
            || name.contains("slab")
            || name.contains("ftdi")
            || name.contains("wchusb"))
}

/// Windows: enumerate COM ports with `reg.exe`. Two sources are merged so a stale or empty device map can't
/// hide a port that Device Manager shows:
///
/// 1. `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` — value *data* is the `COM<n>`
///    port name (this key is sometimes stale/empty after hot-plug).
/// 2. `HKLM\SYSTEM\CurrentControlSet\Enum\USB` (recursive) — USB serial
///    adapters' instance keys end in a `(COM<n>)` suffix, the same text Device
///    Manager displays.
#[cfg(target_os = "windows")]
fn platform_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();

    // CREATE_NO_WINDOW so the console queries don't flash a window.
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let reg_query = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("reg")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };

    // Source 1: the serial-comm device map. Value lines look like
    // "    \Device\Serial0    REG_SZ    COM1" — the value name is the device
    // path and the COM port is the data (last token).
    if let Some(text) = reg_query(&["query", r"HKLM\HARDWARE\DEVICEMAP\SERIALCOMM"]) {
        for line in text.lines() {
            let mut words = line.split_whitespace();
            // Skip the value name and its type; the data is what remains.
            words.next();
            words.next();
            if let Some(data) = words.next() {
                if is_com_name(data) {
                    ports.push(data.to_string());
                }
            }
        }
    }

    // Source 2: USB device enumeration, recursively (`/s`). Serial adapters'
    // instance keys end in "(COMn)" — the same text Device Manager shows. This
    // catches ports missing from or stale in source 1.
    if let Some(text) = reg_query(&["query", r"HKLM\SYSTEM\CurrentControlSet\Enum\USB", "/s"]) {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(idx) = trimmed.rfind("(COM") {
                let token = &trimmed[idx..];
                if token.ends_with(')') && is_com_name(&token[1..token.len() - 1]) {
                    ports.push(token[1..token.len() - 1].to_string());
                }
            }
        }
    }

    // Deduplicate, keeping first-seen order.
    let mut seen: Vec<String> = Vec::new();
    for port in ports {
        if !seen.contains(&port) {
            seen.push(port);
        }
    }
    seen
}

/// True for a bare `COM<n>` port name (e.g. "COM1", "COM23").
#[cfg(target_os = "windows")]
fn is_com_name(name: &str) -> bool {
    name.len() > 3 && name.starts_with("COM") && name[3..].chars().all(|c| c.is_ascii_digit())
}

/// Platform-specific avrdude.conf locations to try, in order, when no
/// explicit path is configured (see [`Avrdude::find_conf`]).
#[cfg(target_os = "linux")]
fn default_conf_candidates(_binary: &str) -> Vec<std::path::PathBuf> {
    vec![
        std::path::PathBuf::from("/etc/avrdude.conf"),
        std::path::PathBuf::from("/usr/local/etc/avrdude.conf"),
    ]
}

/// macOS: Homebrew (Apple Silicon and Intel) and MacPorts layouts.
#[cfg(target_os = "macos")]
fn default_conf_candidates(_binary: &str) -> Vec<std::path::PathBuf> {
    vec![
        std::path::PathBuf::from("/opt/homebrew/etc/avrdude.conf"),
        std::path::PathBuf::from("/usr/local/etc/avrdude.conf"),
        std::path::PathBuf::from("/opt/local/etc/avrdude.conf"),
    ]
}

/// Windows: avrdude.conf usually sits next to the avrdude binary (the
/// installer and portable builds keep them together). Resolve the binary on
/// $PATH, then check its directory; also check a couple of common install
/// locations.
#[cfg(target_os = "windows")]
fn default_conf_candidates(binary: &str) -> Vec<std::path::PathBuf> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();

    // 1. Next to the configured binary, if it is an explicit path.
    let binary_path = std::path::Path::new(binary);
    if binary_path.is_absolute() || binary.contains('\\') || binary.contains('/') {
        if let Some(dir) = binary_path.parent() {
            candidates.push(dir.join("avrdude.conf"));
        }
    }

    // 2. Next to the avrdude found on $PATH (avrdude.exe or avrdude).
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for exe in ["avrdude.exe", "avrdude"] {
                let candidate = dir.join(exe);
                if candidate.is_file() {
                    if let Some(dir) = candidate.parent() {
                        candidates.push(dir.join("avrdude.conf"));
                    }
                }
            }
        }
    }

    // 3. Common install locations (Pololo/WinAVR-style layouts).
    for base in ["ProgramFiles", "ProgramW6432", "LocalAppData"] {
        if let Ok(dir) = std::env::var(base) {
            candidates.push(
                std::path::Path::new(&dir)
                    .join("avrdude")
                    .join("avrdude.conf"),
            );
        }
    }

    candidates
}

/// Maximum parent-chain depth walked by the effective-value accessors
/// (desc/flash/eeprom/signature/memory_types). Real avrdude.conf parent
/// chains are only a few levels deep; this cap exists so that a corrupt or
/// cyclic reference can never overflow the stack.
const MAX_PARENT_DEPTH: usize = 32;

/// Common base for all parts (MCUs and programmers).
#[derive(Debug, Clone)]
pub struct Part {
    pub id: String,
    pub desc: String,
    /// True if the part is deprecated or hidden (id starts with '.' or
    /// desc starts with "deprecated").
    pub ignore: bool,
    /// Id of the parent part as written in avrdude.conf. Stored as a string
    /// because indices are only valid before sorting; [`Part::parent_idx`]
    /// is resolved from this once the final order is known (see
    /// `Avrdude::load`).
    pub parent_id: Option<String>,
    /// Resolved index of the parent part, if any. Only valid after
    /// `Avrdude::load` has resolved it; do not rely on it mid-parse.
    pub parent_idx: Option<usize>,
}

impl Part {
    fn new(id: &str, desc: &str, parent_id: Option<String>) -> Self {
        let id = id.to_string();
        let desc = desc.to_string();
        let ignore = id.starts_with('.') || desc.to_lowercase().starts_with("deprecated");
        Self {
            id,
            desc,
            ignore,
            parent_id,
            parent_idx: None,
        }
    }
}

/// Anything that owns a [`Part`], used to resolve parent indices in bulk.
trait HasPart {
    fn part_ref(&self) -> &Part;
    fn part_mut(&mut self) -> &mut Part;
}

impl HasPart for Programmer {
    fn part_ref(&self) -> &Part {
        &self.part
    }
    fn part_mut(&mut self) -> &mut Part {
        &mut self.part
    }
}

impl HasPart for Mcu {
    fn part_ref(&self) -> &Part {
        &self.part
    }
    fn part_mut(&mut self) -> &mut Part {
        &mut self.part
    }
}

/// An avrdude programmer.
#[derive(Debug, Clone)]
pub struct Programmer {
    pub part: Part,
}

impl Programmer {
    pub fn id(&self) -> &str {
        &self.part.id
    }

    /// Effective description (falls back to parent's description).
    pub fn desc(&self, all: &[Programmer]) -> String {
        self.desc_at(all, 0)
    }

    fn desc_at(&self, all: &[Programmer], depth: usize) -> String {
        if let Some(idx) = self.part.parent_idx {
            if depth < MAX_PARENT_DEPTH {
                if let Some(p) = all.get(idx) {
                    if !p.part.desc.is_empty() {
                        return p.part.desc.clone();
                    }
                    return p.desc_at(all, depth + 1);
                }
            }
        }
        if !self.part.desc.is_empty() {
            self.part.desc.clone()
        } else {
            // No description anywhere in the parent chain: fall back to the id.
            self.part.id.clone()
        }
    }
}

/// An avrdude MCU.
#[derive(Debug, Clone)]
pub struct Mcu {
    pub part: Part,
    pub signature: String,
    pub flash: i32,
    pub eeprom: i32,
    pub memory_types: Vec<String>,
}

impl Mcu {
    pub fn id(&self) -> &str {
        &self.part.id
    }

    /// Effective flash size (falls back to parent's).
    pub fn flash(&self, all: &[Mcu]) -> i32 {
        self.flash_at(all, 0)
    }

    fn flash_at(&self, all: &[Mcu], depth: usize) -> i32 {
        if self.flash != -1 {
            return self.flash;
        }
        if let Some(idx) = self.part.parent_idx {
            if depth < MAX_PARENT_DEPTH {
                if let Some(p) = all.get(idx) {
                    return p.flash_at(all, depth + 1);
                }
            }
        }
        0
    }

    /// Effective EEPROM size (falls back to parent's).
    pub fn eeprom(&self, all: &[Mcu]) -> i32 {
        self.eeprom_at(all, 0)
    }

    fn eeprom_at(&self, all: &[Mcu], depth: usize) -> i32 {
        if self.eeprom != -1 {
            return self.eeprom;
        }
        if let Some(idx) = self.part.parent_idx {
            if depth < MAX_PARENT_DEPTH {
                if let Some(p) = all.get(idx) {
                    return p.eeprom_at(all, depth + 1);
                }
            }
        }
        0
    }

    /// Effective signature (falls back to parent's).
    pub fn signature(&self, all: &[Mcu]) -> String {
        self.signature_at(all, 0)
    }

    fn signature_at(&self, all: &[Mcu], depth: usize) -> String {
        if !self.signature.is_empty() {
            return self.signature.clone();
        }
        if let Some(idx) = self.part.parent_idx {
            if depth < MAX_PARENT_DEPTH {
                if let Some(p) = all.get(idx) {
                    return p.signature_at(all, depth + 1);
                }
            }
        }
        "?".to_string()
    }

    /// All memory types, including those inherited from parents.
    pub fn memory_types(&self, all: &[Mcu]) -> Vec<String> {
        self.memory_types_at(all, 0)
    }

    fn memory_types_at(&self, all: &[Mcu], depth: usize) -> Vec<String> {
        let mut types = self.memory_types.clone();
        if let Some(idx) = self.part.parent_idx {
            if depth < MAX_PARENT_DEPTH {
                if let Some(p) = all.get(idx) {
                    types.extend(p.memory_types_at(all, depth + 1));
                }
            }
        }
        types
    }

    /// ATA661xx parts are combo chips that share a signature with the
    /// standalone microcontroller, so they are skipped during detection.
    pub fn ignore_on_detect(&self) -> bool {
        self.part.id.starts_with("ata661") || self.part.id.starts_with("a661")
    }
}

/// Which memory section a `size` line belongs to while parsing.
#[derive(PartialEq, Clone, Copy)]
enum ParseMemType {
    None,
    Flash,
    Eeprom,
    Unknown,
}

/// Result of a completed avrdude run.
#[derive(Debug, Clone)]
pub struct ProcessOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration: Duration,
}

impl ProcessOutput {
    pub fn success(&self) -> bool {
        self.exit_code == 0
    }

    /// Lowercase the log and strip USBasp firmware noise (avrdude 7.1+
    /// prints these as errors even though they are warnings).
    pub fn clean_log(&self) -> String {
        self.stderr
            .to_lowercase()
            .replace("error: cannot set sck period", "")
    }
}

/// Events sent from the worker thread back to the UI.
pub enum ProcessEvent {
    /// A chunk of stderr output.
    Output(String),
    /// The process finished, with the task kind it was running.
    Finished(TaskKind, ProcessOutput),
}

/// Build a Command for the avrdude binary with piped stdio and
/// platform-specific creation flags. On Windows, avrdude is a console
/// application; without CREATE_NO_WINDOW, spawning it from this GUI app
/// flashes a console window for every run.
fn new_command(binary: &str, args: &[String]) -> Command {
    let mut cmd = Command::new(binary);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Handles the avrdude binary: version, config parsing, launching processes.
pub struct Avrdude {
    pub version: String,
    pub programmers: Vec<Programmer>,
    pub mcus: Vec<Mcu>,
    /// Path to the avrdude binary (defaults to `avrdude` on $PATH).
    pub binary: String,
    /// Explicit path to avrdude.conf (empty = auto-detect).
    pub conf_loc: String,
    rx: Option<Receiver<ProcessEvent>>,
    start: Option<Instant>,
    /// The running child process, shared so `stop_process()` can kill it from
    /// the UI thread even while a waiter thread is polling it.
    child: Arc<Mutex<Option<Child>>>,
    /// The task kind of the currently running process (None = idle).
    active_task: Option<TaskKind>,
}

impl Default for Avrdude {
    fn default() -> Self {
        Self::new()
    }
}

impl Avrdude {
    pub fn new() -> Self {
        Self {
            version: String::new(),
            programmers: Vec::new(),
            mcus: Vec::new(),
            binary: "avrdude".to_string(),
            conf_loc: String::new(),
            rx: None,
            start: None,
            child: Arc::new(Mutex::new(None)),
            active_task: None,
        }
    }

    /// True while an avrdude process is running (before its `Finished` event
    /// has been polled). Used to disable conflicting action buttons.
    pub fn is_running(&self) -> bool {
        self.active_task.is_some()
    }

    /// The task kind of the currently running process, or None if idle.
    pub fn task_kind(&self) -> Option<TaskKind> {
        self.active_task
    }

    /// Kill the running avrdude process (original: btnStop_Click → p.Kill()).
    /// Returns true if a kill signal was sent. The waiter thread notices the
    /// death and delivers the final `Finished` event as usual.
    pub fn stop_process(&self) -> bool {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(child) = guard.as_mut() {
                return child.kill().is_ok();
            }
        }
        false
    }

    /// Kill any running process and drop its event channel (used on window
    /// close so no avrdude survives the app).
    pub fn cleanup(&mut self) {
        self.stop_process();
        self.rx = None;
        self.active_task = None;
    }

    /// Find avrdude.conf: explicit path first, then the platform's default
    /// locations (see [`default_conf_candidates`]).
    pub fn find_conf(&self) -> Option<String> {
        if !self.conf_loc.is_empty() {
            let p = std::path::Path::new(&self.conf_loc);
            if p.exists() {
                return Some(self.conf_loc.clone());
            }
        }
        for candidate in default_conf_candidates(&self.binary) {
            if candidate.exists() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        None
    }

    /// Build the argument vector, prepending `-C <conf>` when a config file
    /// is set or found. `-C` is only added when there are actual arguments:
    /// the version check runs avrdude with no args (original Avrdude.cs does
    /// the same), and with `-C` avrdude 7.x errors out ("no programmer has
    /// been specified") before printing its version banner.
    fn build_args(&self, args: &str) -> Vec<String> {
        let mut full: Vec<String> = Vec::new();
        if !args.trim().is_empty() {
            if let Some(conf) = self.find_conf() {
                full.push("-C".to_string());
                full.push(conf);
            }
            full.extend(split_args(args));
        }
        full
    }

    /// Load everything: version + config file. Returns a status message for
    /// the log (original: Avrdude.loadConfig writes the loaded-parts summary
    /// to the console). Empty string = nothing to report.
    pub fn load(&mut self) -> String {
        self.get_version();
        self.programmers.clear();
        self.mcus.clear();
        let msg = self.load_config();
        // Resolving a programmer's description walks the parent chain, so
        // parent indices must exist before sorting by desc. Sorting moves
        // parts around, so they are re-resolved against the final order
        // afterwards (see below).
        Self::resolve_parent_indices(&mut self.programmers);
        // Sort programmers by their resolved description (case-insensitive),
        // like AVRDUDESS; fall back to the id when descriptions tie. The sort
        // keys are precomputed because `desc()` borrows the list while the
        // sorted result is assigned back to it.
        let keys: Vec<(String, String)> = self
            .programmers
            .iter()
            .map(|p| (p.desc(&self.programmers).to_lowercase(), p.id().to_string()))
            .collect();
        // Compare (lowercased desc, id) tuples: description first, id as the
        // tie-breaker. Ids are unique, so this is a total order.
        let mut keyed: Vec<((String, String), Programmer)> = keys
            .into_iter()
            .zip(std::mem::take(&mut self.programmers).into_iter())
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        self.programmers = keyed.into_iter().map(|(_, p)| p).collect();
        Self::resolve_parent_indices(&mut self.programmers);
        self.mcus.sort_by(|a, b| a.part.desc.cmp(&b.part.desc));
        // Sorting moved parts around, so the parent references stored as ids
        // during parsing must be re-resolved against the final order. Stale
        // indices would make a part point at itself or into a cycle, which
        // overflows the stack in the recursive accessors (desc/flash/eeprom/
        // signature/memory_types).
        Self::resolve_parent_indices(&mut self.mcus);
        msg
    }

    /// Rebuild every part's `parent_idx` from its stored `parent_id`, using
    /// the current positions in `items`. Parts with a missing or unknown
    /// parent id end up with `parent_idx = None`.
    fn resolve_parent_indices<T: HasPart>(items: &mut [T]) {
        let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, item) in items.iter().enumerate() {
            index.insert(item.part_ref().id.clone(), i);
        }
        for item in items.iter_mut() {
            let part = item.part_mut();
            part.parent_idx = part
                .parent_id
                .as_ref()
                .and_then(|pid| index.get(pid).copied());
        }
    }

    /// Get the avrdude version by running it with no arguments.
    fn get_version(&mut self) {
        self.version = String::new();
        if let Some(output) = self.run_sync("") {
            let log = &output.stderr;
            if let Some(pos) = log.find("avrdude version") {
                let tail = &log[pos..];
                let parts: Vec<&str> = tail.split_whitespace().collect();
                if parts.len() > 2 {
                    self.version = parts[2].replace(',', "");
                }
            }
        }
    }

    /// Run avrdude synchronously, capturing all output. Only used for the
    /// startup version check (mirrors the original's synchronous startup).
    fn run_sync(&self, args: &str) -> Option<ProcessOutput> {
        let argv = self.build_args(args);
        let start = Instant::now();
        let output = new_command(&self.binary, &argv).output().ok()?;
        Some(ProcessOutput {
            exit_code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            duration: start.elapsed(),
        })
    }

    /// Launch avrdude in the background for the given task kind. Output
    /// arrives as `ProcessEvent`s from `poll()` (stderr chunks stream as they
    /// are produced; the final `Finished` event carries the task kind, exit
    /// code and full stdout/stderr). The UI thread never blocks: a waiter
    /// thread polls the child with `try_wait()` so `stop_process()` can kill
    /// it at any time. Returns false if the process could not be spawned.
    pub fn launch(&mut self, kind: TaskKind, args: &str) -> bool {
        // Discard any previous receiver and mark the task as active. Kill a
        // stale child first (defensive; the UI disables buttons while busy).
        self.rx = None;
        self.start = Some(Instant::now());
        self.active_task = Some(kind);
        self.stop_process();

        let argv = self.build_args(args);
        let binary = self.binary.clone();

        let mut child = match new_command(&binary, &argv).spawn() {
            Ok(c) => c,
            Err(_) => {
                self.active_task = None;
                return false;
            }
        };

        let (tx, rx) = channel::<ProcessEvent>();
        self.rx = Some(rx);

        // Take stdout/stderr out of the child so threads can own them.
        let stderr = child.stderr.take();
        let stdout = child.stdout.take();

        // Share the child handle so stop_process() can kill it while the
        // waiter thread below polls it with try_wait().
        {
            let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(child);
        }
        let slot = Arc::clone(&self.child);

        // Stream stderr in small chunks so live progress bars (`#`) render immediately
        // without waiting for a trailing newline (`\n`).
        let stderr_thread = if let Some(mut stderr) = stderr {
            let tx_err = tx.clone();
            Some(thread::spawn(move || {
                let mut acc = String::new();
                let mut buf = [0u8; 8];
                while let Ok(n) = stderr.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let chunk = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let _ = tx_err.send(ProcessEvent::Output(chunk.clone()));
                    acc.push_str(&chunk);
                }
                acc
            }))
        } else {
            None
        };

        // Collect stdout in its own thread.
        let stdout_thread = thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut stdout) = stdout {
                let _ = stdout.read_to_string(&mut s);
            }
            s
        });

        // Wait for the process to exit, then report the final result. Polling
        // with try_wait() (instead of a blocking wait()) keeps the child slot
        // lock-free between polls so Stop can acquire it and kill instantly.
        let start = Instant::now();
        thread::spawn(move || {
            let status = loop {
                {
                    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(c) = guard.as_mut() {
                        match c.try_wait() {
                            Ok(Some(s)) => break s,
                            Ok(None) => {}
                            Err(_) => break std::process::ExitStatus::default(),
                        }
                    } else {
                        // Child was taken (should not happen); give up.
                        break std::process::ExitStatus::default();
                    }
                }
                thread::sleep(Duration::from_millis(50));
            };

            let stdout_str = stdout_thread.join().unwrap_or_default();
            let stderr_str = match stderr_thread {
                Some(t) => t.join().unwrap_or_default(),
                None => String::new(),
            };

            let _ = tx.send(ProcessEvent::Finished(
                kind,
                ProcessOutput {
                    exit_code: status.code().unwrap_or(-1),
                    stdout: stdout_str,
                    stderr: stderr_str,
                    duration: start.elapsed(),
                },
            ));
        });

        true
    }

    /// Poll for a single event from a background process. Returns `None`
    /// if no process is running or no event is pending. The `Finished`
    /// event is the last one; afterwards this returns `None`. Receiving it
    /// also clears the active-task state (buttons re-enable).
    pub fn poll(&mut self) -> Option<ProcessEvent> {
        let rx = self.rx.take()?;
        match rx.try_recv() {
            Ok(event) => {
                if matches!(event, ProcessEvent::Finished(_, _)) {
                    // Final event: the task is over. Clear the child slot so
                    // stop_process() is a no-op when idle and no stale handle
                    // lingers for a future launch to replace.
                    self.active_task = None;
                    if let Ok(mut guard) = self.child.lock() {
                        *guard = None;
                    }
                } else {
                    // More events may follow; keep the receiver.
                    self.rx = Some(rx);
                }
                Some(event)
            }
            Err(TryRecvError::Disconnected) => {
                self.active_task = None;
                None
            }
            Err(TryRecvError::Empty) => {
                self.rx = Some(rx);
                None
            }
        }
    }

    /// Extract the detected MCU signature from a completed detect run.
    /// Returns the signature (lowercase, no spaces or 0x prefixes), or an
    /// empty string if detection failed. Pure function over the output so it
    /// can run in the UI's completion handler without blocking.
    pub fn parse_signature(output: &ProcessOutput) -> String {
        let log = &output.stderr;
        if let Some(sig_idx) = log.find("signature = ") {
            // "signature = " is 12 chars; need 8 more after it.
            if log.len() > sig_idx + 12 + 8 {
                // Take 8 chars, then strip spaces and 0x prefixes.
                let raw: String = log[sig_idx + 12..].chars().take(8).collect();
                let cleaned = raw.replace(' ', "").replace("0x", "");
                return cleaned.to_lowercase();
            }
        }
        // AVRDUDE v8.0 does not print a signature on success;
        // assume ATmega8 (see gen_read_sig's -p m8 fallback).
        let log_clean = output.clean_log();
        if !log_clean.contains("error") {
            return "1e9307".to_string();
        }
        String::new()
    }

    /// Parse fuse/lock values read by avrdude from stdout. Returns one
    /// `(type, value)` pair per type that produced a value; types avrdude
    /// skipped (e.g. efuse on ATmega8) are simply absent so the caller keeps
    /// their current UI value for them. Pure function over the output (used
    /// by the non-blocking completion handler).
    pub fn parse_fuse_values(
        output: &ProcessOutput,
        types: &[FuseLockType],
    ) -> Vec<(FuseLockType, String)> {
        let log = output.clean_log();
        if log.contains("error") || log.contains("fail") {
            return Vec::new();
        }

        // avrdude prints one hex value per line on stdout ("0xe1" or bare
        // "e1"), in the order of the -U options, but skips memory types the
        // part doesn't define, so there can be fewer values than types.
        let values: Vec<String> = output
            .stdout
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| {
                let h = l.strip_prefix("0x").unwrap_or(l);
                !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
            })
            .collect();

        // Drop types avrdude warned it skipped ("Warning: skipping -U
        // efuse:... as memory not defined for part ATmega8") so the remaining
        // values stay aligned with their types.
        let stderr = output.stderr.to_lowercase();
        let mapped: Vec<FuseLockType> = types
            .iter()
            .filter(|t| !stderr.contains(&format!("skipping -u {}", t.description())))
            .copied()
            .collect();

        // Zip in order; zip truncates to the shorter side, so a partial read
        // (fewer values than mapped types) still posts what was read. When
        // avrdude printed no skip warnings, `mapped` equals `types` and this
        // is plain positional mapping.
        mapped.iter().zip(values).map(|(t, v)| (*t, v)).collect()
    }

    /// Parse avrdude.conf and populate programmers/MCUs. Returns a status
    /// message for the log (original: Avrdude.loadConfig console output).
    fn load_config(&mut self) -> String {
        let conf_path = match self.find_conf() {
            Some(p) => p,
            None => return "avrdude.conf is missing!".to_string(),
        };

        match parse_conf(&conf_path) {
            Ok((programmers, mcus)) => {
                self.programmers = programmers;
                self.mcus = mcus;
            }
            Err(e) => {
                eprintln!("Failed to parse {}: {}", conf_path, e);
                return format!("Unable to read {}: {}", base_name(&conf_path), e);
            }
        }

        if self.programmers.is_empty() && self.mcus.is_empty() {
            return format!("Nothing was found in config file {}", base_name(&conf_path));
        }

        // Counts of non-deprecated parts, like the original's
        // FindAll(x => !x.ignore) (user-hidden parts are still counted).
        let progs = self.programmers.iter().filter(|p| !p.part.ignore).count();
        let mcus = self.mcus.iter().filter(|m| !m.part.ignore).count();
        format!("Loaded {} programmers and {} MCUs", progs, mcus)
    }
}

/// Base name of a path for log messages (the original logs just the file
/// name, e.g. "avrdude.conf").
fn base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// Parse an avrdude.conf file, returning programmers and MCUs.
pub fn parse_conf(path: &str) -> Result<(Vec<Programmer>, Vec<Mcu>), String> {
    let content =
        std::fs::read_to_string(path).map_err(|e| format!("failed to read {}: {}", path, e))?;

    if content.len() > 10 * 1024 * 1024 {
        return Err(format!("config file is too large (>10 MB)"));
    }

    let mut programmers: Vec<Programmer> = Vec::new();
    let mut mcus: Vec<Mcu> = Vec::new();

    let trim_chars: &[char] = &[' ', '"', ';'];

    let mut parent_id: Option<String> = None;
    let mut id: Option<String> = None;
    let mut desc: Option<String> = None;
    let mut signature: Option<String> = None;
    let mut flash: i32 = -1;
    let mut eeprom: i32 = -1;
    let mut memory_types: Vec<String> = Vec::new();
    let mut mem_type = ParseMemType::None;
    let mut is_programmer = false;
    let mut valid = false;

    for line in content.lines() {
        let s = line.trim();

        let starts_programmer = s.starts_with("programmer");
        let starts_part = s.starts_with("part");

        if starts_programmer || starts_part {
            parent_id = None;
            id = None;
            desc = None;
            signature = None;
            flash = -1;
            eeprom = -1;
            memory_types = Vec::new();
            mem_type = ParseMemType::None;
            valid = true;
            is_programmer = starts_programmer;

            // Get parent ID if present on the header line.
            let words: Vec<&str> = s.split_whitespace().collect();
            if words.len() > 2 && words[1].trim_matches(trim_chars) == "parent" {
                parent_id = Some(words[2].trim_matches(trim_chars).to_string());
            }
        } else if s == ";" {
            if mem_type != ParseMemType::None {
                mem_type = ParseMemType::None;
            } else if valid {
                save_part(
                    &mut programmers,
                    &mut mcus,
                    is_programmer,
                    &parent_id,
                    &id,
                    &desc,
                    &signature,
                    flash,
                    eeprom,
                    &memory_types,
                );
                valid = false;
            }
        } else if valid {
            if let Some(pos) = s.find('=') {
                if pos > 0 {
                    let key = s[..pos].trim().to_string();
                    let val = s[pos + 1..].trim_matches(trim_chars).to_string();

                    match key.as_str() {
                        // Keep the raw text (quotes included) so split_ids can
                        // handle multi-alias lines like `id = "a", "b";`
                        // (AVRDUDE 7.2+). The pre-trimmed `val` would strip
                        // the outer quotes but leave the inner ones mangled.
                        "id" => id = Some(s[pos + 1..].to_string()),
                        "desc" => desc = Some(val),
                        "signature" => {
                            let mut sig = val;
                            // Remove 0x and spaces (0xAA 0xAA 0xAA -> AAAAAA).
                            sig = sig.replace("0x", "").replace(' ', "");
                            signature = Some(sig.to_lowercase());
                        }
                        "size"
                            if mem_type != ParseMemType::None
                                && mem_type != ParseMemType::Unknown =>
                        {
                            let mem_tmp = parse_size(&val);
                            if mem_type == ParseMemType::Flash {
                                flash = mem_tmp;
                            } else if mem_type == ParseMemType::Eeprom {
                                eeprom = mem_tmp;
                            }
                        }
                        _ => {}
                    }
                }
            } else if s.starts_with("memory") {
                if let Some(pos) = s.find('"') {
                    let rest = &s[pos + 1..];
                    if let Some(end) = rest.find('"') {
                        let mem = rest[..end].to_lowercase();
                        if mem == "flash" {
                            mem_type = ParseMemType::Flash;
                        } else if mem == "eeprom" {
                            mem_type = ParseMemType::Eeprom;
                        } else {
                            mem_type = ParseMemType::Unknown;
                        }
                        memory_types.push(mem);
                    }
                }
            }
        }
    }

    Ok((programmers, mcus))
}

/// Save a parsed part, splitting comma-separated multiple IDs into separate
/// parts (AVRDUDE 7.2+ allows alias IDs in one entry).
#[allow(clippy::too_many_arguments)]
fn save_part(
    programmers: &mut Vec<Programmer>,
    mcus: &mut Vec<Mcu>,
    is_programmer: bool,
    parent_id: &Option<String>,
    id: &Option<String>,
    desc: &Option<String>,
    signature: &Option<String>,
    flash: i32,
    eeprom: i32,
    memory_types: &Vec<String>,
) {
    let id = match id {
        Some(id) => id.clone(),
        None => return,
    };

    let ids = split_ids(&id);
    if !ids.is_empty() {
        // Use the parsed (quote-stripped) ids. One entry covers both the plain
        // `"name"` form and multi-alias `"a", "b"` lines; an empty result means
        // an unquoted value, which is used as-is below.
        for sub_id in ids {
            save_part(
                programmers,
                mcus,
                is_programmer,
                parent_id,
                &Some(sub_id),
                desc,
                signature,
                flash,
                eeprom,
                memory_types,
            );
        }
        return;
    }

    if is_programmer {
        programmers.push(Programmer {
            part: Part::new(&id, desc.as_deref().unwrap_or(""), parent_id.clone()),
        });
    } else {
        // Formatting: XMEGA -> xmega, MEGA -> mega, TINY -> tiny.
        let desc = desc.as_deref().unwrap_or("");
        let desc = desc
            .to_uppercase()
            .replace("XMEGA", "xmega")
            .replace("MEGA", "mega")
            .replace("TINY", "tiny");

        mcus.push(Mcu {
            part: Part::new(&id, &desc, parent_id.clone()),
            signature: signature.clone().unwrap_or_default(),
            flash,
            eeprom,
            memory_types: memory_types.clone(),
        });
    }
}

/// Split a comma-separated list of quoted IDs:
/// `"m328p", "m328p0"` -> ["m328p", "m328p0"].
/// Mirrors the C# regex `"[ \t]*,[ \t]*"`.
fn split_ids(id: &str) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    let chars: Vec<char> = id.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        // Skip non-quote, non-comma characters.
        if chars[i] != '"' && chars[i] != ',' {
            i += 1;
            continue;
        }

        if chars[i] == ',' {
            // Look ahead for a quoted string after optional whitespace.
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '"' {
                // Collect the quoted segment.
                j += 1;
                let mut seg = String::new();
                while j < chars.len() && chars[j] != '"' {
                    seg.push(chars[j]);
                    j += 1;
                }
                result.push(seg);
                i = j + 1;
            } else {
                i += 1;
            }
        } else {
            // Found a quote: collect the segment, then continue.
            let mut j = i + 1;
            let mut seg = String::new();
            while j < chars.len() && chars[j] != '"' {
                seg.push(chars[j]);
                j += 1;
            }
            result.push(seg);
            i = j + 1;
        }
    }

    result
}

/// Parse a memory size value: decimal, or hex with a 0x prefix.
fn parse_size(val: &str) -> i32 {
    if let Ok(v) = val.parse::<i32>() {
        return v;
    }
    if let Some(hex) = val.strip_prefix("0x") {
        if let Ok(v) = i32::from_str_radix(hex, 16) {
            return v;
        }
    }
    0
}

/// Split a command-line string into arguments, respecting double quotes.
fn split_args(input: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => in_quotes = !in_quotes,
            ' ' | '\t' => {
                if !in_quotes {
                    if !current.is_empty() {
                        args.push(current.clone());
                        current.clear();
                    }
                } else {
                    current.push(c);
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// Run `avr-size <file>` and return the total size (text + data) in bytes.
/// Mirrors Avrsize.getSize()/parse() from the original C# code: parses the
/// second output line's first two columns (text, data) and sums them.
/// Returns None if the binary fails or the output can't be parsed.
pub fn avr_size(binary: &str, file: &str) -> Option<i32> {
    let args = vec![file.to_string()];
    let output = new_command(binary, &args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() < 2 {
        return None;
    }
    let cols: Vec<&str> = lines[1].split_whitespace().collect();
    if cols.len() < 2 {
        return None;
    }
    let text: i32 = cols[0].parse().ok()?;
    let data: i32 = cols[1].parse().ok()?;
    Some(text + data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_arg_adds_hex_prefix_for_immediate_mode() {
        // Immediate mode (`:m`) requires a `0x` hex prefix; without it avrdude
        // fails with "invalid data E1 in immediate mode: cannot parse".
        assert_eq!(FuseLockType::Lfuse.write_arg("E1"), "lfuse:w:0xE1:m");
        assert_eq!(FuseLockType::Hfuse.write_arg("99"), "hfuse:w:0x99:m");
        assert_eq!(FuseLockType::Efuse.write_arg("FF"), "efuse:w:0xFF:m");
        assert_eq!(FuseLockType::Lock.write_arg("FF"), "lock:w:0xFF:m");

        // Already-prefixed values must not be double-prefixed (any case).
        assert_eq!(FuseLockType::Lfuse.write_arg("0xE1"), "lfuse:w:0xE1:m");
        assert_eq!(FuseLockType::Hfuse.write_arg("0XE1"), "hfuse:w:0XE1:m");

        // Read args are unaffected by the prefix logic.
        assert_eq!(FuseLockType::Lfuse.read_arg(), "lfuse:r:-:h");
    }

    #[test]
    fn parse_conf_handles_multi_alias_programmer_ids() {
        // AVRDUDE 7.2+ allows several alias ids on one `id` line; the parser
        // must split them into separate programmers instead of producing
        // mangled entries like `'`.
        let conf = r#"programmer # pickit_basic
    id                     = "pickit_basic", "pickit_basic_mplab";
    desc                   = "MPLAB(R) PICkit Basic in JTAG mode";
;
programmer
    id                     = "dryrun";
    desc                   = "Dry run programmer";
;
"#;
        let path = std::env::temp_dir().join("avrdudess_test_multi_id.conf");
        std::fs::write(&path, conf).unwrap();

        let (programmers, _mcus) = parse_conf(path.to_str().unwrap()).unwrap();
        let ids: Vec<&str> = programmers.iter().map(|p| p.id()).collect();

        assert_eq!(ids, vec!["pickit_basic", "pickit_basic_mplab", "dryrun"]);
        // No garbage entries (the old bug produced ids like ", ").
        assert!(programmers
            .iter()
            .all(|p| !p.id().contains(',') && !p.id().contains('"')));

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn parse_fuse_values_skips_undefined_efuse_on_atmega8() {
        // Real avrdude 8.3 output for `-p m8 -U lfuse:r:-:h -U hfuse:r:-:h
        // -U efuse:r:-:h -U lock:r:-:h`: ATmega8 defines no efuse, so avrdude
        // skips it and stdout carries only three hex values. The old parser
        // required exactly four lines and posted nothing to the UI.
        let output = ProcessOutput {
            exit_code: 0,
            stdout: "0xe1\n0xd9\n0xff\n".to_string(),
            stderr: "\nProcessing -U lfuse:r:-:h\nReading lfuse memory ...\n\
                     Processing -U hfuse:r:-:h\nReading hfuse memory ...\n\
                     Processing -U efuse:r:-:h\nWarning: skipping -U efuse:... \
                     as memory not defined for part ATmega8\n\
                     Processing -U lock:r:-:h\nReading lock memory ...\n\
                     Avrdude done.  Thank you.\n"
                .to_string(),
            duration: std::time::Duration::ZERO,
        };
        let types = [
            FuseLockType::Lfuse,
            FuseLockType::Hfuse,
            FuseLockType::Efuse,
            FuseLockType::Lock,
        ];

        let values = Avrdude::parse_fuse_values(&output, &types);

        assert_eq!(
            values,
            vec![
                (FuseLockType::Lfuse, "0xe1".to_string()),
                (FuseLockType::Hfuse, "0xd9".to_string()),
                (FuseLockType::Lock, "0xff".to_string()),
            ]
        );
        // Efuse must not be mapped to lock's value.
        assert!(!values.iter().any(|(t, _)| *t == FuseLockType::Efuse));
    }

    #[test]
    fn parse_fuse_values_maps_all_four_when_nothing_skipped() {
        let output = ProcessOutput {
            exit_code: 0,
            stdout: "0x64\n0xd7\n0xff\n0x5c\n".to_string(),
            stderr: String::new(),
            duration: std::time::Duration::ZERO,
        };
        let types = [
            FuseLockType::Lfuse,
            FuseLockType::Hfuse,
            FuseLockType::Efuse,
            FuseLockType::Lock,
        ];

        let values = Avrdude::parse_fuse_values(&output, &types);

        assert_eq!(values.len(), 4);
        assert_eq!(values[0], (FuseLockType::Lfuse, "0x64".to_string()));
        assert_eq!(values[3], (FuseLockType::Lock, "0x5c".to_string()));
    }

    #[test]
    fn parent_indices_survive_sorting() {
        // Regression test for the Detect stack overflow: parse_conf stores
        // parent references as ids, but load() sorts the lists afterwards.
        // If parent_idx isn't re-resolved after sorting, a part can end up
        // pointing at itself (in the real 8.3 conf, m6450a -> itself) and the
        // recursive accessors overflow the stack. Here the parse order is
        // child_a, child_b, base; sorting by desc reverses it, so stale
        // indices would point child_a at child_b's old slot etc.
        let conf = r#"part parent "base" # child_a
    id                     = "child_a";
    desc                   = "Child A";
    signature              = 0x11 0x22 0x33;
;
part parent "child_a" # child_b
    id                     = "child_b";
    desc                   = "Child B";
;
part # base
    id                     = "base";
    desc                   = "Base part";
    signature              = 0xaa 0xbb 0xcc;
;
"#;
        let path = std::env::temp_dir().join("avrdudess_test_parents.conf");
        std::fs::write(&path, conf).unwrap();

        let (_programmers, mut mcus) = parse_conf(path.to_str().unwrap()).unwrap();
        assert_eq!(mcus.len(), 3);

        // Sort exactly like Avrdude::load does...
        mcus.sort_by(|a, b| a.part.desc.cmp(&b.part.desc));
        // ...then re-resolve the parent indices (the fix under test).
        Avrdude::resolve_parent_indices(&mut mcus);

        // Every resolved parent must point at the part with the matching id.
        for m in &mcus {
            if let Some(pid) = &m.part.parent_id {
                let expected = mcus.iter().position(|o| o.id() == pid.as_str());
                assert_eq!(
                    m.part.parent_idx,
                    expected,
                    "parent of {} did not resolve to {}",
                    m.id(),
                    pid
                );
            }
        }

        // Inheritance still works after the sort: child_b -> child_a -> base.
        let by_id = |id: &str| mcus.iter().find(|m| m.id() == id).unwrap();
        assert_eq!(by_id("child_a").signature(&mcus), "112233");
        assert_eq!(by_id("child_b").signature(&mcus), "112233");
        assert_eq!(by_id("base").signature(&mcus), "aabbcc");

        std::fs::remove_file(&path).ok();
    }
}
