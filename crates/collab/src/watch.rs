//! Watch a row (Dexterity Sheets): follow one item of a tracker by its Key value and be told
//! when someone else changes it.
//!
//! - `watches/<person>.json` on the office server: each watch is a workbook id, a sheet and the
//!   item's Key value (`tracker::key_column`, Data > Tracker Column). Never a row number, so
//!   sorting, inserting and deleting rows cannot break a watch.
//! - The server asks [`Store::observe`] about every edit in the step that orders it, at the place
//!   mentions are found. It finds each watched item by its key in the workbook before and after
//!   the edit and compares that row with itself, so a row that only moved (a sort) says nothing.
//!   Only workbooks and sheets that have a watch are looked at, and only when the edit touches
//!   that sheet: the work is bounded by the key column of those sheets.
//! - A changed cell is one notice for the item, whatever the number of cells in the edit. A
//!   changed Key value is notified, and the watch follows the new value. A deleted row (or sheet)
//!   is one "item removed" notice and the watch ends. The person's own edits never notify, but
//!   still move the watch with the item.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use gridcraft_engine::core::{CellRef, col_to_letters};
use gridcraft_engine::model::{Sheet, Workbook};
use serde::{Deserialize, Serialize};

use crate::patch::{Slot, WbPatch};
use crate::{Result, server, tracker};

/// Most items one person watches.
pub const WATCHES_MAX: usize = 500;
/// Most rows of a key column read to find the watched items.
const ROWS_MAX: u32 = 200_000;
/// Most changed cells named in one notice.
const SHOWN: usize = 3;
/// Longest value quoted in a notice (characters).
const VALUE_MAX: usize = 40;

/// One watched item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// The watcher's account in lower case.
    pub user: String,
    pub book: String,
    pub sheet: String,
    /// The item's Key value as the sheet spells it.
    pub key: String,
    pub since: i64,
}

/// What the server should tell a watcher about an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The watcher's account in lower case.
    pub user: String,
    pub sheet: String,
    /// The first changed cell (`B4`); empty for a removed item.
    pub cell: String,
    /// `Line 6"-P-1023 · Status Open → IFC`; the editor's name is added by the notice.
    pub text: String,
    pub removed: bool,
}

/// Every person's watches, indexed by workbook.
#[derive(Default)]
pub struct Store {
    dir: PathBuf,
    by_book: HashMap<String, Vec<Entry>>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct File {
    user: String,
    watches: Vec<Entry>,
}

/// A key as it is compared: trimmed, case ignored.
pub fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

fn path_of(dir: &Path, user: &str) -> PathBuf {
    dir.join(format!("{}.json", server::user_file(user)))
}

impl Store {
    /// Reads every person's file in `<server dir>/watches` (none when the folder is missing).
    pub fn load(server_dir: &Path) -> Store {
        let dir = server_dir.join("watches");
        let mut by_book: HashMap<String, Vec<Entry>> = HashMap::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let Some(f) = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()) else { continue };
                for mut w in f.watches {
                    w.user.clone_from(&f.user);
                    by_book.entry(w.book.clone()).or_default().push(w);
                }
            }
        }
        Store { dir, by_book }
    }

    /// `user`'s watches, oldest first.
    pub fn of(&self, user: &str) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.by_book.values().flatten().filter(|e| e.user == user).cloned().collect();
        v.sort_by(|a, b| (a.since, &a.book, &a.sheet, &a.key).cmp(&(b.since, &b.book, &b.sheet, &b.key)));
        v
    }

    /// Whether any person watches something in the workbook.
    pub fn has_book(&self, book: &str) -> bool {
        self.by_book.get(book).is_some_and(|v| !v.is_empty())
    }

    fn save(&self, user: &str) -> Result<()> {
        let watches = self.of(user);
        let path = path_of(&self.dir, user);
        if watches.is_empty() {
            let _ = fs::remove_file(&path);
            return Ok(());
        }
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        server::write_atomic(&path, &serde_json::to_vec_pretty(&File { user: user.to_string(), watches })?)
    }

    /// Adds a watch. `false`: the person already watches it.
    pub fn add(&mut self, e: Entry) -> Result<bool> {
        let list = self.by_book.entry(e.book.clone()).or_default();
        if list.iter().any(|x| x.user == e.user && x.sheet == e.sheet && norm(&x.key) == norm(&e.key)) {
            return Ok(false);
        }
        let user = e.user.clone();
        list.push(e);
        self.save(&user)?;
        Ok(true)
    }

    /// Takes a watch away. `false`: there was none.
    pub fn remove(&mut self, user: &str, book: &str, sheet: &str, key: &str) -> Result<bool> {
        let Some(list) = self.by_book.get_mut(book) else { return Ok(false) };
        let before = list.len();
        list.retain(|x| !(x.user == user && x.sheet.eq_ignore_ascii_case(sheet) && norm(&x.key) == norm(key)));
        let gone = list.len() != before;
        if list.is_empty() {
            self.by_book.remove(book);
        }
        if gone {
            self.save(user)?;
        }
        Ok(gone)
    }

    /// Compares the workbook before and after the edit `patch` (made by `editor`) at every watched
    /// item of the book: what to tell each watcher, with the watches moved to follow their items
    /// (a changed key, a renamed sheet) and ended for items that are gone. `can_open` says whether
    /// a watcher may still open the workbook; those who can't are left alone.
    pub fn observe(
        &mut self,
        book: &str,
        old: &Workbook,
        new: &Workbook,
        patch: &WbPatch,
        editor: &str,
        can_open: &dyn Fn(&str) -> bool,
    ) -> Vec<Event> {
        let Some(entries) = self.by_book.get(book) else { return Vec::new() };
        let mut events = Vec::new();
        let mut next: Vec<Entry> = Vec::with_capacity(entries.len());
        let mut dirty: Vec<String> = Vec::new();
        let mut old_rows: HashMap<String, Option<Rows>> = HashMap::new();
        let mut new_rows: HashMap<String, Option<Rows>> = HashMap::new();
        for e in entries {
            let mut keep = e.clone();
            match follow(e, old, new, patch, &mut old_rows, &mut new_rows) {
                Outcome::Same => {}
                Outcome::Moved { sheet, key, changes } => {
                    keep.sheet.clone_from(&sheet);
                    keep.key.clone_from(&key);
                    if (keep.sheet != e.sheet || keep.key != e.key) && !dirty.contains(&e.user) {
                        dirty.push(e.user.clone());
                    }
                    if !changes.is_empty() && e.user != editor && can_open(&e.user) {
                        events.push(Event {
                            user: e.user.clone(),
                            sheet,
                            cell: changes[0].cell.clone(),
                            text: describe(&key, &changes),
                            removed: false,
                        });
                    }
                }
                Outcome::Gone => {
                    if !dirty.contains(&e.user) {
                        dirty.push(e.user.clone());
                    }
                    if e.user != editor && can_open(&e.user) {
                        events.push(Event {
                            user: e.user.clone(),
                            sheet: e.sheet.clone(),
                            cell: String::new(),
                            text: format!("{} · item removed", e.key),
                            removed: true,
                        });
                    }
                    continue;
                }
            }
            next.push(keep);
        }
        if next.len() != entries.len() || !dirty.is_empty() {
            if next.is_empty() {
                self.by_book.remove(book);
            } else {
                self.by_book.insert(book.to_string(), next);
            }
            for u in dirty {
                if let Err(e) = self.save(&u) {
                    log::warn!("watches of {u}: {e}");
                }
            }
        }
        events
    }
}

