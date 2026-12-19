//! Dexterity Sheets: `DEXSHEETS_LOCALE` for the command-line tool. `DEXSHEETS_LOCALE=en-IN` (or
//! `en-US`, the default) reads typed dates and numbers, and shows number formats, with those
//! regional settings, as Excel does on a computer set up that way. Files never depend on it.

use gridcraft_engine::core::locale::{Locale, set_locale};

/// Applies `DEXSHEETS_LOCALE`; an unknown name is an error, unset or blank keeps en-US.
pub(crate) fn apply_locale() -> Result<(), String> {
    match std::env::var("DEXSHEETS_LOCALE") {
        Ok(name) if !name.trim().is_empty() => {
            let l = Locale::preset(&name).ok_or_else(|| format!("DEXSHEETS_LOCALE={name}: unknown locale (en-US, en-IN)"))?;
            set_locale(l);
            Ok(())
        }
        _ => Ok(()),
    }
}
