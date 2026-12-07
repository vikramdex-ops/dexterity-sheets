//! Live Dexterity One data (I1): a dataset of Dexterity One (line list, MDR, client document
//! register, hold / RDB / TQ registers, tracksheet, hours) as a read-only table in a workbook,
//! refreshed on demand. The engine never talks to the network and never sees the person's token:
//! the app (or any host) fetches the reply and hands it over as `reply`, which is exactly what
//! Dexterity One's `/api/sheets/v1/` answers (`{dataset, project, columns, key, rows, at}`).
//!
//! What is written: a sheet with a header note in A1, the dataset as an Excel table from row 2,
//! the sheet protected without a password and every cell of the dataset (note, header, rows)
//! locked, so only the columns to the right of the table are editable. Columns a person adds to
//! the right stay beside the right row across refreshes: rows are matched by the dataset's key
//! (line no., document no.), or by row position when the dataset has no key (a warning says so).
//! The connection (address, project, dataset, dates; never a token) is kept in custom document
//! properties named `DexterityOne.<table>.source` and `.state`, so it survives .xlsx.
//!
//! Commands: `data.fromDexterityOne`, `data.refreshDexterityOne`, `data.dexterityOneTables`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};
use gridcraft_model::{Cell, Comment, Formula, Hyperlink, StyleId, Table, TableColumn, TotalsFn, Workbook};
use serde_json::{Value as Json, json};

use super::docprops;
use super::{CommandSpec, EngineError, Result, Session, bad, cmd, edit, has_doc, str_param};

const FROM: &str = "data.fromDexterityOne";
const REFRESH: &str = "data.refreshDexterityOne";
/// Columns to the right of the dataset that are left editable (a person's own columns).
const LOCAL_COLS: u32 = 100;
/// Most cells (rows x columns) one dataset may fill.
const MAX_CELLS: u64 = 10_000_000;
/// The row of the table's header (row 1 holds the note).
const HEADER_ROW: u32 = 1;
/// Longest text of one custom property (see `docprops::MAX_VALUE_CHARS`).
const PROP_CHARS: usize = docprops::MAX_VALUE_CHARS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "data.fromDexterityOne",
            "From Dexterity One",
            ["Data", "Get & Transform Data"],
            None,
            "{reply: {dataset, project, columns, key, rows, at} (Dexterity One's answer), address, project?, dataset, from?, to?, sheet?, by?, time?} → {sheet, table, rows, columns, key, warnings}: puts a Dexterity One dataset into a new sheet as a locked, protected table",
            has_doc,
            from_dexterity_one
        ),
        cmd!(
            "data.refreshDexterityOne",
            "Refresh Dexterity One",
            ["Data", "Queries & Connections"],
            None,
            "{table?, reply, by?, time?} → {table, rows, addedColumns, removedColumns, droppedLocalRows, warnings}: replaces the dataset of a Dexterity One table, keeping the columns to the right beside the same rows",
            has_doc,
            refresh
        ),
        cmd!(
            query "data.dexterityOneTables",
            "Dexterity One Tables",
            ["Data", "Queries & Connections"],
            None,
            "{} → {tables: [{table, sheet, range, address, project, dataset, from, to, key, columns, refreshedAt, refreshedBy}]}: the tables that come from Dexterity One (never a token)",
            has_doc,
            tables_query
        ),
    ]
}

// ---------------------------------------------------------------- what Dexterity One answered

/// One answer of Dexterity One's read API.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub dataset: String,
    pub project: Option<String>,
    pub columns: Vec<String>,
    pub key: Option<String>,
    pub rows: Vec<Vec<Json>>,
    /// Unix milliseconds when Dexterity One built the answer.
    pub at: i64,
}

impl Reply {
    pub fn parse(v: &Json) -> Result<Reply> {
        let err = |m: &str| bad(FROM, format!("the Dexterity One reply is not usable: {m}"));
        let dataset = v.get("dataset").and_then(Json::as_str).filter(|d| !d.is_empty()).ok_or_else(|| err("no `dataset`"))?.to_string();
        let project = v.get("project").and_then(Json::as_str).filter(|p| !p.is_empty()).map(str::to_string);
        let columns: Vec<String> = v
            .get("columns")
            .and_then(Json::as_array)
            .ok_or_else(|| err("no `columns`"))?
            .iter()
            .map(|c| c.as_str().map(str::to_string).ok_or_else(|| err("a column name is not text")))
            .collect::<Result<_>>()?;
        if columns.is_empty() || columns.len() as u32 + LOCAL_COLS + 2 > MAX_COLS {
            return Err(err("the number of columns does not fit a sheet"));
        }
        let key = v.get("key").and_then(Json::as_str).filter(|k| columns.iter().any(|c| c == k)).map(str::to_string);
        let rows: Vec<Vec<Json>> = v
            .get("rows")
            .and_then(Json::as_array)
            .ok_or_else(|| err("no `rows`"))?
            .iter()
            .map(|r| match r.as_array() {
                Some(a) if a.len() == columns.len() => Ok(a.clone()),
                _ => Err(err("a row does not have one value per column")),
            })
            .collect::<Result<_>>()?;
        if rows.len() as u64 + 3 > u64::from(MAX_ROWS) || (rows.len() as u64 + 1).saturating_mul(columns.len() as u64) > MAX_CELLS {
            return Err(EngineError::Other(format!("The dataset is too large to put in a sheet ({MAX_CELLS} cells at most).")));
        }
        Ok(Reply { dataset, project, columns, key, rows, at: v.get("at").and_then(Json::as_i64).unwrap_or(0) })
    }
}

