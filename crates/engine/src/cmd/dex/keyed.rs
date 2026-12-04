//! Data ▸ Cross-check with Report, and the keyed diff under it: two tables joined on a key
//! column, listing the rows only in the left table, the rows only in the right table, and the
//! cells that differ in rows both hold.
//!
//! The comparison is plain text: both sides are read as the text they hold, trimmed at the
//! ends and compared exactly. Nothing is converted or normalised (`6"` and `150` differ), the
//! values listed are the raw ones, and which side is right is for the reader to decide.
//!
//! [`keyed_diff`] is the pure core (two [`Table`]s in, a [`KeyedDiff`] out); it knows nothing of
//! workbooks or files, so other features can call it with any two tables (for example a server
//! version on the left). The commands load the tables from a range of the open workbook or from
//! a CSV/XLSX file, read-only.
//!
//! The commands run to completion: the command layer has no progress or cancel channel, so a
//! 200 000-row report is read and compared in one step (the diff itself is one hash pass).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value, quote_sheet, split_sheet};
use gridcraft_model::{Sheet, StyleId, Visibility};
use serde_json::{Value as Json, json};

use super::compare::{csv_field, report_kind, same_path, write_csv_report};
use super::{CommandSpec, Result, Session, always, bad, cmd, edit, has_doc, str_param};

const ID: &str = "data.keyedCompare";
const MAP_ID: &str = "data.crossCheckMap";
/// Rows listed per section when the call gives no `limit`.
const DEFAULT_LIMIT: usize = 5_000;
/// The most rows one call lists per section, whatever `limit` asks for.
const MAX_LIMIT: usize = 50_000;
/// Offending keys named in a refusal message.
const REFUSAL_LIST: usize = 20;
/// The very hidden sheet that keeps the saved column maps.
pub const MAPS_SHEET: &str = "Dexterity Cross-check Maps";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "data.keyedCompare",
            "Cross-check with Report",
            ["Data", "Cross-check"],
            None,
            "{left: range | path | {file?, sheet?, range?}, right: same, key: header | {left, right}, columns?: [left header], map?: {left header: right header | null}, headerRow?: n | {left, right} (sheet row of the header), reportType?: name (use its saved key, map and header rows), limit?: 5000 (per list, at most 50000), report?: path.xlsx | path.csv, preview?: true (only read the headers and pair the columns), show?: true (open the window)} → {left, right, key, pairs, unpaired, counts: {onlyLeft, onlyRight, changedRows, changedCells, unchanged}, onlyLeft: [{key, row, cell?}], onlyRight, changed: [{key, column, rightColumn, left, right, leftRow, rightRow, leftCell?, rightCell?}], truncated, report?}",
            always,
            keyed_compare
        ),
        cmd!(
            noundo "data.keyedCompareToSheet",
            "Export Cross-check to Sheet",
            ["Data", "Cross-check"],
            None,
            "{…the data.keyedCompare parameters, sheet?: new sheet name} → {sheet, rows} — writes the full cross-check result to a new sheet of the open workbook",
            has_doc,
            keyed_to_sheet
        ),
        cmd!(
            query "data.crossCheckMaps",
            "Saved Cross-check Maps",
            ["Data", "Cross-check"],
            None,
            "{type?: report type name} → {maps: [{type, key: {left, right}, headerRow: {left, right}, map: [{left, right | null}]}]} — the column pairings saved in this workbook",
            has_doc,
            list_maps
        ),
        cmd!(
            "data.crossCheckMap",
            "Save Cross-check Map",
            ["Data", "Cross-check"],
            None,
            "{type: report type name, key?: {left, right}, headerRow?: {left, right}, map?: {left header: right header | null}, delete?: true} → {type, saved} — keeps the pairing in this workbook (a hidden sheet), so next week's report of this type needs no re-pairing",
            has_doc,
            save_map
        ),
    ]
}

// ---------------------------------------------------------------- the pure core

/// One side of a comparison: a header row and the data rows under it, every cell as text.
#[derive(Clone, Debug, Default)]
pub struct Table {
    /// What the side is called in messages and reports (a file name, a workbook title).
    pub label: String,
    /// The sheet it came from (for display).
    pub sheet: String,
    pub headers: Vec<String>,
    pub rows: Vec<Row>,
}

/// A data row: its 1-based row number in the source (so messages and Go to cell can point at it)
/// and its cells, one per header, exactly as read (not trimmed).
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub row: u32,
    pub cells: Vec<String>,
}

/// What to compare: the key column on each side, and how the other columns pair up.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Header of the key column on the left and on the right.
    pub key_left: String,
    pub key_right: String,
    /// Explicit pairs: left header to right header; `None` leaves that left column out. Left
    /// columns not named here pair with the right column of the same header (exact, ignoring
    /// case and spaces at the ends).
    pub map: Vec<(String, Option<String>)>,
    /// Only these left columns are compared (default: every paired column).
    pub columns: Option<Vec<String>>,
}

