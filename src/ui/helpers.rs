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

use crate::avrdude::FILE_FORMATS;
use std::io::Read;

/// Render a labeled combo box over `items`, updating `selected` (an index
/// into `items`). Shows "none" when nothing is selected.
pub(super) fn combo_row(
    ui: &mut egui::Ui,
    label: &str,
    id_salt: &str,
    items: &[String],
    selected: &mut Option<usize>,
) -> egui::Response {
    let text = selected
        .and_then(|i| items.get(i))
        .cloned()
        .unwrap_or_else(|| "none".to_string());
    ui.label(label);
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(text)
        .show_ui(ui, |ui| {
            for (idx, item) in items.iter().enumerate() {
                if ui.selectable_label(*selected == Some(idx), item).clicked() {
                    *selected = Some(idx);
                }
            }
        })
        .response
}

/// Attach a hover tooltip when tool tips are enabled (original: ToolTips.Active).
pub(super) fn tip(resp: egui::Response, on: bool, text: &str) -> egui::Response {
    if on {
        resp.on_hover_text(text)
    } else {
        resp
    }
}

/// Parse a fuse/lock hex value ("FF", "0x2F", "0X2f", ...) into an 8-bit number.
/// Unparseable values become 0xFF (all bits unprogrammed), matching the
/// C# original's fallback. A leading 0x prefix is stripped case-insensitively,
/// like the original's ToLower().Replace("0x", "").
pub(super) fn parse_fuse_hex(hex_value: &str) -> u8 {
    let trimmed = hex_value.trim();
    let hex = if trimmed.len() >= 2 && trimmed[..2].eq_ignore_ascii_case("0x") {
        &trimmed[2..]
    } else {
        trimmed
    };
    u8::from_str_radix(hex, 16).unwrap_or(0xFF)
}

/// Ensure a fuse/lock value carries the 0x prefix for display in the main
/// window's text boxes (original: txtLFuse etc. show "0x2F"). Empty values
/// become "0xFF", matching the original's unparseable-value fallback.
pub(super) fn with_hex_prefix(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return "0xFF".to_string();
    }
    if trimmed.len() >= 2 && trimmed[..2].eq_ignore_ascii_case("0x") {
        trimmed.to_string()
    } else {
        format!("0x{}", trimmed)
    }
}

/// Render a labeled single-line text field with a "Browse..." button that
/// picks a file and stores its path in `target`.
pub(super) fn location_row(ui: &mut egui::Ui, label: &str, target: &mut String) {
    ui.horizontal(|ui| {
        ui.add_sized([95.0, 22.0], egui::Label::new(label));

        let edit_w = 284.0;
        // Put TextEdit in a horizontal ScrollArea locked to edit_w so its text
        // scrolls inside 284px and NEVER pushes the Browse button to the right.
        egui::ScrollArea::horizontal()
            .id_salt(label)
            .max_width(edit_w)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(target)
                        .desired_width(edit_w)
                        .clip_text(false),
                );
            });

        if ui
            .add_sized([75.0, 22.0], egui::Button::new("Browse..."))
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new().pick_file() {
                *target = path.to_string_lossy().into_owned();
            }
        }
    });
}

/// Compute the binary payload size of a firmware file in bytes:
/// - Intel HEX (`.hex`): sum of the data lengths of all valid type-00 records.
/// - Motorola S-Records (`.srec`/`.mot`): sum of the data bytes of S1/S2/S3.
/// - Anything else (e.g. raw `.bin`): the file size itself.
/// Returns 0 for an empty, unreadable or invalid file.
pub(super) fn payload_size(path: &str) -> u64 {
    let mut bytes = Vec::new();
    if std::fs::File::open(path)
        .and_then(|mut f| f.read_to_end(&mut bytes))
        .is_err()
    {
        return 0;
    }

    // Sniff the format from the first non-empty line.
    let text = String::from_utf8_lossy(&bytes);
    let first = text.lines().map(str::trim).find(|l| !l.is_empty());
    match first {
        Some(line) if line.starts_with(':') => intel_hex_payload(&bytes),
        Some(line)
            if line.starts_with('S')
                && line.len() > 2
                && line[1..].starts_with(|c: char| c.is_ascii_digit()) =>
        {
            srec_payload(&bytes)
        }
        _ => bytes.len() as u64,
    }
}

