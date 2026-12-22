//! Dexterity Sheets: regional settings in what a number format shows.
//!
//! Excel shows a cell with the date separator, decimal point and digit grouping of the computer's
//! regional settings (format codes in files always use `/`, `.` and `,`); `TEXT()` takes its
//! format text as typed. Official GridCraft's renderer (`render.rs`) stays as upstream writes it:
//! it asks this module for those characters at the few places that print one, so a rewrite of
//! the renderer upstream never has to be merged with Dexterity's code by hand
//! (packaging/dexterity/reapply_overlay.py places the calls, check_overlay.py checks them).

use std::cell::Cell;

use gridcraft_core::locale::{Grouping, locale};

use crate::parse::{Cond, CondOp, Section};

/// The locale-dependent characters a value is rendered with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ctx {
    /// What `/` in a date section shows.
    pub date_sep: char,
    pub decimal: char,
    pub thousands: char,
    pub grouping: Grouping,
}

thread_local! {
    /// Set while `TEXT()` formats: see [`as_typed`].
    static AS_TYPED: Cell<bool> = const { Cell::new(false) };
}

/// The characters to render with now: the current locale's for a cell's display, or, inside
/// [`as_typed`], the ones of the format text itself.
pub(crate) fn ctx() -> Ctx {
    let l = locale();
    if AS_TYPED.try_with(Cell::get).unwrap_or(false) {
        // `TEXT()`: `/` stays `/` (Excel under en-IN gives `15/03/2026` for
        // `TEXT(x,"dd/mm/yyyy")`); digits still group the locale's way.
        Ctx { date_sep: '/', decimal: '.', thousands: ',', grouping: l.grouping }
    } else {
        Ctx { date_sep: l.date_sep, decimal: l.decimal, thousands: l.thousands, grouping: l.grouping }
    }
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

/// General-format text with the decimal point to show.
pub(crate) fn general(s: String) -> String {
    let decimal = ctx().decimal;
    if decimal == '.' { s } else { s.replace('.', decimal.encode_utf8(&mut [0; 4])) }
}

/// What a value no section takes shows (`#VALUE!` in `TEXT`, `####` in a cell).
pub(crate) fn unshowable() -> crate::Formatted {
    crate::Formatted { text: crate::OVERFLOW.into(), color: None, fill: None, numeric: true }
}

/// The section a conditional number format picks for a number.
pub(crate) enum Selected<'a> {
    /// The section, and whether the minus sign is dropped.
    Section(&'a Section, bool),
    /// Shown as General.
    General,
    /// No section takes the number.
    Invalid,
}

impl<'a> Selected<'a> {
    /// The section and whether the minus sign is dropped; `None` for General and for no section.
    pub(crate) fn section(self) -> Option<(&'a Section, bool)> {
        match self {
            Selected::Section(s, drop) => Some((s, drop)),
            Selected::General | Selected::Invalid => None,
        }
    }
}

/// True when only negative numbers meet the condition (`[<0]`, `[<=-1]`, `[=-5]`).
fn negative_only(c: Cond) -> bool {
    match c.op {
        CondOp::Lt => c.value <= 0.0,
        CondOp::Le | CondOp::Eq => c.value < 0.0,
        CondOp::Ne | CondOp::Gt | CondOp::Ge => false,
    }
}

/// Picks the number section of a format with conditions for `v`: the section and whether the
/// minus sign is dropped (a negative section shows the absolute value). `None` when no section
/// has a condition: official GridCraft's own choice (positive; negative; zero) applies.
///
/// Conditions (in the first two sections only), as observed in Excel 16:
/// - a section picked by its own condition drops the sign when only negative numbers meet the
///   condition (`[<0]`, `[<=-5]`, `[=-5]`), and keeps it otherwise (`[<=0]`, `[<10]`, `[>-10]`);
/// - first condition only, two sections: the second takes the rest; it drops the sign when the
///   condition's number is zero or below and it isn't `=` (`[>=1000]0;0` shows -5 as `-5`,
///   `[>-10]0;0` shows -20 as `20`);
/// - first condition only, three sections: the rest is the second section (no sign) when
///   negative, the third otherwise;
/// - second condition only: the first section takes positive numbers, the second those that
///   meet its condition, the third (signed) the rest;
/// - both conditions: the third section (signed) takes the rest.
///
/// With two sections and nothing left for a value, it can't be shown (`#VALUE!` in `TEXT`,
/// `####` in a cell); a single conditional section shows a value outside it as General.
pub(crate) fn select(secs: &[Section], v: f64) -> Option<Selected<'_>> {
    let k = secs.len();
    let s0 = secs.first()?;
    let pick = |i: usize, drop: bool| secs.get(i).map_or(Selected::General, |s| Selected::Section(s, drop));
    let c0 = s0.cond;
    let c1 = secs.get(1).and_then(|s| s.cond);
    match (c0, c1) {
        (None, None) => None,
        (Some(c0), None) => {
            if c0.test(v) {
                return Some(pick(0, negative_only(c0)));
            }
            Some(match k {
                1 => Selected::General,
                2 => pick(1, c0.op != CondOp::Eq && c0.value <= 0.0),
                _ if v < 0.0 => pick(1, true),
                _ => pick(2, false),
            })
        }
        (c0, Some(c1)) => {
            let first = match c0 {
                Some(c0) => c0.test(v).then_some(negative_only(c0)),
                None => (v > 0.0).then_some(false),
            };
            if let Some(drop) = first {
                return Some(pick(0, drop));
            }
            if c1.test(v) {
                return Some(pick(1, negative_only(c1)));
            }
            Some(if k >= 3 { pick(2, false) } else { Selected::Invalid })
        }
    }
}

/// True when the format has conditions and no section takes `v`.
pub(crate) fn no_section(secs: &[Section], v: f64) -> bool {
    matches!(select(secs, v), Some(Selected::Invalid))
}

#[cfg(test)]
mod display_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_typed_is_scoped_and_nests() {
        assert_eq!(ctx().date_sep, locale().date_sep);
        let inner = as_typed(|| {
            let nested = as_typed(|| ctx().decimal);
            (nested, ctx().decimal, ctx().thousands, ctx().date_sep)
        });
        assert_eq!(inner, ('.', '.', ',', '/'));
        assert_eq!(ctx().decimal, locale().decimal);
    }
}
