//! Review ▸ Changes Since Issue: what changed in this sheet since an issued baseline.
//!
//! The baseline is an earlier copy of the same table (a version the office server kept as issued,
//! which the app fetches and hands over as a file, or any saved file the person picks). It is
//! compared with the current sheet on a key column by the shared keyed diff
//! ([`super::keyed::keyed_diff`]): rows only in the current sheet are **added**, rows only in the
//! baseline are **removed**, and cells that differ in rows both hold are **changed**. Values
//! compare as written; nothing is converted.
//!
//! A key that was edited shows as one removed row and one added row. When every compared column
//! of the two rows is identical the result adds a "possibly renamed" hint to both; the rows are
//! never merged, because only the person knows whether it is the same item.
//!
//! `review.changesSinceIssueSheet` writes a copy of the sheet with a Δ column (New / Changed:
//! columns / Deleted) whose header states the baseline's label and time, ready for the client
//! export.

use std::collections::HashMap;
use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{Sheet, SheetUid, StyleId};
use serde_json::{Value as Json, json};

use super::keyed::{self, KeyedDiff, Loaded, Table};
use super::{CommandSpec, Result, Session, always, bad, cmd, edit, has_doc, str_param};

const ID: &str = "review.changesSinceIssue";
const SHEET_ID: &str = "review.changesSinceIssueSheet";
/// Longest name Excel allows for a sheet.
const SHEET_NAME_MAX: usize = 31;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "review.changesSinceIssue",
            "Changes Since Issue",
            ["Review", "Changes"],
            None,
            "{baseline: path.xlsx | path.csv | {file, sheet?, range?} (the issued copy; in the app also {version: id} or \"issued\" for a version the server holds), baselineLabel?: \"Rev B · IFC · 4 Dec\", baselineTime?: text, current?: range (default the active sheet), key: header | {baseline, current}, columns?: [baseline header], map?: {baseline header: current header | null}, headerRow?: n | {baseline, current}, limit?: 5000, show?: true (open the window)} → {baseline, current, key, counts: {added, removed, changedRows, changedCells, unchanged, possiblyRenamed}, added: [{key, row, cell, possiblyRenamedFrom?: [key]}], removed: [{key, row, possiblyRenamedTo?: [key]}], changed: [{key, column, baseline, current, row, cell}], possiblyRenamed: [{from, to, fromRow, toRow, cell}], truncated}",
            always,
            changes_since_issue
        ),
        cmd!(
            noundo "review.changesSinceIssueSheet",
            "Changes Since Issue to Sheet",
            ["Review", "Changes"],
            None,
            "{…the review.changesSinceIssue parameters, sheet?: new sheet name} → {sheet, deltaColumn, header, added, changedRows, deleted} — writes a copy of the sheet with a Δ column (New / Changed: columns / Deleted) whose header names the baseline label and time; rows removed since the baseline are appended at the end marked Deleted",
            has_doc,
            changes_to_sheet
        ),
    ]
}

/// One removed row that looks like an added row whose key was edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    /// Index into [`KeyedDiff::only_left`] (the removed rows).
    pub removed: usize,
    /// Index into [`KeyedDiff::only_right`] (the added rows).
    pub added: usize,
}

/// Pairs each removed row with every added row whose compared columns are all identical (trimmed,
/// exactly). A row with nothing in its other columns pairs with nothing: an empty match says
/// nothing about a rename. The pairs are hints only.
pub fn possibly_renamed(baseline: &Table, current: &Table, diff: &KeyedDiff) -> Vec<Rename> {
    let others: Vec<(usize, usize)> = diff.pairing.pairs.clone();
    if others.is_empty() {
        return Vec::new();
    }
    let by_row = |t: &Table| -> HashMap<u32, usize> { t.rows.iter().enumerate().map(|(i, r)| (r.row, i)).collect() };
    let (lrows, rrows) = (by_row(baseline), by_row(current));
    let sig = |t: &Table, row: u32, side: usize, idx: &HashMap<u32, usize>| -> Option<Vec<String>> {
        let r = t.rows.get(*idx.get(&row)?)?;
        let v: Vec<String> =
            others.iter().map(|p| r.cells.get(if side == 0 { p.0 } else { p.1 }).map(|c| c.trim().to_string()).unwrap_or_default()).collect();
        v.iter().any(|c| !c.is_empty()).then_some(v)
    };
    let mut added: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for (i, k) in diff.only_right.iter().enumerate() {
        if let Some(s) = sig(current, k.row, 1, &rrows) {
            added.entry(s).or_default().push(i);
        }
    }
    let mut out = Vec::new();
    for (i, k) in diff.only_left.iter().enumerate() {
        let Some(s) = sig(baseline, k.row, 0, &lrows) else { continue };
        for a in added.get(&s).into_iter().flatten() {
            out.push(Rename { removed: i, added: *a });
        }
    }
    out
}

