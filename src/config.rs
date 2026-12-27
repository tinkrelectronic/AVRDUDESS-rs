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

// Configuration and presets storage (~/.config/avrdudess/)
// Port of Config.cs / Presets.cs / HashSetD.cs / XmlFile.cs

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use quick_xml::{de, se};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Constants (from Form1.cs / ConfigData)
// ---------------------------------------------------------------------------

/// File operation modes (from Form1.cs FILEOP_* constants).
pub const FILEOP_WRITE: &str = "w";
pub const FILEOP_READ: &str = "r";
pub const FILEOP_VERIFY: &str = "v";

/// Configuration file format version (ConfigData.CONFIG_VERSION).
pub const CONFIG_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Config directory resolution
// ---------------------------------------------------------------------------

/// Resolve the config directory: `$XDG_CONFIG_HOME/avrdudess`, falling back
/// to `~/.config/avrdudess`.
pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME") {
        let p = PathBuf::from(dir);
        if p.is_absolute() {
            return p.join("avrdudess");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("avrdudess");
    }
    PathBuf::from(".")
}

// ---------------------------------------------------------------------------
// PresetData (Presets.cs)
// ---------------------------------------------------------------------------

/// A saved programming preset.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetData {
    pub name: String,
    pub programmer: String,
    pub mcu: String,
    pub port: String,
    pub baud: String,
    pub bitclock: String,
    pub flash_file: String,
    pub flash_format: String,
    pub flash_op: String,
    pub eeprom_file: String,
    pub eeprom_format: String,
    pub eeprom_op: String,
    pub force: bool,
    pub disable_verify: bool,
    pub disable_flash_erase: bool,
    pub erase_flash_and_eeprom: bool,
    pub do_not_write: bool,
    pub lfuse: String,
    pub hfuse: String,
    pub efuse: String,
    pub set_fuses: bool,
    pub lock_bits: String,
    pub set_lock: bool,
    pub additional: String,
    pub verbosity: u8,
}

impl Default for PresetData {
    fn default() -> Self {
        Self {
            name: String::new(),
            programmer: String::new(),
            mcu: String::new(),
            port: String::new(),
            baud: String::new(),
            bitclock: String::new(),
            flash_file: String::new(),
            flash_format: "a".to_string(),
            flash_op: FILEOP_WRITE.to_string(),
            eeprom_file: String::new(),
            eeprom_format: "a".to_string(),
            eeprom_op: FILEOP_WRITE.to_string(),
            force: false,
            disable_verify: false,
            disable_flash_erase: false,
            erase_flash_and_eeprom: false,
            do_not_write: false,
            lfuse: String::new(),
            hfuse: String::new(),
            efuse: String::new(),
            set_fuses: false,
            lock_bits: String::new(),
            set_lock: false,
            additional: String::new(),
            verbosity: 0,
        }
    }
}

impl PresetData {
    /// Create a new preset with the given name (Presets.cs PresetData(string)).
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), ..Self::default() }
    }

    /// Copy all fields from `source` into `self` (Presets.cs copyFrom).
    pub fn copy_from(&mut self, source: &PresetData) {
        self.name = source.name.clone();
        self.programmer = source.programmer.clone();
        self.mcu = source.mcu.clone();
        self.port = source.port.clone();
        self.baud = source.baud.clone();
        self.bitclock = source.bitclock.clone();
        self.flash_file = source.flash_file.clone();
        self.flash_format = source.flash_format.clone();
        self.flash_op = source.flash_op.clone();
        self.eeprom_file = source.eeprom_file.clone();
        self.eeprom_format = source.eeprom_format.clone();
        self.eeprom_op = source.eeprom_op.clone();
        self.force = source.force;
        self.disable_verify = source.disable_verify;
        self.disable_flash_erase = source.disable_flash_erase;
        self.erase_flash_and_eeprom = source.erase_flash_and_eeprom;
        self.do_not_write = source.do_not_write;
        self.lfuse = source.lfuse.clone();
        self.hfuse = source.hfuse.clone();
        self.efuse = source.efuse.clone();
        self.set_fuses = source.set_fuses;
        self.lock_bits = source.lock_bits.clone();
        self.set_lock = source.set_lock;
        self.additional = source.additional.clone();
        self.verbosity = source.verbosity;
    }
}

