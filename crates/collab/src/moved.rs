//! What moved in a period (Review ▸ What Moved): the status changes of a shared workbook's guarded
//! Status-list columns, counted from the server's audit file, and the rows that became overdue.
//!
//! Plain reading of evidence: a transition is an audit line (not refused, not a format-only
//! change) for a cell below the header of a guarded Status column whose text changed; the list
//! order only decides the label "reopened" (moved back to an earlier value of the list).
//! [`compute`] is pure; the server calls it per request (`Server::status_transitions`).

use std::collections::HashMap;

use chrono::{Local, TimeZone};
use gridcraft_engine::cmd::dex::tracker::ColumnType;
use gridcraft_engine::core::date::{datetime_from_serial, serial_from_ymd};
use gridcraft_engine::core::{CellRef, DateSystem, Value, col_to_letters};
use gridcraft_engine::model::Workbook;
use serde::{Deserialize, Serialize};

use crate::proto::Change;
use crate::tracker::{TrackerColumn, key_column, tracker_columns};

/// The rule the panel states for "newly overdue".
pub const OVERDUE_RULE: &str = "A row is newly overdue when its date fell on or after the first day of the period and before its last day, and its status is not the last value of the allowed list.";

/// One status change of one cell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// A1 address of the cell that changed.
    pub cell: String,
    /// The row's Key column text now ("" when the sheet has no Key column).
    pub key: String,
    pub user: String,
    pub display: String,
    pub time: i64,
    /// The server's number of the edit.
    pub seq: u64,
    pub from: String,
    pub to: String,
    /// Made before the column was guarded (the history is kept; the column was not yet checked).
    pub before_guard: bool,
}

/// All the changes from one value to another in a column.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub from: String,
    pub to: String,
    /// `to` comes before `from` in the allowed list: the row went backwards.
    pub reopened: bool,
    pub rows: Vec<Row>,
}

/// A row whose date passed in the period while its status was not the last value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OverdueRow {
    /// A1 address of the date cell.
    pub cell: String,
    pub key: String,
    /// The date, `2026-12-01`.
    pub due: String,
    pub status: String,
    /// Who last changed the date, when the history has it.
    pub user: String,
    pub display: String,
    pub time: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Overdue {
    pub date_header: String,
    pub date_column: String,
    /// The status that counts as done: the last value of the allowed list.
    pub done: String,
    pub rows: Vec<OverdueRow>,
}

/// One guarded Status column's movement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MovedColumn {
    pub sheet: String,
    pub column: String,
    pub header: String,
    pub values: Vec<String>,
    pub groups: Vec<Group>,
    pub overdue: Option<Overdue>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    /// The period, ms since 1970: `from` inclusive, `to` exclusive.
    pub from: i64,
    pub to: i64,
    /// When this was worked out (answers are kept for ten minutes).
    pub computed: i64,
    pub rule: String,
    pub columns: Vec<MovedColumn>,
}

impl Moved {
    /// Every row as the table Export writes: header first.
    pub fn table(&self) -> Vec<Vec<String>> {
        let mut out = vec![["Sheet", "Column", "What", "Key", "Cell", "From", "To", "Changed by", "When", "Note"].map(String::from).to_vec()];
        for c in &self.columns {
            let col = if c.header.is_empty() { c.column.clone() } else { c.header.clone() };
            for g in &c.groups {
                for r in &g.rows {
                    let mut note = Vec::new();
                    if g.reopened {
                        note.push("reopened");
                    }
                    if r.before_guard {
                        note.push("before guard");
                    }
                    out.push(vec![
                        c.sheet.clone(),
                        col.clone(),
                        "Status change".into(),
                        r.key.clone(),
                        r.cell.clone(),
                        g.from.clone(),
                        g.to.clone(),
                        r.display.clone(),
                        stamp(r.time),
                        note.join(", "),
                    ]);
                }
            }
            if let Some(o) = &c.overdue {
                for r in &o.rows {
                    out.push(vec![
                        c.sheet.clone(),
                        col.clone(),
                        "Newly overdue".into(),
                        r.key.clone(),
                        r.cell.clone(),
                        r.due.clone(),
                        r.status.clone(),
                        r.display.clone(),
                        if r.time > 0 { stamp(r.time) } else { String::new() },
                        format!("due {}; not {}", r.due, o.done),
                    ]);
                }
            }
        }
        out
    }
}

/// `2026-12-04 09:30`, this PC's time.
pub fn stamp(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn text_of(v: &Value) -> String {
    match v {
        Value::Empty => String::new(),
        v => v.display(),
    }
}

/// The local calendar day of `ms` as an Excel serial.
fn day_serial(ms: i64) -> Option<i64> {
    use chrono::Datelike;
    let d = Local.timestamp_millis_opt(ms).single()?;
    serial_from_ymd(DateSystem::D1900, i64::from(d.year()), i64::from(d.month()), i64::from(d.day())).map(|s| s as i64)
}

fn serial_text(serial: i64) -> String {
    datetime_from_serial(DateSystem::D1900, serial as f64).map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)).unwrap_or_default()
}

