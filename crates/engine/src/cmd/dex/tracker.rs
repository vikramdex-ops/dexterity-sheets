//! Guarded tracker columns (Data ▸ Tracker Column…): a column of a tracker sheet that only takes
//! what it is meant to hold (a status from a list, a date, a revision, a person, a document
//! number pattern, a number with its unit) and, optionally, only from the people who own it.
//!
//! **Where the definitions live.** In the workbook itself, so they travel with the file, with a
//! shared workbook's edits and into the office server's copy, with no part of ours to keep in step:
//!
//! - the settings of every guarded column are one JSON item in the hidden defined names
//!   `_gc_dex_tracker_<n>` (`cmd/stash.rs`, which the xlsx writer already saves and Excel accepts);
//! - the place of each guarded column is a hidden defined name `_dex_trk_<id>` that refers to its
//!   header cell. Names are rewritten by every insert, delete and sheet rename, so the guard moves
//!   with its column and a deleted column ends its guard, with no code of ours in those commands;
//! - a Status list, Date or Number column also gets an ordinary Data Validation (titled
//!   [`RULE_TITLE`]), so Excel shows the drop-down and Circle Invalid Data works. Excel ignores the
//!   editors; the office server enforces them.
//!
//! **Where it is enforced.** [`check_edits`] is the one check. The office server runs it, in the
//! step that orders each edit, on the cells the edit changes (`collab/src/tracker.rs`); the
//! engine runs it locally after every command ([`after_command`]) and puts back or corrects what
//! it refuses, so an unshared workbook (and a typed edit before it is sent) is guarded by type.
//! Who may edit needs a signed-in identity: only the server enforces it.
//!
//! **For features built on this** (keyed compare, watch a row, status summaries):
//! [`key_column`], [`status_columns`] and [`tracker_columns`] read the definitions from any
//! [`Workbook`], whether it is a document here or the server's copy.

use std::collections::{BTreeMap, HashMap};

use gridcraft_core::date::datetime_from_serial;
use gridcraft_core::parse::parse_input;
use gridcraft_core::{CellRef, DateSystem, MAX_ROWS, RangeRef, Value, col_to_letters, number_to_text, quote_sheet, split_sheet};
use gridcraft_model::{DefinedName, ErrorStyle, Validation, ValidationKind, Workbook};
use gridcraft_numfmt::{FormatKind, NumberFormat};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, bad, cmd, edit, has_doc, str_param, target_sheet};
use crate::cmd::stash;

/// The workbook item that holds every guarded column's settings.
pub const ITEM: &str = "dex_tracker";
/// Prefix of the hidden names that put each guard on its header cell.
const ANCHOR: &str = "_dex_trk_";
/// Title of the Data Validation a guarded column gets (and the end of every refusal message).
pub const RULE_TITLE: &str = "Tracker Column";
/// The most values in a typed or range-sourced list.
const MAX_VALUES: usize = 5_000;
/// Excel's limit for a typed validation list.
const LIST_CHARS: usize = 255;
/// The most cells listed in a refusal of the Key flag, and in `existingInvalid`.
const LISTED: usize = 50;
/// The most guarded columns in one workbook.
const MAX_COLUMNS: usize = 200;
/// Most cells of one column read for the key check and the `existingInvalid` list.
const MAX_SCAN: usize = 1_000_000;

// ---------------------------------------------------------------- the definitions

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnType {
    /// One of a list of values, typed or taken from a range.
    Status,
    Date,
    /// A revision from a pattern such as `0, A-Z, 1-99`.
    Revision,
    /// Someone from the office server's People list.
    Person,
    /// Text matching a regular expression (a document number).
    Pattern,
    /// A number, with its unit named in the header tooltip.
    Number,
    /// Anything: only the editors and the Key flag apply.
    Free,
}

impl ColumnType {
    pub const ALL: [ColumnType; 7] =
        [ColumnType::Status, ColumnType::Date, ColumnType::Revision, ColumnType::Person, ColumnType::Pattern, ColumnType::Number, ColumnType::Free];

    pub fn name(self) -> &'static str {
        match self {
            ColumnType::Status => "status",
            ColumnType::Date => "date",
            ColumnType::Revision => "revision",
            ColumnType::Person => "person",
            ColumnType::Pattern => "pattern",
            ColumnType::Number => "number",
            ColumnType::Free => "free",
        }
    }

    /// The label the dialog shows.
    pub fn label(self) -> &'static str {
        match self {
            ColumnType::Status => "Status list",
            ColumnType::Date => "Date",
            ColumnType::Revision => "Revision",
            ColumnType::Person => "Person",
            ColumnType::Pattern => "Pattern",
            ColumnType::Number => "Number with unit",
            ColumnType::Free => "Free",
        }
    }

    pub fn parse(s: &str) -> Option<ColumnType> {
        let t = s.trim().to_ascii_lowercase();
        ColumnType::ALL
            .into_iter()
            .find(|k| k.name() == t || k.label().to_ascii_lowercase() == t || (t == "number with unit" || t == "unit") && *k == ColumnType::Number)
    }
}

/// A person who may edit a column, as the server's People list names them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonRef {
    /// The sign-in name (`DOMAIN\user`), which is what the server matches.
    pub user: String,
    /// The name shown.
    #[serde(default)]
    pub name: String,
}

/// Who may edit a guarded column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Editors {
    #[default]
    Everyone,
    /// `admin` (administrators) and/or `editor` (everyone who may edit the workbook).
    Roles(Vec<String>),
    People(Vec<PersonRef>),
}