/// Where a table's data comes from. Never holds a token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub address: String,
    pub project: String,
    /// The dataset as asked for (`lines`, `mdr`, `client_list`, `hold`, `rdb`, `tq`, `tracksheet`, `hours`, `projects`).
    pub dataset: String,
    pub from: String,
    pub to: String,
}

/// What the last refresh left in the sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The dataset's key column (its name), if it has one.
    pub key: Option<String>,
    /// How many leading columns of the sheet are the dataset's.
    pub columns: usize,
    pub at: i64,
    pub by: String,
}

fn prop(table: &str, what: &str) -> String {
    format!("DexterityOne.{table}.{what}")
}

fn read_source(wb: &Workbook, table: &str) -> Option<Source> {
    let j: Json = serde_json::from_str(&docprops::get(wb, &prop(table, "source"))?).ok()?;
    let s = |k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    Some(Source { address: s("a"), project: s("p"), dataset: s("d"), from: s("f"), to: s("t") })
}

fn read_state(wb: &Workbook, table: &str) -> Option<State> {
    let j: Json = serde_json::from_str(&docprops::get(wb, &prop(table, "state"))?).ok()?;
    Some(State {
        key: j.get("k").and_then(Json::as_str).map(str::to_string),
        columns: j.get("n").and_then(Json::as_u64)? as usize,
        at: j.get("at").and_then(Json::as_i64).unwrap_or(0),
        by: j.get("by").and_then(Json::as_str).unwrap_or("").to_string(),
    })
}

fn write_props(wb: &mut Workbook, table: &str, source: &Source, state: &State) -> Result<()> {
    let src = json!({"a": source.address, "p": source.project, "d": source.dataset, "f": source.from, "t": source.to}).to_string();
    let st = json!({"k": state.key, "n": state.columns, "at": state.at, "by": state.by}).to_string();
    // A property is cut at 255 characters, which would leave broken JSON: refuse instead.
    if src.chars().count() > PROP_CHARS || st.chars().count() > PROP_CHARS {
        return Err(EngineError::Other("The Dexterity One address, project or column name is too long to be kept in the workbook.".into()));
    }
    docprops::set(wb, &prop(table, "source"), Some(&src));
    docprops::set(wb, &prop(table, "state"), Some(&st));
    Ok(())
}

/// Every Dexterity One table in the workbook: (sheet index, table index, source, state).
fn connections(wb: &Workbook) -> Vec<(usize, usize, Source, State)> {
    let mut out = Vec::new();
    for (si, sh) in wb.sheets.iter().enumerate() {
        for (ti, t) in sh.tables.iter().enumerate() {
            if let (Some(src), Some(st)) = (read_source(wb, &t.name), read_state(wb, &t.name)) {
                out.push((si, ti, src, st));
            }
        }
    }
    out
}

// ---------------------------------------------------------------- text helpers

/// The dataset's name as people say it, for the header note.
fn label(dataset: &str) -> String {
    match dataset {
        "lines" => "line list",
        "mdr" => "MDR",
        "client_list" => "client document register",
        "register_hold" => "hold register",
        "register_rdb" => "RDB register",
        "register_tq" => "TQ register",
        "tracksheet" => "tracksheet",
        "hours" => "hours",
        "projects" => "project list",
        other => other,
    }
    .to_string()
}

/// "4 Dec 2026 10:42" for a Unix time in milliseconds, in UTC (the app passes local time as `time`).
fn utc_text(ms: i64) -> String {
    let serial = ms as f64 / 86_400_000.0 + 25_569.0;
    let t = gridcraft_numfmt::text_function(&Value::Number(serial), "d mmm yyyy hh:mm", gridcraft_core::DateSystem::D1900).unwrap_or_default();
    format!("{t} UTC")
}