/// How the columns of two tables pair up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairing {
    /// (left column index, right column index) for the key columns.
    pub key: (usize, usize),
    /// (left column index, right column index) for the compared columns, in left order.
    pub pairs: Vec<(usize, usize)>,
    /// Left and right columns that are not compared (the key columns excluded), by index.
    pub unpaired_left: Vec<usize>,
    pub unpaired_right: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub key: String,
    pub row: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellChange {
    pub key: String,
    /// Header on the left, and on the right.
    pub column: String,
    pub right_column: String,
    /// Raw values, untrimmed.
    pub left: String,
    pub right: String,
    pub left_row: u32,
    pub right_row: u32,
    /// 0-based source columns.
    pub left_col: usize,
    pub right_col: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyedDiff {
    pub pairing: Pairing,
    pub only_left: Vec<KeyRow>,
    pub only_right: Vec<KeyRow>,
    /// One entry per differing cell, in left row order.
    pub changed: Vec<CellChange>,
    /// Rows both sides hold with no difference in the compared columns.
    pub unchanged: usize,
}

impl KeyedDiff {
    /// Rows with at least one differing cell.
    pub fn changed_rows(&self) -> usize {
        let mut n = 0;
        let mut last: Option<(&str, u32)> = None;
        for c in &self.changed {
            if last != Some((c.key.as_str(), c.left_row)) {
                n += 1;
                last = Some((c.key.as_str(), c.left_row));
            }
        }
        n
    }
}

fn norm(h: &str) -> String {
    h.trim().to_lowercase()
}

/// The one column of `t` whose header is `name` (exact, ignoring case and end spaces).
fn find_column(t: &Table, name: &str, what: &str) -> std::result::Result<usize, String> {
    let want = norm(name);
    let hits: Vec<usize> = t.headers.iter().enumerate().filter(|(_, h)| !want.is_empty() && norm(h) == want).map(|(i, _)| i).collect();
    match hits.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!("{what} `{}` is not a header of {} (its headers: {})", name.trim(), t.label, header_list(t))),
        many => Err(format!(
            "{what} `{}` is the header of {} columns of {} (columns {}): rename one so the pairing is unambiguous",
            name.trim(),
            many.len(),
            t.label,
            many.iter().map(|i| gridcraft_core::col_to_letters(*i as u32)).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn header_list(t: &Table) -> String {
    let h: Vec<&str> = t.headers.iter().map(|h| h.trim()).filter(|h| !h.is_empty()).take(30).collect();
    if h.is_empty() { "none: is the header row right?".into() } else { h.join(", ") }
}

/// Pairs the columns of two tables: the key columns, then the explicit `map`, then every
/// remaining left column with the right column of the same header.
pub fn pair_columns(left: &Table, right: &Table, opts: &Options) -> std::result::Result<Pairing, String> {
    let key = (find_column(left, &opts.key_left, "key column")?, find_column(right, &opts.key_right, "key column")?);
    let mut taken_right = vec![false; right.headers.len()];
    if let Some(t) = taken_right.get_mut(key.1) {
        *t = true;
    }
    let mut chosen: HashMap<usize, Option<usize>> = HashMap::new();
    for (l, r) in &opts.map {
        let li = find_column(left, l, "column")?;
        if li == key.0 {
            continue;
        }
        let ri = match r {
            Some(r) if !r.trim().is_empty() => Some(find_column(right, r, "column")?),
            _ => None,
        };
        if let Some(ri) = ri {
            if ri == key.1 {
                return Err(format!("column `{}` is paired with the key column of {}", l.trim(), right.label));
            }
            if let Some(t) = taken_right.get_mut(ri)
                && std::mem::replace(t, true)
            {
                return Err(format!("two columns are paired with `{}` of {}", r.as_deref().unwrap_or("").trim(), right.label));
            }
        }
        if chosen.insert(li, ri).is_some() {
            return Err(format!("column `{}` of {} is mapped twice", l.trim(), left.label));
        }
    }
    let only: Option<Vec<usize>> = match &opts.columns {
        Some(cols) => Some(cols.iter().map(|c| find_column(left, c, "column")).collect::<std::result::Result<_, _>>()?),
        None => None,
    };
    let mut pairs = Vec::new();
    let mut unpaired_left = Vec::new();
    for li in 0..left.headers.len() {
        if li == key.0 {
            continue;
        }
        let wanted = only.as_ref().is_none_or(|o| o.contains(&li));
        let ri = match chosen.get(&li) {
            Some(r) => *r,
            None => auto_pair(left, right, li, &taken_right),
        };
        match ri {
            Some(ri) if wanted => {
                if let Some(t) = taken_right.get_mut(ri) {
                    *t = true;
                }
                pairs.push((li, ri));
            }
            _ => {
                if !left.headers.get(li).is_some_and(|h| h.trim().is_empty()) {
                    unpaired_left.push(li);
                }
            }
        }
    }
    let used: Vec<usize> = pairs.iter().map(|p| p.1).collect();
    let unpaired_right = (0..right.headers.len())
        .filter(|ri| *ri != key.1 && !used.contains(ri) && right.headers.get(*ri).is_some_and(|h| !h.trim().is_empty()))
        .collect();
    Ok(Pairing { key, pairs, unpaired_left, unpaired_right })
}

/// The right column with the same header as left column `li`, when both are unique and free.
fn auto_pair(left: &Table, right: &Table, li: usize, taken: &[bool]) -> Option<usize> {
    let name = norm(left.headers.get(li)?);
    if name.is_empty() || left.headers.iter().filter(|h| norm(h) == name).count() != 1 {
        return None;
    }
    let mut hits = right.headers.iter().enumerate().filter(|(_, h)| norm(h) == name);
    match (hits.next(), hits.next()) {
        (Some((ri, _)), None) if !taken.get(ri).copied().unwrap_or(true) => Some(ri),
        _ => None,
    }
}

/// Keys of a table, trimmed, with the row of each. A blank or repeated key is a refusal: which row
/// a key means must never be a guess.
fn index_keys(t: &Table, col: usize) -> std::result::Result<HashMap<String, usize>, String> {
    let mut seen: HashMap<String, usize> = HashMap::with_capacity(t.rows.len());
    let mut blanks: Vec<u32> = Vec::new();
    let mut dups: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    let mut dup_key: HashMap<usize, String> = HashMap::new();
    for (i, r) in t.rows.iter().enumerate() {
        let k = r.cells.get(col).map(|c| c.trim()).unwrap_or("");
        if k.is_empty() {
            blanks.push(r.row);
        } else if let Some(&first) = seen.get(k) {
            let rows = dups.entry(first).or_insert_with(|| vec![t.rows.get(first).map_or(0, |f| f.row)]);
            rows.push(r.row);
            dup_key.entry(first).or_insert_with(|| k.to_string());
        } else {
            seen.insert(k.to_string(), i);
        }
    }
    if blanks.is_empty() && dups.is_empty() {
        return Ok(seen);
    }
    let rows_text = |rows: &[u32]| rows.iter().take(8).map(u32::to_string).collect::<Vec<_>>().join(", ") + if rows.len() > 8 { ", …" } else { "" };
    let mut parts = Vec::new();
    for (shown, (first, rows)) in dups.iter().enumerate() {
        if shown >= REFUSAL_LIST {
            parts.push(format!("and {} more repeated keys", dups.len() - REFUSAL_LIST));
            break;
        }
        parts.push(format!("`{}` on rows {}", dup_key.get(first).map_or("", String::as_str), rows_text(rows)));
    }
    if !blanks.is_empty() {
        parts.push(format!("{} blank key{} on rows {}", blanks.len(), if blanks.len() == 1 { "" } else { "s" }, rows_text(&blanks)));
    }
    Err(format!(
        "{} cannot be compared: its key column `{}` has {}: {}. Make every key unique and filled in, then compare again",
        t.label,
        t.headers.get(col).map_or("", |h| h.trim()),
        match (dups.len(), blanks.len()) {
            (0, _) => "blank keys".to_string(),
            (d, 0) => format!("{d} repeated key{}", if d == 1 { "" } else { "s" }),
            (d, _) => format!("{d} repeated key{} and blank keys", if d == 1 { "" } else { "s" }),
        },
        parts.join("; ")
    ))
}

/// Compares two tables on a key column. Refuses (an error that lists the offending keys and their
/// rows) when either side has a blank or repeated key, or when a named column cannot be found.
///
/// Keys and cell texts compare exactly after trimming spaces at the ends; no unit conversion,
/// no case folding, no number parsing. Values in the result are the raw, untrimmed cell texts.
pub fn keyed_diff(left: &Table, right: &Table, opts: &Options) -> std::result::Result<KeyedDiff, String> {
    let pairing = pair_columns(left, right, opts)?;
    let (lk, rk) = pairing.key;
    // Both sides are checked, so one refusal names every problem.
    let (li, ri) = match (index_keys(left, lk), index_keys(right, rk)) {
        (Ok(l), Ok(r)) => (l, r),
        (Err(a), Err(b)) => return Err(format!("{a}. Also: {b}")),
        (Err(a), _) | (_, Err(a)) => return Err(a),
    };
    let mut diff = KeyedDiff { pairing: pairing.clone(), ..KeyedDiff::default() };
    fn cell(r: &Row, c: usize) -> &str {
        r.cells.get(c).map(String::as_str).unwrap_or("")
    }
    for lrow in &left.rows {
        let key = cell(lrow, lk).trim();
        if key.is_empty() {
            continue;
        }
        let Some(&rpos) = ri.get(key) else {
            diff.only_left.push(KeyRow { key: key.to_string(), row: lrow.row });
            continue;
        };
        let Some(rrow) = right.rows.get(rpos) else { continue };
        let before = diff.changed.len();
        for &(lc, rc) in &pairing.pairs {
            let (a, b) = (cell(lrow, lc), cell(rrow, rc));
            if a.trim() != b.trim() {
                diff.changed.push(CellChange {
                    key: key.to_string(),
                    column: left.headers.get(lc).map(|h| h.trim().to_string()).unwrap_or_default(),
                    right_column: right.headers.get(rc).map(|h| h.trim().to_string()).unwrap_or_default(),
                    left: a.to_string(),
                    right: b.to_string(),
                    left_row: lrow.row,
                    right_row: rrow.row,
                    left_col: lc,
                    right_col: rc,
                });
            }
        }
        if diff.changed.len() == before {
            diff.unchanged += 1;
        }
    }
    for rrow in &right.rows {
        let key = cell(rrow, rk).trim();
        if !key.is_empty() && !li.contains_key(key) {
            diff.only_right.push(KeyRow { key: key.to_string(), row: rrow.row });
        }
    }
    Ok(diff)
}

// ---------------------------------------------------------------- loading a side

/// Where one side comes from.
pub(super) struct Source {
    /// A file path, or `None` for the open workbook.
    pub(super) file: Option<String>,
    pub(super) sheet: Option<String>,
    pub(super) range: Option<RangeRef>,
}

const FILE_EXTENSIONS: [&str; 8] = ["csv", "tsv", "txt", "xlsx", "xlsm", "xltx", "xltm", "xls"];

fn looks_like_file(t: &str) -> bool {
    let ext = std::path::Path::new(t).extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase);
    ext.is_some_and(|e| FILE_EXTENSIONS.contains(&e.as_str())) && !t.contains('!')
}

pub(super) fn parse_source(v: Option<&Json>, side: &str) -> Result<Source> {
    let missing =
        || bad(ID, format!("`{side}` is missing: pass a range of the open workbook (Sheet1!A1:F200), a file path, or {{file?, sheet?, range?}}"));
    let v = v.filter(|v| !v.is_null()).ok_or_else(missing)?;
    let range_of = |t: &str| -> Result<(Option<String>, Option<RangeRef>)> {
        let (sh, body) = split_sheet(t.trim());
        let body = body.trim();
        if body.is_empty() {
            return Ok((sh, None));
        }
        let r = RangeRef::parse(body).ok_or_else(|| bad(ID, format!("`{side}`: `{t}` is not a range or a CSV/XLSX file path")))?;
        Ok((sh, Some(r)))
    };
    match v {
        Json::String(t) if t.trim().is_empty() => Err(missing()),
        Json::String(t) if t.trim().eq_ignore_ascii_case("active") => Ok(Source { file: None, sheet: None, range: None }),
        Json::String(t) if looks_like_file(t.trim()) => Ok(Source { file: Some(t.trim().trim_matches('"').to_string()), sheet: None, range: None }),
        Json::String(t) => {
            let (sheet, range) = range_of(t)?;
            Ok(Source { file: None, sheet, range })
        }
        Json::Object(o) => {
            let file = o.get("file").and_then(Json::as_str).map(|f| f.trim().trim_matches('"').to_string()).filter(|f| !f.is_empty());
            let sheet = o.get("sheet").and_then(Json::as_str).map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
            let (sh2, range) = match o.get("range").and_then(Json::as_str).filter(|r| !r.trim().is_empty()) {
                Some(r) => range_of(r)?,
                None => (None, None),
            };
            Ok(Source { file, sheet: sheet.or(sh2), range })
        }
        _ => Err(bad(ID, format!("`{side}` must be a range, a file path or {{file?, sheet?, range?}}"))),
    }
}

/// Cell text exactly as typed: text as it is, numbers without formatting, TRUE/FALSE, error codes.
fn cell_text(v: Value) -> String {
    match v {
        Value::Empty => String::new(),
        Value::Text(t) => t.to_string(),
        other => other.display(),
    }
}

pub(super) struct Loaded {
    pub(super) table: Table,
    /// The side is a range of the open workbook, so its cells can be gone to.
    pub(super) in_workbook: bool,
    pub(super) range: String,
    pub(super) header_row: u32,
    pub(super) first_col: u32,
}

pub(super) fn load_side(s: &Session, src: &Source, side: &str, header_row: Option<u32>) -> Result<Loaded> {
    let (wb, label, in_workbook): (Arc<gridcraft_model::Workbook>, String, bool) = match &src.file {
        None => {
            let d = s.doc()?;
            (d.wb.clone(), d.display_title(), true)
        }
        Some(path) => {
            let bytes = crate::io::read_file(path)?;
            // A CSV keeps every field as text: codes such as 007 and sizes such as 6" stay as written.
            let (wb, _warnings) = crate::io::open_bytes_with(path, &bytes, None, true)?;
            let name = std::path::Path::new(path).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or(path).to_string();
            (Arc::new(wb), name, false)
        }
    };
    let si = match &src.sheet {
        Some(n) => wb.sheet_index(n).ok_or_else(|| bad(ID, format!("`{side}`: {label} has no sheet named `{n}`")))?,
        None if in_workbook => wb.active_sheet(),
        None => 0,
    };
    let sh: &Sheet = wb.sheet(si).ok_or_else(|| bad(ID, format!("`{side}`: {label} has no sheets")))?;
    let used = src.range.or_else(|| sh.used_range()).ok_or_else(|| bad(ID, format!("`{side}`: sheet `{}` of {label} is empty", sh.name)))?;
    let header0 = match header_row {
        Some(0) => return Err(bad(ID, "headerRow counts from 1")),
        Some(n) => n - 1,
        None => used.start.row,
    };
    if header0 > used.end.row {
        return Err(bad(ID, format!("`{side}`: the header row {} is below the last row ({}) of {label}", header0 + 1, used.end.row + 1)));
    }
    let (c0, c1) = (used.start.col, used.end.col);
    let headers: Vec<String> = (c0..=c1).map(|c| cell_text(sh.value(CellRef::new(header0, c)))).collect();
    if headers.iter().all(|h| h.trim().is_empty()) {
        return Err(bad(ID, format!("`{side}`: row {} of {label} has no headers: set the header row", header0 + 1)));
    }
    let mut rows = Vec::new();
    for r in header0 + 1..=used.end.row {
        let cells: Vec<String> = (c0..=c1).map(|c| cell_text(sh.value(CellRef::new(r, c)))).collect();
        // A row with nothing in it is a gap, not a row with a blank key.
        if cells.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        rows.push(Row { row: r + 1, cells });
    }
    let range = RangeRef::new(CellRef::new(header0, c0), CellRef::new(used.end.row, c1)).a1();
    Ok(Loaded { table: Table { label, sheet: sh.name.clone(), headers, rows }, in_workbook, range, header_row: header0 + 1, first_col: c0 })
}

// ---------------------------------------------------------------- the commands

fn header_rows(p: &Json, saved: Option<&SavedMap>) -> Result<(Option<u32>, Option<u32>)> {
    let one = |v: &Json| -> Result<Option<u32>> {
        match v {
            Json::Null => Ok(None),
            other => other
                .as_u64()
                .filter(|n| *n >= 1 && *n <= 1_048_576)
                .map(|n| Some(n as u32))
                .ok_or_else(|| bad(ID, "headerRow must be a row number from 1")),
        }
    };
    match p.get("headerRow") {
        None | Some(Json::Null) => Ok(saved.map_or((None, None), |m| (m.header_left, m.header_right))),
        Some(Json::Object(o)) => Ok((one(o.get("left").unwrap_or(&Json::Null))?, one(o.get("right").unwrap_or(&Json::Null))?)),
        Some(v) => {
            let n = one(v)?;
            Ok((n, n))
        }
    }
}

fn names(v: &Json, what: &str) -> Result<Vec<String>> {
    match v {
        Json::Array(a) => {
            a.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| bad(ID, format!("{what} must be a list of header names")))).collect()
        }
        Json::String(t) => Ok(t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()),
        _ => Err(bad(ID, format!("{what} must be a list of header names"))),
    }
}