impl Editors {
    pub fn mode(&self) -> &'static str {
        match self {
            Editors::Everyone => "everyone",
            Editors::Roles(_) => "roles",
            Editors::People(_) => "people",
        }
    }

    pub fn is_restricted(&self) -> bool {
        !matches!(self, Editors::Everyone)
    }

    /// For the header tooltip and the dialog: "everyone", "administrators", "Anita, Ravi".
    pub fn describe(&self) -> String {
        match self {
            Editors::Everyone => "everyone".into(),
            Editors::Roles(r) => {
                let names: Vec<&str> = r.iter().map(|x| if x == "admin" { "administrators" } else { "editors" }).collect();
                names.join(" and ")
            }
            Editors::People(p) => p.iter().map(|x| if x.name.is_empty() { x.user.as_str() } else { x.name.as_str() }).collect::<Vec<_>>().join(", "),
        }
    }

    fn to_json(&self) -> Json {
        match self {
            Editors::Everyone => json!({"mode": "everyone"}),
            Editors::Roles(r) => json!({"mode": "roles", "roles": r}),
            Editors::People(p) => json!({"mode": "people", "people": p}),
        }
    }

    fn from_json(v: &Json) -> Editors {
        match v.get("mode").and_then(Json::as_str) {
            Some("roles") => Editors::Roles(v.get("roles").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default()),
            Some("people") => Editors::People(v.get("people").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default()),
            _ => Editors::Everyone,
        }
    }

    /// The editors a command's `editors` parameter names: `"everyone"`, `"admin"`, `["admin"]`,
    /// `{mode, roles?, people?}`, or a list of people (`"DOMAIN\\user"` or `{user, name}`).
    fn parse(v: &Json) -> std::result::Result<Editors, String> {
        let roles = |items: &[Json]| -> std::result::Result<Vec<String>, String> {
            items
                .iter()
                .map(|x| match x.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                    Some("admin" | "admins" | "administrator" | "administrators") => Ok("admin".to_string()),
                    Some("editor" | "editors") => Ok("editor".to_string()),
                    _ => Err(format!("roles are admin and editor, not {x}")),
                })
                .collect()
        };
        let people = |items: &[Json]| -> std::result::Result<Vec<PersonRef>, String> {
            items
                .iter()
                .map(|x| match x {
                    Json::String(s) if !s.trim().is_empty() => Ok(PersonRef { user: s.trim().to_string(), name: String::new() }),
                    Json::Object(_) => serde_json::from_value::<PersonRef>(x.clone())
                        .ok()
                        .filter(|p| !p.user.trim().is_empty())
                        .ok_or_else(|| "a person needs a `user`".to_string()),
                    _ => Err(format!("not a person: {x}")),
                })
                .collect()
        };
        match v {
            Json::Null => Ok(Editors::Everyone),
            Json::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "" | "everyone" | "all" => Ok(Editors::Everyone),
                _ => roles(std::slice::from_ref(v)).map(Editors::Roles),
            },
            Json::Array(a) if a.is_empty() => Ok(Editors::Everyone),
            Json::Array(a)
                if a.iter().all(|x| {
                    x.as_str().is_some_and(|s| {
                        matches!(
                            s.trim().to_ascii_lowercase().as_str(),
                            "admin" | "editor" | "admins" | "editors" | "administrator" | "administrators"
                        )
                    })
                }) =>
            {
                roles(a).map(Editors::Roles)
            }
            Json::Array(a) => people(a).map(Editors::People),
            Json::Object(o) => match o.get("mode").and_then(Json::as_str).unwrap_or("").to_ascii_lowercase().as_str() {
                "everyone" | "" if !o.contains_key("roles") && !o.contains_key("people") => Ok(Editors::Everyone),
                "roles" => roles(o.get("roles").and_then(Json::as_array).map_or(&[][..], Vec::as_slice)).map(Editors::Roles),
                "people" => people(o.get("people").and_then(Json::as_array).map_or(&[][..], Vec::as_slice)).map(Editors::People),
                other => Err(format!("editors: everyone, roles or people, not {other:?}")),
            },
            other => Err(format!("editors: everyone, roles or people, not {other}")),
        }
    }
}

/// What the workbook stores for one guarded column (its place is the anchor name).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stored {
    id: String,
    kind: ColumnType,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    editors: Json,
    #[serde(default)]
    key: bool,
}

/// One guarded column, as it stands in a workbook now.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackerColumn {
    pub id: String,
    pub sheet: String,
    /// Zero-based column.
    pub column: u32,
    /// Zero-based row of the header cell. Rows below it are guarded.
    pub header_row: u32,
    /// The header text now (empty when the header cell is).
    pub header: String,
    pub kind: ColumnType,
    /// A Status column's typed values, or the last values read from `source`.
    pub values: Vec<String>,
    /// A Status column's list range (`Lists!$A$2:$A$9`), read live.
    pub source: Option<String>,
    /// A Pattern column's regular expression, or a Revision column's pattern.
    pub pattern: Option<String>,
    /// A Number column's unit.
    pub unit: Option<String>,
    pub editors: Editors,
    /// The sheet's Key column: unique and non-blank.
    pub key: bool,
}

impl TrackerColumn {
    pub fn letter(&self) -> String {
        col_to_letters(self.column)
    }

    /// The header cell, `C5`.
    pub fn header_cell(&self) -> String {
        CellRef::new(self.header_row, self.column).a1()
    }

    /// What the column is called in messages.
    pub fn name(&self) -> String {
        if self.header.trim().is_empty() { format!("column {}", self.letter()) } else { self.header.trim().to_string() }
    }

    /// The shield's tooltip: the type, what it takes and who may edit.
    pub fn describe(&self) -> String {
        let what = match self.kind {
            ColumnType::Status => {
                format!("Status list: {}", if self.values.is_empty() { "values from a range".into() } else { self.values.join(", ") })
            }
            ColumnType::Date => "Date".into(),
            ColumnType::Revision => format!("Revision: {}", self.revision_pattern()),
            ColumnType::Person => "Person from the People list".into(),
            ColumnType::Pattern => format!("Pattern: {}", self.pattern.as_deref().unwrap_or("")),
            ColumnType::Number => match self.unit.as_deref().filter(|u| !u.is_empty()) {
                Some(u) => format!("Number in {u}"),
                None => "Number".into(),
            },
            ColumnType::Free => "Free text".into(),
        };
        let key = if self.key { "; the Key column (unique, never blank)" } else { "" };
        format!("{what}{key}. Who may edit: {}.", self.editors.describe())
    }

    fn revision_pattern(&self) -> String {
        self.pattern.clone().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| DEFAULT_REVISION.to_string())
    }

    pub fn to_json(&self) -> Json {
        json!({
            "id": self.id, "sheet": self.sheet, "column": self.letter(), "headerRow": self.header_row + 1, "header": self.header,
            "type": self.kind.name(), "values": self.values, "source": self.source, "pattern": self.pattern, "unit": self.unit,
            "editors": self.editors.to_json(), "key": self.key, "description": self.describe(),
        })
    }
}

/// The revisions a Revision column takes without a pattern.
pub const DEFAULT_REVISION: &str = "0, A-Z, 1-99";

/// Every guarded column of the workbook, by sheet and column.
pub fn tracker_columns(wb: &Workbook) -> Vec<TrackerColumn> {
    if !wb.names.iter().any(|n| n.name.starts_with(ANCHOR)) {
        return Vec::new();
    }
    let stored: HashMap<String, Stored> = load(wb).into_iter().map(|s| (s.id.clone(), s)).collect();
    let mut out: Vec<TrackerColumn> = wb
        .names
        .iter()
        .filter_map(|n| {
            let id = n.name.strip_prefix(ANCHOR)?;
            let s = stored.get(id)?;
            let (sheet, body) = split_sheet(&n.formula);
            let at = CellRef::parse(body.trim())?;
            let sheet = sheet?;
            let si = wb.sheet_index(&sheet)?;
            let header = wb.sheet(si)?.cell(at).map(|c| c.value.display()).unwrap_or_default();
            let mut col = TrackerColumn {
                id: s.id.clone(),
                sheet: wb.sheet(si)?.name.clone(),
                column: at.col,
                header_row: at.row,
                header,
                kind: s.kind,
                values: s.values.clone(),
                source: s.source.clone(),
                pattern: s.pattern.clone(),
                unit: s.unit.clone(),
                editors: Editors::from_json(&s.editors),
                key: s.key,
            };
            if col.source.is_some() {
                col.values = allowed_values(wb, &col);
            }
            Some(col)
        })
        .collect();
    out.sort_by(|a, b| (a.sheet.as_str(), a.column, a.header_row).cmp(&(b.sheet.as_str(), b.column, b.header_row)));
    out
}

