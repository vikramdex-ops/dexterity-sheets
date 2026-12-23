//! Regional settings from the operating system, so typed dates and numbers, and how cells show
//! them (date separator, digit grouping, built-in formats), match Excel on the same computer.
//! Windows: `HKCU\Control Panel\International`. Elsewhere, and when the settings can't be read,
//! GridCraft's own reading of the system's number format stays. `DEXSHEETS_LOCALE` (`en-US`,
//! `en-IN`) overrides the system.
//!
//! Official GridCraft's `Region` decides typed input and display; the settings read here become
//! the session's System region, with everything the computer says (date order and separators,
//! short date, grouping, currency), where GridCraft's own reading takes the number marks only.
//! The order, highest first:
//! 1. `--region <tag>` (GridCraft's launch override);
//! 2. a region chosen in File › Options › Regional format (saved in `prefs.json`);
//! 3. System: `DEXSHEETS_LOCALE`, else the Windows regional settings;
//! 4. English (United States).
//!
//! With 1 or 2 the region is GridCraft's own and the computer's settings stay out entirely
//! (`gridcraft_core::locale::follow_system`), so typed text and display agree; choosing System
//! brings them back without a restart. Saved files never depend on any of it.

use gridcraft_engine::Session;
use gridcraft_engine::core::locale::{Locale, computer_region, set_locale};

/// Makes the computer's settings the session's System region. Called once at start-up, before any
/// workbook is read. Settings that can't be read leave GridCraft's own System region in place.
pub fn apply(session: &mut Session) {
    if let Some(l) = settings() {
        set_locale(l);
        session.set_system_region(computer_region());
    }
}

fn settings() -> Option<Locale> {
    if let Ok(name) = std::env::var("DEXSHEETS_LOCALE")
        && !name.trim().is_empty()
        && !name.trim().eq_ignore_ascii_case("system")
    {
        match Locale::preset(&name) {
            Some(l) => {
                log::info!("regional settings: {} (DEXSHEETS_LOCALE)", l.name);
                return Some(l);
            }
            None => log::warn!("DEXSHEETS_LOCALE={name}: unknown locale (en-US, en-IN); using the system settings"),
        }
    }
    let l = system()?;
    log::info!(
        "regional settings: {} ({:?}, date separator {:?}, decimal {:?}, thousands {:?}, {:?} grouping)",
        l.name,
        l.date_order,
        l.date_sep,
        l.decimal,
        l.thousands,
        l.grouping
    );
    Some(l)
}

#[cfg(windows)]
fn system() -> Option<Locale> {
    let key = match windows_registry::CURRENT_USER.open(r"Control Panel\International") {
        Ok(k) => k,
        Err(e) => {
            log::warn!("regional settings unreadable ({e}); using the system's number marks only");
            return None;
        }
    };
    Some(Locale::from_windows(|name| key.get_string(name).ok()))
}

#[cfg(not(windows))]
fn system() -> Option<Locale> {
    None
}