// ---------------------------------------------------------------------------
// Presets manager (Presets.cs)
// ---------------------------------------------------------------------------

/// Root element for presets.xml. quick-xml refuses to serialize a top-level
/// `Vec<T>` ("cannot serialize sequence without defined root tag"), so the
/// preset list is wrapped in this struct; each item serializes as a
/// `<PresetData>` child (the field rename sets the per-item tag).
#[derive(Serialize, Deserialize)]
struct PresetsFile {
    #[serde(rename = "PresetData")]
    items: Vec<PresetData>,
}

/// Manages the list of saved presets (presets.xml).
pub struct Presets {
    items: Vec<PresetData>,
    path: PathBuf,
    is_import: bool,
}

impl Presets {
    /// Create a new Presets manager using the default presets.xml location.
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            path: config_dir().join("presets.xml"),
            is_import: false,
        }
    }

    /// Create a Presets manager from an explicit file path (for import/export).
    pub fn from_file(path: PathBuf) -> Self {
        Self { items: Vec::new(), path, is_import: true }
    }

    /// Get the list of presets.
    pub fn items(&self) -> &[PresetData] {
        &self.items
    }

    /// Get a mutable reference to the preset at `index`, if in range.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut PresetData> {
        self.items.get_mut(index)
    }

    /// Append all `items` to this manager (used by import).
    pub fn extend(&mut self, items: Vec<PresetData>) {
        for item in items {
            self.add(item);
        }
    }

    /// Replace the entire contents with `items` (used by export).
    pub fn set_items(&mut self, items: Vec<PresetData>) {
        self.items = items;
    }

    /// Add a preset, bumping "Default" to the top.
    pub fn add(&mut self, preset: PresetData) {
        self.items.push(preset);
        self.bump_default();
    }

    /// Remove the preset at the given index, bumping "Default" to the top.
    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            self.bump_default();
        }
    }

    /// Make sure the "Default" preset is at the top of the list.
    fn bump_default(&mut self) {
        if let Some(idx) = self.items.iter().position(|p| p.name == "Default") {
            if idx > 0 {
                let p = self.items.remove(idx);
                self.items.insert(0, p);
            }
        }
    }

    /// Save the presets list to disk.
    pub fn save(&self) -> Result<(), String> {
        // quick-xml cannot serialize a bare Vec<T> ("cannot serialize sequence
        // without defined root tag"), which made every preset save fail; wrap
        // the list in a named root element instead.
        let wrapper = PresetsFile { items: self.items.clone() };
        let xml = se::to_string(&wrapper)
            .map_err(|e| format!("failed to serialize presets: {}", e))?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create config dir: {}", e))?;
        }
        fs::write(&self.path, xml)
            .map_err(|e| format!("failed to write presets: {}", e))?;
        Ok(())
    }

    /// Load the presets list from disk. If the file does not exist, start with
    /// a single "Default" preset (unless this is an import).
    pub fn load(&mut self) -> Result<(), String> {
        match fs::read_to_string(&self.path) {
            Ok(content) => {
                // Prefer the wrapped format written by save(); also accept a
                // bare sequence of <PresetData> elements (quick-xml can
                // deserialize those even though it cannot serialize them).
                match de::from_str::<PresetsFile>(&content)
                    .map(|f| f.items)
                    .or_else(|_| de::from_str::<Vec<PresetData>>(&content))
                {
                    Ok(items) => self.items = items,
                    Err(e) => {
                        return Err(format!("failed to parse presets: {}", e));
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.items = Vec::new();
                if !self.is_import {
                    self.items.push(PresetData::new("Default"));
                }
            }
            Err(e) => {
                return Err(format!("failed to read presets: {}", e));
            }
        }
        Ok(())
    }
}

impl Default for Presets {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// ConfigData (Config.cs)
// ---------------------------------------------------------------------------

/// Version to skip during update checks (ConfigData.SkipVersion).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SkipVersion {
    pub major: i32,
    pub minor: i32,
}

/// Lenient Option deserializer: quick-xml serializes `None` as an empty
/// element (`<tag/>`) that its struct deserializer rejects ("missing field"),
/// which used to make the whole config.xml unparseable and silently reset
/// every setting on launch. Treat a failed inner parse as `None` so one bad
/// optional field can't discard the rest of the configuration.
fn lenient_option<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(d).or_else(|_| Ok(None))
}