/// The guarded columns of one sheet.
pub fn sheet_columns(wb: &Workbook, sheet: &str) -> Vec<TrackerColumn> {
    tracker_columns(wb).into_iter().filter(|c| c.sheet.eq_ignore_ascii_case(sheet)).collect()
}

/// The sheet's Key column, if it has one.
pub fn key_column(wb: &Workbook, sheet: &str) -> Option<TrackerColumn> {
    sheet_columns(wb, sheet).into_iter().find(|c| c.key)
}

/// A guarded Status-list column and what it allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusColumn {
    pub sheet: String,
    pub column: u32,
    pub header_row: u32,
    pub header: String,
    /// The allowed values in the list's spelling and order.
    pub values: Vec<String>,
}

/// The guarded Status-list columns, of one sheet or of every sheet, with their allowed values.
pub fn status_columns(wb: &Workbook, sheet: Option<&str>) -> Vec<StatusColumn> {
    tracker_columns(wb)
        .into_iter()
        .filter(|c| c.kind == ColumnType::Status && sheet.is_none_or(|s| c.sheet.eq_ignore_ascii_case(s)))
        .map(|c| StatusColumn {
            sheet: c.sheet.clone(),
            column: c.column,
            header_row: c.header_row,
            header: c.header.clone(),
            values: c.values.clone(),
        })
        .collect()
}

fn load(wb: &Workbook) -> Vec<Stored> {
    stash::get_json(wb, ITEM).and_then(|j| j.get("columns").cloned()).and_then(|c| serde_json::from_value::<Vec<Stored>>(c).ok()).unwrap_or_default()
}

/// The settings of every guarded column by id, as stored: what the office server compares to tell
/// that a rule (not just a column's place) changed.
pub fn stored_rules(wb: &Workbook) -> BTreeMap<String, String> {
    load(wb).into_iter().filter_map(|s| serde_json::to_string(&s).ok().map(|j| (s.id, j))).collect()
}

/// Writes the settings and the anchors: `columns` pairs each stored column with its header cell.
fn save(wb: &mut Workbook, columns: &[(Stored, String, CellRef)]) -> Result<()> {
    wb.names_mut().retain(|n| !n.name.starts_with(ANCHOR));
    if columns.is_empty() {
        stash::remove(wb, ITEM);
        return Ok(());
    }
    let items: Vec<&Stored> = columns.iter().map(|(s, ..)| s).collect();
    stash::set_json(wb, ITEM, &json!({"v": 1, "columns": items}))?;
    for (s, sheet, at) in columns {
        let formula = format!("{}!${}${}", quote_sheet(sheet), col_to_letters(at.col), at.row + 1);
        wb.names.push(DefinedName {
            name: format!("{ANCHOR}{}", s.id),
            scope: None,
            formula,
            comment: "Dexterity tracker column".into(),
            hidden: true,
        });
    }
    Ok(())
}

/// Stored columns that still have a header cell, with where it is.
fn placed(wb: &Workbook) -> Vec<(Stored, String, CellRef)> {
    let at: HashMap<String, (String, CellRef)> =
        tracker_columns(wb).into_iter().map(|c| (c.id, (c.sheet, CellRef::new(c.header_row, c.column)))).collect();
    load(wb).into_iter().filter_map(|s| at.get(&s.id).cloned().map(|(sh, c)| (s, sh, c))).collect()
}

// ---------------------------------------------------------------- what a column takes

/// The values a Status column allows now: its range read live, else the typed list.
pub fn allowed_values(wb: &Workbook, col: &TrackerColumn) -> Vec<String> {
    let Some(src) = col.source.as_deref() else { return col.values.clone() };
    let (sheet, body) = split_sheet(src);
    let si = match sheet {
        Some(n) => wb.sheet_index(&n),
        None => wb.sheet_index(&col.sheet),
    };
    let (Some(si), Some(range)) = (si, RangeRef::parse(body)) else { return col.values.clone() };
    let Some(sh) = wb.sheet(si) else { return col.values.clone() };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (_, c) in sh.cells.iter_range(range) {
        let t = value_text(&c.value);
        let t = t.trim();
        if !t.is_empty() && seen.insert(t.to_lowercase()) {
            out.push(t.to_string());
            if out.len() >= MAX_VALUES {
                break;
            }
        }
    }
    if out.is_empty() { col.values.clone() } else { out }
}

fn value_text(v: &Value) -> String {
    match v {
        Value::Number(n) => number_to_text(*n),
        other => other.display(),
    }
}

/// A person the check knows (the server's People list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub user: String,
    pub name: String,
}

/// Who is editing, for the editors check. `None` for the local check, which has no identity.
#[derive(Clone, Copy, Debug)]
pub struct Actor<'a> {
    pub user: &'a str,
    pub admin: bool,
}

/// One cell an edit changed, as the checks read it.
#[derive(Clone, Debug)]
pub struct Edit {
    pub sheet: String,
    pub at: CellRef,
    /// What the cell holds after the edit (the computed value of a formula).
    pub value: Value,
    pub formula: bool,
    /// The number format of the cell after the edit (a date is a number in a date format).
    pub num_fmt: String,
    /// What it held before.
    pub old: Value,
}

/// The verdict on one edit.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Accept,
    /// Accept, with the value in the list's spelling (`ifc` is stored as `IFC`).
    Adjust(Value),
    Refuse(Refusal),
}

/// A refused edit, with the rule that refused it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub sheet: String,
    /// `C7`.
    pub cell: String,
    /// "Status must be one of Open, In progress, IFC — refused by Tracker Column".
    pub rule: String,
    /// `type`, `editors` or `key`.
    pub kind: String,
    /// The value kept (before) and the value turned down.
    pub old: String,
    pub new: String,
}

fn is_date_format(code: &str) -> bool {
    NumberFormat::parse(code).kind() == FormatKind::Date
}

fn refused(kind: &str, rule: String, e: &Edit) -> Outcome {
    Outcome::Refuse(Refusal {
        sheet: e.sheet.clone(),
        cell: e.at.a1(),
        rule: format!("{rule} — refused by {RULE_TITLE}"),
        kind: kind.into(),
        old: value_text(&e.old),
        new: value_text(&e.value),
    })
}