fn parse_map(v: &Json) -> Result<Vec<(String, Option<String>)>> {
    match v {
        Json::Object(o) => o
            .iter()
            .map(|(k, v)| match v {
                Json::Null => Ok((k.clone(), None)),
                Json::String(t) => Ok((k.clone(), Some(t.clone()))),
                _ => Err(bad(ID, "map: each value is a right-hand header or null (leave the column out)")),
            })
            .collect(),
        Json::Array(a) => a
            .iter()
            .map(|e| {
                let l = e.get("left").and_then(Json::as_str).ok_or_else(|| bad(ID, "map entries need `left`"))?;
                Ok((l.to_string(), e.get("right").and_then(Json::as_str).map(str::to_string)))
            })
            .collect(),
        _ => Err(bad(ID, "map must be {left header: right header}")),
    }
}

/// The key, map and header rows a call asks for, with the saved map of its `reportType` filling
/// in what the call leaves out.
pub(super) struct Request {
    pub(super) opts: Options,
    pub(super) header_left: Option<u32>,
    pub(super) header_right: Option<u32>,
}

pub(super) fn request(s: &Session, p: &Json) -> Result<Request> {
    let saved = match str_param(p, "reportType").map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => Some(
            read_maps(s)
                .into_iter()
                .find(|m| m.name.eq_ignore_ascii_case(t))
                .ok_or_else(|| bad(ID, format!("no saved cross-check map for report type `{t}` in this workbook")))?,
        ),
        None => None,
    };
    let (key_left, key_right) = match p.get("key") {
        None | Some(Json::Null) => saved
            .as_ref()
            .map(|m| (m.key_left.clone(), m.key_right.clone()))
            .ok_or_else(|| bad(ID, "key is missing: name the key column's header (for example \"Tag No\") or {left, right}"))?,
        Some(Json::String(t)) => (t.clone(), t.clone()),
        Some(Json::Object(o)) => {
            let g = |k: &str| o.get(k).and_then(Json::as_str).map(str::to_string);
            let l = g("left").or_else(|| g("tracker")).ok_or_else(|| bad(ID, "key needs `left`"))?;
            (l.clone(), g("right").or_else(|| g("report")).unwrap_or(l))
        }
        Some(_) => return Err(bad(ID, "key must be a header name or {left, right}")),
    };
    let map = match p.get("map") {
        None | Some(Json::Null) => saved.as_ref().map(|m| m.map.clone()).unwrap_or_default(),
        Some(v) => parse_map(v)?,
    };
    let columns = match p.get("columns") {
        None | Some(Json::Null) => None,
        Some(v) => Some(names(v, "columns")?),
    };
    let (header_left, header_right) = header_rows(p, saved.as_ref())?;
    Ok(Request { opts: Options { key_left, key_right, map, columns }, header_left, header_right })
}

