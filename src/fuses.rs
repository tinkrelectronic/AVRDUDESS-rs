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

// Fuse bit definitions and fuse/lock value conversion
// Port of FusesAndLocks.cs (FusesList) + hex/binary helpers from
// FormFuseSelector.cs
//
// bits.xml is embedded at compile time (the C# original ships it as a
// bundled resource next to the executable).

// This module is ported ahead of its consumer (ui.rs); its public API is not
// yet called, so the compiler reports "never used" warnings. These clear once
// the UI wires the entry points up.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::OnceLock;

use quick_xml::de;
use serde::Deserialize;

/// Raw `<mcu>` entry from bits.xml.
#[derive(Debug, Clone, Deserialize)]
pub struct McuBitsXml {
    /// Fuse signature (e.g. "1e9781"), matched against the MCU signature.
    #[serde(rename = "@signature")]
    pub signature: String,
    /// Human-readable MCU name (e.g. "at90can128").
    #[serde(rename = "@name")]
    pub name: String,
    /// Comma-separated high fuse bit names (8 entries).
    pub high: String,
    /// Comma-separated low fuse bit names (8 entries).
    pub low: String,
    /// Comma-separated extended fuse bit names (8 entries).
    pub ext: String,
    /// Comma-separated lock bit names (8 entries); C# calls this `lb`.
    #[serde(rename = "lock")]
    pub lb: String,
}

/// Root `<fuseBits>` element of bits.xml.
#[derive(Debug, Deserialize)]
#[serde(rename = "fuseBits")]
pub struct FuseBitsXml {
    #[serde(rename = "mcu")]
    pub mcus: Vec<McuBitsXml>,
}

/// Bit names for one MCU signature, split into 4 groups of 8.
///
/// Mirrors `FusesList.FuseBitNames`: each group is the comma-separated
/// names from bits.xml; a group that does not have exactly 8 entries
/// (or is missing) becomes 8 `"?"` placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuseBitNames {
    /// Low fuse bit names (lfuse).
    pub lfd: [String; 8],
    /// High fuse bit names (hfuse).
    pub hfd: [String; 8],
    /// Extended fuse bit names (efuse).
    pub efd: [String; 8],
    /// Lock bit names.
    pub lbd: [String; 8],
}

impl Default for FuseBitNames {
    fn default() -> Self {
        Self {
            lfd: question_names(),
            hfd: question_names(),
            efd: question_names(),
            lbd: question_names(),
        }
    }
}

/// 8 `"?"` placeholders (C# `new string[8] { "?", "?", ... }`).
fn question_names() -> [String; 8] {
    std::array::from_fn(|_| "?".to_string())
}

impl FuseBitNames {
    /// Build from a raw XML entry (FuseBitNames(McuBitsXML) in C#).
    pub fn from_xml(bits: &McuBitsXml) -> Self {
        Self {
            lfd: get_bit_names(&bits.low),
            hfd: get_bit_names(&bits.high),
            efd: get_bit_names(&bits.ext),
            lbd: get_bit_names(&bits.lb),
        }
    }
}

/// Split a comma-separated bit name list into exactly 8 entries.
///
/// Mirrors the C# `GetBitNames`: if the list does not have exactly
/// 8 entries, every entry becomes `"?"`. Empty entries are kept as-is
/// (a bit may legitimately have no name).
fn get_bit_names(s: &str) -> [String; 8] {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() == 8 {
        parts
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap_or_default()
    } else {
        question_names()
    }
}

/// Fuse bit name database, keyed by MCU signature.
///
/// Mirrors `FusesList` (a singleton in C#; here it is lazily
/// initialized once per process via [`fuses_list`]).
pub struct FusesList {
    items: HashMap<String, FuseBitNames>,
}

impl FusesList {
    /// Parse bits.xml content directly (used for tests and custom files).
    pub fn from_xml(xml: &str) -> Result<Self, String> {
        let bits: FuseBitsXml =
            de::from_str(xml).map_err(|e| format!("failed to parse bits.xml: {}", e))?;

        let mut items = HashMap::with_capacity(bits.mcus.len());
        for m in &bits.mcus {
            items.insert(m.signature.clone(), FuseBitNames::from_xml(m));
        }
        Ok(Self { items })
    }

    /// Load the embedded bits.xml.
    pub fn load_embedded() -> Result<Self, String> {
        Self::from_xml(include_str!("../data/bits.xml"))
    }

    /// Look up bit names for a signature.
    pub fn get(&self, signature: &str) -> Option<&FuseBitNames> {
        self.items.get(signature)
    }

    /// True if the signature has fuse bit definitions.
    pub fn is_supported(&self, signature: &str) -> bool {
        self.items.contains_key(signature)
    }

    /// Bit names for a signature; all `"?"` if unsupported.
    ///
    /// Mirrors the C# fallback in FormFuseSelector: unsupported MCUs get
    /// `new FuseBitNames()` (all placeholders).
    pub fn bit_names(&self, signature: &str) -> FuseBitNames {
        self.items.get(signature).cloned().unwrap_or_default()
    }
}