/// Whether the actor may edit the column.
pub fn may_edit(col: &TrackerColumn, who: &Actor) -> bool {
    match &col.editors {
        Editors::Everyone => true,
        Editors::Roles(r) => r.iter().any(|x| x == "editor" || (x == "admin" && who.admin)),
        Editors::People(p) => p.iter().any(|x| x.user.eq_ignore_ascii_case(who.user)),
    }
}

/// A Revision pattern read: letter ranges, number ranges and literal tokens.
enum Term {
    Letters(char, char),
    Numbers(u64, u64),
    Literal(String),
}

fn revision_terms(pattern: &str) -> Vec<Term> {
    pattern
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            let range = t.split_once(['-', '–']).map(|(a, b)| (a.trim(), b.trim()));
            match range {
                Some((a, b))
                    if a.chars().count() == 1
                        && b.chars().count() == 1
                        && a.chars().all(|c| c.is_ascii_alphabetic())
                        && b.chars().all(|c| c.is_ascii_alphabetic()) =>
                {
                    let (x, y) = (a.to_ascii_uppercase().chars().next().unwrap_or('A'), b.to_ascii_uppercase().chars().next().unwrap_or('Z'));
                    Term::Letters(x.min(y), x.max(y))
                }
                Some((a, b)) => match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(x), Ok(y)) => Term::Numbers(x.min(y), x.max(y)),
                    _ => Term::Literal(t.to_string()),
                },
                None => Term::Literal(t.to_string()),
            }
        })
        .collect()
}

/// The revision `text` is, in its canonical spelling, or `None`.
fn revision_of(terms: &[Term], text: &str) -> Option<String> {
    let t = text.trim();
    terms.iter().find_map(|term| match term {
        Term::Letters(a, b) => {
            let mut cs = t.chars();
            let c = cs.next()?.to_ascii_uppercase();
            (cs.next().is_none() && (*a..=*b).contains(&c)).then(|| c.to_string())
        }
        Term::Numbers(a, b) => {
            let n: u64 = t.parse().ok().filter(|_| t.bytes().all(|x| x.is_ascii_digit()))?;
            (*a..=*b).contains(&n).then(|| n.to_string())
        }
        Term::Literal(l) => l.eq_ignore_ascii_case(t).then(|| l.clone()),
    })
}

/// Compiles a Pattern column's expression, matching the whole cell.
pub fn compile_pattern(pattern: &str) -> std::result::Result<regex::Regex, String> {
    regex::RegexBuilder::new(&format!("^(?:{pattern})$")).size_limit(1 << 20).build().map_err(|e| format!("not a valid pattern: {e}"))
}

/// Checks one value against a column's type. `people` is the server's People list; without it a
/// Person column takes any text.
fn check_type(wb: &Workbook, col: &TrackerColumn, e: &Edit, people: Option<&[Person]>) -> std::result::Result<Option<Value>, String> {
    let name = col.name();
    let text = value_text(&e.value);
    let t = text.trim();
    if matches!(e.value, Value::Empty) || t.is_empty() {
        return Ok(None);
    }
    // A formula's computed value is checked, but never rewritten.
    let adjust = |v: Value| if e.formula { None } else { Some(v) };
    match col.kind {
        ColumnType::Free => Ok(None),
        ColumnType::Status => {
            let allowed = allowed_values(wb, col);
            if allowed.is_empty() {
                return Ok(None);
            }
            match allowed.iter().find(|a| a.trim().eq_ignore_ascii_case(t)) {
                Some(a) if a.as_str() == text => Ok(None),
                Some(a) => Ok(adjust(Value::text(a.as_str()))),
                None => Err(format!("{name} must be one of {}", allowed.join(", "))),
            }
        }
        ColumnType::Date => {
            let sys = DateSystem::D1900;
            let ok_serial = |n: f64| datetime_from_serial(sys, n).is_some_and(|d| (1900..=2200).contains(&d.year));
            match &e.value {
                Value::Number(n) if is_date_format(&e.num_fmt) && ok_serial(*n) => Ok(None),
                Value::Text(s) => match parse_input(s.trim(), sys) {
                    p if matches!(p.value, Value::Number(n) if p.format.is_some_and(is_date_format) && ok_serial(n)) => Ok(None),
                    _ => Err(format!("{name} must be a date")),
                },
                _ => Err(format!("{name} must be a date")),
            }
        }
        ColumnType::Revision => {
            let terms = revision_terms(&col.revision_pattern());
            match revision_of(&terms, t) {
                Some(r) if matches!(e.value, Value::Number(_)) || r == text => Ok(None),
                Some(r) => Ok(adjust(Value::text(r))),
                None => Err(format!("{name} must be a revision ({})", col.revision_pattern())),
            }
        }
        ColumnType::Person => {
            let Some(people) = people else { return Ok(None) };
            let found = people.iter().find(|p| p.name.trim().eq_ignore_ascii_case(t) || p.user.eq_ignore_ascii_case(t));
            match found {
                Some(p) if p.name == text || p.name.is_empty() => Ok(None),
                Some(p) => Ok(adjust(Value::text(p.name.as_str()))),
                None => Err(format!("{name} must be a person from People")),
            }
        }
        ColumnType::Pattern => {
            let pattern = col.pattern.as_deref().unwrap_or("");
            match compile_pattern(pattern) {
                Ok(re) if re.is_match(t) => Ok(None),
                Ok(_) => Err(format!("{name} must match {pattern}")),
                // A pattern that cannot compile never guards: it is refused when it is set.
                Err(_) => Ok(None),
            }
        }
        ColumnType::Number => {
            let unit = col.unit.as_deref().map(str::trim).filter(|u| !u.is_empty());
            let shown = || unit.map_or(String::new(), |u| format!(" in {u}"));
            match &e.value {
                Value::Number(_) => Ok(None),
                Value::Text(s) => {
                    // "12.5 mm" is the number 12.5 with its unit.
                    let s = s.trim();
                    let num = unit.and_then(|u| strip_unit(s, u)).map(str::trim);
                    match num.and_then(|n| n.parse::<f64>().ok()).filter(|n| n.is_finite()) {
                        Some(n) => Ok(adjust(Value::number(n))),
                        None => Err(format!("{name} must be a number{}", shown())),
                    }
                }
                _ => Err(format!("{name} must be a number{}", shown())),
            }
        }
    }
}

/// `s` without the unit at its end (any case), when it ends with it.
fn strip_unit<'a>(s: &'a str, unit: &str) -> Option<&'a str> {
    let cut = s.len().checked_sub(unit.len())?;
    let (head, tail) = (s.get(..cut)?, s.get(cut..)?);
    tail.eq_ignore_ascii_case(unit).then_some(head)
}

