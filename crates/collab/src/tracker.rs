//! The office server's side of guarded tracker columns (Data ▸ Tracker Column…): the check that
//! runs in the step that orders each edit, so two people cannot both pass it.
//!
//! The definitions are not mirrored in a file of their own: they are in the workbook (hidden
//! defined names, `gridcraft_engine::cmd::dex::tracker`), and the server's copy of the workbook is
//! the mirror, ordered with every edit. What the server adds is the person: who may edit a
//! column, and the People list for Person columns.
//!
//! **For features built on this** (watch a row by key, status summaries, keyed compare):
//! [`Server::tracker_key_column`](crate::server::Server::tracker_key_column) and
//! [`Server::tracker_status_columns`](crate::server::Server::tracker_status_columns) read a shared
//! workbook's Key column and guarded Status-list columns (with their allowed values), and
//! [`key_column`] and [`status_columns`] read them from any [`Workbook`], such as a version
//! the server has open.

use std::collections::BTreeMap;

use gridcraft_engine::cmd::dex::tracker as engine;
pub use gridcraft_engine::cmd::dex::tracker::{
    Actor, ColumnType, Editors, Person, Refusal, StatusColumn, TrackerColumn, key_column, status_columns, tracker_columns,
};
use gridcraft_engine::core::{CellRef, Value};
use gridcraft_engine::model::Workbook;

use crate::patch::{self, WbPatch};

/// What the server did with a patch.
#[derive(Debug, Default)]
pub struct Checked {
    /// The patch to order: refused cells taken out, spellings corrected.
    pub patch: WbPatch,
    /// The edits refused, each with the rule that refused it.
    pub refused: Vec<Refusal>,
    /// How many cells were stored in the list's spelling.
    pub adjusted: usize,
}

/// Checks the cells `patch` changes against the guarded columns of `wb`, the workbook before it.
/// `admin`: the person is an administrator. `people`: the server's People list.
pub fn check_patch(wb: &Workbook, mut patch: WbPatch, user: &str, admin: bool, people: &[Person]) -> Checked {
    let columns = tracker_columns(wb);
    if columns.is_empty() {
        return Checked { patch, ..Checked::default() };
    }
    let who = Actor { user, admin };
    let mut edits: Vec<engine::Edit> = Vec::new();
    // Where each edit is in the patch, to take it out or correct it.
    let mut places: Vec<(usize, usize)> = Vec::new();
    for (si, sp) in patch.sheets.iter().enumerate() {
        let Some(sheet) = wb.sheets.iter().find(|s| s.name == sp.name) else { continue };
        for (ci, ch) in sp.cells.iter().enumerate() {
            let at = CellRef::new(ch.r, ch.c);
            if !columns.iter().any(|c| c.sheet == sp.name && c.column == at.col && at.row > c.header_row) {
                continue;
            }
            let old = sheet.cells.get(at);
            let (old_value, old_formula) =
                (old.map(|c| c.value.clone()).unwrap_or_default(), old.and_then(|c| c.formula.as_ref().map(|f| f.text.clone())));
            let (new_value, new_formula) = match &ch.cell {
                Some(n) => (n.v.clone(), n.f.as_ref().map(|f| f.text.clone())),
                None => (Value::Empty, None),
            };
            // A formula whose text is unchanged only had its value recalculated; a cell that
            // holds what it held changed only its format.
            if new_formula.is_some() && new_formula == old_formula {
                continue;
            }
            if new_formula.is_none() && old_formula.is_none() && new_value == old_value {
                continue;
            }
            edits.push(engine::Edit {
                sheet: sp.name.clone(),
                at,
                value: new_value,
                formula: new_formula.is_some(),
                num_fmt: ch.cell.as_ref().and_then(|n| n.s.as_ref()).map(|s| s.num_fmt.as_str().to_string()).unwrap_or_default(),
                old: old_value,
            });
            places.push((si, ci));
        }
    }
    let mut out = Checked::default();
    if !edits.is_empty() {
        let outcomes = engine::check_edits(wb, &edits, Some(&who), Some(people));
        let mut drop: Vec<(usize, usize)> = Vec::new();
        for (o, &(si, ci)) in outcomes.into_iter().zip(&places) {
            match o {
                engine::Outcome::Accept => {}
                engine::Outcome::Adjust(v) => {
                    if let Some(cell) = patch.sheets.get_mut(si).and_then(|s| s.cells.get_mut(ci)).and_then(|c| c.cell.as_mut()) {
                        cell.v = v;
                        out.adjusted += 1;
                    }
                }
                engine::Outcome::Refuse(r) => {
                    out.refused.push(r);
                    drop.push((si, ci));
                }
            }
        }
        for (si, sp) in patch.sheets.iter_mut().enumerate() {
            let mut ci = 0;
            sp.cells.retain(|_| {
                let keep = !drop.contains(&(si, ci));
                ci += 1;
                keep
            });
        }
    }
    // The rules of a restricted column are changed only by the people who may edit it.
    if patch.fields.contains_key("names") && !rules_may_change(wb, &patch, &who) {
        patch.fields.remove("names");
        out.refused.push(Refusal {
            sheet: String::new(),
            cell: String::new(),
            rule: format!("Only the people who may edit a guarded column may change its rules — refused by {}", engine::RULE_TITLE),
            kind: "editors".into(),
            old: String::new(),
            new: String::new(),
        });
    }
    out.patch = patch;
    out
}

/// Whether applying the patch leaves the rules of every column this person may not edit as they were.
fn rules_may_change(wb: &Workbook, patch: &WbPatch, who: &Actor) -> bool {
    let restricted: BTreeMap<String, TrackerColumn> =
        tracker_columns(wb).into_iter().filter(|c| c.editors.is_restricted() && !engine::may_edit(c, who)).map(|c| (c.id.clone(), c)).collect();
    if restricted.is_empty() {
        return true;
    }
    let mut next = wb.clone();
    if patch::apply(&mut next, patch).is_err() {
        return true;
    }
    let before = engine::stored_rules(wb);
    let after = engine::stored_rules(&next);
    restricted.keys().all(|id| before.get(id) == after.get(id))
}