fn note_text(source: &Source, reply: &Reply, time: &str) -> String {
    let mut what = String::new();
    if let Some(p) = &reply.project {
        what.push_str(p);
        what.push(' ');
    }
    what.push_str(&label(&reply.dataset));
    if !source.from.is_empty() || !source.to.is_empty() {
        what.push_str(&format!(" ({} to {})", source.from, source.to));
    }
    format!("From Dexterity One \u{b7} {what} \u{b7} {time} \u{b7} Refresh")
}

fn names_unique(raw: &[String]) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for (i, n) in raw.iter().enumerate() {
        let base = if n.trim().is_empty() { format!("Column{}", i + 1) } else { n.trim().to_string() };
        let mut name = base.clone();
        let mut k = 2;
        while !taken.insert(name.to_ascii_lowercase()) {
            name = format!("{base}{k}");
            k += 1;
        }
        out.push(name);
    }
    out
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn new_table_name(wb: &Workbook, reply: &Reply) -> String {
    let base = format!("DexOne_{}_{}", sanitize(reply.project.as_deref().unwrap_or("all")), sanitize(&reply.dataset));
    let taken = |n: &str| wb.table(n).is_some() || wb.names.iter().any(|x| x.name.eq_ignore_ascii_case(n));
    let mut name = base.clone();
    let mut k = 2;
    while taken(&name) {
        name = format!("{base}_{k}");
        k += 1;
    }
    name
}

fn new_sheet_name(wb: &Workbook, source: &Source, reply: &Reply) -> String {
    let wanted = source.project_or(reply);
    let base: String = format!("{} {}", wanted, label(&reply.dataset)).trim().chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    let mut name = base.clone();
    let mut k = 2;
    while wb.sheet_index(&name).is_some() {
        let suffix = format!(" ({k})");
        name = format!("{}{suffix}", base.chars().take(31 - suffix.chars().count()).collect::<String>());
        k += 1;
    }
    name
}

impl Source {
    fn project_or(&self, reply: &Reply) -> String {
        reply.project.clone().unwrap_or_else(|| self.project.clone())
    }
}

fn to_value(j: &Json) -> Value {
    match j {
        Json::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
        Json::String(s) if s.is_empty() => Value::Empty,
        Json::String(s) => Value::text(s.as_str()),
        Json::Bool(b) => Value::Bool(*b),
        _ => Value::Empty,
    }
}

fn key_text(v: &Value) -> String {
    v.display().trim().to_string()
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

// ---------------------------------------------------------------- the plan of one write

/// The dataset laid out for the sheet: its columns in sheet order and its rows' values.
struct Layout {
    header: Vec<String>,
    body: Vec<Vec<Value>>,
    /// Index of the key column in `header`.
    key_col: Option<usize>,
    added: Vec<String>,
    removed: Vec<String>,
}

/// The reply as the sheet will hold it. With `old_header` (a refresh) the columns already there
/// keep their place, the added ones follow, the removed ones are reported.
fn layout(reply: &Reply, old_header: Option<&[String]>) -> Layout {
    let names = names_unique(&reply.columns);
    let mut order: Vec<usize> = Vec::new();
    let (mut added, mut removed) = (Vec::new(), Vec::new());
    match old_header {
        None => order.extend(0..names.len()),
        Some(old) => {
            for o in old {
                match names.iter().position(|n| n == o) {
                    Some(i) if !order.contains(&i) => order.push(i),
                    Some(_) => {}
                    None => removed.push(o.clone()),
                }
            }
            for (i, n) in names.iter().enumerate() {
                if !order.contains(&i) {
                    order.push(i);
                    added.push(n.clone());
                }
            }
        }
    }
    let header: Vec<String> = order.iter().filter_map(|&i| names.get(i).cloned()).collect();
    let body = reply.rows.iter().map(|r| order.iter().map(|&i| r.get(i).map_or(Value::Empty, to_value)).collect()).collect();
    let key_col = reply
        .key
        .as_ref()
        .and_then(|k| reply.columns.iter().position(|c| c == k))
        .and_then(|i| names.get(i))
        .and_then(|n| header.iter().position(|h| h == n));
    Layout { header, body, key_col, added, removed }
}

/// What a person added to the right of the dataset, moved to where the same rows are now.
#[derive(Default)]
struct Carried {
    cells: Vec<(CellRef, Cell)>,
    comments: Vec<(CellRef, Comment)>,
    links: Vec<(CellRef, Hyperlink)>,
    /// Rows that held the person's own data whose key is no longer in the dataset.
    dropped_rows: Vec<u32>,
}

/// For each old data row, the data row it becomes (`None` when its key is gone).
fn align(old_keys: Option<&[String]>, new_keys: Option<&[String]>, old_rows: usize, new_rows: usize) -> Vec<Option<usize>> {
    let (Some(old), Some(new)) = (old_keys, new_keys) else {
        return (0..old_rows).map(|i| (i < new_rows).then_some(i)).collect();
    };
    let mut by_key: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, k) in new.iter().enumerate() {
        by_key.entry(k.as_str()).or_default().push_back(i);
    }
    old.iter().map(|k| by_key.get_mut(k.as_str()).and_then(VecDeque::pop_front)).collect()
}