/// The key of a value for the uniqueness check: trimmed, case-insensitive text.
fn key_of(v: &Value) -> String {
    value_text(v).trim().to_lowercase()
}

/// Checks the cells an edit changed, in order, against the guarded columns of `wb` (the workbook
/// before the edit). Cells in no guarded column are accepted. `who` is the person editing (absent:
/// the editors are not checked); `people` the server's People list (absent: a Person column takes
/// any text). Within one column a pure rearrangement (a sort, a row inserted or deleted above)
/// makes no new value, so it is accepted whole, whoever does it.
pub fn check_edits(wb: &Workbook, edits: &[Edit], who: Option<&Actor>, people: Option<&[Person]>) -> Vec<Outcome> {
    let columns = tracker_columns(wb);
    let mut out = vec![Outcome::Accept; edits.len()];
    if columns.is_empty() {
        return out;
    }
    let mut by_col: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, e) in edits.iter().enumerate() {
        if let Some(ci) = columns.iter().position(|c| c.sheet.eq_ignore_ascii_case(&e.sheet) && c.column == e.at.col && e.at.row > c.header_row) {
            by_col.entry(ci).or_default().push(i);
        }
    }
    for (ci, mut idx) in by_col {
        let Some(col) = columns.get(ci) else { continue };
        idx.sort_by_key(|&i| edits.get(i).map_or(0, |e| e.at.row));
        if rearranges(edits, &idx) {
            continue;
        }
        let mut keys: Option<(HashMap<String, u32>, HashMap<u32, String>)> = None;
        for &i in &idx {
            let Some(e) = edits.get(i) else { continue };
            let verdict = (|| {
                if let Some(who) = who
                    && !may_edit(col, who)
                {
                    return refused("editors", format!("Only {} may edit {}", col.editors.describe(), col.name()), e);
                }
                let adjusted = match check_type(wb, col, e, people) {
                    Ok(a) => a,
                    Err(rule) => return refused("type", rule, e),
                };
                if col.key {
                    let value = adjusted.as_ref().unwrap_or(&e.value);
                    let k = key_of(value);
                    let (by_key, by_row) = keys.get_or_insert_with(|| key_index(wb, col));
                    if !k.is_empty()
                        && let Some(&row) = by_key.get(&k)
                        && row != e.at.row
                    {
                        return refused("key", format!("{} {} is already used in row {}", col.name(), value_text(value).trim(), row + 1), e);
                    }
                    if let Some(old) = by_row.remove(&e.at.row) {
                        by_key.remove(&old);
                    }
                    if !k.is_empty() {
                        by_key.insert(k.clone(), e.at.row);
                        by_row.insert(e.at.row, k);
                    }
                }
                match adjusted {
                    Some(v) => Outcome::Adjust(v),
                    None => Outcome::Accept,
                }
            })();
            if let Some(slot) = out.get_mut(i) {
                *slot = verdict;
            }
        }
    }
    out
}

/// Whether the new contents of the changed cells are all among their old contents (a sort, a row
/// inserted or deleted above): nothing new was typed.
fn rearranges(edits: &[Edit], idx: &[usize]) -> bool {
    if idx.len() < 2 {
        return false;
    }
    // Spelled as written: `open` where `Open` was is a new value (the list's spelling is applied).
    let exact = |v: &Value| value_text(v).trim().to_string();
    let mut have: HashMap<String, i64> = HashMap::new();
    for &i in idx {
        if let Some(e) = edits.get(i) {
            let k = exact(&e.old);
            if !k.is_empty() {
                *have.entry(k).or_default() += 1;
            }
        }
    }
    for &i in idx {
        let Some(e) = edits.get(i) else { continue };
        let k = exact(&e.value);
        if k.is_empty() {
            continue;
        }
        match have.get_mut(&k) {
            Some(n) if *n > 0 => *n -= 1,
            _ => return false,
        }
    }
    true
}

/// The keys already in a Key column: key → row, row → key.
fn key_index(wb: &Workbook, col: &TrackerColumn) -> (HashMap<String, u32>, HashMap<u32, String>) {
    let (mut by_key, mut by_row) = (HashMap::new(), HashMap::new());
    let Some(sh) = wb.sheet_index(&col.sheet).and_then(|i| wb.sheet(i)) else { return (by_key, by_row) };
    let range = RangeRef::new(CellRef::new(col.header_row + 1, col.column), CellRef::new(MAX_ROWS - 1, col.column));
    for (at, c) in sh.cells.iter_range(range).take(MAX_SCAN) {
        let k = key_of(&c.value);
        if !k.is_empty() {
            by_key.entry(k.clone()).or_insert(at.row);
            by_row.insert(at.row, k);
        }
    }
    (by_key, by_row)
}

// ---------------------------------------------------------------- local enforcement

/// Commands whose result is never checked: they do not edit cells, or they put a history state back.
fn unchecked(id: &str) -> bool {
    const PREFIX: &[&str] = &["tracker.", "file.", "document.", "window.", "history.", "selection.", "view.", "collab."];
    id == "edit.undo" || id == "edit.redo" || PREFIX.iter().any(|p| id.starts_with(p))
}

/// Called after every top-level command (`dex::after_command`): puts back or corrects what a
/// guarded column refuses, and tells the front end why in [`super::DexState::tracker_notes`].
pub fn after_command(s: &mut Session, id: &str, before: Option<(u64, u64)>) {
    if unchecked(id) {
        return;
    }
    let Some((uid, rev)) = before else { return };
    let Some(d) = s.active() else { return };
    if d.uid != uid || d.revision == rev || d.undo.is_empty() || !d.wb.names.iter().any(|n| n.name.starts_with(ANCHOR)) {
        return;
    }
    let Some(old) = d.undo.last().map(|h| h.wb.clone()) else { return };
    let (edits, positions) = local_edits(&old, &d.wb);
    if edits.is_empty() {
        return;
    }
    let outcomes = check_edits(&old, &edits, None, None);
    if outcomes.iter().all(|o| *o == Outcome::Accept) {
        return;
    }
    let mut notes = Vec::new();
    let mut wb = (*d.wb).clone();
    for ((e, o), (si, was)) in edits.iter().zip(&outcomes).zip(positions) {
        let at = e.at;
        let Some(sheet) = wb.sheets.get_mut(si).map(std::sync::Arc::make_mut) else { continue };
        match o {
            Outcome::Accept => {}
            Outcome::Adjust(v) => {
                let style = sheet.cell(at).map(|c| c.style).unwrap_or_default();
                sheet.set_cell(at, gridcraft_model::Cell { value: v.clone(), formula: None, style, py: None });
            }
            Outcome::Refuse(r) => {
                match was {
                    Some(c) => sheet.set_cell(at, c),
                    None => {
                        sheet.remove_cell(at);
                    }
                }
                notes.push(r.clone());
            }
        }
    }
    let uid = d.uid;
    let Some(d) = s.document_mut(uid) else { return };
    d.calc.rebuild(&wb);
    d.calc.recalc_all(&mut wb);
    d.wb = std::sync::Arc::new(wb);
    d.revision += 1;
    s.dex.tracker_notes.extend(notes);
}