/// The Δ column's text for each current row (by sheet row number): `New`, or `Changed: A, B`
/// naming the current sheet's headers in column order. Unchanged rows have none.
pub fn delta_by_row(diff: &KeyedDiff) -> HashMap<u32, String> {
    let mut out: HashMap<u32, String> = HashMap::new();
    for k in &diff.only_right {
        out.insert(k.row, "New".into());
    }
    let mut changed: Vec<(u32, usize, String)> = diff.changed.iter().map(|c| (c.right_row, c.right_col, c.right_column.clone())).collect();
    changed.sort();
    changed.dedup();
    let mut names: HashMap<u32, Vec<String>> = HashMap::new();
    for (row, _, name) in changed {
        names.entry(row).or_default().push(name);
    }
    for (row, n) in names {
        out.insert(row, format!("Changed: {}", n.join(", ")));
    }
    out
}

/// The Δ column header: names the baseline and when it was issued.
pub fn delta_header(label: &str, time: &str) -> String {
    let (label, time) = (label.trim(), time.trim());
    match (label.is_empty(), time.is_empty()) {
        (_, false) => format!("Δ since {label} ({time})"),
        (_, true) => format!("Δ since {label} (time not recorded)"),
    }
}

struct Run {
    baseline: Loaded,
    current: Loaded,
    diff: KeyedDiff,
    label: String,
    time: String,
}

/// Translates the parameters (baseline / current) to the keyed diff's (left / right), loads both
/// sides and compares.
fn prepare(s: &Session, p: &Json, id: &str) -> Result<Run> {
    if p.get("baseline").is_none_or(Json::is_null) {
        return Err(bad(
            id,
            "give the baseline: a saved copy of this table (a path to a CSV or XLSX file, or {file, sheet?, range?}) or, in the app, an issued version of a shared workbook. Example: {\"baseline\": \"Q:\\\\Issued\\\\Rev B.xlsx\", \"key\": \"Tag No\"}",
        ));
    }
    let mut q = serde_json::Map::new();
    q.insert("left".into(), p["baseline"].clone());
    q.insert("right".into(), p.get("current").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| json!("active")));
    let sides = |v: &Json| match v {
        Json::Object(o) => {
            let g = |k: &str| o.get(k).cloned().unwrap_or(Json::Null);
            Json::Object([("left".to_string(), g("baseline")), ("right".to_string(), g("current"))].into_iter().collect())
        }
        other => other.clone(),
    };
    for k in ["key", "columns", "map", "headerRow", "limit"] {
        if let Some(v) = p.get(k) {
            q.insert(k.into(), if k == "key" || k == "headerRow" { sides(v) } else { v.clone() });
        }
    }
    let q = Json::Object(q);
    if q.get("key").is_none_or(Json::is_null) {
        return Err(bad(
            id,
            "key is missing: name the key column's header (for example \"Tag No\"), the column whose value identifies a row in both copies",
        ));
    }
    let req = keyed::request(s, &q)?;
    let (mut baseline, current) = keyed::load_both(s, &q, (req.header_left, req.header_right))?;
    let label =
        str_param(p, "baselineLabel").map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).unwrap_or_else(|| baseline.table.label.clone());
    // Refusals name the baseline by its issue label, not by a temporary file.
    baseline.table.label = label.clone();
    let time = str_param(p, "baselineTime").unwrap_or("").trim().to_string();
    let diff = keyed::keyed_diff(&baseline.table, &current.table, &req.opts).map_err(|e| bad(id, e))?;
    Ok(Run { baseline, current, diff, label, time })
}

fn changes_since_issue(s: &mut Session, p: &Json) -> Result<Json> {
    let limit = keyed::limit_of(p)?;
    let r = prepare(s, p, ID)?;
    Ok(result_json(&r, limit))
}