/// Window position (System.Drawing.Point equivalent).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WindowLocation {
    pub x: i32,
    pub y: i32,
}

/// Window size (System.Drawing.Size equivalent).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: i32,
    pub height: i32,
}

/// Application configuration (ConfigData from Config.cs).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigData {
    /// Config file format version.
    pub config_version: u32,
    /// Unix timestamp of the last update check.
    pub update_check: i64,
    /// Version to skip during update checks.
    pub skip_version: SkipVersion,
    /// Tool tips enabled.
    pub tool_tips: bool,
    /// avrdude binary location (empty = search $PATH).
    pub avrdude_loc: String,
    /// avrdude.conf location (empty = auto-detect).
    pub avrdude_conf_loc: String,
    /// avr-size binary location (empty = search $PATH).
    pub avr_size_loc: String,
    /// Persistent window position across sessions.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_option")]
    pub window_location: Option<WindowLocation>,
    /// Language to use.
    pub language: String,
    /// MCU IDs to hide from the dropdown list.
    pub hidden_mcus: HashSet<String>,
    /// Programmer IDs to hide from the dropdown list.
    pub hidden_programmers: HashSet<String>,
    /// Settings from when the program was last closed.
    pub previous_settings: PresetData,
    /// Enable saving settings when closing.
    pub use_previous_settings: bool,
    /// Persistent window size across sessions.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_option")]
    pub window_size: Option<WindowSize>,
    /// Check for updates on startup.
    pub check_for_updates: bool,
}

