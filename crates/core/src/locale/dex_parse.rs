//! Dexterity Sheets: typed text, on top of official GridCraft's reader (`crate::parse`).
//!
//! GridCraft's [`Region`] reads separators, grouping, day-month-year order and month names. What
//! stays Dexterity's is what Excel does on a computer with these settings and GridCraft's reader
//! does not (each observed in Excel under en-US and en-IN): the rules for typed dates, Indian
//! digit groups, the currency symbol inside accounting parentheses and the locale's own format
//! codes for what was typed. They apply only in the region of the computer's settings
//! ([`super::is_current`]); a region chosen by tag reads exactly as official GridCraft's.
//!
//! `parse.rs` calls in here with one line per hook (packaging/dexterity/reapply_overlay.py
//! places them, check_overlay.py checks them).

use crate::date::DateSystem;
use crate::parse::current_year;
use crate::region::{DateOrder, Grouping, Region};

/// The region typed text is read in where GridCraft reads it the en-US way (`parse_input`,
/// `parse_number_text`, the "Number Stored as Text" check): the computer's ([`super::region`]),
/// which is GridCraft's `en_us` itself unless the settings say otherwise.
pub(crate) fn region_for(en_us: &'static Region) -> &'static Region {
    let current = super::region();
    if std::ptr::eq(current, en_us) || *current == *en_us { en_us } else { current }
}

/// Whether what a person types in `region` needs no respelling for `parse_input`: in the region of
/// the computer's settings `parse_input` reads that region itself ([`region_for`]). GridCraft's
/// `canonical_typed_input` respells for an en-US reader, and doing both would turn `1234,5` into
/// `1234.5` and then, where `.` groups digits, into text.
pub(crate) fn reads_as_typed(region: &Region) -> bool {
    super::is_current(region)
}

/// The currency symbol typed amounts may carry (`$` in en-US, `₹` in en-IN; Excel under en-IN
/// keeps `$5` as text), also before accounting parentheses (`₹(5)`).
pub(crate) fn currency_symbol() -> &'static str {
    let symbol = super::locale().currency.as_str();
    if symbol.is_empty() { "$" } else { symbol }
}

/// Whether the digit groups between the separators of a typed number are acceptable, where
/// Dexterity's rule differs from GridCraft's: Indian grouping. Observed in Excel under en-IN,
/// typed and in `VALUE`: the first group has any digits, the last one at least three and those
/// between at least two, so `1,23,456`, `123,456`, `1,2345` and `12,34,56,789` are numbers but
/// `1,23`, `12,345,67` and `1,2,345` text. `None`: GridCraft's rule (groups of three).
pub(crate) fn groups_ok(groups: &[&str], grouping: Grouping) -> Option<bool> {
    if grouping != Grouping::Indian {
        return None;
    }
    let (first, rest) = groups.split_first()?;
    if first.is_empty() {
        return Some(false);
    }
    let Some((last, middle)) = rest.split_last() else { return Some(true) };
    Some(last.len() >= 3 && middle.iter().all(|g| g.len() >= 2))
}

/// The format a typed value gets: GridCraft's canonical code, or in the region of the computer's
/// settings the locale's own code for the same built-in (en-IN: `dd/mm/yyyy` for 14, `hh:mm` for
/// 20, the rupee codes of 6 and 8 for typed amounts), and the short date for a typed ISO date
/// where Excel does not keep `yyyy-mm-dd` (en-IN). In en-US every code is GridCraft's own.
pub(crate) fn format(f: Option<&'static str>, r: &Region) -> Option<&'static str> {
    let f = f?;
    if !super::is_current(r) {
        return Some(f);
    }
    let loc = super::locale();
    let other_currency = loc.currency != "$";
    let id = match f {
        "m/d/yyyy" => 14,
        "d-mmm-yy" => 15,
        "d-mmm" => 16,
        "mmm-yy" => 17,
        "h:mm AM/PM" => 18,
        "h:mm:ss AM/PM" => 19,
        "h:mm" => 20,
        "h:mm:ss" => 21,
        "m/d/yyyy h:mm" => 22,
        "yyyy-mm-dd" if !loc.iso_keeps_format => 14,
        _ if other_currency && f == r.currency_format => 8,
        _ if other_currency && f == r.currency_format_int => 6,
        _ => return Some(f),
    };
    Some(loc.builtin(id).unwrap_or(f))
}

/// All digits, at most `max` of them (Excel keeps `001-002` and `1-002-2026` as text).
fn digits_part(s: &str, max: usize) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() || s.len() > max || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok()
}