fn result_json(r: &Run, limit: usize) -> Json {
    let d = &r.diff;
    let renames = possibly_renamed(&r.baseline.table, &r.current.table, d);
    let key_cell =
        |row: u32| r.current.in_workbook.then(|| keyed::cell_ref_text(&r.current.table.sheet, row, r.current.first_col + d.pairing.key.1 as u32));
    let mut added: Vec<Json> = d.only_right.iter().take(limit).map(|x| json!({"key": x.key, "row": x.row})).collect();
    for (a, x) in added.iter_mut().zip(&d.only_right) {
        if let Some(c) = key_cell(x.row) {
            a["cell"] = json!(c);
        }
    }
    let mut removed: Vec<Json> = d.only_left.iter().take(limit).map(|x| json!({"key": x.key, "row": x.row})).collect();
    for rn in &renames {
        if let Some(a) = added.get_mut(rn.added) {
            let from = d.only_left[rn.removed].key.clone();
            a.as_object_mut().map(|o| o.entry("possiblyRenamedFrom").or_insert_with(|| json!([])).as_array_mut().map(|v| v.push(json!(from))));
        }
        if let Some(x) = removed.get_mut(rn.removed) {
            let to = d.only_right[rn.added].key.clone();
            x.as_object_mut().map(|o| o.entry("possiblyRenamedTo").or_insert_with(|| json!([])).as_array_mut().map(|v| v.push(json!(to))));
        }
    }
    let changed: Vec<Json> = d
        .changed
        .iter()
        .take(limit)
        .map(|c| {
            let mut o = json!({"key": c.key, "column": c.right_column, "baselineColumn": c.column, "baseline": c.left, "current": c.right,
                               "baselineRow": c.left_row, "row": c.right_row});
            if r.current.in_workbook {
                o["cell"] = json!(keyed::cell_ref_text(&r.current.table.sheet, c.right_row, r.current.first_col + c.right_col as u32));
            }
            o
        })
        .collect();
    let rename_rows: Vec<Json> = renames
        .iter()
        .take(limit)
        .map(|rn| {
            let (a, b) = (&d.only_left[rn.removed], &d.only_right[rn.added]);
            let mut o = json!({"from": a.key, "to": b.key, "fromRow": a.row, "toRow": b.row, "hint": "possibly renamed: every other column matches"});
            if let Some(c) = key_cell(b.row) {
                o["cell"] = json!(c);
            }
            o
        })
        .collect();
    let (pairs, unpaired) = keyed::pairing_json(&r.baseline.table, &r.current.table, &d.pairing);
    let key_name = |t: &Table, i: usize| t.headers.get(i).map(|h| h.trim().to_string()).unwrap_or_default();
    let mut baseline = keyed::side_json(&r.baseline);
    baseline["label"] = json!(r.label);
    baseline["time"] = json!(r.time);
    json!({
        "baseline": baseline,
        "current": keyed::side_json(&r.current),
        "key": {"baseline": key_name(&r.baseline.table, d.pairing.key.0), "current": key_name(&r.current.table, d.pairing.key.1)},
        "pairs": pairs,
        "unpaired": unpaired,
        "counts": {"added": d.only_right.len(), "removed": d.only_left.len(), "changedRows": d.changed_rows(), "changedCells": d.changed.len(),
                   "unchanged": d.unchanged, "possiblyRenamed": renames.len()},
        "added": added,
        "removed": removed,
        "changed": changed,
        "possiblyRenamed": rename_rows,
        "truncated": d.only_left.len() > limit || d.only_right.len() > limit || d.changed.len() > limit,
    })
}