impl Default for ConfigData {
    fn default() -> Self {
        Self {
            config_version: 0,
            update_check: 0,
            skip_version: SkipVersion { major: 0, minor: 0 },
            tool_tips: true,
            avrdude_loc: String::new(),
            avrdude_conf_loc: String::new(),
            avr_size_loc: String::new(),
            window_location: None,
            language: "english".to_string(),
            hidden_mcus: HashSet::new(),
            hidden_programmers: HashSet::new(),
            previous_settings: PresetData::default(),
            use_previous_settings: true,
            window_size: None,
            check_for_updates: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Config manager (Config.cs)
// ---------------------------------------------------------------------------

/// Manages loading/saving the application configuration (config.xml).
pub struct Config {
    pub data: ConfigData,
    path: PathBuf,
}

impl Config {
    /// Create a new Config with default data and the default config.xml path.
    pub fn new() -> Self {
        Self { data: ConfigData::default(), path: config_dir().join("config.xml") }
    }

    /// Load the configuration from disk. If the file does not exist or cannot
    /// be parsed, fall back to defaults.
    pub fn load(&mut self) -> Result<(), String> {
        match fs::read_to_string(&self.path) {
            Ok(content) => {
                match de::from_str::<ConfigData>(&content) {
                    Ok(data) => {
                        self.data = data;
                    }
                    Err(e) => {
                        // Corrupt/unparseable config: keep defaults.
                        eprintln!("failed to parse config: {}", e);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // No config file yet: use defaults.
            }
            Err(e) => {
                return Err(format!("failed to read config: {}", e));
            }
        }

        // Check config file version (Config.cs Load).
        if self.data.config_version > CONFIG_VERSION {
            eprintln!(
                "Configuration file version ({}) is newer than expected ({}), \
                 things might not work properly...",
                self.data.config_version, CONFIG_VERSION
            );
        }

        Ok(())
    }

    /// Save the configuration to disk.
    pub fn save(&self) -> Result<(), String> {
        let data = {
            // Clone so we can bump the version without a mutable borrow.
            let mut d = self.data.clone();
            d.config_version = CONFIG_VERSION;
            d
        };
        let xml = se::to_string(&data)
            .map_err(|e| format!("failed to serialize config: {}", e))?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create config dir: {}", e))?;
        }
        fs::write(&self.path, xml)
            .map_err(|e| format!("failed to write config: {}", e))?;
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_data_round_trip() {
        let mut p = PresetData::new("MyPreset");
        p.programmer = "usbasp".to_string();
        p.mcu = "m328p".to_string();
        p.port = "/dev/ttyUSB0".to_string();
        p.baud = "115200".to_string();
        p.flash_file = "/tmp/fw.hex".to_string();
        p.flash_op = FILEOP_VERIFY.to_string();
        p.force = true;
        p.verbosity = 2;

        let xml = se::to_string(&p).expect("serialize preset");
        let parsed: PresetData = de::from_str(&xml).expect("deserialize preset");

        assert_eq!(parsed.name, "MyPreset");
        assert_eq!(parsed.programmer, "usbasp");
        assert_eq!(parsed.mcu, "m328p");
        assert_eq!(parsed.port, "/dev/ttyUSB0");
        assert_eq!(parsed.baud, "115200");
        assert_eq!(parsed.flash_file, "/tmp/fw.hex");
        assert_eq!(parsed.flash_op, FILEOP_VERIFY);
        assert_eq!(parsed.flash_format, "a"); // default preserved
        assert!(parsed.force);
        assert_eq!(parsed.verbosity, 2);
    }

    #[test]
    fn preset_data_copy_from() {
        let mut src = PresetData::new("Source");
        src.programmer = "stk500v2".to_string();
        src.mcu = "atmega328p".to_string();
        src.force = true;

        let mut dst = PresetData::new("Dest");
        dst.copy_from(&src);

        assert_eq!(dst.name, "Source");
        assert_eq!(dst.programmer, "stk500v2");
        assert_eq!(dst.mcu, "atmega328p");
        assert!(dst.force);
    }

    #[test]
    fn presets_bump_default() {
        let mut presets = Presets::new();
        presets.items.push(PresetData::new("Default"));
        presets.items.push(PresetData::new("Other"));

        // Manually reorder to simulate: Default not at top.
        // (add() bumps, but here we test bump_default directly via remove/add)
        presets.bump_default();
        assert_eq!(presets.items[0].name, "Default");
    }

    #[test]
    fn presets_save_load_round_trip() {
        // Regression: quick-xml cannot serialize a bare Vec<T> ("cannot
        // serialize sequence without defined root tag"), so every preset save
        // failed and presets never persisted across restarts.
        let path = std::env::temp_dir().join("avrdudess_test_presets_rt.xml");
        let _ = std::fs::remove_file(&path);

        let mut presets = Presets::from_file(path.clone());
        presets.add(PresetData::new("Default"));
        let mut test = PresetData::new("test");
        test.programmer = "usbasp".to_string();
        test.mcu = "atmega328p".to_string();
        presets.add(test);

        presets.save().expect("save presets");

        // The file must be wrapped in a root element, not a bare sequence.
        let xml = std::fs::read_to_string(&path).expect("read presets file");
        assert!(xml.contains("<PresetsFile>"), "missing root element: {}", xml);
        assert!(xml.contains("<PresetData>"), "missing item elements: {}", xml);

        // Reload and verify contents survive.
        let mut reloaded = Presets::from_file(path.clone());
        reloaded.load().expect("load presets");
        assert_eq!(reloaded.items().len(), 2);
        assert_eq!(reloaded.items()[0].name, "Default");
        assert_eq!(reloaded.items()[1].name, "test");
        assert_eq!(reloaded.items()[1].programmer, "usbasp");
        assert_eq!(reloaded.items()[1].mcu, "atmega328p");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn presets_load_accepts_bare_sequence() {
        // quick-xml can deserialize a bare sequence of <PresetData> elements
        // even though it cannot serialize one; load() must accept that shape
        // too (fallback path).
        let path = std::env::temp_dir().join("avrdudess_test_presets_bare.xml");
        let _ = std::fs::remove_file(&path);

        std::fs::write(&path, "<PresetData><name>a</name></PresetData>\
            <PresetData><name>b</name></PresetData>").expect("write bare presets");

        let mut presets = Presets::from_file(path.clone());
        presets.load().expect("load bare presets");
        assert_eq!(presets.items().len(), 2);
        assert_eq!(presets.items()[0].name, "a");
        assert_eq!(presets.items()[1].name, "b");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn config_data_defaults() {
        let cfg = ConfigData::default();
        assert!(cfg.tool_tips);
        assert_eq!(cfg.language, "english");
        assert!(cfg.use_previous_settings);
        assert!(cfg.check_for_updates);
        assert_eq!(cfg.config_version, 0);
        assert!(cfg.hidden_mcus.is_empty());
        assert!(cfg.hidden_programmers.is_empty());
    }

    #[test]
    fn config_data_round_trip() {
        let mut cfg = ConfigData::default();
        cfg.config_version = CONFIG_VERSION;
        cfg.avrdude_loc = "/usr/bin/avrdude".to_string();
        cfg.language = "german".to_string();
        cfg.hidden_mcus.insert("m328pb".to_string());
        cfg.window_location = Some(WindowLocation { x: 100, y: 200 });
        cfg.window_size = Some(WindowSize { width: 900, height: 680 });
        cfg.previous_settings.programmer = "usbasp".to_string();
        cfg.check_for_updates = false;

        let xml = se::to_string(&cfg).expect("serialize config");
        let parsed: ConfigData = de::from_str(&xml).expect("deserialize config");

        assert_eq!(parsed.config_version, CONFIG_VERSION);
        assert!(!parsed.check_for_updates);
        assert_eq!(parsed.avrdude_loc, "/usr/bin/avrdude");
        assert_eq!(parsed.language, "german");
        assert!(parsed.hidden_mcus.contains("m328pb"));
        assert_eq!(parsed.window_location.unwrap().x, 100);
        assert_eq!(parsed.window_location.unwrap().y, 200);
        assert_eq!(parsed.window_size.unwrap().width, 900);
        assert_eq!(parsed.window_size.unwrap().height, 680);
        assert_eq!(parsed.previous_settings.programmer, "usbasp");
    }

    #[test]
    fn config_data_none_option_fields_round_trip() {
        // Regression: quick-xml used to serialize None as an empty element
        // (<window_location/>) that failed to parse back, discarding the whole
        // config. Both directions must work for None values.
        let mut cfg = ConfigData::default();
        cfg.config_version = CONFIG_VERSION;
        cfg.avrdude_loc = "/usr/bin/avrdude".to_string();

        let xml = se::to_string(&cfg).expect("serialize config");
        // None fields must not be written as empty elements.
        assert!(!xml.contains("<window_location"));
        assert!(!xml.contains("<window_size"));

        let parsed: ConfigData = de::from_str(&xml).expect("deserialize config");
        assert_eq!(parsed.avrdude_loc, "/usr/bin/avrdude");
        assert!(parsed.window_location.is_none());
        assert!(parsed.window_size.is_none());
    }

    #[test]
    fn config_data_parses_legacy_empty_option_elements() {
        // Config files written by the buggy version contain empty elements for
        // None Option fields; they must still load (as None) instead of being
        // rejected wholesale.
        let xml = "<ConfigData><config_version>1</config_version><update_check>0</update_check>\
            <skip_version><major>0</major><minor>0</minor></skip_version><tool_tips>true</tool_tips>\
            <avrdude_loc>/usr/bin/avrdude</avrdude_loc><window_location/><window_size/>\
            <language>english</language><use_previous_settings>true</use_previous_settings>\
            <check_for_updates>true</check_for_updates></ConfigData>";

        let parsed: ConfigData = de::from_str(xml).expect("deserialize legacy config");
        assert_eq!(parsed.avrdude_loc, "/usr/bin/avrdude");
        assert!(parsed.window_location.is_none());
        assert!(parsed.window_size.is_none());
    }
}