fn shifted(cell: &Cell, dr: i64, dc: i64) -> Cell {
    let mut c = cell.clone();
    if let Some(f) = &cell.formula
        && let Some(e) = f.expr()
    {
        c.formula = Some(Arc::new(Formula::from_expr(gridcraft_formula::adjust::shift_relative(e, dr, dc))));
    }
    c
}

/// Reads what sits to the right of the dataset in the table's rows and places it for the new layout.
fn carry(wb: &Workbook, si: usize, old: &RangeRef, old_cols: u32, rows: &[Option<usize>], col_shift: i64) -> Carried {
    let mut out = Carried::default();
    let Some(sh) = wb.sheet(si) else { return out };
    let region = RangeRef::new(CellRef::new(old.start.row, old_cols), CellRef::new(old.end.row, MAX_COLS - 1));
    let place = |r: u32| -> Option<u32> {
        if r == old.start.row {
            return Some(r);
        }
        let idx = (r - old.start.row - 1) as usize;
        rows.get(idx).copied().flatten().map(|j| old.start.row + 1 + j as u32)
    };
    let dst = |at: CellRef| -> Option<CellRef> {
        let col = i64::from(at.col) + col_shift;
        let row = place(at.row)?;
        u32::try_from(col).ok().filter(|c| *c < MAX_COLS).map(|c| CellRef::new(row, c))
    };
    let mut dropped: HashSet<u32> = HashSet::new();
    for (at, cell) in sh.cells.iter_range(region) {
        match dst(at) {
            Some(to) => out.cells.push((to, shifted(cell, i64::from(to.row) - i64::from(at.row), i64::from(to.col) - i64::from(at.col)))),
            None if cell.has_content() => {
                dropped.insert(at.row);
            }
            None => {}
        }
    }
    for (at, c) in sh.comments.iter().filter(|(a, _)| region.contains(**a)) {
        match dst(*at) {
            Some(to) => out.comments.push((to, c.clone())),
            None => {
                dropped.insert(at.row);
            }
        }
    }
    for (at, h) in sh.hyperlinks.iter().filter(|(a, _)| region.contains(**a)) {
        if let Some(to) = dst(*at) {
            out.links.push((to, h.clone()));
        }
    }
    out.dropped_rows = dropped.into_iter().collect();
    out.dropped_rows.sort_unstable();
    out
}

/// Everything a write needs.
struct Plan {
    table: String,
    sheet: usize,
    /// The table before this write (a refresh), whose cells and the person's columns beside it are cleared first.
    old: Option<RangeRef>,
    note: String,
    layout: Layout,
    carried: Carried,
    /// The table's id for a new one.
    id: u32,
}

fn cell_of(value: Value) -> Cell {
    // The default style is locked: protecting the sheet is what makes these cells read-only.
    Cell { value, formula: None, style: StyleId::default(), py: None }
}

/// Writes the plan into the sheet (inside one edit; the sheet's protection does not stop it).
fn write(cx: &mut crate::cmd::Ctx, plan: Plan) -> Result<()> {
    cx.protection_checked = true;
    cx.structural = true;
    let n = plan.layout.header.len() as u32;
    let rows = plan.layout.body.len().max(1) as u32;
    let table_range = RangeRef::new(CellRef::new(HEADER_ROW, 0), CellRef::new(HEADER_ROW + rows, n - 1));
    let unlocked = {
        let mut st = cx.wb.styles.get(StyleId::default()).clone();
        st.protection.locked = false;
        cx.wb.styles.intern(st)
    };
    let sh = cx.sheet_mut(plan.sheet)?;
    if let Some(old) = plan.old {
        let last = old.end.row;
        let all = RangeRef::new(CellRef::new(old.start.row, 0), CellRef::new(last, MAX_COLS - 1));
        sh.take_cells(all);
        sh.comments.retain(|a, _| !all.contains(*a));
        sh.hyperlinks.retain(|a, _| !all.contains(*a));
    }
    sh.set_cell(CellRef::new(0, 0), cell_of(Value::text(plan.note.as_str())));
    for (c, h) in plan.layout.header.iter().enumerate() {
        sh.set_cell(CellRef::new(HEADER_ROW, c as u32), cell_of(Value::text(h.as_str())));
    }
    for (r, row) in plan.layout.body.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            if !v.is_empty() {
                sh.set_cell(CellRef::new(HEADER_ROW + 1 + r as u32, c as u32), cell_of(v.clone()));
            }
        }
    }
    for (at, cell) in plan.carried.cells {
        sh.set_cell(at, cell);
    }
    sh.comments.extend(plan.carried.comments);
    sh.hyperlinks.extend(plan.carried.links);
    // The columns to the right are the person's: unlocked, so they stay editable on the protected sheet.
    for c in n..(n + LOCAL_COLS).min(MAX_COLS) {
        let info = sh.cols.entry(c).or_default();
        if info.style.is_none() {
            info.style = Some(unlocked);
        }
    }
    put_table(sh, &plan.table, plan.id, table_range, &plan.layout.header);
    Ok(())
}