fn changes_to_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    let r = prepare(s, p, SHEET_ID)?;
    if !r.current.in_workbook {
        return Err(bad(SHEET_ID, "the Δ copy is made from a sheet of the open workbook: `current` must be a range of it, not a file"));
    }
    let header = delta_header(&r.label, &r.time);
    let deltas = delta_by_row(&r.diff);
    let wanted = str_param(p, "sheet").map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    let src_name = r.current.table.sheet.clone();
    let (added, changed_rows, deleted) = (r.diff.only_right.len(), r.diff.changed_rows(), r.diff.only_left.len());
    let header_row0 = r.current.header_row.saturating_sub(1);
    let (key_col, first_col) = (r.diff.pairing.key.1 as u32 + r.current.first_col, r.current.first_col);
    let deleted_rows: Vec<Vec<(u32, String)>> = r
        .diff
        .only_left
        .iter()
        .filter_map(|k| {
            let row = r.baseline.table.rows.iter().find(|x| x.row == k.row)?;
            let mut cells = vec![(key_col, k.key.clone())];
            for (lc, rc) in &r.diff.pairing.pairs {
                if let Some(t) = row.cells.get(*lc).filter(|t| !t.trim().is_empty()) {
                    cells.push((first_col + *rc as u32, t.clone()));
                }
            }
            Some(cells)
        })
        .collect();
    let (name, delta_col) = edit(s, |cx| {
        let idx = cx.wb.sheet_index(&src_name).ok_or_else(|| bad(SHEET_ID, format!("sheet `{src_name}` is gone")))?;
        let src: Arc<Sheet> = cx.wb.sheets.get(idx).cloned().ok_or_else(|| bad(SHEET_ID, "no such sheet"))?;
        let base = wanted.clone().unwrap_or_else(|| format!("{src_name} Δ"));
        let name = (1..)
            .map(|k| {
                let suffix = if k == 1 { String::new() } else { format!(" ({k})") };
                let keep = SHEET_NAME_MAX.saturating_sub(suffix.chars().count());
                format!("{}{suffix}", base.chars().take(keep).collect::<String>().trim_end())
            })
            .find(|n| cx.wb.sheet_index(n).is_none())
            .unwrap_or_else(|| base.clone());
        let mut sh = (*src).clone();
        // The copy is a sheet of its own. Objects that need workbook-wide ids and the table names
        // (which must stay unique) are left with the original: this copy is the data, for export.
        sh.uid = SheetUid::fresh();
        sh.name = name.clone();
        sh.tables.clear();
        sh.preserved = None;
        sh.charts.clear();
        sh.images.clear();
        sh.shapes.clear();
        sh.slicers.clear();
        sh.controls.clear();
        let used = src.used_range();
        let delta_col = used.map_or(0, |u| u.end.col + 1);
        let last_row = used.map_or(0, |u| u.end.row);
        let bold = cx.wb.styles.derive(StyleId::DEFAULT, |st| st.font.bold = true);
        sh.set_value(CellRef::new(header_row0, delta_col), Value::text(header.as_str()));
        sh.set_style(CellRef::new(header_row0, delta_col), bold);
        for (row, text) in &deltas {
            sh.set_value(CellRef::new(row.saturating_sub(1), delta_col), Value::text(text.as_str()));
        }
        // Rows removed since the baseline are not on the sheet: they follow the last row.
        for (n, cells) in deleted_rows.iter().enumerate() {
            let row0 = last_row + 1 + n as u32;
            for (col, text) in cells {
                sh.set_value(CellRef::new(row0, *col), Value::text(text.as_str()));
            }
            sh.set_value(CellRef::new(row0, delta_col), Value::text("Deleted"));
        }
        cx.wb.sheets.push(Arc::new(sh));
        cx.structural = true;
        Ok((name, delta_col))
    })?;
    Ok(json!({"sheet": name, "deltaColumn": gridcraft_core::col_to_letters(delta_col),
        "header": header, "added": added, "changedRows": changed_rows, "deleted": deleted}))
}

#[cfg(test)]
mod tests {
    use super::keyed::{Options, Row, keyed_diff};
    use super::*;

    fn table(label: &str, headers: &[&str], rows: &[Vec<String>]) -> Table {
        Table {
            label: label.into(),
            sheet: "S".into(),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            rows: rows.iter().enumerate().map(|(i, r)| Row { row: i as u32 + 2, cells: r.clone() }).collect(),
        }
    }

    fn opts() -> Options {
        Options { key_left: "Tag".into(), key_right: "Tag".into(), ..Options::default() }
    }

    fn base(n: usize) -> Vec<Vec<String>> {
        (0..n).map(|i| vec![format!("P-{i:03}"), format!("{}\"", 2 + i % 6), format!("S{}", i % 4)]).collect()
    }