/// The cells of every guarded column that now differ from `old`, with their sheet's index and
/// what the cell held (to put back).
fn local_edits(old: &Workbook, new: &Workbook) -> (Vec<Edit>, Vec<(usize, Option<gridcraft_model::Cell>)>) {
    let (mut edits, mut positions) = (Vec::new(), Vec::new());
    let before: HashMap<String, TrackerColumn> = tracker_columns(old).into_iter().map(|c| (c.id.clone(), c)).collect();
    for col in tracker_columns(new) {
        let (Some(si), Some(prev)) = (new.sheet_index(&col.sheet), before.get(&col.id)) else { continue };
        let (Some(nsh), Some(osh)) = (new.sheet(si), old.sheet_index(&prev.sheet).and_then(|i| old.sheet(i))) else { continue };
        let range = |c: &TrackerColumn| RangeRef::new(CellRef::new(c.header_row + 1, c.column), CellRef::new(MAX_ROWS - 1, c.column));
        let (nr, or) = (range(&col), range(prev));
        // Cells by their row below the header, so a header that moved compares like with like.
        let mut rows: BTreeMap<u32, (Option<&gridcraft_model::Cell>, Option<&gridcraft_model::Cell>)> = BTreeMap::new();
        for (at, c) in nsh.cells.iter_range(nr).take(MAX_SCAN) {
            rows.entry(at.row - col.header_row).or_default().0 = Some(c);
        }
        for (at, c) in osh.cells.iter_range(or).take(MAX_SCAN) {
            rows.entry(at.row - prev.header_row).or_default().1 = Some(c);
        }
        for (rel, (n, o)) in rows {
            let same = match (n, o) {
                (Some(n), Some(o)) => n.value == o.value && n.formula.as_ref().map(|f| &f.text) == o.formula.as_ref().map(|f| &f.text),
                (None, None) => true,
                (Some(n), None) => n.value.is_empty() && n.formula.is_none(),
                (None, Some(o)) => o.value.is_empty() && o.formula.is_none(),
            };
            // A formula whose text is unchanged only had its value recalculated.
            let recalculated = matches!((n, o), (Some(n), Some(o)) if n.formula.is_some() && n.formula.as_ref().map(|f| &f.text) == o.formula.as_ref().map(|f| &f.text));
            if same || recalculated {
                continue;
            }
            let at = CellRef::new(col.header_row + rel, col.column);
            edits.push(Edit {
                sheet: col.sheet.clone(),
                at,
                value: n.map(|c| c.value.clone()).unwrap_or_default(),
                formula: n.is_some_and(|c| c.formula.is_some()),
                num_fmt: n.map(|c| new.styles.get(c.style).num_fmt.as_str().to_string()).unwrap_or_default(),
                old: o.map(|c| c.value.clone()).unwrap_or_default(),
            });
            positions.push((si, o.cloned()));
        }
    }
    (edits, positions)
}

// ---------------------------------------------------------------- commands

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "tracker.setColumn",
            "Tracker Column",
            ["Data", "Data Tools"],
            None,
            "{sheet?, column: \"C\" | \"C5\" (its header cell) | header text, header?: row number (default: the first non-empty row), type: status|date|revision|person|pattern|number|free, values?: [\"Open\", \"IFC\"] (status, no commas) | source?: \"Lists!A2:A9\" (status, read live), pattern? (a regular expression for pattern; the revision terms for revision, default \"0, A-Z, 1-99\"), unit? (number), editors?: \"everyone\" | [\"admin\"] | [{user, name}] | {mode, roles?, people?}, key?: bool} → {id, sheet, column, headerRow, type, key, editorsEnforced, existingInvalid: [cells that already break the rule], note}: guards the column below its header",
            has_doc,
            set_column
        ),
        cmd!(
            "tracker.clearColumn",
            "Clear Tracker Column",
            ["Data", "Data Tools"],
            None,
            "{sheet?, column: \"C\" | header text} → {cleared: bool}: removes the guard and its validation; the cells keep what they hold",
            has_doc,
            clear_column
        ),
        cmd!(
            query "tracker.columns",
            "Tracker Columns",
            ["Data", "Data Tools"],
            None,
            "{sheet?} (every sheet without it) → {columns: [{id, sheet, column, headerRow, header, type, values, source, pattern, unit, editors, key, description}], key: {sheet: column}}",
            has_doc,
            list_columns
        ),
    ]
}

/// Finds the header cell a command's `column` (and `header`) names.
fn locate(wb: &Workbook, si: usize, p: &Json, id: &str) -> Result<CellRef> {
    let sh = wb.sheet(si).ok_or_else(|| bad(id, "no such sheet"))?;
    let want = match p.get("column") {
        Some(Json::String(s)) => s.trim().to_string(),
        Some(Json::Number(n)) => return Err(bad(id, format!("column: a letter, a header cell or header text, not {n}"))),
        _ => return Err(bad(id, "column: a letter (C), a header cell (C5) or the header text")),
    };
    let header_param = match p.get("header") {
        None | Some(Json::Null) => None,
        Some(v) => Some(
            v.as_u64().filter(|n| (1..=u64::from(MAX_ROWS)).contains(n)).ok_or_else(|| bad(id, "header must be a row number from 1"))? as u32 - 1,
        ),
    };
    let first_row = || sh.cells.used_range().and_then(|u| sh.cells.iter_range(u).map(|(a, _)| a.row).min()).unwrap_or(0);
    if let Some(at) = CellRef::parse(&want) {
        return Ok(at);
    }
    // Header text first (a header named Rev is not column REV): the first cell with that text in
    // the header row, or in the first rows.
    let rows: Vec<u32> = match header_param {
        Some(h) => vec![h],
        None => (first_row()..first_row().saturating_add(10)).collect(),
    };
    for r in rows {
        let hit = sh
            .cells
            .iter_range(RangeRef::new(CellRef::new(r, 0), CellRef::new(r, gridcraft_core::MAX_COLS - 1)))
            .find(|(_, c)| c.value.display().trim().eq_ignore_ascii_case(&want));
        if let Some((at, _)) = hit {
            return Ok(at);
        }
    }
    if let Some(col) = gridcraft_core::letters_to_col(&want) {
        return Ok(CellRef::new(header_param.unwrap_or_else(first_row), col));
    }
    Err(bad(id, format!("no column `{want}`: give its letter, its header cell (C5) or its header text")))
}