/// Works out what moved in `[from, to)` from `audit` (every line of the book's audit file, in
/// order) and the workbook as it is now. `computed`: the time to stamp the answer with.
pub fn compute(wb: &Workbook, audit: impl Iterator<Item = Change>, from: i64, to: i64, computed: i64) -> Moved {
    let columns: Vec<TrackerColumn> = tracker_columns(wb);
    let statuses: Vec<&TrackerColumn> = columns.iter().filter(|c| c.kind == ColumnType::Status).collect();
    let mut out = Moved { from, to, computed, rule: OVERDUE_RULE.into(), columns: Vec::new() };
    if statuses.is_empty() {
        return out;
    }
    // When each column was guarded, from the markers the server writes; a column guarded before
    // the server wrote markers has none, and nothing of it is marked "before guard".
    let mut guarded_at: HashMap<&str, u64> = HashMap::new();
    let mut groups: Vec<Vec<Group>> = vec![Vec::new(); statuses.len()];
    // Who last changed each Date column cell, up to the period's end.
    let date_cols: Vec<&TrackerColumn> = columns.iter().filter(|c| c.kind == ColumnType::Date).collect();
    let mut last_date_edit: HashMap<(String, CellRef), (String, i64)> = HashMap::new();
    for ch in audit {
        if ch.time >= to {
            continue;
        }
        if let Some(id) = &ch.guard {
            if let Some(c) = columns.iter().find(|c| c.id == *id) {
                guarded_at.entry(c.id.as_str()).or_insert(ch.seq);
            }
            continue;
        }
        if ch.refused.is_some() || ch.cell.is_empty() {
            continue;
        }
        let Some(at) = CellRef::parse(&ch.cell) else { continue };
        if date_cols.iter().any(|c| c.sheet == ch.sheet && c.column == at.col && at.row > c.header_row) {
            last_date_edit.insert((ch.sheet.clone(), at), (ch.display.clone(), ch.time));
        }
        if ch.time < from || ch.new.ends_with(" (format)") {
            continue;
        }
        let Some(i) = statuses.iter().position(|c| c.sheet == ch.sheet && c.column == at.col && at.row > c.header_row) else { continue };
        let (old, new) = (ch.old.trim(), ch.new.trim());
        if old.eq_ignore_ascii_case(new) {
            continue;
        }
        let col = statuses[i];
        let pos = |s: &str| col.values.iter().position(|v| v.trim().eq_ignore_ascii_case(s));
        let reopened = matches!((pos(old), pos(new)), (Some(a), Some(b)) if b < a);
        let key = key_text(wb, &ch.sheet, at.row);
        let row = Row {
            cell: ch.cell.clone(),
            key,
            user: ch.user.clone(),
            display: ch.display.clone(),
            time: ch.time,
            seq: ch.seq,
            from: old.to_string(),
            to: new.to_string(),
            before_guard: false,
        };
        match groups[i].iter_mut().find(|g| g.from == old && g.to == new) {
            Some(g) => g.rows.push(row),
            None => groups[i].push(Group { from: old.into(), to: new.into(), reopened, rows: vec![row] }),
        }
    }
    // A period that runs past now ends today: a date is overdue the day after it.
    let (from_day, to_day) = (day_serial(from), day_serial(to.min(computed)));
    for (i, col) in statuses.iter().enumerate() {
        let mut gs = std::mem::take(&mut groups[i]);
        if let Some(&g) = guarded_at.get(col.id.as_str()) {
            for r in gs.iter_mut().flat_map(|g| g.rows.iter_mut()) {
                r.before_guard = r.seq < g;
            }
        }
        gs.sort_by(|a, b| b.rows.len().cmp(&a.rows.len()).then_with(|| a.from.cmp(&b.from)).then_with(|| a.to.cmp(&b.to)));
        for g in &mut gs {
            g.rows.sort_by_key(|r| r.time);
        }
        let overdue = match (date_cols.iter().find(|d| d.sheet == col.sheet), from_day, to_day, col.values.last()) {
            (Some(d), Some(f), Some(t), Some(done)) => Some(overdue_rows(wb, col, d, done, f, t, &last_date_edit)),
            _ => None,
        };
        out.columns.push(MovedColumn {
            sheet: col.sheet.clone(),
            column: col_to_letters(col.column),
            header: col.header.clone(),
            values: col.values.clone(),
            groups: gs,
            overdue,
        });
    }
    out
}

fn key_text(wb: &Workbook, sheet: &str, row: u32) -> String {
    let Some(k) = key_column(wb, sheet) else { return String::new() };
    wb.sheets.iter().find(|s| s.name == sheet).and_then(|s| s.cells.get(CellRef::new(row, k.column))).map(|c| text_of(&c.value)).unwrap_or_default()
}

fn overdue_rows(
    wb: &Workbook,
    status: &TrackerColumn,
    date: &TrackerColumn,
    done: &str,
    from_day: i64,
    to_day: i64,
    last: &HashMap<(String, CellRef), (String, i64)>,
) -> Overdue {
    let mut o = Overdue { date_header: date.header.clone(), date_column: col_to_letters(date.column), done: done.to_string(), rows: Vec::new() };
    let Some(sheet) = wb.sheets.iter().find(|s| s.name == status.sheet) else { return o };
    let mut rows: Vec<(u32, OverdueRow)> = Vec::new();
    for (at, cell) in sheet.cells.iter() {
        if at.col != date.column || at.row <= date.header_row {
            continue;
        }
        let Value::Number(n) = cell.value else { continue };
        let due = n.floor() as i64;
        if due < from_day || due >= to_day {
            continue;
        }
        let state = sheet.cells.get(CellRef::new(at.row, status.column)).map(|c| text_of(&c.value)).unwrap_or_default();
        if state.trim().eq_ignore_ascii_case(done.trim()) {
            continue;
        }
        let (display, time) = last.get(&(status.sheet.clone(), at)).cloned().unwrap_or_default();
        rows.push((
            at.row,
            OverdueRow {
                cell: at.a1(),
                key: key_text(wb, &status.sheet, at.row),
                due: serial_text(due),
                status: state,
                user: String::new(),
                display,
                time,
            },
        ));
    }
    rows.sort_by_key(|(r, _)| *r);
    o.rows = rows.into_iter().map(|(_, r)| r).collect();
    o
}