    /// A hundred-row baseline; the current copy adds two rows, drops one and edits three cells in
    /// two rows: two added, one removed, two rows changed listing the three cells.
    #[test]
    fn a_hundred_row_baseline_lists_added_removed_and_changed_cells() {
        let b = base(100);
        let mut cur = b.clone();
        cur.remove(10);
        cur[20][1] = "99\"".into();
        cur[20][2] = "X9".into();
        cur[50][2] = "Y1".into();
        cur.push(vec!["N-001".into(), "3\"".into(), "S1".into()]);
        cur.push(vec!["N-002".into(), "4\"".into(), "S2".into()]);
        let (left, right) = (table("Rev B", &["Tag", "Size", "Spec"], &b), table("Now", &["Tag", "Size", "Spec"], &cur));
        let d = keyed_diff(&left, &right, &opts()).unwrap();
        assert_eq!((d.only_right.len(), d.only_left.len(), d.changed_rows(), d.changed.len()), (2, 1, 2, 3));
        let delta = delta_by_row(&d);
        assert_eq!(delta.values().filter(|t| t.as_str() == "New").count(), 2);
        let changed: Vec<&String> = delta.values().filter(|t| t.starts_with("Changed")).collect();
        assert_eq!(changed.len(), 2);
        assert!(changed.iter().any(|t| t.contains("Size") && t.contains("Spec")), "the row with two edited cells names both columns: {changed:?}");
        assert!(possibly_renamed(&left, &right, &d).is_empty(), "added and removed rows differ in their other columns");
    }

    #[test]
    fn a_repeated_key_refuses_the_comparison_and_lists_it() {
        let mut dup = base(5);
        dup.push(dup[2].clone());
        let (left, right) = (table("Rev B", &["Tag", "Size", "Spec"], &base(5)), table("Now", &["Tag", "Size", "Spec"], &dup));
        let e = keyed_diff(&left, &right, &opts()).unwrap_err();
        assert!(e.contains("P-002") && e.contains("Now"), "{e}");
    }

    #[test]
    fn a_renamed_key_is_one_removed_and_one_added_with_a_hint_never_a_change() {
        let b = base(4);
        let mut cur = b.clone();
        cur[1][0] = "P-001A".into();
        let (left, right) = (table("Rev B", &["Tag", "Size", "Spec"], &b), table("Now", &["Tag", "Size", "Spec"], &cur));
        let d = keyed_diff(&left, &right, &opts()).unwrap();
        assert_eq!((d.only_left.len(), d.only_right.len(), d.changed.len()), (1, 1, 0));
        let r = possibly_renamed(&left, &right, &d);
        assert_eq!(r, vec![Rename { removed: 0, added: 0 }]);
        // One other column also changed: not offered as a rename.
        cur[1][2] = "S9".into();
        let right = table("Now", &["Tag", "Size", "Spec"], &cur);
        let d = keyed_diff(&left, &right, &opts()).unwrap();
        assert!(possibly_renamed(&left, &right, &d).is_empty());
    }

    #[test]
    fn a_baseline_without_the_key_column_is_refused_with_its_headers() {
        let left = table("Rev B", &["Item", "Size"], &[vec!["a".into(), "1".into()]]);
        let right = table("Now", &["Tag", "Size"], &[vec!["a".into(), "1".into()]]);
        let e = keyed_diff(&left, &right, &opts()).unwrap_err();
        assert!(e.contains("`Tag`") && e.contains("Rev B") && e.contains("Item"), "{e}");
    }

    #[test]
    fn the_delta_header_names_the_baseline_and_its_time() {
        let h = delta_header("Rev B · IFC · 4 Dec", "4 Dec 2026 14:30");
        assert!(h.contains("Rev B · IFC · 4 Dec") && h.contains("4 Dec 2026 14:30"), "{h}");
        assert!(delta_header("Rev B", "").contains("time not recorded"));
    }