fn next_id(wb: &Workbook) -> String {
    let taken: Vec<String> = load(wb).into_iter().map(|s| s.id).collect();
    (1..).map(|n| format!("c{n}")).find(|id| !taken.contains(id)).unwrap_or_else(|| "c0".into())
}

fn set_column(s: &mut Session, p: &Json) -> Result<Json> {
    const ID: &str = "tracker.setColumn";
    let si = target_sheet(s, p)?;
    let kind = match str_param(p, "type") {
        Some(t) => {
            ColumnType::parse(t).ok_or_else(|| bad(ID, format!("type: status, date, revision, person, pattern, number or free, not {t:?}")))?
        }
        None => return Err(bad(ID, "type: status, date, revision, person, pattern, number or free")),
    };
    let editors = Editors::parse(p.get("editors").unwrap_or(&Json::Null)).map_err(|m| bad(ID, m))?;
    let key = p.get("key").and_then(Json::as_bool).unwrap_or(false);
    let d = s.doc()?;
    let at = locate(&d.wb, si, p, ID)?;
    let sheet = d.wb.sheet(si).map(|x| x.name.clone()).unwrap_or_default();

    let mut values: Vec<String> = Vec::new();
    let mut source: Option<String> = None;
    let mut pattern: Option<String> = None;
    let mut unit: Option<String> = None;
    match kind {
        ColumnType::Status => {
            if let Some(src) = str_param(p, "source").map(str::trim).filter(|x| !x.is_empty()) {
                let (shn, body) = split_sheet(src);
                let range = RangeRef::parse(body).ok_or_else(|| bad(ID, format!("source: not a range: `{src}`")))?;
                let sheet_of_list = shn.clone().unwrap_or_else(|| sheet.clone());
                if d.wb.sheet_index(&sheet_of_list).is_none() {
                    return Err(bad(ID, format!("source: no sheet named `{sheet_of_list}`")));
                }
                source = Some(format!("{}!{}", quote_sheet(&sheet_of_list), absolute(range)));
            } else {
                let list = p
                    .get("values")
                    .and_then(Json::as_array)
                    .ok_or_else(|| bad(ID, "a status list needs `values` (or `source`: the range that holds them)"))?;
                for v in list {
                    let t = v.as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad(ID, format!("values: text, not {v}")))?;
                    if t.contains(',') {
                        return Err(bad(ID, format!("the value `{t}` has a comma: put the list in cells and give `source`")));
                    }
                    if !values.iter().any(|x: &String| x.eq_ignore_ascii_case(t)) {
                        values.push(t.to_string());
                    }
                }
                if values.is_empty() {
                    return Err(bad(ID, "a status list needs at least one value"));
                }
                if values.join(",").chars().count() > LIST_CHARS {
                    return Err(bad(ID, format!("a typed list takes at most {LIST_CHARS} characters: put the values in cells and give `source`")));
                }
            }
        }
        ColumnType::Pattern => {
            let pat = str_param(p, "pattern")
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .ok_or_else(|| bad(ID, "a pattern column needs `pattern`, a regular expression such as P12513-\\w+-\\d{4}"))?;
            compile_pattern(pat).map_err(|m| bad(ID, format!("pattern {m}")))?;
            pattern = Some(pat.to_string());
        }
        ColumnType::Revision => {
            pattern = str_param(p, "pattern").map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
            if pattern.as_deref().is_some_and(|x| revision_terms(x).is_empty()) {
                return Err(bad(ID, "pattern: revision terms such as `0, A-Z, 1-99`"));
            }
        }
        ColumnType::Number => unit = str_param(p, "unit").map(str::trim).filter(|x| !x.is_empty()).map(str::to_string),
        ColumnType::Date | ColumnType::Person | ColumnType::Free => {}
    }

    // The Key flag: one per sheet, and only when the rows already hold unique, filled keys.
    if key {
        if let Some(other) = key_column(&d.wb, &sheet).filter(|c| !(c.column == at.col && c.header_row == at.row)) {
            return Err(bad(ID, format!("{sheet} already has a Key column ({}): clear its Key flag first", other.letter())));
        }
        let problems = key_problems(&d.wb, si, at);
        if !problems.is_empty() {
            return Err(bad(ID, format!("{} cannot be the Key column: {}", CellRef::new(at.row, at.col).a1(), problems.join("; "))));
        }
    }

    let stored_editors = editors.to_json();
    let draft = TrackerColumn {
        id: String::new(),
        sheet: sheet.clone(),
        column: at.col,
        header_row: at.row,
        header: d.wb.sheet(si).and_then(|x| x.cell(at)).map(|c| c.value.display()).unwrap_or_default(),
        kind,
        values: values.clone(),
        source: source.clone(),
        pattern: pattern.clone(),
        unit: unit.clone(),
        editors: editors.clone(),
        key,
    };
    let invalid = existing_invalid(&d.wb, si, &draft);

    let id = edit(s, |cx| {
        let mut cols = placed(&cx.wb);
        // Setting a column that is already guarded replaces its guard.
        let existing = cols.iter().position(|(_, sh, c)| sh.eq_ignore_ascii_case(&sheet) && c.col == at.col);
        if existing.is_none() && cols.len() >= MAX_COLUMNS {
            return Err(bad(ID, format!("a workbook takes at most {MAX_COLUMNS} guarded columns")));
        }
        let id = match existing {
            Some(i) => cols.remove(i).0.id,
            None => next_id(&cx.wb),
        };
        let mut st = Stored {
            id: id.clone(),
            kind,
            values: values.clone(),
            source: source.clone(),
            pattern: pattern.clone(),
            unit: unit.clone(),
            editors: stored_editors,
            key,
        };
        if source.is_some() {
            st.values = Vec::new();
        }
        cols.push((st, sheet.clone(), at));
        save(&mut cx.wb, &cols)?;
        // The validation: an old one of ours on this column goes, the new one comes first.
        let sh = cx.sheet_mut(si)?;
        sh.validations.retain(|v| !is_ours(v, at.col));
        if let Some(v) = validation(&draft) {
            sh.validations.insert(0, v);
        }
        Ok(id)
    })?;
    let note = if editors.is_restricted() {
        "The editors list is enforced by the office server, in a shared workbook. An unshared workbook has no sign-in, so it checks the type only."
    } else {
        ""
    };
    Ok(json!({
        "id": id, "sheet": sheet, "column": col_to_letters(at.col), "headerRow": at.row + 1, "type": kind.name(), "key": key,
        "editorsEnforced": false, "existingInvalid": invalid, "note": note,
    }))
}

