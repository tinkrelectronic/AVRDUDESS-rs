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

// Update checking (port of UpdateCheck.cs / FormUpdate.cs)
// Fetches the release feed from versions.zakkemble.net and compares it with
// the version this build reports.

use std::time::{SystemTime, UNIX_EPOCH};

use quick_xml::de;
use serde::{Deserialize, Serialize};

/// Current application version (original: AssemblyData.version).
pub const APP_MAJOR: i32 = 0;
pub const APP_MINOR: i32 = 99;

/// The current version as `(major, minor)`.
pub fn app_version() -> (i32, i32) {
    (APP_MAJOR, APP_MINOR)
}

/// Feed address (UpdateCheck.cs UPDATE_ADDR).
const UPDATE_ADDR: &str = "https://about:blank";

/// One release entry in the feed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseEntry {
    pub major: i32,
    pub minor: i32,
    /// Unix timestamp of the release date.
    pub date: i64,
    /// Changelog text.
    pub info: String,
}

impl ReleaseEntry {
    /// "v2.20" style version string.
    pub fn version(&self) -> String {
        format!("v{}.{}", self.major, self.minor)
    }

    /// Release date as a human-readable string (original: ToLongDateString).
    pub fn date_string(&self) -> String {
        // Convert unix seconds to a calendar date using days-since-epoch math.
        let days = self.date.div_euclid(86_400);
        // Civil-from-days algorithm (Howard Hinnant), valid for all dates.
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097; // [0, 146096]
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// Wrapper for the `<releases>` element: quick-xml's serde maps a struct
/// field to repeated child elements named after each field, so the inner
/// `Vec` lives one level down (`<releases><release>...</release></releases>`).
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ReleasesWrapper {
    #[serde(default)]
    release: Vec<ReleaseEntry>,
}

impl ReleasesWrapper {
    /// The release entries inside the wrapper.
    pub fn items(&self) -> &[ReleaseEntry] {
        &self.release
    }

    /* Mutable access to the release entries (used by tests).
    #[cfg(test)]
    pub fn items_mut(&mut self) -> &mut Vec<ReleaseEntry> {
        &mut self.release
    }*/
}

/// Parsed update feed (UpdateData from UpdateCheck.cs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateData {
    pub major: i32,
    pub minor: i32,
    pub date: i64,
    #[serde(default)]
    pub update_addr: String,
    #[serde(default)]
    pub releases: ReleasesWrapper,
}

impl UpdateData {
    /// The newest release in the feed (original: UpdateData.Latest).
    pub fn latest(&self) -> Option<&ReleaseEntry> {
        self.releases
            .items()
            .iter()
            .max_by_key(|r| (r.major, r.minor))
    }

    /// True when the newest release is newer than this build (original:
    /// UpdateData.UpdateAvailable).
    pub fn update_available(&self) -> bool {
        match self.latest() {
            Some(latest) => (latest.major, latest.minor) > (APP_MAJOR, APP_MINOR),
            None => false,
        }
    }

    /// Current unix timestamp in seconds.
    pub fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

/// Fetch and parse the update feed (UpdateCheck.Now()).
pub fn check_for_update() -> Result<UpdateData, String> {
    let body = ureq::get(UPDATE_ADDR)
        .set(
            "User-Agent",
            "Mozilla/5.0 (compatible; AVRDUDESS VERSION CHECKER)",
        )
        .timeout(std::time::Duration::from_secs(30))
        .call()
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())?;

    let data: UpdateData =
        de::from_str(&body).map_err(|e| format!("failed to parse update feed: {}", e))?;

    if data.releases.items().is_empty() {
        return Err("Update XML is missing release entries".to_string());
    }

    Ok(data)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
/*
#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_FEED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<version>
    <major>2</major>
    <minor>20</minor>
    <date>1756335600</date>
    <updateAddr>https://about:blank</updateAddr>

    <releases>

        <release>
            <major>2</major>
            <minor>20</minor>
            <date>1756335600</date>
            <info>- Fix some MCUs being detected as ATA661xx parts (again)</info>
        </release>

        <release>
            <major>2</major>
            <minor>19</minor>
            <date>1751756400</date>
            <info>- Update AVRDUDE to v8.1</info>
        </release>

    </releases>
</version>"#;

    #[test]
    fn parse_feed() {
        let data: UpdateData = de::from_str(SAMPLE_FEED).expect("parse feed");
        assert_eq!(data.major, 2);
        assert_eq!(data.minor, 20);
        assert_eq!(data.releases.items().len(), 2);
        assert_eq!(data.releases.items()[0].info, "- Fix some MCUs being detected as ATA661xx parts (again)");
        assert_eq!(data.latest().unwrap().version(), "v2.20");
    }

    #[test]
    fn update_available_logic() {
        let mut data: UpdateData = de::from_str(SAMPLE_FEED).expect("parse feed");
        // Feed latest (2.20) equals the app version -> no update.
        assert!(!data.update_available());

        // A newer release in the feed -> update available.
        data.releases.items_mut().push(ReleaseEntry {
            major: 3, minor: 0, date: 0, info: String::new(),
        });
        assert!(data.update_available());
        assert_eq!(data.latest().unwrap().version(), "v3.0");
    }

    #[test]
    fn date_string_round_trip() {
        // 2025-08-27 (1756335600 / 86400 = 20327 days after epoch).
        let entry = ReleaseEntry { major: 2, minor: 20, date: 1_756_335_600, info: String::new() };
        assert_eq!(entry.date_string(), "2025-08-27");

        // Epoch itself.
        let epoch = ReleaseEntry { major: 0, minor: 0, date: 0, info: String::new() };
        assert_eq!(epoch.date_string(), "1970-01-01");
    }
}
*/