/// A one- or two-digit year as Excel completes it (00–29 → 2000s, 30–99 → 1900s), or a
/// four-digit year. Three- and five-digit years are not years.
fn year_part(s: &str) -> Option<i64> {
    let y = digits_part(s, 4)?;
    match s.trim().len() {
        1 | 2 => Some(if y < 30 { 2000 + y } else { 1900 + y }),
        4 => Some(y),
        _ => None,
    }
}

/// Whether `word` could be a month name in `r`: its first letters (up to three, any case) start
/// one. [`Region::month_from_name`] needs at least that, but builds lower-case copies of every
/// name for each word it is asked about; opening a text file asks for millions (`P-12`).
fn may_be_month(word: &str, r: &Region) -> bool {
    let stem = word.trim().trim_end_matches('.');
    let ascii = if stem.is_ascii() { stem.as_bytes().get(..stem.len().min(3)) } else { None };
    let starts = |name: &&'static str| {
        if let Some(letters) = ascii {
            return name.as_bytes().get(..letters.len()).is_some_and(|n| n.eq_ignore_ascii_case(letters));
        }
        let mut name = name.chars().flat_map(char::to_lowercase);
        stem.chars().flat_map(char::to_lowercase).take(3).all(|c| name.next() == Some(c))
    };
    !stem.is_empty() && r.months.iter().chain(&r.months_abbr).chain(r.months_genitive.iter().flatten()).any(starts)
}

/// [`Region::month_from_name`], asked only about words that could be one.
fn month_from_name(word: &str, r: &Region) -> Option<u32> {
    if may_be_month(word, r) { r.month_from_name(word) } else { None }
}

/// Whether any word of `t`, however these rules and GridCraft's reader split it, could be a month
/// name. Text with letters and no month name is a date to neither.
fn names_a_month(t: &str, r: &Region) -> bool {
    t.split(['/', '-', '.', ' ', ',', r.date_sep]).any(|w| may_be_month(w, r))
}

/// GridCraft's check that a year, month and day make a date (`parse.rs`'s `valid_ymd`).
pub(crate) type ValidYmd = fn(DateSystem, i64, i64, i64) -> Option<f64>;

/// A typed date in the region of the computer's settings, as Excel reads it there (observed
/// under en-IN, and en-US rules):
/// - `/` and `-` separate the parts, and so does the region's date separator; `.` does not
///   otherwise, so `1.2.3` and `1.5.2026` stay text;
/// - day and month have one or two digits, the year one, two or four (`001-002` is text);
/// - a four-digit first part is always year-month-day; otherwise the region's order applies;
/// - two numbers are day and month of the current year in the region's order, else month and
///   year (`5-45` is May 1945);
/// - a month name first is a day in en-US (`Mar-26` is 26 March) and the year elsewhere; with a
///   day and a year it is text where the day comes first (`Mar 4, 2026` under en-IN).
///
/// `None` lets GridCraft's reader decide: any other region, and the forms these rules leave
/// alone (a long date with a connector, `25. září 2026`). `Some(None)` is text. The formats are
/// GridCraft's canonical codes; [`format`] gives the locale's.
pub(crate) fn date(t: &str, sys: DateSystem, r: &Region, valid_ymd: ValidYmd) -> Option<Option<(f64, &'static str)>> {
    if !super::is_current(r) {
        return None;
    }
    let t = t.trim().trim_end_matches(',');
    let alphabetic = t.chars().any(char::is_alphabetic);
    // Most text in a file (`P-12`, `IFC`) is settled here, before anything is split or copied.
    if alphabetic && !r.date_sep.is_alphabetic() && !names_a_month(t, r) {
        return Some(None);
    }
    if let Some(found) = dexterity_date(t, sys, r, valid_ymd) {
        return Some(Some(found));
    }
    // What these rules own stays text here, so GridCraft's reader can't take it another way:
    // numbers and separators only (`1.2.3`, `001-002`), parts that are each digits or a month
    // name (`004-Mar-2026`), and a month name first where the day comes first.
    let is_sep = |c: char| c == '/' || c == '-' || c == r.date_sep;
    let parts: Vec<&str> = t.split(is_sep).map(str::trim).collect();
    let owned_parts = matches!(parts.len(), 2 | 3)
        && parts.iter().all(|p| !p.is_empty() && (p.bytes().all(|b| b.is_ascii_digit()) || month_from_name(p, r).is_some()));
    let words: Vec<&str> = t.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let month_first = r.date_order == DateOrder::Dmy && words.len() == 3 && words.first().is_some_and(|w| month_from_name(w, r).is_some());
    if owned_parts || month_first || !alphabetic { Some(None) } else { None }
}