fn put_table(sh: &mut gridcraft_model::Sheet, name: &str, id: u32, range: RangeRef, header: &[String]) {
    let column = |n: &String, old: Option<&Vec<TableColumn>>| {
        old.and_then(|o| o.iter().find(|c| &c.name == n).cloned()).unwrap_or(TableColumn {
            name: n.clone(),
            totals: TotalsFn::None,
            totals_label: None,
            formula: None,
            unique_name: None,
            query_field_id: None,
            xml: None,
        })
    };
    if let Some(t) = sh.tables.iter_mut().find(|t| t.name == name) {
        let old = t.columns.clone();
        t.columns = header.iter().map(|n| column(n, Some(&old))).collect();
        t.range = range;
        t.filter.clear();
        return;
    }
    sh.tables.push(Table {
        id,
        name: name.to_string(),
        range,
        header_row: true,
        totals_row: false,
        columns: header.iter().map(|n| column(n, None)).collect(),
        style: "TableStyleMedium2".into(),
        banded_rows: true,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: vec![],
        table_type: None,
        connection_id: None,
        query_table: None,
    });
}

// ---------------------------------------------------------------- the commands

fn text_param(p: &Json, k: &str) -> String {
    str_param(p, k).map(|v| v.trim().to_string()).unwrap_or_default()
}

fn no_control(what: &str, v: &str) -> Result<()> {
    if v.chars().any(char::is_control) {
        return Err(bad(FROM, format!("`{what}` has a control character")));
    }
    Ok(())
}

fn reply_of(id: &str, p: &Json) -> Result<Reply> {
    let Some(r) = p.get("reply").filter(|r| r.is_object()) else {
        return Err(bad(
            id,
            "give Dexterity One's answer as `reply`. The desktop app fetches it with your own token (Data \u{203a} Get Data \u{203a} From Dexterity One); a headless host has to fetch it itself.",
        ));
    };
    Reply::parse(r)
}

fn source_of(p: &Json, reply: &Reply) -> Result<Source> {
    let s = Source {
        address: text_param(p, "address"),
        project: if text_param(p, "project").is_empty() { reply.project.clone().unwrap_or_default() } else { text_param(p, "project") },
        dataset: if text_param(p, "dataset").is_empty() { reply.dataset.clone() } else { text_param(p, "dataset") },
        from: text_param(p, "from"),
        to: text_param(p, "to"),
    };
    for (what, v) in
        [("address", &s.address), ("project", &s.project), ("dataset", &s.dataset), ("from", &s.from), ("to", &s.to), ("by", &text_param(p, "by"))]
    {
        no_control(what, v)?;
    }
    if s.address.is_empty() {
        return Err(bad(FROM, "give the Dexterity One address as `address` (https://\u{2026}:8443)"));
    }
    Ok(s)
}

fn time_of(p: &Json, reply: &Reply) -> String {
    let t = text_param(p, "time");
    if t.is_empty() { utc_text(reply.at) } else { t }
}

const NO_KEY: &str = "This dataset has no key, so the columns you add to the right are matched by row position. If Dexterity One adds or removes rows they can end up beside the wrong row.";

fn from_dexterity_one(s: &mut Session, p: &Json) -> Result<Json> {
    let reply = reply_of(FROM, p)?;
    let source = source_of(p, &reply)?;
    let state = State { key: reply.key.clone(), columns: 0, at: reply.at, by: text_param(p, "by") };
    let note = note_text(&source, &reply, &time_of(p, &reply));
    let g = s.group_begin("From Dexterity One")?;
    let made = create(s, p, &reply, &source, state, note);
    match made {
        Ok(v) => {
            s.group_end(g)?;
            Ok(v)
        }
        Err(e) => {
            let _ = s.group_rollback(g);
            Err(e)
        }
    }
}

