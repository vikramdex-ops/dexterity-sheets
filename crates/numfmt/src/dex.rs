//! Dexterity Sheets: the computer's regional settings in what a number format shows.
//!
//! Official GridCraft's [`Region`] decides the decimal point, the group separator and grouping,
//! month and day names and the system short date, and its renderer (`render.rs`) prints them.
//! What stays here:
//! - the region a display the en-US way uses (`format_value`, Save As CSV/Text, `TEXT()`): the
//!   computer's, so charts, exports and cells agree, as Excel shows them on that computer;
//! - `/` in a date code shows the computer's date separator (en-IN `-`), which GridCraft's
//!   regions do not do (they write their own separator into their own codes);
//! - `TEXT()` takes its format text as typed: `/` stays `/` and `.` `,` stay, while digits still
//!   group the computer's way (Excel under en-IN gives `12,34,56,789`).
//!
//! The renderer calls in here at one place (packaging/dexterity/reapply_overlay.py places the
//! calls, check_overlay.py checks them).

use std::cell::Cell;
use std::sync::LazyLock;

use gridcraft_core::locale;
use gridcraft_core::region::{EN_US, Grouping, Region};

thread_local! {
    /// Set while `TEXT()` formats: see [`as_typed`].
    static AS_TYPED: Cell<bool> = const { Cell::new(false) };
}

/// English (United States) with Indian digit grouping: `TEXT()` on a computer that groups 3;2.
static EN_US_INDIAN: LazyLock<Region> = LazyLock::new(|| Region { grouping: Grouping::Indian, ..EN_US });

/// The region to show values in where official GridCraft uses `en_us`: the computer's
/// ([`locale::region`]) for a cell's display, or inside [`as_typed`] the format text's own
/// characters with the computer's grouping.
pub(crate) fn region_for(en_us: &'static Region) -> &'static Region {
    let current = locale::region();
    if AS_TYPED.try_with(Cell::get).unwrap_or(false) {
        return if current.grouping == Grouping::Indian && en_us.grouping != Grouping::Indian { &EN_US_INDIAN } else { en_us };
    }
    if *current == *en_us { en_us } else { current }
}

/// What `/` in a date section shows in `region`: the computer's date separator when `region` is
/// the computer's ([`locale::is_current`]), else `/` as official GridCraft prints it.
pub(crate) fn date_sep(region: &Region) -> char {
    if locale::is_current(region) { region.date_sep } else { '/' }
}

/// Whether `m/d/yyyy` and `m/d/yyyy h:mm` show as written in `region` rather than as its system
/// short date: in the computer's region. There the built-in formats 14 and 22 already carry the
/// locale's own codes (crates/xlsx/src/tables.rs, typed values through core's `dex_parse`), so
/// `m/d/yyyy` is a custom code, which Excel shows as written (`3-15-2026` under en-IN).
pub(crate) fn codes_are_literal(region: &Region) -> bool {
    locale::is_current(region)
}

/// Runs `f` with format text taken as typed: what the `TEXT()` worksheet function does.
pub(crate) fn as_typed<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = AS_TYPED.try_with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(AS_TYPED.try_with(|c| c.replace(true)).unwrap_or(false));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TEXT()` reads its code as typed, nested calls included, and the display region comes
    /// back afterwards. Under en-IN the typed region still groups 3;2.
    #[test]
    fn as_typed_is_scoped_and_nests() {
        let chars = |r: &Region| (r.decimal, r.group, date_sep(r));
        let _l = locale::scoped(locale::Locale::en_in());
        assert_eq!(chars(region_for(&EN_US)), (locale::locale().decimal, locale::locale().thousands, locale::locale().date_sep));
        let inner = as_typed(|| {
            let nested = as_typed(|| region_for(&EN_US).decimal);
            let r = region_for(&EN_US);
            (nested, r.decimal, r.group, date_sep(r), r.grouping)
        });
        assert_eq!(inner, ('.', '.', ',', '/', Grouping::Indian));
        assert_eq!(chars(region_for(&EN_US)), (locale::locale().decimal, locale::locale().thousands, locale::locale().date_sep));
    }
}