/// Sum the data bytes of all valid Intel HEX type-00 (data) records.
/// Returns 0 if any record is malformed or has a bad checksum.
pub(super) fn intel_hex_payload(bytes: &[u8]) -> u64 {
    let text = String::from_utf8_lossy(bytes);
    let mut total: u64 = 0;
    let mut found_data = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with(':') {
            return 0; // Not a HEX record.
        }
        // Decode the record body after the leading ':' (count + address +
        // type + data + checksum): pair hex nibbles into bytes.
        let nibbles: Vec<u8> = line.as_bytes()[1..]
            .iter()
            .map(|&c| (c as char).to_digit(16).map(|d| d as u8).unwrap_or(u8::MAX))
            .collect();
        if nibbles.len() % 2 != 0 {
            return 0; // Odd number of hex digits.
        }
        let raw: Vec<u8> = nibbles
            .chunks_exact(2)
            .map(|p| (p[0] << 4) | p[1])
            .collect();
        if raw.len() < 5 {
            return 0; // Truncated record.
        }
        // Checksum: two's complement of the sum of all bytes except itself.
        let sum: u32 = raw[..raw.len() - 1].iter().map(|&b| b as u32).sum();
        if (sum & 0xFF) as u8 != raw[raw.len() - 1].wrapping_neg() {
            return 0; // Bad checksum.
        }
        let count = raw[0] as usize;
        let r#type = raw[3];
        if raw.len() != 5 + count {
            return 0; // Byte count does not match the record length.
        }
        if r#type == 0x00 {
            total += count as u64;
            found_data = true;
        }
    }
    if found_data {
        total
    } else {
        0
    }
}

/// Sum the data bytes of all valid Motorola S1/S2/S3 records.
/// Returns 0 if any record is malformed or has a bad checksum.
pub(super) fn srec_payload(bytes: &[u8]) -> u64 {
    let text = String::from_utf8_lossy(bytes);
    let mut total: u64 = 0;
    let mut found_data = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with('S') || line.len() < 5 {
            return 0; // Not an S-record.
        }
        let r#type = line.as_bytes()[1];
        if !matches!(r#type, b'0'..=b'9') {
            return 0;
        }
        // Byte count covers address + data + checksum (hex field).
        let count: usize = match u8::from_str_radix(&line[2..4], 16) {
            Ok(c) => c as usize,
            Err(_) => return 0,
        };
        if line.len() != 4 + 2 * count {
            return 0; // Truncated record.
        }
        // Decode the record body (count + address + data + checksum);
        // 'S' and the type digit are not part of the hex payload. The slice
        // after "S1" holds the 2-char count field plus 2*count body chars.
        let nibbles: Vec<u8> = line.as_bytes()[2..]
            .iter()
            .map(|&c| (c as char).to_digit(16).map(|d| d as u8).unwrap_or(u8::MAX))
            .collect();
        if nibbles.len() != 2 * (count + 1) {
            return 0; // Non-hex characters in the record.
        }
        let raw: Vec<u8> = nibbles
            .chunks_exact(2)
            .map(|p| (p[0] << 4) | p[1])
            .collect();
        // Checksum: sum of all bytes from the count field through the
        // checksum must end in 0xFF (two's complement convention).
        let sum: u32 = raw.iter().map(|&b| b as u32).sum();
        if (sum & 0xFF) as u8 != 0xFF {
            return 0; // Bad checksum.
        }
        // Address size: S1 = 2, S2 = 3, S3 = 4 bytes; data follows.
        let addr_len = match r#type {
            b'1' => 2,
            b'2' => 3,
            b'3' => 4,
            _ => continue, // S0/S5/S7/S8/S9 carry no payload.
        };
        if count > addr_len + 1 {
            total += (count - addr_len - 1) as u64;
            found_data = true;
        }
    }
    if found_data {
        total
    } else {
        0
    }
}