/// The rules of [`date`]: the date, or `None`.
fn dexterity_date(t: &str, sys: DateSystem, r: &Region, valid_ymd: ValidYmd) -> Option<(f64, &'static str)> {
    let num2 = |s: &str| digits_part(s, 2);
    let month_from_name = |s: &str| month_from_name(s, r);
    let is_sep = |c: char| c == '/' || c == '-' || c == r.date_sep;
    let parts: Vec<&str> = t.split(is_sep).collect();
    if let [a, b, c] = parts.as_slice() {
        let (a, b, c) = (a.trim(), b.trim(), c.trim());
        // yyyy-mm-dd or yyyy/mm/dd in every region.
        if a.len() == 4
            && let (Some(y), Some(m), Some(d)) = (digits_part(a, 4), num2(b), num2(c))
        {
            return valid_ymd(sys, y, m, d).map(|s| (s, "yyyy-mm-dd"));
        }
        let (d, m, y) = match r.date_order {
            DateOrder::Mdy => (b, a, c),
            DateOrder::Dmy => (a, b, c),
            DateOrder::Ymd => (c, b, a),
        };
        if let (Some(m), Some(d), Some(y)) = (num2(m), num2(d), year_part(y)) {
            return valid_ymd(sys, y, m, d).map(|s| (s, "m/d/yyyy"));
        }
        // 4-Mar-2026
        if let (Some(d), Some(m), Some(y)) = (num2(a), month_from_name(b), year_part(c)) {
            return valid_ymd(sys, y, m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
    }
    if let [a, b] = parts.as_slice() {
        let (a, b) = (a.trim(), b.trim());
        if let Some(x) = num2(a)
            && !b.is_empty()
            && b.bytes().all(|c| c.is_ascii_digit())
        {
            // Day and month of the current year: 3/4 is 4 March in en-US, 3 April in en-IN.
            if let Some(y) = num2(b) {
                let (m, d) = if r.date_order == DateOrder::Dmy { (y, x) } else { (x, y) };
                if let Some(s) = valid_ymd(sys, current_year(), m, d) {
                    return Some((s, "d-mmm"));
                }
            }
            // Month and year: 5-45 is May 1945, 3/2026 March 2026.
            return year_part(b).and_then(|y| valid_ymd(sys, y, x, 1)).map(|s| (s, "mmm-yy"));
        }
        if let (Some(d), Some(m)) = (num2(a), month_from_name(b)) {
            return valid_ymd(sys, current_year(), m as i64, d).map(|s| (s, "d-mmm"));
        }
        if let Some(m) = month_from_name(a) {
            // Month first: `Mar-26` is 26 March in en-US but March 2026 where the day comes first;
            // a number that can't be a day is the year (`Mar-32` is March 1932).
            if r.date_order == DateOrder::Mdy
                && let Some(s) = num2(b).and_then(|d| valid_ymd(sys, current_year(), m as i64, d))
            {
                return Some((s, "d-mmm"));
            }
            return year_part(b).and_then(|y| valid_ymd(sys, y, m as i64, 1)).map(|s| (s, "mmm-yy"));
        }
    }
    // "Mar 4, 2026" / "March 4 2026" / "4 March 2026". Month first is text where the day comes
    // first (observed under en-IN).
    let words: Vec<&str> = t.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    if let [w0, w1, w2] = words.as_slice() {
        if r.date_order != DateOrder::Dmy
            && let (Some(m), Some(d), Some(y)) = (month_from_name(w0), num2(w1), year_part(w2))
        {
            return valid_ymd(sys, y, m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
        if let (Some(d), Some(m), Some(y)) = (num2(w0), month_from_name(w1), year_part(w2)) {
            return valid_ymd(sys, y, m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick check never turns away a word GridCraft's reader takes as a month: every name of
    /// every region, whole, shortened, in capitals and with a period.
    #[test]
    fn the_quick_month_check_misses_no_month() {
        for r in crate::region::all() {
            for name in r.months.iter().chain(&r.months_abbr).chain(r.months_genitive.iter().flatten()) {
                for len in 1..=name.chars().count() {
                    assert!(names_a_month(&format!("4 {name}, 2026"), r) && names_a_month(&format!("4-{name}-2026"), r), "{} {name}", r.tag);
                    let short: String = name.chars().take(len).collect();
                    for word in [short.clone(), short.to_uppercase(), format!("{short}."), format!(" {short} ")] {
                        assert_eq!(month_from_name(&word, r), r.month_from_name(&word), "{} {word:?}", r.tag);
                    }
                }
            }
        }
    }
}