pub(super) fn load_both(s: &Session, p: &Json, header: (Option<u32>, Option<u32>)) -> Result<(Loaded, Loaded)> {
    let (ls, rs) = (parse_source(p.get("left"), "left")?, parse_source(p.get("right"), "right")?);
    Ok((load_side(s, &ls, "left", header.0)?, load_side(s, &rs, "right", header.1)?))
}

pub(super) fn cell_ref_text(sheet: &str, row1: u32, col: u32) -> String {
    format!("{}!{}", quote_sheet(sheet), CellRef::new(row1.saturating_sub(1), col).a1())
}

pub(super) fn side_json(l: &Loaded) -> Json {
    json!({"label": l.table.label, "sheet": l.table.sheet, "range": l.range, "headerRow": l.header_row,
           "rows": l.table.rows.len(), "headers": l.table.headers.iter().map(|h| h.trim()).collect::<Vec<_>>(), "inWorkbook": l.in_workbook})
}

pub(super) fn pairing_json(l: &Table, r: &Table, pr: &Pairing) -> (Json, Json) {
    let h = |t: &Table, i: usize| t.headers.get(i).map(|h| h.trim().to_string()).unwrap_or_default();
    let pairs: Vec<Json> = pr.pairs.iter().map(|(a, b)| json!({"left": h(l, *a), "right": h(r, *b)})).collect();
    let unpaired = json!({"left": pr.unpaired_left.iter().map(|i| h(l, *i)).collect::<Vec<_>>(),
                          "right": pr.unpaired_right.iter().map(|i| h(r, *i)).collect::<Vec<_>>()});
    (json!(pairs), unpaired)
}

pub(super) fn limit_of(p: &Json) -> Result<usize> {
    match p.get("limit") {
        None | Some(Json::Null) => Ok(DEFAULT_LIMIT),
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| bad(ID, "limit must be a whole number of rows (0 to 50000)"))?;
            Ok(usize::try_from(n).unwrap_or(MAX_LIMIT).min(MAX_LIMIT))
        }
    }
}