fn create(s: &mut Session, p: &Json, reply: &Reply, source: &Source, mut state: State, note: String) -> Result<Json> {
    let d = s.doc()?;
    let name = str_param(p, "sheet").map(|n| n.chars().take(31).collect::<String>()).unwrap_or_else(|| new_sheet_name(&d.wb, source, reply));
    let table = new_table_name(&d.wb, reply);
    let id = d.wb.next_object_id();
    s.execute("home.insertSheet", json!({"name": name}))?;
    let sheet = s.doc()?.wb.active_sheet();
    let lay = layout(reply, None);
    state.columns = lay.header.len();
    let (rows, cols, key) = (lay.body.len(), lay.header.len(), reply.key.clone());
    let warnings: Vec<&str> = if reply.key.is_none() { vec![NO_KEY] } else { vec![] };
    let plan = Plan { table: table.clone(), sheet, old: None, note, layout: lay, carried: Carried::default(), id };
    edit(s, |cx| {
        write(cx, plan)?;
        write_props(&mut cx.wb, &table, source, &state)
    })?;
    s.execute("review.protectSheet", json!({"formatColumns": true, "formatRows": true, "autofilter": true}))?;
    s.execute("home.autofitColumnWidth", json!({"cols": RangeRef::cols(0, cols as u32 - 1).a1()}))?;
    let sheet_name = s.doc()?.wb.sheet(sheet).map(|sh| sh.name.clone()).unwrap_or_default();
    Ok(json!({"sheet": sheet_name, "table": table, "rows": rows, "columns": cols, "key": key, "warnings": warnings}))
}

/// The connection of the table a refresh is for.
fn pick(s: &Session, p: &Json) -> Result<(usize, usize, Source, State)> {
    let all = connections(&s.doc()?.wb);
    let want = str_param(p, "table");
    let mut hit = all.into_iter().filter(|(si, ti, ..)| match want {
        Some(w) => s.doc().ok().and_then(|d| d.wb.sheet(*si)?.tables.get(*ti).map(|t| t.name.eq_ignore_ascii_case(w))).unwrap_or(false),
        None => true,
    });
    let first = hit.next().ok_or_else(|| match want {
        Some(w) => EngineError::Other(format!("`{w}` is not a Dexterity One table in this workbook.")),
        None => EngineError::Other("This workbook has no table from Dexterity One.".into()),
    })?;
    if want.is_none() && hit.next().is_some() {
        return Err(bad(REFRESH, "this workbook has more than one Dexterity One table: name one as `table`"));
    }
    Ok(first)
}

fn old_header(wb: &Workbook, si: usize, range: &RangeRef, n: usize) -> Vec<String> {
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    (0..n as u32).map(|c| sh.value(CellRef::new(range.start.row, c)).display()).collect()
}

fn key_values(wb: &Workbook, si: usize, range: &RangeRef, col: usize) -> Vec<String> {
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    (range.start.row + 1..=range.end.row).map(|r| key_text(&sh.value(CellRef::new(r, col as u32)))).collect()
}

fn refresh(s: &mut Session, p: &Json) -> Result<Json> {
    let reply = reply_of(REFRESH, p)?;
    let (si, ti, source, old_state) = pick(s, p)?;
    let (table, range) = {
        let t = s.doc()?.wb.sheet(si).and_then(|sh| sh.tables.get(ti)).ok_or(EngineError::NoDocument)?;
        (t.name.clone(), t.range)
    };
    let wb = &s.doc()?.wb;
    let old_n = old_state.columns;
    if old_n == 0 || old_n as u32 > range.width() {
        return Err(EngineError::Other(format!(
            "The table {table} no longer has the shape Dexterity One gave it, so it cannot be refreshed. Get the data again."
        )));
    }
    let header_before = old_header(wb, si, &range, old_n);
    let lay = layout(&reply, Some(&header_before));
    let old_key_col = old_state.key.as_ref().and_then(|k| header_before.iter().position(|h| same_name(h, k)));
    let old_keys = old_key_col.map(|c| key_values(wb, si, &range, c));
    let new_keys = lay.key_col.map(|c| lay.body.iter().map(|r| r.get(c).map(key_text).unwrap_or_default()).collect::<Vec<_>>());
    let keyed = old_keys.is_some() && new_keys.is_some();
    let old_rows = range.height().saturating_sub(1) as usize;
    let map = align(old_keys.as_deref().filter(|_| keyed), new_keys.as_deref().filter(|_| keyed), old_rows, lay.body.len());
    let shift = lay.header.len() as i64 - old_n as i64;
    let carried = carry(wb, si, &range, old_n as u32, &map, shift);
    let dropped: Vec<u32> = carried.dropped_rows.clone();
    let dropped_keys: Vec<String> = match (&old_keys, keyed) {
        (Some(keys), true) => dropped.iter().filter_map(|r| keys.get((*r - range.start.row - 1) as usize).cloned()).take(20).collect(),
        _ => Vec::new(),
    };
    let mut warnings: Vec<String> = Vec::new();
    if !keyed {
        warnings.push(NO_KEY.to_string());
    }
    let state = State { key: reply.key.clone(), columns: lay.header.len(), at: reply.at, by: text_param(p, "by") };
    let note = note_text(&source, &reply, &time_of(p, &reply));
    let (rows, added, removed) = (lay.body.len(), lay.added.clone(), lay.removed.clone());
    let plan = Plan { table: table.clone(), sheet: si, old: Some(range), note, layout: lay, carried, id: 0 };
    edit(s, |cx| {
        write(cx, plan)?;
        write_props(&mut cx.wb, &table, &source, &state)
    })?;
    Ok(json!({
        "table": table, "rows": rows, "keyed": keyed, "addedColumns": added, "removedColumns": removed,
        "droppedLocalRows": dropped.len(), "droppedLocalKeys": dropped_keys, "warnings": warnings,
    }))
}