/// Render a thin, full-width memory usage bar above a file path box
/// (AVRDUDESS 2.5 style): blue when the payload fits the selected MCU's
/// memory, red when it overflows. Always rendered; shows an empty track
/// when no valid file is selected.
pub(super) fn storage_bar(ui: &mut egui::Ui, used: u64, total: i32) {
    let frac = if total > 0 {
        (used as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let color = if used as i64 > total as i64 {
        egui::Color32::RED
    } else {
        egui::Color32::LIGHT_BLUE
    };
    ui.add(
        egui::ProgressBar::new(frac)
            .desired_width(ui.available_width())
            .desired_height(7.0)
            .rounding(2.0)
            .fill(color),
    );
}

/// Return the base name of a path (Path.GetFileName in the original).
pub(super) fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

/// Format an integer with comma-separated thousands (C#'s "#,#0" format).
pub(super) fn format_thousands(n: i32) -> String {
    let s = n.to_string();
    let neg = s.starts_with('-');
    let digits = if neg { &s[1..] } else { &s[..] };
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    if neg {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Render a scrollable checklist of parts where each checkbox toggles whether
/// the part is hidden from the main lists (checked = hidden). `ids` and
/// `descs` are parallel slices; `hidden` is updated in place.
pub(super) fn hidden_parts_section(
    ui: &mut egui::Ui,
    label: &str,
    id_salt: &str,
    ids: &[String],
    descs: &[String],
    hidden: &mut std::collections::HashSet<String>,
) {
    ui.label(egui::RichText::new(label).strong());

    // Toggle-all button: if fewer than half are checked, check all; otherwise
    // uncheck all (FormOptions.cs btnCheckUncheckProgs/MCU_Click).
    let checked_count = ids.iter().filter(|id| hidden.contains(id.as_str())).count();
    let check_all = checked_count * 2 < ids.len();
    if ui.button("Check/Uncheck all").clicked() {
        hidden.clear();
        if check_all {
            for id in ids {
                hidden.insert(id.clone());
            }
        }
    }

    // Bordered box around the checklist so each column reads as one panel.
    egui::Frame::group(ui.style()).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(format!("{}_scroll", id_salt))
            .max_height(180.0)
            .show(ui, |ui| {
                for (id, desc) in ids.iter().zip(descs.iter()) {
                    let mut checked = hidden.contains(id.as_str());
                    if ui
                        .checkbox(&mut checked, format!("{} ({})", id, desc))
                        .changed()
                    {
                        if checked {
                            hidden.insert(id.clone());
                        } else {
                            hidden.remove(id);
                        }
                    }
                }
            });
    });
}

/// Human-readable label for a file format (original: english.xml maps the
/// _FILEFMT_* keys, e.g. "Intel Hex", "Raw binary").
pub(super) fn fmt_label(fmt: &crate::avrdude::FileFormat) -> &'static str {
    match fmt.ext {
        "a" => "Auto (writing only)",
        "i" => "Intel Hex",
        "s" => "Motorola S-record",
        "r" => "Raw binary",
        "d" => "Decimal (reading only)",
        "h" => "Hexadecimal (reading only)",
        "b" => "Binary (reading only)",
        _ => "",
    }
}

/// Render the file format combo box for a file row, updating `fmt_idx`
/// (an index into `FILE_FORMATS`). The operation (Write/Read/Verify) is
/// selected via radio buttons in the Flash/EEPROM groups instead.
pub(super) fn fmt_combo(ui: &mut egui::Ui, id_salt: &str, fmt_idx: &mut usize) {
    ui.label("Format:");
    egui::ComboBox::from_id_salt(format!("{}_fmt", id_salt))
        .selected_text(fmt_label(&FILE_FORMATS[*fmt_idx]))
        .show_ui(ui, |ui| {
            for (idx, fmt) in FILE_FORMATS.iter().enumerate() {
                if ui
                    .selectable_label(*fmt_idx == idx, fmt_label(fmt))
                    .clicked()
                {
                    *fmt_idx = idx;
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_thousands_basic() {
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1_000), "1,000");
        assert_eq!(format_thousands(123_456), "123,456");
        assert_eq!(format_thousands(1_234_567), "1,234,567");
        assert_eq!(format_thousands(-1_234), "-1,234");
    }

    #[test]
    fn file_name_extracts_base() {
        assert_eq!(file_name("/home/dale/firmware.hex"), "firmware.hex");
        assert_eq!(file_name("relative.eep"), "relative.eep");
    }

    #[test]
    fn intel_hex_payload_sums_data_records() {
        // Two 4-byte data records (0x12345678 and 0x9ABCDEF0) + EOF.
        let hex = ":0400000078563412E8\n\
                   :04000400F0DEBC9AD4\n\
                   :00000001FF\n";
        assert_eq!(intel_hex_payload(hex.as_bytes()), 8);
    }

    #[test]
    fn intel_hex_payload_rejects_bad_checksum() {
        // Same record but the checksum byte is wrong.
        let hex = ":0400000078563412BB\n";
        assert_eq!(intel_hex_payload(hex.as_bytes()), 0);
    }

    #[test]
    fn srec_payload_sums_data_records() {
        // S1 record with 4 data bytes at address 0x0000.
        let srec = "S107000012345678E4\n";
        assert_eq!(srec_payload(srec.as_bytes()), 4);
    }

    #[test]
    fn srec_payload_rejects_bad_checksum() {
        let srec = "S107000012345678EA\n";
        assert_eq!(srec_payload(srec.as_bytes()), 0);
    }

    #[test]
    fn payload_size_raw_file_is_file_size() {
        let dir = std::env::temp_dir().join("avrdudess_rs_payload_test");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("raw.bin");
        std::fs::write(&bin, [0u8; 1234]).unwrap();
        assert_eq!(payload_size(bin.to_str().unwrap()), 1234);

        // Missing file -> 0.
        assert_eq!(payload_size("/nonexistent/file.hex"), 0);
        std::fs::remove_file(&bin).ok();
    }
}