fn keyed_compare(s: &mut Session, p: &Json) -> Result<Json> {
    if p.get("left").is_none_or(Json::is_null) && p.get("right").is_none_or(Json::is_null) {
        return Err(bad(
            ID,
            "Cross-check needs two tables: pass {left, right, key}, each a range of the open workbook or a CSV/XLSX path (e.g. {\"left\": \"Tracker!A3:K400\", \"right\": \"C:\\\\Reports\\\\lines.csv\", \"key\": \"Line No\"}); `show: true` opens the window",
        ));
    }
    let limit = limit_of(p)?;
    let report = match p.get("report") {
        None | Some(Json::Null) => None,
        Some(Json::String(t)) if !t.trim().is_empty() => Some((t.trim().to_string(), report_kind(t.trim(), ID)?)),
        Some(_) => return Err(bad(ID, "report must be a file path ending in .xlsx or .csv")),
    };
    // A preview needs no key: it reads the headers and pairs them for the person to adjust.
    let preview = p.get("preview").and_then(Json::as_bool) == Some(true);
    let hdr = request_headers_only(s, p)?;
    let (l, r) = load_both(s, p, hdr)?;
    if preview {
        let guess = |t: &Table| t.headers.iter().find(|h| !h.trim().is_empty()).cloned().unwrap_or_default();
        let opts = match request(s, p) {
            Ok(req) => req.opts,
            Err(_) => Options {
                key_left: guess(&l.table),
                key_right: guess(&r.table),
                map: match p.get("map") {
                    None | Some(Json::Null) => Vec::new(),
                    Some(v) => parse_map(v)?,
                },
                columns: None,
            },
        };
        let pr = pair_columns(&l.table, &r.table, &opts).ok();
        let (pairs, unpaired) = pr.as_ref().map_or((json!([]), json!({})), |pr| pairing_json(&l.table, &r.table, pr));
        return Ok(json!({"left": side_json(&l), "right": side_json(&r), "pairs": pairs, "unpaired": unpaired}));
    }
    let req = request(s, p)?;
    if let Some((path, _)) = &report {
        let active = s.active().and_then(|d| d.path.clone());
        for input in [str_file(p, "left"), str_file(p, "right"), active].into_iter().flatten() {
            if same_path(path, &input) {
                return Err(bad(ID, format!("the report would overwrite {input}: choose another report path")));
            }
        }
    }
    let diff = keyed_diff(&l.table, &r.table, &req.opts).map_err(|e| bad(ID, e))?;
    let mut out = result_json(&l, &r, &diff, limit);
    if let Some((path, kind)) = report {
        write_csv_report(&path, kind, report_csv(&l.table, &r.table, &diff), "Cross-check", 7)?;
        if let Some(o) = out.as_object_mut() {
            o.insert("report".into(), json!(path));
        }
    }
    Ok(out)
}

/// The header rows of a call that names a `reportType` (its saved rows fill in what is not given).
fn request_headers_only(s: &Session, p: &Json) -> Result<(Option<u32>, Option<u32>)> {
    let saved = match str_param(p, "reportType").map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => read_maps(s).into_iter().find(|m| m.name.eq_ignore_ascii_case(t)),
        None => None,
    };
    header_rows(p, saved.as_ref())
}

fn str_file(p: &Json, side: &str) -> Option<String> {
    parse_source(p.get(side), side).ok().and_then(|s| s.file)
}

fn result_json(l: &Loaded, r: &Loaded, d: &KeyedDiff, limit: usize) -> Json {
    let (pairs, unpaired) = pairing_json(&l.table, &r.table, &d.pairing);
    let key_name = |t: &Table, i: usize| t.headers.get(i).map(|h| h.trim().to_string()).unwrap_or_default();
    let key_row = |x: &KeyRow, side: &Loaded, col: usize| {
        let mut o = json!({"key": x.key, "row": x.row});
        if side.in_workbook {
            o["cell"] = json!(cell_ref_text(&side.table.sheet, x.row, side.first_col + col as u32));
        }
        o
    };
    let only_left: Vec<Json> = d.only_left.iter().take(limit).map(|x| key_row(x, l, d.pairing.key.0)).collect();
    let only_right: Vec<Json> = d.only_right.iter().take(limit).map(|x| key_row(x, r, d.pairing.key.1)).collect();
    let changed: Vec<Json> = d
        .changed
        .iter()
        .take(limit)
        .map(|c| {
            let mut o = json!({"key": c.key, "column": c.column, "rightColumn": c.right_column, "left": c.left, "right": c.right,
                               "leftRow": c.left_row, "rightRow": c.right_row});
            if l.in_workbook {
                o["leftCell"] = json!(cell_ref_text(&l.table.sheet, c.left_row, l.first_col + c.left_col as u32));
            }
            if r.in_workbook {
                o["rightCell"] = json!(cell_ref_text(&r.table.sheet, c.right_row, r.first_col + c.right_col as u32));
            }
            o
        })
        .collect();
    let truncated = d.only_left.len() > limit || d.only_right.len() > limit || d.changed.len() > limit;
    json!({
        "left": side_json(l),
        "right": side_json(r),
        "key": {"left": key_name(&l.table, d.pairing.key.0), "right": key_name(&r.table, d.pairing.key.1)},
        "pairs": pairs,
        "unpaired": unpaired,
        "counts": {"onlyLeft": d.only_left.len(), "onlyRight": d.only_right.len(), "changedRows": d.changed_rows(),
                   "changedCells": d.changed.len(), "unchanged": d.unchanged},
        "onlyLeft": only_left,
        "onlyRight": only_right,
        "changed": changed,
        "truncated": truncated,
    })
}

/// The result as report rows: a header row, then one row per finding.
fn report_rows(l: &Table, r: &Table, d: &KeyedDiff) -> Vec<Vec<String>> {
    let mut rows = vec![vec![
        "Result".to_string(),
        "Key".into(),
        "Column".into(),
        format!("Left: {}", l.label),
        format!("Right: {}", r.label),
        "Left row".into(),
        "Right row".into(),
    ]];
    for x in &d.only_left {
        rows.push(vec!["Only in left".into(), x.key.clone(), String::new(), String::new(), String::new(), x.row.to_string(), String::new()]);
    }
    for x in &d.only_right {
        rows.push(vec!["Only in right".into(), x.key.clone(), String::new(), String::new(), String::new(), String::new(), x.row.to_string()]);
    }
    for c in &d.changed {
        let col = if c.column == c.right_column { c.column.clone() } else { format!("{} / {}", c.column, c.right_column) };
        rows.push(vec!["Different".into(), c.key.clone(), col, c.left.clone(), c.right.clone(), c.left_row.to_string(), c.right_row.to_string()]);
    }
    rows
}

fn report_csv(l: &Table, r: &Table, d: &KeyedDiff) -> String {
    let mut out = String::from("\u{FEFF}");
    for row in report_rows(l, r, d) {
        for (i, f) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            csv_field(&mut out, f);
        }
        out.push_str("\r\n");
    }
    out
}