/// Why the cells below `header` cannot be a Key column: duplicates and blanks, with their rows.
fn key_problems(wb: &Workbook, si: usize, header: CellRef) -> Vec<String> {
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    let Some(used) = sh.cells.used_range() else { return Vec::new() };
    let last = used.end.row;
    if last <= header.row {
        return Vec::new();
    }
    let mut filled_rows = std::collections::BTreeSet::new();
    let mut keys: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut shown: HashMap<String, String> = HashMap::new();
    let area = RangeRef::new(CellRef::new(header.row + 1, 0), CellRef::new(last, used.end.col));
    for (at, c) in sh.cells.iter_range(area).take(MAX_SCAN) {
        if c.value.is_empty() && c.formula.is_none() {
            continue;
        }
        if at.col == header.col {
            let k = key_of(&c.value);
            if !k.is_empty() {
                shown.entry(k.clone()).or_insert_with(|| value_text(&c.value).trim().to_string());
                keys.entry(k).or_default().push(at.row);
                filled_rows.insert(at.row);
            }
        } else {
            filled_rows.insert(at.row);
        }
    }
    let keyed: std::collections::BTreeSet<u32> = keys.values().flatten().copied().collect();
    let blanks: Vec<u32> = filled_rows.difference(&keyed).copied().collect();
    let mut out = Vec::new();
    for (k, rows) in keys.iter().filter(|(_, r)| r.len() > 1).take(LISTED) {
        let list: Vec<String> = rows.iter().take(LISTED).map(|r| (r + 1).to_string()).collect();
        out.push(format!("\"{}\" is in rows {}", shown.get(k).map_or(k.as_str(), String::as_str), list.join(", ")));
    }
    if !blanks.is_empty() {
        let list: Vec<String> = blanks.iter().take(LISTED).map(|r| (r + 1).to_string()).collect();
        out.push(format!("blank in rows {}", list.join(", ")));
    }
    out
}

/// Cells that already break the rule (they are left as they are; Circle Invalid Data shows them).
fn existing_invalid(wb: &Workbook, si: usize, col: &TrackerColumn) -> Vec<String> {
    let Some(sh) = wb.sheet(si) else { return Vec::new() };
    let range = RangeRef::new(CellRef::new(col.header_row + 1, col.column), CellRef::new(MAX_ROWS - 1, col.column));
    let mut out = Vec::new();
    // The list is read once; a range-sourced list would otherwise be read for every cell.
    let mut probe = col.clone();
    probe.values = allowed_values(wb, col);
    probe.source = None;
    for (at, c) in sh.cells.iter_range(range).take(MAX_SCAN) {
        let e = Edit {
            sheet: col.sheet.clone(),
            at,
            value: c.value.clone(),
            formula: c.formula.is_some(),
            num_fmt: wb.styles.get(c.style).num_fmt.as_str().to_string(),
            old: Value::Empty,
        };
        let bad_type = matches!(check_type(wb, &probe, &e, None), Err(_) | Ok(Some(_)));
        if bad_type {
            out.push(at.a1());
            if out.len() >= LISTED {
                break;
            }
        }
    }
    out
}

fn absolute(r: RangeRef) -> String {
    let a = |c: CellRef| format!("${}${}", col_to_letters(c.col), c.row + 1);
    if r.is_single() { a(r.start) } else { format!("{}:{}", a(r.start), a(r.end)) }
}

fn is_ours(v: &Validation, col: u32) -> bool {
    v.error_title == RULE_TITLE && v.ranges.iter().any(|r| r.start.col == col && r.end.col == col)
}

/// The validation a column's type adds, so that Excel shows the drop-down and Circle Invalid Data works.
fn validation(col: &TrackerColumn) -> Option<Validation> {
    let range = RangeRef::new(CellRef::new(col.header_row + 1, col.column), CellRef::new(MAX_ROWS - 1, col.column));
    let base = Validation {
        ranges: vec![range],
        error_title: RULE_TITLE.into(),
        error_style: ErrorStyle::Stop,
        show_error: true,
        allow_blank: true,
        ..Validation::default()
    };
    match col.kind {
        ColumnType::Status => {
            let f1 = match &col.source {
                Some(src) => format!("={src}"),
                None => format!("\"{}\"", col.values.join(",")),
            };
            Some(Validation {
                kind: ValidationKind::List,
                f1,
                in_cell_dropdown: true,
                error_message: format!(
                    "{} must be one of: {}",
                    col.name(),
                    if col.source.is_some() { "the values in the list".into() } else { col.values.join(", ") }
                ),
                ..base
            })
        }
        ColumnType::Date => Some(Validation {
            kind: ValidationKind::Date,
            op: gridcraft_model::CfOperator::GreaterOrEqual,
            f1: "1".into(),
            error_message: format!("{} must be a date", col.name()),
            ..base
        }),
        ColumnType::Number => Some(Validation {
            kind: ValidationKind::Decimal,
            op: gridcraft_model::CfOperator::Between,
            f1: "-1E+15".into(),
            f2: Some("1E+15".into()),
            error_message: format!(
                "{} must be a number{}",
                col.name(),
                col.unit.as_deref().filter(|u| !u.is_empty()).map_or(String::new(), |u| format!(" in {u}"))
            ),
            ..base
        }),
        _ => None,
    }
}

fn clear_column(s: &mut Session, p: &Json) -> Result<Json> {
    const ID: &str = "tracker.clearColumn";
    let si = target_sheet(s, p)?;
    let d = s.doc()?;
    let at = locate(&d.wb, si, p, ID)?;
    let sheet = d.wb.sheet(si).map(|x| x.name.clone()).unwrap_or_default();
    let mut cols = placed(&d.wb);
    let Some(i) = cols.iter().position(|(_, sh, c)| sh.eq_ignore_ascii_case(&sheet) && c.col == at.col) else {
        return Ok(json!({"cleared": false}));
    };
    cols.remove(i);
    edit(s, |cx| {
        save(&mut cx.wb, &cols)?;
        cx.sheet_mut(si)?.validations.retain(|v| !is_ours(v, at.col));
        Ok(())
    })?;
    Ok(json!({"cleared": true, "sheet": sheet, "column": col_to_letters(at.col)}))
}

fn list_columns(s: &mut Session, p: &Json) -> Result<Json> {
    let d = s.doc()?;
    let only = match p.get("sheet") {
        None | Some(Json::Null) => None,
        Some(_) => Some(d.wb.sheet(target_sheet(s, p)?).map(|x| x.name.clone()).unwrap_or_default()),
    };
    let cols: Vec<TrackerColumn> =
        tracker_columns(&d.wb).into_iter().filter(|c| only.as_ref().is_none_or(|n| c.sheet.eq_ignore_ascii_case(n))).collect();
    let keys: serde_json::Map<String, Json> = cols.iter().filter(|c| c.key).map(|c| (c.sheet.clone(), Json::String(c.letter()))).collect();
    Ok(json!({"columns": cols.iter().map(TrackerColumn::to_json).collect::<Vec<_>>(), "key": keys}))
}

#[cfg(test)]
mod tests;