fn tables_query(s: &mut Session, _: &Json) -> Result<Json> {
    let wb = &s.doc()?.wb;
    let list: Vec<Json> = connections(wb)
        .into_iter()
        .filter_map(|(si, ti, src, st)| {
            let sh = wb.sheet(si)?;
            let t = sh.tables.get(ti)?;
            Some(json!({
                "table": t.name, "sheet": sh.name, "range": t.range.a1(), "address": src.address, "project": src.project, "dataset": src.dataset,
                "from": src.from, "to": src.to, "key": st.key, "columns": st.columns, "refreshedAt": st.at, "refreshedBy": st.by,
            }))
        })
        .collect();
    Ok(json!({"tables": list}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s
    }

    fn reply(rows: &[(&str, &str)]) -> Json {
        json!({"dataset": "lines", "project": "P12513", "columns": ["Line No", "Service"], "key": "Line No",
               "rows": rows.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(), "at": 1_796_380_000_000_i64})
    }

    fn get(s: &Session, sheet: &str, a1: &str) -> String {
        let d = s.doc().unwrap();
        d.wb.sheet(d.wb.sheet_index(sheet).unwrap()).unwrap().value(CellRef::parse(a1).unwrap()).display()
    }

    fn make(s: &mut Session, r: Json) -> Json {
        s.execute(
            FROM,
            json!({"reply": r, "address": "https://dexone.local:8443", "dataset": "lines", "by": "DDS\\Vikram", "time": "4 Dec 2026 10:42"}),
        )
        .unwrap()
    }

    #[test]
    fn a_dataset_becomes_a_locked_table_whose_rows_equal_the_reply() {
        let mut s = session();
        let r = make(&mut s, reply(&[("00123", "Steam"), ("L-2", ""), ("=1+1", "Air")]));
        let sheet = r["sheet"].as_str().unwrap().to_string();
        assert_eq!(get(&s, &sheet, "A1"), "From Dexterity One \u{b7} P12513 line list \u{b7} 4 Dec 2026 10:42 \u{b7} Refresh");
        assert_eq!((get(&s, &sheet, "A2"), get(&s, &sheet, "B2")), ("Line No".into(), "Service".into()));
        // Text stays text: leading zeros and text that looks like a formula are not parsed.
        assert_eq!((get(&s, &sheet, "A3"), get(&s, &sheet, "A5")), ("00123".into(), "=1+1".into()));
        assert_eq!(get(&s, &sheet, "B4"), "");
        // Locked: the dataset refuses an edit, the column to the right takes one.
        assert!(s.execute("cell.set", json!({"cell": "A3", "value": "x"})).is_err(), "the dataset is read-only");
        assert!(s.execute("cell.set", json!({"cell": "B3", "value": "x"})).is_err());
        s.execute("cell.set", json!({"cell": "C3", "value": "my note"})).unwrap();
        assert_eq!(get(&s, &sheet, "C3"), "my note");
        let t = s.execute("data.dexterityOneTables", json!({})).unwrap();
        assert_eq!((t["tables"][0]["project"].as_str(), t["tables"][0]["key"].as_str()), (Some("P12513"), Some("Line No")));
    }

    #[test]
    fn local_columns_stay_beside_their_line_when_lines_are_added_and_removed() {
        let mut s = session();
        let r = make(&mut s, reply(&[("L-1", "a"), ("L-2", "b"), ("L-3", "c"), ("L-4", "d")]));
        let sheet = r["sheet"].as_str().unwrap().to_string();
        s.execute("cell.set", json!({"cell": "C3", "value": "note for L-1"})).unwrap();
        s.execute("cell.set", json!({"cell": "C5", "value": "note for L-3"})).unwrap();
        s.execute("cell.set", json!({"cell": "C6", "value": "note for L-4"})).unwrap();
        s.execute("cell.set", json!({"cell": "C2", "value": "My remark"})).unwrap();
        // Dexterity One now has a new line first, no L-1, L-4 moved up.
        let out = s.execute(REFRESH, json!({"reply": reply(&[("L-0", "z"), ("L-4", "d"), ("L-2", "b"), ("L-3", "c")]), "time": "t"})).unwrap();
        assert_eq!(out["droppedLocalRows"], 1, "{out}");
        assert_eq!(out["droppedLocalKeys"][0], "L-1");
        let find = |s: &Session, key: &str| (3..=6).find(|r| get(s, &sheet, &format!("A{r}")) == key).unwrap();
        for (key, text) in [("L-3", "note for L-3"), ("L-4", "note for L-4"), ("L-2", ""), ("L-0", "")] {
            assert_eq!(get(&s, &sheet, &format!("C{}", find(&s, key))), text, "{key}");
        }
        assert_eq!(get(&s, &sheet, "C2"), "My remark", "the person's own header stays");
        assert!(get(&s, &sheet, "A1").contains(" t "), "the note carries the refresh time");
    }

    #[test]
    fn changed_columns_append_added_report_removed_and_keep_local_columns() {
        let mut s = session();
        let r = make(&mut s, reply(&[("L-1", "a"), ("L-2", "b")]));
        let sheet = r["sheet"].as_str().unwrap().to_string();
        s.execute("cell.set", json!({"cell": "C3", "value": "mine"})).unwrap();
        let changed = json!({"dataset": "lines", "project": "P12513", "columns": ["Line No", "Size", "Rating"], "key": "Line No",
                             "rows": [["L-1", 2, "150"], ["L-2", 4, "300"]], "at": 1});
        let out = s.execute(REFRESH, json!({"reply": changed})).unwrap();
        assert_eq!((out["addedColumns"].clone(), out["removedColumns"].clone()), (json!(["Size", "Rating"]), json!(["Service"])));
        assert_eq!((get(&s, &sheet, "A2"), get(&s, &sheet, "B2"), get(&s, &sheet, "C2")), ("Line No".into(), "Size".into(), "Rating".into()));
        assert_eq!(get(&s, &sheet, "D3"), "mine", "the local column moved right of the dataset and stayed beside L-1");
        assert_eq!(get(&s, &sheet, "B3"), "2");
    }

    #[test]
    fn a_dataset_without_a_key_is_matched_by_row_position_and_says_so() {
        let mut s = session();
        let mut r = reply(&[("a", "x"), ("b", "y")]);
        r["key"] = Json::Null;
        let made = make(&mut s, r.clone());
        assert!(made["warnings"][0].as_str().unwrap().contains("row position"));
        s.execute("cell.set", json!({"cell": "C3", "value": "first"})).unwrap();
        let out = s.execute(REFRESH, json!({"reply": r})).unwrap();
        assert_eq!(out["keyed"], false);
        assert!(!out["warnings"].as_array().unwrap().is_empty());
        let sheet = made["sheet"].as_str().unwrap();
        assert_eq!(get(&s, sheet, "C3"), "first");
    }

    #[test]
    fn the_connection_survives_xlsx_without_any_token_and_a_refresh_is_one_undo_step() {
        let mut s = session();
        let made = make(&mut s, reply(&[("L-1", "a")]));
        let wb = s.doc().unwrap().wb.clone();
        let bytes = crate::io::save_bytes(&wb, "t.xlsx").unwrap();
        let (back, _) = crate::io::open_bytes("t.xlsx", &bytes).unwrap();
        let c = connections(&back);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].2.address.as_str(), c[0].2.project.as_str(), c[0].3.columns), ("https://dexone.local:8443", "P12513", 2));
        let sheet = made["sheet"].as_str().unwrap().to_string();
        s.execute(REFRESH, json!({"reply": reply(&[("L-1", "changed")])})).unwrap();
        assert_eq!(get(&s, &sheet, "B3"), "changed");
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(get(&s, &sheet, "B3"), "a");
    }

    #[test]
    fn a_bad_reply_or_a_missing_reply_is_refused_and_changes_nothing() {
        let mut s = session();
        let sheets = s.doc().unwrap().wb.sheets.len();
        assert!(s.execute(FROM, json!({"address": "https://x"})).is_err(), "no reply");
        let bad = json!({"dataset": "lines", "columns": ["A", "B"], "rows": [["only one"]], "key": null, "at": 0});
        assert!(s.execute(FROM, json!({"reply": bad, "address": "https://x"})).is_err());
        assert!(s.execute(FROM, json!({"reply": reply(&[("a", "b")])})).is_err(), "no address");
        assert_eq!(s.doc().unwrap().wb.sheets.len(), sheets);
        assert!(s.execute(REFRESH, json!({"reply": reply(&[("a", "b")])})).is_err(), "no Dexterity One table yet");
    }
}