fn keyed_to_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    const TO: &str = "data.keyedCompareToSheet";
    let req = request(s, p)?;
    let (l, r) = load_both(s, p, (req.header_left, req.header_right))?;
    let diff = keyed_diff(&l.table, &r.table, &req.opts).map_err(|e| bad(TO, e))?;
    let rows = report_rows(&l.table, &r.table, &diff);
    let wanted = str_param(p, "sheet").map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Cross-check").to_string();
    let count = rows.len().saturating_sub(1);
    let name = edit(s, |cx| {
        // A name in use gets a number, so an earlier result is never overwritten.
        let mut name = wanted.clone();
        let mut n = 2;
        while cx.wb.sheet_index(&name).is_some() {
            name = format!("{wanted} ({n})");
            n += 1;
        }
        let bold = cx.wb.styles.derive(StyleId::DEFAULT, |st| st.font.bold = true);
        let mut sh = Sheet::new(name.clone());
        for (ri, row) in rows.iter().enumerate() {
            for (ci, text) in row.iter().enumerate() {
                if !text.is_empty() {
                    sh.set_value(CellRef::new(ri as u32, ci as u32), Value::text(text.as_str()));
                }
            }
        }
        for c in 0..7 {
            sh.set_style(CellRef::new(0, c), bold);
        }
        sh.freeze = Some((1, 0));
        cx.wb.sheets.push(Arc::new(sh));
        cx.structural = true;
        Ok(name)
    })?;
    Ok(json!({"sheet": name, "rows": count}))
}

// ---------------------------------------------------------------- saved maps

/// A column pairing kept in the workbook for one kind of report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SavedMap {
    name: String,
    key_left: String,
    key_right: String,
    header_left: Option<u32>,
    header_right: Option<u32>,
    map: Vec<(String, Option<String>)>,
}

/// Rows of the maps sheet: report type, item (`key`, `header` or `pair`), left, right.
fn read_maps(s: &Session) -> Vec<SavedMap> {
    let Some(d) = s.active() else { return Vec::new() };
    let Some(sh) = d.wb.sheet_index(MAPS_SHEET).and_then(|i| d.wb.sheet(i)) else { return Vec::new() };
    let Some(used) = sh.used_range() else { return Vec::new() };
    let text = |r: u32, c: u32| cell_text(sh.value(CellRef::new(r, c)));
    let mut maps: Vec<SavedMap> = Vec::new();
    for r in 1..=used.end.row {
        let (name, item, a, b) = (text(r, 0), text(r, 1), text(r, 2), text(r, 3));
        if name.is_empty() {
            continue;
        }
        let at = match maps.iter().position(|m| m.name == name) {
            Some(i) => i,
            None => {
                maps.push(SavedMap { name, ..SavedMap::default() });
                maps.len() - 1
            }
        };
        let Some(m) = maps.get_mut(at) else { continue };
        match item.as_str() {
            "key" => (m.key_left, m.key_right) = (a, b),
            "header" => (m.header_left, m.header_right) = (a.parse().ok(), b.parse().ok()),
            "pair" => m.map.push((a, if b.is_empty() { None } else { Some(b) })),
            _ => {}
        }
    }
    maps
}

fn map_json(m: &SavedMap) -> Json {
    json!({
        "type": m.name,
        "key": {"left": m.key_left, "right": m.key_right},
        "headerRow": {"left": m.header_left, "right": m.header_right},
        "map": m.map.iter().map(|(l, r)| json!({"left": l, "right": r})).collect::<Vec<_>>(),
    })
}

fn list_maps(s: &mut Session, p: &Json) -> Result<Json> {
    let mut maps = read_maps(s);
    if let Some(t) = str_param(p, "type").map(str::trim).filter(|t| !t.is_empty()) {
        maps.retain(|m| m.name.eq_ignore_ascii_case(t));
    }
    Ok(json!({"maps": maps.iter().map(map_json).collect::<Vec<_>>()}))
}

