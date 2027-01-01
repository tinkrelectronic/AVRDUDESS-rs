use eframe::egui;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

// Update this path to point to your generated avr_fuses.json
const FUSE_DB_JSON: &str = include_str!("../assets/avr_fuses.json");

/// Internal key used in `values` / `hex_inputs` for the Lock Bits byte (maps to `fuse_hex[3]`).
pub const LOCKBIT_KEY: u8 = 255;

#[derive(Debug, Clone, Deserialize)]
pub struct McuFuseDef {
    pub name: String,
    pub arch: String,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub registers: Vec<FuseRegisterDef>,
    #[serde(default)]
    pub lockbits: Vec<FuseRegisterDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FuseRegisterDef {
    pub name: String,
    pub offset: u8,
    pub default: u8,
    #[serde(default)]
    pub bitfields: Vec<FuseBitfieldDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FuseBitfieldDef {
    pub name: String,
    #[serde(default)]
    pub caption: String,
    #[serde(deserialize_with = "deserialize_u8_trunc")]
    pub mask: u8,
    #[serde(default)]
    pub options: Vec<FuseOptionDef>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FuseOptionDef {
    pub caption: String,
    #[serde(deserialize_with = "deserialize_u8_trunc")]
    pub value: u8,
}

pub fn mcu_named_registers(mcu_name: &str, signature: &str) -> Option<&'static [FuseRegisterDef]> {
    let def = FuseCalcModal::find_mcu(mcu_name, signature)?;
    if def.arch == "updi" {
        Some(&def.registers)
    } else {
        None
    }
}

pub fn mcu_has_extended_fuse(mcu_name: &str, signature: &str) -> bool {
    match FuseCalcModal::find_mcu(mcu_name, signature) {
        Some(def) => def.registers.iter().any(|r| r.offset == 2),
        None => true,
    }
}

pub fn fuse_database() -> &'static HashMap<String, McuFuseDef> {
    static DB: OnceLock<HashMap<String, McuFuseDef>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut map: HashMap<String, McuFuseDef> =
            serde_json::from_str(FUSE_DB_JSON).expect("Invalid avr_fuses.json schema");
        for mcu in map.values_mut() {
            mcu.registers.sort_by_key(|r| r.offset);
            mcu.lockbits.sort_by_key(|r| r.offset);
        }
        map
    })
}

#[inline]
pub fn read_bitfield(byte: u8, mask: u8) -> u8 {
    if mask == 0 {
        return 0;
    }
    (byte & mask) >> mask.trailing_zeros()
}

#[inline]
pub fn write_bitfield(byte: u8, mask: u8, unshifted_val: u8) -> u8 {
    if mask == 0 {
        return byte;
    }
    let shift = mask.trailing_zeros();
    (byte & !mask) | ((unshifted_val << shift) & mask)
}

pub struct FuseCalcModal {
    pub open: bool,
    pub mcu_name: String,
    pub mcu_signature: String,
    pub values: HashMap<u8, u8>,
    pub hex_inputs: HashMap<u8, String>,
}

impl Default for FuseCalcModal {
    fn default() -> Self {
        Self {
            open: false,
            mcu_name: String::new(),
            mcu_signature: String::new(),
            values: HashMap::new(),
            hex_inputs: HashMap::new(),
        }
    }
}
fn deserialize_u8_trunc<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = u32::deserialize(deserializer)?;
    Ok((v & 0xFF) as u8)
}
impl FuseCalcModal {
    pub(crate) fn find_mcu(name: &str, signature: &str) -> Option<&'static McuFuseDef> {
        let db = fuse_database();
        let clean_sig = signature
            .trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X")
            .replace(' ', "")
            .to_ascii_lowercase();