/// The process-wide fuse bit database (the C# `FusesList.fl` singleton).
pub fn fuses_list() -> &'static FusesList {
    static FUSES: OnceLock<FusesList> = OnceLock::new();
    FUSES.get_or_init(|| match FusesList::load_embedded() {
        Ok(fl) => fl,
        Err(e) => {
            eprintln!("failed to load embedded bits.xml: {}", e);
            FusesList {
                items: HashMap::new(),
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Value conversion (FormFuseSelector.cs)
// ---------------------------------------------------------------------------

/// Convert a hex fuse value (e.g. "2F" or "0x2F") to an 8-bit binary string.
///
/// Mirrors the C# `hex2binary`: unparseable values become `0xFF`.
pub fn hex_to_binary(hex_value: &str) -> String {
    let hex = hex_value
        .trim()
        .strip_prefix("0x")
        .unwrap_or(hex_value.trim());
    let value = u8::from_str_radix(hex, 16).unwrap_or(0xFF);
    format!("{:08b}", value)
}

/// Convert an 8-bit binary string (e.g. "00101111") to 2-digit uppercase hex.
///
/// Mirrors the C# `binaryToHex` (`{value:X2}`). Unparseable input becomes
/// "00" (the C# original would throw; the UI only ever passes internally
/// generated binary strings).
pub fn binary_to_hex(binary_value: &str) -> String {
    match u8::from_str_radix(binary_value.trim(), 2) {
        Ok(v) => format!("{:02X}", v),
        Err(_) => "00".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<fuseBits xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:xsd="http://www.w3.org/2001/XMLSchema">
    <mcu signature="1e9781" name="at90can128">
        <high>BOOTRST,BOOTSZ0,BOOTSZ1,EESAVE,WDTON,,JTAGEN,OCDEN</high>
        <low>CKSEL0,CKSEL1,CKSEL2,CKSEL3,SUT0,SUT1,CKOUT,CKDIV8</low>
        <ext>TA0SEL,BODLEVEL0,BODLEVEL1,BODLEVEL2,,,,</ext>
        <lock>LB1,LB2,BLB01,BLB02,BLB11,BLB12,,</lock>
    </mcu>
    <mcu signature="1e9103" name="at90s2343">
        <high>,,,,,,,</high>
        <low>RCEN,,,,,,,</low>
        <ext>,,,,,,,</ext>
        <lock>,LB2,LB1,,,,,</lock>
    </mcu>
    <mcu signature="1e9999" name="badcount">
        <high>A,B,C</high>
        <low>1,2,3,4,5,6,7,8</low>
        <ext>1,2,3,4,5,6,7,8</ext>
        <lock>1,2,3,4,5,6,7,8</lock>
    </mcu>
</fuseBits>"#;

    #[test]
    fn parse_sample() {
        let fl = FusesList::from_xml(SAMPLE_XML).expect("parse sample");
        assert!(fl.is_supported("1e9781"));
        assert!(fl.is_supported("1e9103"));
        assert!(fl.is_supported("1e9999"));
        assert!(!fl.is_supported("000000"));
    }

    #[test]
    fn bit_names_from_sample() {
        let fl = FusesList::from_xml(SAMPLE_XML).expect("parse sample");

        let names = fl.bit_names("1e9781");
        assert_eq!(names.hfd[0], "BOOTRST");
        assert_eq!(names.hfd[4], "WDTON");
        assert_eq!(names.hfd[5], ""); // empty name kept
        assert_eq!(names.hfd[7], "OCDEN");
        assert_eq!(names.lfd[7], "CKDIV8");
        assert_eq!(names.lbd[6], "");
        assert_eq!(names.lbd[7], "");
    }

    #[test]
    fn bit_names_wrong_count_becomes_questions() {
        let fl = FusesList::from_xml(SAMPLE_XML).expect("parse sample");

        let names = fl.bit_names("1e9999");
        // "A,B,C" has 3 entries -> all "?".
        assert_eq!(names.hfd, question_names());
        // 8 entries kept as-is.
        let expected: Vec<String> = ["1", "2", "3", "4", "5", "6", "7", "8"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(names.lfd.to_vec(), expected);
    }

    #[test]
    fn unsupported_signature_gets_placeholders() {
        let fl = FusesList::from_xml(SAMPLE_XML).expect("parse sample");
        let names = fl.bit_names("ffffffff");
        assert_eq!(names, FuseBitNames::default());
        assert_eq!(names.lfd, question_names());
    }

    #[test]
    fn hex_to_binary_conversion() {
        assert_eq!(hex_to_binary("2F"), "00101111");
        assert_eq!(hex_to_binary("0x2f"), "00101111");
        assert_eq!(hex_to_binary("FF"), "11111111");
        assert_eq!(hex_to_binary("00"), "00000000");
        assert_eq!(hex_to_binary(""), "11111111"); // unparseable -> 0xFF
        assert_eq!(hex_to_binary("zz"), "11111111");
    }

    #[test]
    fn binary_to_hex_conversion() {
        assert_eq!(binary_to_hex("00101111"), "2F");
        assert_eq!(binary_to_hex("11111111"), "FF");
        assert_eq!(binary_to_hex("00000000"), "00");
        assert_eq!(binary_to_hex("zzz"), "00");
    }

    #[test]
    fn hex_binary_round_trip() {
        for v in 0u8..=255 {
            let bin = hex_to_binary(&format!("{:02X}", v));
            assert_eq!(bin.len(), 8);
            assert_eq!(binary_to_hex(&bin), format!("{:02X}", v));
        }
    }

    #[test]
    fn embedded_loads_and_has_entries() {
        let fl = FusesList::load_embedded().expect("load embedded bits.xml");
        // The real bits.xml has ~77 entries; sanity-check a known one.
        assert!(fl.items.len() >= 50);
        assert!(fl.is_supported("1e9781")); // at90can128
    }

    #[test]
    fn global_accessor_works() {
        let fl = fuses_list();
        assert!(fl.items.len() >= 50);
    }
}