/// One changed cell of a watched row.
struct Change {
    cell: String,
    header: String,
    old: String,
    new: String,
}

enum Outcome {
    /// Not touched by the edit, or not found (a missing key column leaves the watch as it is).
    Same,
    /// Still there: where it is now, with what changed in it.
    Moved { sheet: String, key: String, changes: Vec<Change> },
    /// The row (or its sheet) is gone.
    Gone,
}

/// The key column of a sheet and where each key is.
struct Rows {
    column: u32,
    header_row: u32,
    at: HashMap<String, u32>,
}

fn rows_of(wb: &Workbook, sheet: &str) -> Option<Rows> {
    let kc = tracker::key_column(wb, sheet)?;
    let sh = wb.sheet(wb.sheet_index(sheet)?)?;
    let last = sh.used_range()?.end.row.min(kc.header_row.saturating_add(ROWS_MAX));
    let mut at = HashMap::new();
    for r in kc.header_row + 1..=last {
        if let Some(c) = sh.cell(CellRef::new(r, kc.column)) {
            let k = norm(&c.value.display());
            if !k.is_empty() {
                at.entry(k).or_insert(r);
            }
        }
    }
    Some(Rows { column: kc.column, header_row: kc.header_row, at })
}

/// The row (0-based, as the model counts) of the item whose Key value is `key` on `sheet` now.
/// `None`: the sheet has no Key column or no such item. Used by the My trackers summary.
pub fn row_of(wb: &Workbook, sheet: &str, key: &str) -> Option<u32> {
    rows_of(wb, sheet)?.at.get(&norm(key)).copied()
}

/// The name `sheet` has after the edit (`None`: the edit removed it).
fn sheet_after(patch: &WbPatch, new: &Workbook, sheet: &str) -> Option<String> {
    let name = match &patch.structure {
        Some(st) => st.slots.iter().find_map(|s| match s {
            Slot::Existing { from, name } if from == sheet => Some(name.clone()),
            _ => None,
        })?,
        None => sheet.to_string(),
    };
    new.sheet_index(&name).and_then(|i| new.sheet(i)).map(|s| s.name.clone())
}

