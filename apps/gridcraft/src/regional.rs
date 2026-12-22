//! Regional settings from the operating system, so typed dates and numbers, and how cells show
//! them (date separator, digit grouping, built-in formats), match Excel on the same computer.
//! Windows: `HKCU\Control Panel\International`. Elsewhere, and when the settings can't be read,
//! GridCraft stays en-US. `DEXSHEETS_LOCALE` (`en-US`, `en-IN`) overrides the system.
//!
//! Official GridCraft's `Region` decides typed input and display; the settings read here become
//! the session's region (`gridcraft_core::locale::region`, through `Session::region`). The order
//! at start-up, highest first:
//! 1. `--region <tag>` (GridCraft's launch override);
//! 2. a region saved in `prefs.json` other than the default `en-US` (GridCraft's saved choice);
//! 3. `DEXSHEETS_LOCALE`, else the Windows regional settings;
//! 4. English (United States).
//!
//! With 1 or 2 the region is GridCraft's own and the computer's settings stay out entirely, so
//! typed text and display agree. Saved files never depend on any of it.

use gridcraft_engine::core::locale::{Locale, is_region_choice, set_locale};

/// Sets the process locale from the computer unless `--region` (`region_override`) or a saved
/// region choice (`saved_region`, `prefs.region`) decides. Called once at start-up, after the
/// preferences are read and before any workbook is.
pub fn apply(saved_region: &str, region_override: bool) {
    if region_override {
        log::info!("regional settings: --region decides; the computer's settings are not used");
        return;
    }
    if is_region_choice(saved_region) {
        log::info!("regional settings: the saved region {saved_region} decides; the computer's settings are not used");
        return;
    }
    if let Ok(name) = std::env::var("DEXSHEETS_LOCALE")
        && !name.trim().is_empty()
        && !name.trim().eq_ignore_ascii_case("system")
    {
        match Locale::preset(&name) {
            Some(l) => {
                log::info!("regional settings: {} (DEXSHEETS_LOCALE)", l.name);
                set_locale(l);
                return;
            }
            None => log::warn!("DEXSHEETS_LOCALE={name}: unknown locale (en-US, en-IN); using the system settings"),
        }
    }
    if let Some(l) = system() {
        log::info!(
            "regional settings: {} ({:?}, date separator {:?}, decimal {:?}, thousands {:?}, {:?} grouping)",
            l.name,
            l.date_order,
            l.date_sep,
            l.decimal,
            l.thousands,
            l.grouping
        );
        set_locale(l);
    }
}

#[cfg(windows)]
fn system() -> Option<Locale> {
    let key = match windows_registry::CURRENT_USER.open(r"Control Panel\International") {
        Ok(k) => k,
        Err(e) => {
            log::warn!("regional settings unreadable ({e}); using en-US");
            return None;
        }
    };
    Some(Locale::from_windows(|name| key.get_string(name).ok()))
}

#[cfg(not(windows))]
fn system() -> Option<Locale> {
    None
}