        // 1. Exact or case-insensitive name match (handles variants sharing a signature, like m168 vs m168p)
        db.get(name)
            .or_else(|| db.values().find(|m| m.name.eq_ignore_ascii_case(name)))
            // 2. Fallback to 3-byte hardware signature match (e.g. "1e950f")
            .or_else(|| {
                if clean_sig.len() == 6 {
                    db.values().find(|m| {
                        m.signature
                            .as_deref()
                            .map(|s| s.eq_ignore_ascii_case(&clean_sig))
                            .unwrap_or(false)
                    })
                } else {
                    None
                }
            })
    }

    /// Opens the calculator for `mcu_name`.
    /// `current_bytes` should contain `0 => Low`, `1 => High`, `2 => Ext`, and optionally `LOCKBIT_KEY => Lock`.
    pub fn open_for_mcu(
        &mut self,
        mcu_name: &str,
        signature: &str,
        current_bytes: &HashMap<u8, u8>,
    ) {
        self.mcu_name = mcu_name.to_string();
        self.mcu_signature = signature.to_string();
        self.values.clear();
        self.hex_inputs.clear();

        if let Some(def) = Self::find_mcu(mcu_name, signature) {
            for reg in &def.registers {
                let val = current_bytes
                    .get(&reg.offset)
                    .copied()
                    .unwrap_or(reg.default);
                self.values.insert(reg.offset, val);
                self.hex_inputs.insert(reg.offset, format!("{:02X}", val));
            }
            if def.arch == "classic" {
                if let Some(lock_reg) = def.lockbits.first() {
                    let val = current_bytes
                        .get(&LOCKBIT_KEY)
                        .copied()
                        .unwrap_or(lock_reg.default);
                    self.values.insert(LOCKBIT_KEY, val);
                    self.hex_inputs.insert(LOCKBIT_KEY, format!("{:02X}", val));
                }
            }
        } else {
            // Raw Bits fallback for unlisted MCUs: Low (0), High (1), Extended (2), Lock (255)
            for key in [0u8, 1u8, 2u8, LOCKBIT_KEY] {
                let val = current_bytes.get(&key).copied().unwrap_or(0xFF);
                self.values.insert(key, val);
                self.hex_inputs.insert(key, format!("{:02X}", val));
            }
        }
        self.open = true;
    }

    pub fn load_defaults(&mut self) {
        if let Some(def) = Self::find_mcu(&self.mcu_name, &self.mcu_signature) {
            for reg in &def.registers {
                self.values.insert(reg.offset, reg.default);
                self.hex_inputs
                    .insert(reg.offset, format!("{:02X}", reg.default));
            }
            if def.arch == "classic" {
                if let Some(lock_reg) = def.lockbits.first() {
                    self.values.insert(LOCKBIT_KEY, lock_reg.default);
                    self.hex_inputs
                        .insert(LOCKBIT_KEY, format!("{:02X}", lock_reg.default));
                }
            }
        } else {
            for key in [0u8, 1u8, 2u8, LOCKBIT_KEY] {
                self.values.insert(key, 0xFF);
                self.hex_inputs.insert(key, "FF".to_string());
            }
        }
    }

    /// Helper to render a single collapsible register section (used for both Fuses and Lock Bits).
    fn render_register_section(
        ui: &mut egui::Ui,
        reg: &FuseRegisterDef,
        storage_key: u8,
        is_classic: bool,
        values: &mut HashMap<u8, u8>,
        hex_inputs: &mut HashMap<u8, String>,
    ) {
        let byte = values.entry(storage_key).or_insert(reg.default);
        let mut byte_changed = false;

        egui::CollapsingHeader::new(
            egui::RichText::new(format!(
                "{} (0x{:02X} | Default: 0x{:02X})",
                reg.name, *byte, reg.default
            ))
            .strong(),
        )
        .default_open(true)
        .show(ui, |ui| {
            egui::Grid::new(format!("reg_grid_{}_{}", reg.name, storage_key))
                .num_columns(2)
                .spacing([16.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for bf in &reg.bitfields {
                        let current_val = read_bitfield(*byte, bf.mask);
                        let label = if bf.caption.is_empty() {
                            bf.name.clone()
                        } else {
                            format!("{} ({})", bf.caption, bf.name)
                        };

                        if bf.options.is_empty() && bf.mask.count_ones() == 1 {
                            // Classic AVR: 0 = Programmed (checked), 1 = Unprogrammed
                            // Modern UPDI AVR (AVR-Dx, tinyAVR 0/1/2, megaAVR 0): 1 = Enabled (checked), 0 = Disabled
                            let mut enabled = if is_classic {
                                current_val == 0
                            } else {
                                current_val != 0
                            };

                            ui.allocate_ui_with_layout(
                                egui::vec2(320.0, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if ui.add(egui::Checkbox::new(&mut enabled, &label)).changed() {
                                        let new_bit = if is_classic {
                                            if enabled {
                                                0
                                            } else {
                                                1
                                            }
                                        } else if enabled {
                                            1
                                        } else {
                                            0
                                        };
                                        *byte = write_bitfield(*byte, bf.mask, new_bit);
                                        byte_changed = true;
                                    }
                                },
                            );
                            ui.label(
                                egui::RichText::new(format!("Bit {}", bf.mask.trailing_zeros()))
                                    .weak(),
                            );
                        } else {
                            ui.allocate_ui_with_layout(
                                egui::vec2(320.0, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(egui::Label::new(&label).wrap());
                                },
                            );

                            let selected_caption = bf
                                .options
                                .iter()
                                .find(|o| o.value == current_val)
                                .map(|o| o.caption.as_str())
                                .unwrap_or("Unknown / Custom value");

                            let right_pad = 28.0; // Space between dropdown and scrollbar/window edge
                            let max_w = (ui.available_width() - right_pad).max(120.0);

                            ui.scope(|ui| {
                                ui.set_max_width(max_w);
                                egui::ComboBox::from_id_salt((storage_key, &bf.name))
                                    .selected_text(selected_caption)
                                    .width(max_w)
                                    .truncate() // or .wrap_mode(egui::TextWrapMode::Truncate)
                                    .show_ui(ui, |ui| {
                                        for opt in &bf.options {
                                            if ui
                                                .selectable_label(
                                                    opt.value == current_val,
                                                    &opt.caption,
                                                )
                                                .clicked()
                                            {
                                                *byte = write_bitfield(*byte, bf.mask, opt.value);
                                                byte_changed = true;
                                            }
                                        }
                                    });
                            });
                        }

                        ui.end_row();
                    }
                });
        });

        if byte_changed {
            hex_inputs.insert(storage_key, format!("{:02X}", *byte));
        }
        ui.add_space(6.0);
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<HashMap<u8, u8>> {
        if !self.open {
            return None;
        }

        let mut applied_result = None;
        let mut keep_open = self.open;
        let mut close_requested = false;

        egui::Window::new(format!("Fuse Calculator — {}", self.mcu_name))
            .id(egui::Id::new("fuse_calc_modal_v2"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut keep_open)
            .movable(false)
            .collapsible(false)
            .fixed_size([720.0, 580.0])
            .show(ctx, |ui| {
                ui.set_max_width(700.0);

                if let Some(def) = Self::find_mcu(&self.mcu_name, &self.mcu_signature) {
                    let has_classic_lock = def.arch == "classic" && !def.lockbits.is_empty();
                    let is_classic = def.arch == "classic";
                    // Top bar: 4-column grid of quick hex inputs + Load Defaults on right
                    ui.horizontal(|ui| {
                        let mut top_items: Vec<(String, u8, u8)> = def
                            .registers
                            .iter()
                            .map(|r| (r.name.clone(), r.offset, r.default))
                            .collect();

                        if has_classic_lock {
                            let lock_reg = &def.lockbits[0];
                            top_items.push(("LOCK".to_string(), LOCKBIT_KEY, lock_reg.default));
                        }

                        egui::Grid::new("top_hex_grid")
                            .num_columns(4)
                            .spacing([14.0, 4.0])
                            .show(ui, |ui| {
                                for (i, (label, key, default_val)) in
                                    top_items.into_iter().enumerate()
                                {
                                    ui.horizontal(|ui| {
                                        let byte = self.values.entry(key).or_insert(default_val);
                                        let text = self
                                            .hex_inputs
                                            .entry(key)
                                            .or_insert_with(|| format!("{:02X}", *byte));

                                        ui.label(egui::RichText::new(&label).strong());
                                        ui.label("0x");
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(text)
                                                .desired_width(26.0)
                                                .char_limit(2),
                                        );

                                        if resp.changed() {
                                            let clean = text.trim().trim_start_matches("0x");
                                            if let Ok(parsed) = u8::from_str_radix(clean, 16) {
                                                *byte = parsed;
                                            }
                                        } else if !resp.has_focus() {
                                            *text = format!("{:02X}", *byte);
                                        }
                                    });
                                    if i % 4 == 3 {
                                        ui.end_row();
                                    }
                                }
                            });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            if ui.button("Load Defaults").clicked() {
                                self.load_defaults();
                            }
                        });
                    });

                    ui.separator();

                    // Scrollable Fuse & Lock Bit sections pinned to full window width
                    ui.allocate_ui(egui::vec2(ui.available_width(), 455.0), |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width() - 16.0);
                                for reg in &def.registers {
                                    Self::render_register_section(
                                        ui,
                                        reg,
                                        reg.offset,
                                        is_classic,
                                        &mut self.values,
                                        &mut self.hex_inputs,
                                    );
                                }

                                if has_classic_lock {
                                    Self::render_register_section(
                                        ui,
                                        &def.lockbits[0],
                                        LOCKBIT_KEY,
                                        is_classic,
                                        &mut self.values,
                                        &mut self.hex_inputs,
                                    );
                                }
                            });
                    });
                } else {
                    // Fallback: Raw 0/1 bit toggles for unlisted MCUs
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 130, 0),
                        format!(
                            "No ATDF fuse descriptions for '{}' — using raw bit editor.",
                            self.mcu_name
                        ),
                    );
                    ui.add_space(6.0);

                    let fallback_regs = [
                        (0u8, "LOW"),
                        (1u8, "HIGH"),
                        (2u8, "EXTENDED"),
                        (LOCKBIT_KEY, "LOCK"),
                    ];

                    egui::Grid::new("fallback_bits_grid")
                        .num_columns(10)
                        .spacing([6.0, 6.0])
                        .striped(true)
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Byte").strong());
                            for bit in (0..8).rev() {
                                ui.label(egui::RichText::new(format!("Bit {}", bit)).strong());
                            }
                            ui.label(egui::RichText::new("Hex").strong());
                            ui.end_row();

                            for (key, name) in fallback_regs {
                                let byte = self.values.entry(key).or_insert(0xFF);
                                let text = self
                                    .hex_inputs
                                    .entry(key)
                                    .or_insert_with(|| format!("{:02X}", *byte));

                                ui.label(egui::RichText::new(name).strong());

                                let mut bit_clicked = false;
                                for bit in (0..8).rev() {
                                    let is_one = (*byte & (1 << bit)) != 0;
                                    let btn_text = if is_one { "1" } else { "0" };
                                    if ui
                                        .add_sized([26.0, 22.0], egui::Button::new(btn_text))
                                        .clicked()
                                    {
                                        *byte ^= 1 << bit;
                                        bit_clicked = true;
                                    }
                                }

                                if bit_clicked {
                                    *text = format!("{:02X}", *byte);
                                }

                                ui.horizontal(|ui| {
                                    ui.label("0x");
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(text)
                                            .desired_width(28.0)
                                            .char_limit(2),
                                    );
                                    if resp.changed() {
                                        let clean = text.trim().trim_start_matches("0x");
                                        if let Ok(parsed) = u8::from_str_radix(clean, 16) {
                                            *byte = parsed;
                                        }
                                    } else if !resp.has_focus() {
                                        *text = format!("{:02X}", *byte);
                                    }
                                });
                                ui.end_row();
                            }
                        });
                }

                ui.separator();

                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        applied_result = Some(self.values.clone());
                        close_requested = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close_requested = true;
                    }
                });
            });

        self.open = keep_open && !close_requested;
        applied_result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitfield_power_of_two_mask() {
        assert_eq!(read_bitfield(0xA5, 0xF0), 0xA);
        assert_eq!(write_bitfield(0x35, 0xF0, 0xA), 0xA5);
    }

    #[test]
    fn bitfield_zero_mask_is_noop() {
        assert_eq!(read_bitfield(0xFF, 0x00), 0);
        assert_eq!(write_bitfield(0x35, 0x00, 0x9), 0x35);
    }

    #[test]
    fn bitfield_contiguous_mask() {
        // BODLEVEL-style mask: bits 1..=3 (0b1110)
        assert_eq!(read_bitfield(0b011, 0b1110), 0b01);
        assert_eq!(write_bitfield(0b0000, 0b1110, 0b101), 0b1010);
    }

    #[test]
    fn bitfield_round_trip() {
        for byte in [0x00, 0x5A, 0xA5, 0xFF] {
            for mask in [0x01, 0x02, 0x0F, 0xF0] {
                let val = read_bitfield(byte, mask);
                assert_eq!(read_bitfield(write_bitfield(byte, mask, val), mask), val);
            }
        }
    }

    #[test]
    fn find_mcu_by_name_case_insensitive() {
        assert!(FuseCalcModal::find_mcu("atmega328p", "").is_some());
        assert!(FuseCalcModal::find_mcu("ATMEGA328P", "").is_some());
    }

    #[test]
    fn find_mcu_by_signature_with_prefix_and_spaces() {
        let def = FuseCalcModal::find_mcu("no-such-mcu", "0x1E 95 0F").expect("signature match");
        assert_eq!(def.name, "ATmega328P");
    }

    #[test]
    fn find_mcu_unknown_returns_none() {
        assert!(FuseCalcModal::find_mcu("no-such-mcu", "no-such-signature").is_none());
    }

    #[test]
    fn find_mcu_shared_signature_variant() {
        // ATmega168 and ATmega168A share signature 1e9406; a signature lookup
        // must resolve to one of them regardless of which is found first.
        let def = FuseCalcModal::find_mcu("no-such-mcu", "1e9406").expect("signature match");
        assert!(def.name == "ATmega168" || def.name == "ATmega168A");
    }

    #[test]
    fn mcu_named_registers_updi_only() {
        assert!(mcu_named_registers("ATmega4809", "1e9651").is_some()); // updi
        assert!(mcu_named_registers("ATmega328P", "1e950f").is_none()); // classic
    }

    #[test]
    fn extended_fuse_detection() {
        assert!(mcu_has_extended_fuse("ATmega328P", "1e950f"));
        assert!(mcu_has_extended_fuse("no-such-mcu", "")); // unknown -> true fallback
    }

    #[test]
    fn fuse_database_sanity() {
        let db = fuse_database();
        assert!(db.values().any(|m| m.arch == "classic"));
        assert!(db.values().any(|m| m.arch == "updi"));

        for mcu in db.values() {
            // registers must be sorted by offset with no duplicates (sorted on load)
            assert!(mcu.registers.windows(2).all(|w| w[0].offset < w[1].offset));
            assert!(mcu.lockbits.windows(2).all(|w| w[0].offset <= w[1].offset));
        }
    }

    #[test]
    fn open_for_mcu_classic_populates_registers_and_lock() {
        let mut m = FuseCalcModal::default();
        let mut current = HashMap::new();
        current.insert(0u8, 0x66); // LOW
        m.open_for_mcu("ATmega328P", "1e950f", &current);

        assert!(m.open);
        assert_eq!(m.values[&0], 0x66); // provided byte kept
        assert_eq!(m.hex_inputs[&0], "66");
        assert!(m.values.contains_key(&1)); // HIGH default filled in
        assert!(m.values.contains_key(&LOCKBIT_KEY));
    }

    #[test]
    fn open_for_mcu_unknown_falls_back_to_raw_bytes() {
        let mut m = FuseCalcModal::default();
        m.open_for_mcu("no-such-mcu", "", &HashMap::new());

        assert!(m.open);
        for key in [0u8, 1u8, 2u8, LOCKBIT_KEY] {
            assert_eq!(m.values[&key], 0xFF);
            assert_eq!(m.hex_inputs[&key], "FF");
        }
    }

    #[test]
    fn load_defaults_restores_db_values() {
        let mut m = FuseCalcModal::default();
        m.open_for_mcu("ATmega328P", "1e950f", &HashMap::new());
        m.values.insert(0u8, 0x00); // clobber LOW
        m.load_defaults();

        let def = FuseCalcModal::find_mcu("ATmega328P", "1e950f").unwrap();
        let low_default = def.registers.iter().find(|r| r.offset == 0).unwrap().default;
        assert_eq!(m.values[&0], low_default);
    }
}
