//! Quality Check rules whose allowed values live in a table of the workbook (or of another open
//! workbook) instead of in the rule: `allowedCombination` and `lookupEquals`.
//!
//! The engine holds no engineering value. A person writes the rules table as ordinary cells; a
//! rule names the tracker columns, the table and its columns. Texts are compared exactly after
//! trimming: no unit conversion, no case folding, no normalisation. A blank tracker cell is
//! reported as "not checked", never as a pass. Each table is read once per run and indexed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gridcraft_core::date::{datetime_from_serial, serial_from_unix_ms, unix_now_ms};
use gridcraft_core::{CellRef, DateSystem, RangeRef, letters_to_col, quote_sheet, split_sheet};
use gridcraft_model::Workbook;
use serde_json::{Value as Json, json};

use super::{Check, Column, Scan, bad, find_column, str_param, string_list};
use crate::Session;

/// The most cells one rule table may hold; a larger table is not read (a partial table would
/// report allowed rows as findings).
const TABLE_MAX_CELLS: u64 = 5_000_000;

/// A table rule as given, before the tracker columns and the table are found.
pub(super) struct TableRule {
    pub check: Check,
    /// Allowed combination: the tracker columns. Lookup: the key column, then the checked column.
    pub columns: Vec<String>,
    /// The table's headers matching `columns`, in the same order.
    pub table_columns: Vec<String>,
    /// `Rules!A1:C400` (first row = headers) or the name of a table.
    pub table: String,
    /// An open workbook (its title or path) or a file; the active workbook when absent.
    pub workbook: Option<String>,
}

/// `Ok(None)` when `name` is not one of the two table kinds.
pub(super) fn parse(name: &str, r: &Json) -> super::Result<Option<TableRule>> {
    let check = match name.trim().to_ascii_lowercase().as_str() {
        "allowedcombination" => Check::AllowedCombination,
        "lookupequals" => Check::LookupEquals,
        _ => return Ok(None),
    };
    let text = |key: &str| str_param(r, key).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let table = text("table")
        .ok_or_else(|| bad(super::ID, format!("{} needs `table`: a range with its sheet, such as Rules!A1:C400, or a table name", check.name())))?;
    let workbook = text("tableWorkbook");
    let (columns, table_columns) = if check == Check::AllowedCombination {
        let columns = string_list(r, "columns", "columns")?;
        if columns.is_empty() {
            return Err(bad(super::ID, "allowedCombination needs `columns`: the tracker columns to check together"));
        }
        let table_columns = string_list(r, "tableColumns", "tableColumns")?;
        if table_columns.is_empty() {
            let same = columns.clone();
            (columns, same)
        } else if table_columns.len() == columns.len() {
            (columns, table_columns)
        } else {
            return Err(bad(super::ID, "tableColumns must list one table column for each of `columns`"));
        }
    } else {
        let need = |key: &str| text(key).ok_or_else(|| bad(super::ID, format!("lookupEquals needs `{key}`")));
        (vec![need("key")?, need("column")?], vec![need("tableKey")?, need("tableColumn")?])
    };
    Ok(Some(TableRule { check, columns, table_columns, table, workbook }))
}

/// One table as read: its cells as trimmed texts, column by column.
pub(super) struct Loaded {
    /// `Rules!A1:C400`, with `[Book]` in front for another workbook.
    range: String,
    data_range: String,
    rows: usize,
    read_at: String,
    headers: Vec<String>,
    first_col: u32,
    cols: Vec<Vec<String>>,
}

/// Tables already read in this run, by workbook and table text.
pub(super) type Cache = HashMap<(String, String), Result<Loaded, String>>;

pub(super) fn read_once<'a>(cache: &'a mut Cache, s: &Session, rule: &TableRule) -> &'a Result<Loaded, String> {
    let key = (rule.workbook.as_deref().unwrap_or("").to_lowercase(), rule.table.to_lowercase());
    cache.entry(key).or_insert_with(|| load(s, rule.workbook.as_deref(), &rule.table))
}

