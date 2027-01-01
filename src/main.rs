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

// On Windows, build as a GUI app instead of a console app so launching the
// executable never attaches/spawns a command prompt window. Ignored on other
// platforms.
#![windows_subsystem = "windows"]

mod avrdude;
mod config;
mod fuse_calc;
mod fuses;
mod ui;
mod update;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([880.0, 660.0])
            .with_min_inner_size([880.0, 660.0]),
        ..Default::default()
    };

    eframe::run_native(
        "AVRDUDESS Unofficial Port",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            cc.egui_ctx.style_mut(|style| {
                //Add a little spacing between all items
                style.spacing.item_spacing = egui::vec2(8.0, 6.0);
                // A little extra vertical padding on all buttons app-wide
                // (egui default is vec2(4.0, 1.0)).
                style.spacing.button_padding = egui::vec2(4.0, 3.0);
                style.visuals.widgets.inactive.bg_fill = egui::Color32::WHITE;
                style.visuals.widgets.hovered.bg_fill = egui::Color32::from_gray(245);
                style.visuals.widgets.active.bg_fill = egui::Color32::from_gray(235);
                style.visuals.widgets.inactive.bg_stroke =
                    egui::Stroke::new(1.0_f32, egui::Color32::from_gray(140));
                style.visuals.widgets.hovered.bg_stroke =
                    egui::Stroke::new(1.0_f32, egui::Color32::from_gray(80));
                style.visuals.widgets.active.bg_stroke =
                    egui::Stroke::new(1.5_f32, egui::Color32::BLACK);
            });
            Ok(Box::new(ui::App::default()))
        }),
    )
}