    fn tracker() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        let rows = [["Tag", "Size", "Spec"], ["P-1", "6\"", "A1"], ["P-2", "4\"", "A1"], ["P-3", "2\"", "A1"]];
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                s.execute("cell.set", json!({"cell": format!("{}{}", (b'A' + c as u8) as char, r + 3), "input": format!("'{v}")})).unwrap();
            }
        }
        s
    }

    fn baseline_file(test: &str, text: &str) -> String {
        let d = std::env::temp_dir().join(format!("dex-issued-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("Rev B.csv");
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_string()
    }

    #[test]
    fn the_command_lists_the_three_kinds_with_cells_and_the_sheet_copy_gets_a_delta_column() {
        let mut s = tracker();
        let file = baseline_file("cmd", "Tag,Size,Spec\r\nP-1,8\",A1\r\nP-2,4\",A1\r\nP-9,1\",B2\r\n");
        let p = json!({"baseline": file, "baselineLabel": "Rev B · IFC · 4 Dec", "baselineTime": "4 Dec 2026 14:30", "key": "Tag"});
        let r = s.execute("review.changesSinceIssue", p.clone()).unwrap();
        assert_eq!(
            (r["counts"]["added"].as_u64(), r["counts"]["removed"].as_u64(), r["counts"]["changedCells"].as_u64()),
            (Some(1), Some(1), Some(1))
        );
        assert_eq!(r["added"][0]["key"], "P-3");
        assert_eq!(r["added"][0]["cell"], "Sheet1!A6", "an added row can be gone to");
        assert_eq!(r["removed"][0]["key"], "P-9");
        assert_eq!((r["changed"][0]["baseline"].as_str(), r["changed"][0]["current"].as_str()), (Some("8\""), Some("6\"")));
        assert_eq!(r["baseline"]["label"], "Rev B · IFC · 4 Dec");
        // Not renamed: the removed and the added row differ in other columns.
        assert_eq!(r["counts"]["possiblyRenamed"], 0);

        let w = s.execute("review.changesSinceIssueSheet", p).unwrap();
        let name = w["sheet"].as_str().unwrap().to_string();
        let doc = s.doc().unwrap();
        let sh = doc.wb.sheet(doc.wb.sheet_index(&name).unwrap()).unwrap();
        let header = sh.value(CellRef::new(2, 3)).display();
        assert!(header.contains("Rev B · IFC · 4 Dec") && header.contains("4 Dec 2026 14:30"), "{header}");
        assert_eq!(sh.value(CellRef::new(3, 3)).display(), "Changed: Size", "P-1");
        assert_eq!(sh.value(CellRef::new(4, 3)).display(), "", "P-2 is unchanged");
        assert_eq!(sh.value(CellRef::new(5, 3)).display(), "New", "P-3");
        assert_eq!((sh.value(CellRef::new(6, 0)).display(), sh.value(CellRef::new(6, 3)).display()), ("P-9".into(), "Deleted".into()));
        // The original sheet is untouched.
        assert!(doc.wb.sheet(0).unwrap().value(CellRef::new(2, 3)).display().is_empty());
    }

    #[test]
    fn a_renamed_key_through_the_command_is_a_hint_not_a_change() {
        let mut s = tracker();
        let file = baseline_file("ren", "Tag,Size,Spec\r\nP-1,6\",A1\r\nP-2,4\",A1\r\nP-3-OLD,2\",A1\r\n");
        let r = s.execute("review.changesSinceIssue", json!({"baseline": file, "key": "Tag"})).unwrap();
        assert_eq!(
            (r["counts"]["added"].as_u64(), r["counts"]["removed"].as_u64(), r["counts"]["changedCells"].as_u64()),
            (Some(1), Some(1), Some(0))
        );
        assert_eq!((r["possiblyRenamed"][0]["from"].as_str(), r["possiblyRenamed"][0]["to"].as_str()), (Some("P-3-OLD"), Some("P-3")));
        assert_eq!(r["added"][0]["possiblyRenamedFrom"][0], "P-3-OLD");
        assert_eq!(r["removed"][0]["possiblyRenamedTo"][0], "P-3");
    }

    #[test]
    fn a_missing_baseline_key_and_a_repeated_key_are_refused_with_the_reason() {
        let mut s = tracker();
        let no_key = baseline_file("nokey", "Item,Size\r\nP-1,6\"\r\n");
        let e = s.execute("review.changesSinceIssue", json!({"baseline": no_key, "baselineLabel": "Rev B", "key": "Tag"})).unwrap_err().to_string();
        assert!(e.contains("Tag") && e.contains("Rev B"), "{e}");
        let dup = baseline_file("dup", "Tag,Size\r\nP-1,6\"\r\nP-1,4\"\r\n");
        let e = s.execute("review.changesSinceIssue", json!({"baseline": dup, "key": "Tag"})).unwrap_err().to_string();
        assert!(e.contains("`P-1`"), "{e}");
        assert!(s.execute("review.changesSinceIssue", json!({"key": "Tag"})).is_err(), "no baseline");
    }
}