fn now_text() -> String {
    unix_now_ms()
        .and_then(|ms| datetime_from_serial(DateSystem::D1900, serial_from_unix_ms(ms)))
        .map(|d| format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", d.year, d.month, d.day, d.hour, d.minute, d.second))
        .unwrap_or_else(|| "unknown".to_string())
}

fn open_workbook(s: &Session, name: &str) -> Result<Arc<Workbook>, String> {
    let same = |a: &str| a.trim().eq_ignore_ascii_case(name);
    let hits: Vec<_> = s.documents().iter().filter(|d| same(&d.display_title()) || same(&d.title) || d.path.as_deref().is_some_and(same)).collect();
    match hits.as_slice() {
        [one] => Ok(one.wb.clone()),
        [] => {
            let opened: Vec<String> = s.documents().iter().map(|d| d.display_title()).collect();
            let from_file = crate::io::read_file(name)
                .map_err(|e| e.to_string())
                .and_then(|bytes| crate::io::open_bytes(name, &bytes).map_err(|e| e.to_string()));
            match from_file {
                Ok((wb, _)) => Ok(Arc::new(wb)),
                Err(e) => {
                    Err(format!("workbook \"{name}\" is not open and could not be read as a file ({e}); open workbooks: {}", opened.join(", ")))
                }
            }
        }
        _ => Err(format!("{} open workbooks are called \"{name}\"; give the full path", hits.len())),
    }
}

fn load(s: &Session, workbook: Option<&str>, table: &str) -> Result<Loaded, String> {
    let wb = match workbook {
        None => s.doc().map_err(|e| e.to_string())?.wb.clone(),
        Some(name) => open_workbook(s, name)?,
    };
    let (si, asked) = resolve(&wb, table)?;
    let sh = wb.sheet(si).ok_or("the sheet is missing")?;
    let used = sh.cells.used_range().ok_or_else(|| format!("{} is empty", table.trim()))?;
    let end = CellRef::new(asked.end.row.min(used.end.row), asked.end.col.min(used.end.col));
    if end.row <= asked.start.row || end.col < asked.start.col {
        return Err(format!("{} holds no rows below its header row", table.trim()));
    }
    let area = RangeRef::new(asked.start, end);
    if u64::from(area.width()).saturating_mul(u64::from(area.height())) > TABLE_MAX_CELLS {
        return Err(format!("{} is larger than {TABLE_MAX_CELLS} cells; nothing was read", area.a1()));
    }
    let prefix = workbook.map(|w| format!("[{w}]")).unwrap_or_default();
    let place = |r: RangeRef| format!("{prefix}{}!{}", quote_sheet(&sh.name), r.a1());
    let rows = (area.height() - 1) as usize;
    let first_data = area.start.row + 1;
    let headers = (area.start.col..=area.end.col).map(|c| sh.value(CellRef::new(area.start.row, c)).scalar().display().trim().to_string()).collect();
    let mut cols = vec![vec![String::new(); rows]; area.width() as usize];
    let data = RangeRef::new(CellRef::new(first_data, area.start.col), end);
    for (at, cell) in sh.cells.iter_range(data) {
        let text = cell.value.scalar().display();
        if let Some(slot) = cols.get_mut((at.col - area.start.col) as usize).and_then(|c| c.get_mut((at.row - first_data) as usize)) {
            *slot = text.trim().to_string();
        }
    }
    Ok(Loaded { range: place(area), data_range: place(data), rows, read_at: now_text(), headers, first_col: area.start.col, cols })
}

/// The sheet and the range (first row = headers) a rule's `table` text names.
fn resolve(wb: &Workbook, table: &str) -> Result<(usize, RangeRef), String> {
    let (sheet, body) = split_sheet(table.trim());
    if let Some(r) = RangeRef::parse(body) {
        let name = sheet.ok_or("name the sheet with the range, for example Rules!A1:C400")?;
        let si = wb.sheet_index(&name).ok_or_else(|| format!("no sheet \"{name}\" in that workbook"))?;
        return Ok((si, r));
    }
    if sheet.is_none()
        && let Some((si, ti)) = wb.table(body)
        && let Some(t) = wb.sheet(si).and_then(|sh| sh.tables.get(ti))
    {
        if !t.header_row {
            return Err(format!("table \"{}\" has no header row", t.name));
        }
        let mut r = t.range;
        if t.totals_row && r.end.row > r.start.row {
            r.end.row -= 1;
        }
        return Ok((si, r));
    }
    Err(format!("`{}` is neither a range with its sheet (Rules!A1:C400) nor the name of a table in that workbook", table.trim()))
}

impl Loaded {
    /// A table column by header text (case-insensitive), then by column letter.
    fn find(&self, name: &str) -> Result<usize, String> {
        let t = name.trim();
        if let Some(i) = self.headers.iter().position(|h| !h.is_empty() && h.eq_ignore_ascii_case(t)) {
            return Ok(i);
        }
        letters_to_col(&t.to_ascii_uppercase())
            .and_then(|c| c.checked_sub(self.first_col))
            .filter(|i| (*i as usize) < self.cols.len())
            .map(|i| i as usize)
            .ok_or_else(|| format!("the table {} has no column \"{t}\"", self.range))
    }
    fn at(&self, col: usize, row: usize) -> &str {
        self.cols.get(col).and_then(|c| c.get(row)).map_or("", String::as_str)
    }
}

/// Findings not made because a cell was blank, kept up to `limit`.
pub(super) struct NotChecked {
    pub items: Vec<Json>,
    pub total: usize,
    pub limit: usize,
}

fn quoted(t: &str) -> String {
    format!("\"{t}\"")
}

/// Runs one table rule over the tracker rows and describes how it went.
pub(super) fn run(sc: &mut Scan, columns: &[Column], rule: &TableRule, loaded: &Result<Loaded, String>, nc: &mut NotChecked) -> super::Result<Json> {
    let mut at = Vec::with_capacity(rule.columns.len());
    for name in &rule.columns {
        match find_column(columns, name) {
            Some(i) => at.push(i),
            None => return Err(bad(super::ID, format!("no column `{name}` in the checked range (give its letter or its header text)"))),
        }
    }
    let mut info = json!({"check": rule.check.name(), "table": rule.table, "workbook": rule.workbook});
    let not_run = |info: &mut Json, reason: String| {
        info["status"] = json!("not run");
        info["reason"] = json!(format!("rule not run: {reason}"));
    };
    let table = match loaded {
        Ok(t) => t,
        Err(reason) => {
            not_run(&mut info, reason.clone());
            return Ok(info);
        }
    };
    info["range"] = json!(table.range);
    info["dataRange"] = json!(table.data_range);
    info["rows"] = json!(table.rows);
    info["readAt"] = json!(table.read_at);
    let tcols: Result<Vec<usize>, String> = rule.table_columns.iter().map(|n| table.find(n)).collect();
    let tcols = match tcols {
        Ok(c) => c,
        Err(reason) => {
            not_run(&mut info, reason);
            return Ok(info);
        }
    };
    let Some(first) = at.first().and_then(|i| columns.get(*i)) else { return Ok(info) };
    let tracker: Vec<&Column> = at.iter().filter_map(|i| columns.get(*i)).collect();
    let (found_before, nc_before) = (sc.sink.total, nc.total);
    let rows = sc.rows;

    // The row's texts, or the names of its blank cells.
    let read = |row: u32| -> Result<Vec<String>, Vec<(String, CellRef)>> {
        let mut texts = Vec::with_capacity(tracker.len());
        let mut blank = Vec::new();
        for c in &tracker {
            match c.at(row).filter(|i| !i.blank()) {
                Some(item) => texts.push(item.shown()),
                None => blank.push((c.name(), CellRef::new(row, c.col))),
            }
        }
        if blank.is_empty() { Ok(texts) } else { Err(blank) }
    };
    let skip = |nc: &mut NotChecked, sc: &Scan, blank: Vec<(String, CellRef)>| {
        nc.total = nc.total.saturating_add(1);
        if nc.items.len() < nc.limit {
            let names: Vec<&str> = blank.iter().map(|(n, _)| n.as_str()).collect();
            let place = blank.first().map(|(_, c)| format!("{}!{}", sc.sheet, c.a1()));
            nc.items.push(json!({"check": rule.check.name(), "cell": place, "message": format!("not checked — blank: {}", names.join(", "))}));
        }
    };

    if rule.check == Check::AllowedCombination {
        let allowed: HashSet<Vec<&str>> = (0..table.rows).map(|r| tcols.iter().map(|&c| table.at(c, r)).collect()).collect();
        for &row in rows {
            let texts = match read(row) {
                Ok(t) => t,
                Err(blank) => {
                    skip(nc, sc, blank);
                    continue;
                }
            };
            if allowed.contains(&texts.iter().map(String::as_str).collect::<Vec<_>>()) {
                continue;
            }
            let shown: Vec<String> = tracker.iter().zip(&texts).map(|(c, t)| format!("{}={t}", c.name())).collect();
            sc.issue(
                Check::AllowedCombination,
                CellRef::new(row, first.col),
                format!("no row in {} with {}", table.data_range, shown.join(", ")),
                "Correct the row, or add the combination to the rules table if it is allowed",
            );
        }
    } else {
        let mut map: HashMap<&str, Vec<&str>> = HashMap::new();
        for r in 0..table.rows {
            let (k, v) = (table.at(tcols[0], r), table.at(tcols[1], r));
            if k.is_empty() {
                continue;
            }
            let values = map.entry(k).or_default();
            if !values.contains(&v) {
                values.push(v);
            }
        }
        let (key_name, col_name) = (tracker[0].name(), tracker[1].name());
        for &row in rows {
            let texts = match read(row) {
                Ok(t) => t,
                Err(blank) => {
                    skip(nc, sc, blank);
                    continue;
                }
            };
            let (key, value) = (texts[0].as_str(), texts[1].as_str());
            let place = CellRef::new(row, tracker[1].col);
            match map.get(key) {
                None => sc.issue(
                    Check::LookupEquals,
                    place,
                    format!(
                        "no row in {} with {}={key}, so {col_name} {} cannot be compared",
                        table.data_range,
                        rule.table_columns[0],
                        quoted(value)
                    ),
                    "Check the key, or add it to the rules table",
                ),
                Some(values) if values.contains(&value) => {}
                Some(values) => {
                    let wanted: Vec<String> = values.iter().map(|v| quoted(v)).collect();
                    sc.issue(
                        Check::LookupEquals,
                        place,
                        format!("{col_name} is {} but {} gives {} for {key_name}={key}", quoted(value), table.data_range, wanted.join(" or ")),
                        format!("Use {}, or correct the rules table", wanted.join(" or ")),
                    );
                }
            }
        }
    }
    info["status"] = json!("ran");
    info["reason"] = Json::Null;
    info["findings"] = json!(sc.sink.total - found_before);
    info["notChecked"] = json!(nc.total - nc_before);
    Ok(info)
}