fn follow(
    e: &Entry,
    old: &Workbook,
    new: &Workbook,
    patch: &WbPatch,
    old_rows: &mut HashMap<String, Option<Rows>>,
    new_rows: &mut HashMap<String, Option<Rows>>,
) -> Outcome {
    // The old sheet may not be there at all (the watch outlived it): nothing to compare with.
    let Some(osi) = old.sheet_index(&e.sheet) else { return Outcome::Same };
    let Some(after) = sheet_after(patch, new, &old.sheet(osi).map(|s| s.name.clone()).unwrap_or_default()) else { return Outcome::Gone };
    let touched = patch.structure.is_some() || patch.sheets.iter().any(|s| s.name == after && !s.cells.is_empty());
    if !touched {
        return Outcome::Same;
    }
    let Some(orows) = old_rows.entry(e.sheet.clone()).or_insert_with(|| rows_of(old, &e.sheet)).as_ref() else { return Outcome::Same };
    let Some(&r_old) = orows.at.get(&norm(&e.key)) else { return Outcome::Same };
    let Some(nrows) = new_rows.entry(after.clone()).or_insert_with(|| rows_of(new, &after)).as_ref() else { return Outcome::Same };
    let (Some(osh), Some(nsh)) = (old.sheet(osi), new.sheet(new.sheet_index(&after).unwrap_or(usize::MAX))) else { return Outcome::Same };
    let header = |c: u32| {
        let h = nsh.cell(CellRef::new(nrows.header_row, c)).map(|x| x.value.display()).unwrap_or_default();
        if h.trim().is_empty() { col_to_letters(c) } else { h.trim().to_string() }
    };
    if let Some(&r_new) = nrows.at.get(&norm(&e.key)) {
        let key = nsh.cell(CellRef::new(r_new, nrows.column)).map(|c| c.value.display()).unwrap_or_else(|| e.key.clone());
        return Outcome::Moved { sheet: after, key: key.trim().to_string(), changes: row_changes(osh, r_old, nsh, r_new, &header) };
    }
    // The key is not there any more. Its cell now holds a value that no row had before: the key
    // was edited and the watch follows it. Anything else (the row deleted, the cell cleared, a
    // neighbour's key shifted into its place) ends the watch.
    let now = nsh.cell(CellRef::new(r_old, nrows.column)).map(|c| c.value.display()).unwrap_or_default();
    let now = now.trim().to_string();
    if !now.is_empty() && !orows.at.contains_key(&norm(&now)) && nrows.at.get(&norm(&now)) == Some(&r_old) {
        let key_cell = CellRef::new(r_old, nrows.column).to_string();
        let mut changes = vec![Change { cell: key_cell.clone(), header: header(nrows.column), old: e.key.clone(), new: now.clone() }];
        changes.extend(row_changes(osh, r_old, nsh, r_old, &header).into_iter().filter(|c| c.cell != key_cell));
        return Outcome::Moved { sheet: after, key: now, changes };
    }
    Outcome::Gone
}

/// The cells of row `r_old` of `old` that differ from row `r_new` of `new`. A formula with the
/// same text on both sides only recalculated, so it is not a change (and a sort that moves a
/// formula's row changes its text but not what it shows).
fn row_changes(old: &Sheet, r_old: u32, new: &Sheet, r_new: u32, header: &dyn Fn(u32) -> String) -> Vec<Change> {
    let last = old.used_range().map_or(0, |r| r.end.col).max(new.used_range().map_or(0, |r| r.end.col));
    let mut out = Vec::new();
    for c in 0..=last {
        let (o, n) = (old.cell(CellRef::new(r_old, c)), new.cell(CellRef::new(r_new, c)));
        let (ov, nv) = (o.map(|x| x.value.display()).unwrap_or_default(), n.map(|x| x.value.display()).unwrap_or_default());
        if ov == nv {
            continue;
        }
        if let (Some(of), Some(nf)) = (o.and_then(|x| x.formula.as_ref()), n.and_then(|x| x.formula.as_ref()))
            && of.text == nf.text
        {
            continue;
        }
        out.push(Change { cell: CellRef::new(r_new, c).to_string(), header: header(c), old: ov, new: nv });
    }
    out
}

fn quote(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return "(blank)".into();
    }
    if s.chars().count() > VALUE_MAX { s.chars().take(VALUE_MAX - 1).chain(['…']).collect() } else { s.to_string() }
}

/// `Line 6"-P-1023 · Status Open → IFC` (the first few cells, then how many more).
fn describe(key: &str, changes: &[Change]) -> String {
    let mut parts: Vec<String> = changes.iter().take(SHOWN).map(|c| format!("{} {} → {}", c.header, quote(&c.old), quote(&c.new))).collect();
    if changes.len() > SHOWN {
        parts.push(format!("and {} more", changes.len() - SHOWN));
    }
    format!("{key} · {}", parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_compare_without_case_or_edge_spaces() {
        assert_eq!(norm("  Line 6\"-P-1023 "), norm("line 6\"-p-1023"));
    }

    #[test]
    fn a_long_value_is_cut_and_a_blank_is_named() {
        assert_eq!(quote("  "), "(blank)");
        assert!(quote(&"x".repeat(200)).chars().count() <= VALUE_MAX);
    }

    #[test]
    fn many_changes_name_the_first_few() {
        let c = |i: usize| Change { cell: format!("B{i}"), header: format!("H{i}"), old: "a".into(), new: "b".into() };
        let all: Vec<Change> = (1..=5).map(c).collect();
        let t = describe("K-1", &all);
        assert!(t.starts_with("K-1 · H1 a → b"), "{t}");
        assert!(t.ends_with("and 2 more"), "{t}");
    }
}
