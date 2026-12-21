//! Formatting of numbers, sizes, dates and times for people – following the region settings
//! (Settings → Language & Region). Each value defaults to "system", derived from the locale
//! environment (LC_ALL / LC_NUMERIC / LC_TIME / LANG): de_DE gives "1,2 MB" and "31.12.2026 14:05",
//! en_US "1.2 MB" and "12/31/2026 2:05 PM", en_GB "31/12/2026 14:05".

use crate::kern::settings::Settings;
use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DateOrder {
    /// 31.12.2026
    DayMonthDots,
    /// 31/12/2026
    DayMonthSlash,
    /// 12/31/2026
    MonthDaySlash,
    /// 2026-12-31
    Iso,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prefs {
    pub decimal: char,
    /// None: no grouping of thousands
    pub thousands: Option<char>,
    pub date: DateOrder,
    pub clock24: bool,
    /// Sizes in steps of 1024 (KiB, MiB) instead of 1000 (kB, MB)
    pub binary: bool,
}

static PREFS: RwLock<Option<Prefs>> = RwLock::new(None);

/// Region defaults for a locale name like "de_DE.UTF-8".
pub fn defaults_for(locale: &str) -> Prefs {
    let lang = locale.split(['.', '@']).next().unwrap_or("");
    let (language, country) = lang.split_once('_').unwrap_or((lang, ""));
    let comma = matches!(
        language,
        "de" | "fr" | "es" | "it" | "nl" | "pt" | "da" | "sv" | "nb" | "nn" | "fi" | "pl" | "cs" | "sk" | "ru" | "uk" | "tr" | "el" | "hu" | "ro" | "sl" | "hr"
    );
    let (decimal, thousands) = match (comma, language) {
        (true, "fr" | "sv" | "nb" | "nn" | "fi" | "pl" | "cs" | "sk" | "ru" | "uk" | "hu") => (',', Some('\u{202f}')),
        (true, _) => (',', Some('.')),
        (false, _) if country == "CH" => ('.', Some('\'')),
        _ => ('.', Some(',')),
    };
    let date = match (language, country) {
        ("en", "US") | ("en", "PH") => DateOrder::MonthDaySlash,
        ("en", _) | ("fr", _) | ("es", _) | ("it", _) | ("pt", _) | ("el", _) => DateOrder::DayMonthSlash,
        ("de" | "da" | "nb" | "nn" | "fi" | "pl" | "cs" | "sk" | "ru" | "uk" | "tr" | "ro" | "sl" | "hr", _) => DateOrder::DayMonthDots,
        ("", _) | ("C", _) | ("POSIX", _) => DateOrder::Iso,
        _ => DateOrder::Iso,
    };
    let clock24 = !matches!((language, country), ("en", "US") | ("en", "PH") | ("en", "AU") | ("en", "CA") | ("en", "IN"));
    Prefs { decimal, thousands, date, clock24, binary: false }
}

fn system_locale(category: &str) -> String {
    for var in ["LC_ALL", category, "LANG"] {
        if let Ok(v) = std::env::var(var) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    String::new()
}

/// Region settings from the settings file; "system" values come from the locale.
pub fn prefs_from(settings: &Settings) -> Prefs {
    let numeric = defaults_for(&system_locale("LC_NUMERIC"));
    let time = defaults_for(&system_locale("LC_TIME"));
    let decimal = match settings.get("decimal_separator").unwrap_or("system") {
        "comma" => ',',
        "point" => '.',
        _ => numeric.decimal,
    };
    let thousands = match settings.get("thousands_separator").unwrap_or("system") {
        "point" => Some('.'),
        "comma" => Some(','),
        "space" => Some('\u{202f}'),
        "apostrophe" => Some('\''),
        "none" => None,
        _ => numeric.thousands,
    };
    // a decimal separator never doubles as thousands separator
    let thousands = if thousands == Some(decimal) { if decimal == ',' { Some('.') } else { Some(',') } } else { thousands };
    let date = match settings.get("date_format").unwrap_or("system") {
        "dmy_dots" => DateOrder::DayMonthDots,
        "dmy_slash" => DateOrder::DayMonthSlash,
        "mdy_slash" => DateOrder::MonthDaySlash,
        "iso" => DateOrder::Iso,
        _ => time.date,
    };
    let clock24 = match settings.get("time_format").unwrap_or("system") {
        "24" => true,
        "12" => false,
        _ => time.clock24,
    };
    let binary = settings.get("size_units") == Some("binary");
    Prefs { decimal, thousands, date, clock24, binary }
}

pub fn set_prefs(p: Prefs) {
    if let Ok(mut g) = PREFS.write() {
        *g = Some(p);
    }
}

pub fn prefs() -> Prefs {
    PREFS.read().ok().and_then(|g| *g).unwrap_or_else(|| defaults_for(&system_locale("LC_NUMERIC")))
}

/// Size for people: "1.2 MB" / "1,2 MB" (or KiB/MiB in steps of 1024).
pub fn size(bytes: u64) -> String {
    size_with(bytes, &prefs())
}

pub fn size_with(bytes: u64, p: &Prefs) -> String {
    let step = if p.binary { 1024.0 } else { 1000.0 };
    if (bytes as f64) < step {
        return format!("{bytes} {}", if bytes == 1 { crate::i18n::tr("byte") } else { crate::i18n::tr("bytes") });
    }
    let units: [&str; 5] = if p.binary { ["KiB", "MiB", "GiB", "TiB", "PiB"] } else { ["kB", "MB", "GB", "TB", "PB"] };
    let mut value = bytes as f64 / step;
    let mut unit = 0;
    while value >= step - 0.05 && unit < units.len() - 1 {
        value /= step;
        unit += 1;
    }
    let number = if value < 10.0 { format!("{value:.1}") } else { format!("{value:.0}") };
    format!("{} {}", number.replace('.', &p.decimal.to_string()), units[unit])
}

/// 1234567 → "1,234,567" / "1.234.567" / "1 234 567".
pub fn thousands(n: u64) -> String {
    thousands_with(n, &prefs())
}

pub fn thousands_with(n: u64, p: &Prefs) -> String {
    let digits = n.to_string();
    let Some(sep) = p.thousands else { return digits };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// strftime pattern for a date (GLib's DateTime::format understands it).
pub fn date_pattern() -> &'static str {
    match prefs().date {
        DateOrder::DayMonthDots => "%d.%m.%Y",
        DateOrder::DayMonthSlash => "%d/%m/%Y",
        DateOrder::MonthDaySlash => "%m/%d/%Y",
        DateOrder::Iso => "%Y-%m-%d",
    }
}

/// strftime pattern for a time of day (without seconds unless asked).
pub fn time_pattern(seconds: bool) -> &'static str {
    match (prefs().clock24, seconds) {
        (true, false) => "%H:%M",
        (true, true) => "%H:%M:%S",
        (false, false) => "%l:%M %p",
        (false, true) => "%l:%M:%S %p",
    }
}

/// Date and time pattern, separated by `between` (e.g. "  " in lists, ", " in details).
pub fn date_time_pattern(between: &str) -> String {
    format!("{}{between}{}", date_pattern(), time_pattern(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn german() -> Prefs {
        defaults_for("de_DE.UTF-8")
    }

    #[test]
    fn groessen() {
        let p = german();
        assert_eq!(size_with(999, &p).split(' ').next(), Some("999"));
        assert_eq!(size_with(1_000, &p), "1,0 kB");
        assert_eq!(size_with(1_234_567, &p), "1,2 MB");
        assert_eq!(size_with(45_600_000, &p), "46 MB");
        assert_eq!(size_with(999_999, &p), "1,0 MB");
        assert_eq!(size_with(3_000_000_000_000, &p), "3,0 TB");
        let us = defaults_for("en_US.UTF-8");
        assert_eq!(size_with(1_234_567, &us), "1.2 MB");
        let bin = Prefs { binary: true, ..us };
        assert_eq!(size_with(1_048_576, &bin), "1.0 MiB");
    }

    #[test]
    fn regionen() {
        let de = german();
        assert_eq!((de.decimal, de.thousands, de.date, de.clock24), (',', Some('.'), DateOrder::DayMonthDots, true));
        let us = defaults_for("en_US.UTF-8");
        assert_eq!((us.decimal, us.date, us.clock24), ('.', DateOrder::MonthDaySlash, false));
        let gb = defaults_for("en_GB.UTF-8");
        assert_eq!((gb.date, gb.clock24), (DateOrder::DayMonthSlash, true));
        assert_eq!(thousands_with(1_234_567, &de), "1.234.567");
        assert_eq!(thousands_with(1_234_567, &us), "1,234,567");
    }
}