fn save_map(s: &mut Session, p: &Json) -> Result<Json> {
    let name = str_param(p, "type")
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| bad(MAP_ID, "type is missing: name this kind of report (for example \"PDS line list\")"))?
        .to_string();
    let delete = p.get("delete").and_then(Json::as_bool) == Some(true);
    let mut maps = read_maps(s);
    maps.retain(|m| !m.name.eq_ignore_ascii_case(&name));
    if !delete {
        let old = read_maps(s).into_iter().find(|m| m.name.eq_ignore_ascii_case(&name)).unwrap_or_default();
        let (key_left, key_right) = match p.get("key") {
            Some(Json::Object(o)) => {
                let g = |k: &str| o.get(k).and_then(Json::as_str).unwrap_or("").trim().to_string();
                (g("left"), g("right"))
            }
            Some(Json::String(t)) => (t.trim().to_string(), t.trim().to_string()),
            _ => (old.key_left.clone(), old.key_right.clone()),
        };
        if key_left.is_empty() || key_right.is_empty() {
            return Err(bad(MAP_ID, "key is missing: save the key column of each side as {left, right}"));
        }
        let (header_left, header_right) = match p.get("headerRow") {
            None | Some(Json::Null) => (old.header_left, old.header_right),
            Some(_) => header_rows(p, None).map_err(|_| bad(MAP_ID, "headerRow must be a row number from 1, or {left, right}"))?,
        };
        let map = match p.get("map") {
            None | Some(Json::Null) => old.map,
            Some(v) => parse_map(v)?,
        };
        maps.push(SavedMap { name: name.clone(), key_left, key_right, header_left, header_right, map });
    }
    let rows: Vec<[String; 4]> = std::iter::once(["Report type", "Item", "Tracker column", "Report column"].map(String::from))
        .chain(maps.iter().flat_map(|m| {
            let mut v = vec![[m.name.clone(), "key".into(), m.key_left.clone(), m.key_right.clone()]];
            v.push([
                m.name.clone(),
                "header".into(),
                m.header_left.map(|n| n.to_string()).unwrap_or_default(),
                m.header_right.map(|n| n.to_string()).unwrap_or_default(),
            ]);
            v.extend(m.map.iter().map(|(l, r)| [m.name.clone(), "pair".into(), l.clone(), r.clone().unwrap_or_default()]));
            v
        }))
        .collect();
    edit(s, |cx| {
        let at = match cx.wb.sheet_index(MAPS_SHEET) {
            Some(i) => i,
            None => {
                let mut sh = Sheet::new(MAPS_SHEET);
                sh.visibility = Visibility::VeryHidden;
                cx.wb.sheets.push(Arc::new(sh));
                cx.structural = true;
                cx.wb.sheets.len() - 1
            }
        };
        let sh = cx.sheet_mut(at)?;
        if let Some(old) = sh.used_range() {
            for r in old.start.row..=old.end.row {
                for c in 0..4 {
                    sh.set_value(CellRef::new(r, c), Value::Empty);
                }
            }
        }
        for (r, row) in rows.iter().enumerate() {
            for (c, t) in row.iter().enumerate() {
                if !t.is_empty() {
                    sh.set_value(CellRef::new(r as u32, c as u32), Value::text(t.as_str()));
                }
            }
        }
        Ok(())
    })?;
    Ok(json!({"type": name, "saved": !delete}))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn table(label: &str, headers: &[&str], rows: &[&[&str]]) -> Table {
        Table {
            label: label.into(),
            sheet: "S".into(),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            rows: rows.iter().enumerate().map(|(i, r)| Row { row: i as u32 + 2, cells: r.iter().map(|c| c.to_string()).collect() }).collect(),
        }
    }

    fn opts(key: &str) -> Options {
        Options { key_left: key.into(), key_right: key.into(), ..Options::default() }
    }

    #[test]
    fn lists_missing_extra_and_differing_cells_and_nothing_else() {
        let tracker =
            table("Tracker", &["Tag", "Size", "Spec"], &[&["A", "6\"", "X1"], &["B", "4\"", "X1"], &["C", "2\"", "X1"], &["D", "3\"", "X2"]]);
        let report = table(
            "Report",
            &["tag", "Size", "SPEC", "Extra"],
            &[&["A", "150", "X1", ""], &["B", "4\"", "X1", ""], &["D", "3\"", "X9", ""], &["E", "1\"", "X1", ""]],
        );
        let d = keyed_diff(&tracker, &report, &opts("Tag")).unwrap();
        assert_eq!(d.only_left.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), ["C"]);
        assert_eq!(d.only_right.iter().map(|k| k.key.as_str()).collect::<Vec<_>>(), ["E"]);
        let cells: Vec<_> = d.changed.iter().map(|c| (c.key.as_str(), c.column.as_str(), c.left.as_str(), c.right.as_str())).collect();
        // 6" against 150 is a difference, shown as it is on both sides; nothing is converted.
        assert_eq!(cells, [("A", "Size", "6\"", "150"), ("D", "Spec", "X2", "X9")]);
        assert_eq!(d.unchanged, 1);
        assert_eq!(d.changed_rows(), 2);
        assert!(d.pairing.unpaired_right.iter().any(|i| report.headers[*i] == "Extra"));
    }

    #[test]
    fn trims_before_comparing_but_reports_the_raw_text() {
        let a = table("A", &["Tag", "Note"], &[&[" P1 ", "ok "]]);
        let b = table("B", &["Tag", "Note"], &[&["P1", " ok"]]);
        assert!(keyed_diff(&a, &b, &opts("Tag")).unwrap().changed.is_empty());
        let c = table("C", &["Tag", "Note"], &[&["p1", "OK"]]);
        let d = keyed_diff(&a, &c, &opts("Tag")).unwrap();
        // Keys and text compare exactly: case is a difference.
        assert_eq!((d.only_left.len(), d.only_right.len()), (1, 1));
        let e = table("E", &["Tag", "Note"], &[&["P1", "OK"]]);
        let d = keyed_diff(&a, &e, &opts("Tag")).unwrap();
        assert_eq!((d.changed[0].left.as_str(), d.changed[0].right.as_str()), ("ok ", "OK"));
    }

    #[test]
    fn repeated_and_blank_keys_refuse_and_name_them_with_their_rows() {
        let bad = table("Tracker", &["Tag", "V"], &[&["A", "1"], &["B", "2"], &["A", "3"], &[" ", "4"]]);
        let ok = table("Report", &["Tag", "V"], &[&["A", "1"]]);
        let e = keyed_diff(&bad, &ok, &opts("Tag")).unwrap_err();
        assert!(e.contains("`A` on rows 2, 4"), "{e}");
        assert!(e.contains("blank key on rows 5"), "{e}");
        assert!(e.contains("Tracker"), "{e}");
        // The other side refuses the same way, and a message with both sides names both.
        let e = keyed_diff(&ok, &bad, &opts("Tag")).unwrap_err();
        assert!(e.contains("Tracker") && e.contains("`A`"), "{e}");
        let e = keyed_diff(&bad, &bad, &opts("Tag")).unwrap_err();
        assert!(e.contains("Also:"), "{e}");
    }

    #[test]
    fn explicit_map_overrides_names_and_none_leaves_a_column_out() {
        let a = table("A", &["Tag", "Dia", "Spec"], &[&["1", "6", "X"]]);
        let b = table("B", &["Tag", "Size", "Spec"], &[&["1", "8", "Y"]]);
        let mut o = opts("Tag");
        o.map = vec![("Dia".into(), Some("Size".into())), ("Spec".into(), None)];
        let d = keyed_diff(&a, &b, &o).unwrap();
        assert_eq!(d.changed.len(), 1);
        assert_eq!((d.changed[0].column.as_str(), d.changed[0].right_column.as_str()), ("Dia", "Size"));
        // Without the map nothing pairs Dia and Size, and Spec differs.
        let d = keyed_diff(&a, &b, &opts("Tag")).unwrap();
        assert_eq!(d.changed.iter().map(|c| c.column.as_str()).collect::<Vec<_>>(), ["Spec"]);
        // An unknown header is an error naming the real ones.
        let mut o = opts("Tag");
        o.map = vec![("Nope".into(), None)];
        assert!(keyed_diff(&a, &b, &o).unwrap_err().contains("Dia"));
    }

    #[test]
    fn two_hundred_thousand_rows_compare_in_one_pass() {
        let rows_a: Vec<Row> = (0..200_000).map(|i| Row { row: i + 2, cells: vec![format!("K{i}"), (i % 7).to_string()] }).collect();
        let rows_b: Vec<Row> = (1..200_001).map(|i| Row { row: i + 2, cells: vec![format!("K{i}"), (i % 7).to_string()] }).collect();
        let a = Table { label: "A".into(), sheet: "S".into(), headers: vec!["Key".into(), "V".into()], rows: rows_a };
        let b = Table { rows: rows_b, ..a.clone() };
        let d = keyed_diff(&a, &b, &opts("Key")).unwrap();
        assert_eq!((d.only_left.len(), d.only_right.len(), d.changed.len()), (1, 1, 0));
        assert_eq!(d.unchanged, 199_999);
    }

    // ------------------------------------------------------------ the commands

    fn dir(test: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dex-keyed-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn tracker() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        let rows = [["Tag", "Size", "Spec"], ["P-1", "6\"", "A1"], ["P-2", "4\"", "A1"], ["P-3", "2\"", "A1"]];
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let cell = format!("{}{}", (b'A' + c as u8) as char, r + 3);
                s.execute("cell.set", json!({"cell": cell, "input": format!("'{v}")})).unwrap();
            }
        }
        s
    }

    fn report(test: &str, name: &str, text: &str) -> String {
        let p = dir(test).join(name);
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_string()
    }

    #[test]
    fn compares_a_tracker_range_with_a_csv_and_points_at_the_tracker_cells() {
        let mut s = tracker();
        // Header on row 3 of the tracker; the report has two lines of title above its header.
        let csv = report("cmd", "pds.csv", "PDS report\r\nrun 4 Dec\r\nTAG,Size,Spec\r\nP-1,150,A1\r\nP-2,4\",A1\r\nP-9,1\",A1\r\n");
        let r = s
            .execute("data.keyedCompare", json!({"left": "Sheet1!A3:C6", "right": csv, "key": "Tag", "headerRow": {"left": 3, "right": 3}}))
            .unwrap();
        assert_eq!(r["onlyLeft"][0]["key"], "P-3");
        assert_eq!(r["onlyLeft"][0]["cell"], "Sheet1!A6");
        assert_eq!(r["onlyRight"][0]["key"], "P-9");
        assert!(r["onlyRight"][0].get("cell").is_none(), "a file has no cells to go to");
        assert_eq!(r["changed"].as_array().unwrap().len(), 1);
        let c = &r["changed"][0];
        assert_eq!((c["left"].as_str(), c["right"].as_str()), (Some("6\""), Some("150")));
        assert_eq!(c["leftCell"], "Sheet1!B4");
        assert_eq!(r["counts"]["unchanged"], 1);
    }

    #[test]
    fn a_saved_map_pairs_next_weeks_report_without_re_pairing() {
        let mut s = tracker();
        let week1 = report("map", "w1.csv", "Item,Dia,Grade\r\nP-1,6\",A1\r\nP-2,4\",A2\r\nP-3,2\",A1\r\n");
        let call = json!({"left": "Sheet1!A3:C6", "right": week1, "key": {"left": "Tag", "right": "Item"},
                          "map": {"Size": "Dia", "Spec": "Grade"}, "headerRow": {"left": 3, "right": 1}});
        assert_eq!(s.execute("data.keyedCompare", call.clone()).unwrap()["counts"]["changedCells"], 1);
        s.execute(
            "data.crossCheckMap",
            json!({"type": "PDS lines", "key": {"left": "Tag", "right": "Item"}, "map": {"Size": "Dia", "Spec": "Grade"}, "headerRow": {"left": 3, "right": 1}}),
        )
        .unwrap();
        let week2 = report("map", "w2.csv", "Item,Dia,Grade\r\nP-1,6\",A1\r\nP-2,4\",A1\r\nP-3,3\",A1\r\n");
        let r = s.execute("data.keyedCompare", json!({"left": "Sheet1!A3:C6", "right": week2, "reportType": "PDS lines"})).unwrap();
        assert_eq!(r["pairs"], json!([{"left": "Size", "right": "Dia"}, {"left": "Spec", "right": "Grade"}]));
        assert_eq!(r["changed"].as_array().unwrap().len(), 1);
        assert_eq!(r["changed"][0]["key"], "P-3");
        // The map is data in the workbook: a very hidden sheet that saves with it.
        let m = s.execute("data.crossCheckMaps", json!({})).unwrap();
        assert_eq!(m["maps"][0]["type"], "PDS lines");
        let sh = s.doc().unwrap().wb.sheet_index(MAPS_SHEET).unwrap();
        assert_eq!(s.doc().unwrap().wb.sheet(sh).unwrap().visibility, Visibility::VeryHidden);
        s.execute("data.crossCheckMap", json!({"type": "PDS lines", "delete": true})).unwrap();
        assert!(s.execute("data.crossCheckMaps", json!({})).unwrap()["maps"].as_array().unwrap().is_empty());
        assert!(s.execute("data.keyedCompare", json!({"left": "Sheet1!A3:C6", "right": week2, "reportType": "PDS lines"})).is_err());
    }

    #[test]
    fn a_repeated_key_refuses_the_command_and_lists_it() {
        let mut s = tracker();
        s.execute("cell.set", json!({"cell": "A7", "input": "P-1"})).unwrap();
        let csv = report("dup", "r.csv", "Tag,Size\r\nP-1,6\"\r\n");
        let e = s.execute("data.keyedCompare", json!({"left": "Sheet1!A3:C7", "right": csv, "key": "Tag"})).unwrap_err().to_string();
        assert!(e.contains("`P-1` on rows 4, 7"), "{e}");
    }

    #[test]
    fn a_report_file_and_a_sheet_export_carry_the_raw_values() {
        let mut s = tracker();
        let csv = report("exp", "r.csv", "Tag,Size,Spec\r\nP-1,150,A1\r\nP-2,4\",A1\r\n");
        let out = dir("exp").join("result.csv");
        let out = out.to_str().unwrap();
        let call = json!({"left": "Sheet1!A3:C6", "right": csv, "key": "Tag", "headerRow": {"left": 3}});
        s.execute("data.keyedCompare", {
            let mut c = call.clone();
            c["report"] = json!(out);
            c
        })
        .unwrap();
        let text = std::fs::read_to_string(out).unwrap();
        assert!(text.contains("Different,P-1,Size,6\"\"") || text.contains("Different,P-1,Size,\"6\"\"\""), "{text}");
        assert!(text.contains(",150,"), "{text}");
        assert!(text.contains("Only in left,P-3"), "{text}");
        let r = s.execute("data.keyedCompareToSheet", call).unwrap();
        let name = r["sheet"].as_str().unwrap().to_string();
        let at = s.doc().unwrap().wb.sheet_index(&name).unwrap();
        // Row 2 is Only in left (P-3), row 3 the Size difference: the right value is the raw 150.
        assert_eq!(s.doc().unwrap().wb.sheet(at).unwrap().value(CellRef::new(2, 4)), Value::text("150"));
        // Exporting again does not overwrite the first result.
        let again = s
            .execute(
                "data.keyedCompareToSheet",
                json!({"left": "Sheet1!A3:C6", "right": report("exp", "r2.csv", "Tag,Size\r\nP-1,6\"\r\n"), "key": "Tag", "headerRow": {"left": 3}}),
            )
            .unwrap();
        assert_ne!(again["sheet"], r["sheet"]);
    }

    #[test]
    fn preview_pairs_columns_without_a_key() {
        let mut s = tracker();
        let csv = report("pre", "r.csv", "tag,SIZE,Other\r\nP-1,6\",x\r\n");
        let r = s.execute("data.keyedCompare", json!({"left": "Sheet1!A3:C6", "right": csv, "preview": true, "headerRow": {"left": 3}})).unwrap();
        // The first header is guessed as the key; Size pairs by name; Spec has no partner.
        assert_eq!(r["pairs"], json!([{"left": "Size", "right": "SIZE"}]));
        assert_eq!(r["unpaired"]["left"], json!(["Spec"]));
        assert_eq!(r["unpaired"]["right"], json!(["Other"]));
    }
}
