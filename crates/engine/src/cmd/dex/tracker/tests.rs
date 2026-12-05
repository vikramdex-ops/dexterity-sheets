use serde_json::{Value as Json, json};

use super::*;
use crate::Session;

/// A tracker: header on row 1 (Doc No, Status, Due), three documents.
fn tracker() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["Doc No", "Status", "Due"], ["D-1", "Open", ""], ["D-2", "Open", ""], ["D-3", "IFC", ""]]}),
    )
    .unwrap();
    s
}

fn guard_status(s: &mut Session) {
    s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Open", "In progress", "IFC"]})).unwrap();
}

fn text(s: &Session, at: &str) -> String {
    s.doc().unwrap().wb.sheet(0).unwrap().input_text(CellRef::parse(at).unwrap())
}

fn notes(s: &mut Session) -> Vec<Refusal> {
    std::mem::take(&mut s.dex.tracker_notes)
}

#[test]
fn a_status_column_takes_its_spelling_and_refuses_the_rest() {
    let mut s = tracker();
    guard_status(&mut s);
    s.execute("cell.set", json!({"cell": "B5", "input": "ifc"})).unwrap();
    assert_eq!(text(&s, "B5"), "IFC", "a typed value is stored in the list's spelling");
    assert!(notes(&mut s).is_empty());

    s.execute("cell.set", json!({"cell": "B2", "input": "Done"})).unwrap();
    assert_eq!(text(&s, "B2"), "Open", "the refused edit is put back");
    let n = notes(&mut s);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].cell, "B2");
    assert!(n[0].rule.contains("Status must be one of Open, In progress, IFC") && n[0].rule.contains("refused by Tracker Column"), "{}", n[0].rule);
}

#[test]
fn a_pasted_block_applies_what_is_valid_and_reports_each_refusal() {
    let mut s = tracker();
    guard_status(&mut s);
    let rows: Vec<Json> = (0..100).map(|i| json!([format!("P-{i}"), if i % 40 == 7 { "Nope" } else { "Open" }])).collect();
    s.execute("range.setValues", json!({"range": "A10", "values": rows})).unwrap();
    let n = notes(&mut s);
    assert_eq!(n.len(), 3, "{n:?}");
    let applied = (10..110).filter(|r| text(&s, &format!("B{r}")) == "Open").count();
    assert_eq!(applied, 97);
    assert_eq!(text(&s, "A10"), "P-0", "other columns of the block are applied");
}

#[test]
fn undo_after_a_refusal_puts_back_the_state_before_the_command() {
    let mut s = tracker();
    guard_status(&mut s);
    s.execute("cell.set", json!({"cell": "B2", "input": "Done"})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(text(&s, "B2"), "Open");
}

#[test]
fn the_guard_moves_with_its_column_and_clears() {
    let mut s = tracker();
    guard_status(&mut s);
    s.execute("home.insertColumns", json!({"cols": "A"})).unwrap();
    let r = s.execute("tracker.columns", json!({})).unwrap();
    assert_eq!(r["columns"][0]["column"], "C", "{r}");
    s.execute("cell.set", json!({"cell": "C2", "input": "Done"})).unwrap();
    assert_eq!(notes(&mut s).len(), 1);
    s.execute("cell.set", json!({"cell": "B2", "input": "anything"})).unwrap();
    assert!(notes(&mut s).is_empty(), "the column that is now B is not guarded");

    let c = s.execute("tracker.clearColumn", json!({"column": "C"})).unwrap();
    assert_eq!(c["cleared"], true);
    s.execute("cell.set", json!({"cell": "C2", "input": "Done"})).unwrap();
    assert_eq!(text(&s, "C2"), "Done");
    assert!(s.doc().unwrap().wb.sheet(0).unwrap().validations.is_empty(), "its validation goes with it");
}

#[test]
fn the_guard_also_writes_ordinary_validation_and_survives_a_save() {
    let mut s = tracker();
    guard_status(&mut s);
    let wb = s.doc().unwrap().wb.clone();
    let dv = &wb.sheet(0).unwrap().validations;
    assert_eq!(dv.len(), 1);
    assert_eq!(dv[0].kind, ValidationKind::List);
    assert!(dv[0].in_cell_dropdown);
    let bytes = crate::io::save_bytes(&wb, "tracker.xlsx").unwrap();
    let (back, _) = crate::io::open_bytes("tracker.xlsx", &bytes).unwrap();
    let cols = tracker_columns(&back);
    assert_eq!(cols.len(), 1);
    assert_eq!((cols[0].column, cols[0].kind), (1, ColumnType::Status));
    assert_eq!(cols[0].values, ["Open", "In progress", "IFC"]);
    assert_eq!(back.sheet(0).unwrap().validations.len(), 1, "Excel shows the drop-down");
}

#[test]
fn a_key_column_must_be_unique_and_filled_and_the_rows_are_listed() {
    let mut s = tracker();
    s.execute("cell.set", json!({"cell": "A4", "input": "d-1"})).unwrap();
    let e = s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).unwrap_err().to_string();
    assert!(e.contains("rows 2, 4"), "{e}");
    s.execute("cell.set", json!({"cell": "A4", "input": "D-3"})).unwrap();
    s.execute("cell.set", json!({"cell": "A3", "input": ""})).unwrap();
    let e = s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).unwrap_err().to_string();
    assert!(e.contains("blank in rows 3"), "{e}");
    s.execute("cell.set", json!({"cell": "A3", "input": "D-2"})).unwrap();
    s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).unwrap();
    // The flag now also refuses a duplicate typed later.
    s.execute("cell.set", json!({"cell": "A5", "input": "d-2"})).unwrap();
    let n = notes(&mut s);
    assert_eq!(n.len(), 1);
    assert!(n[0].rule.contains("already used in row 3"), "{}", n[0].rule);
    assert_eq!(text(&s, "A5"), "");
    // One Key column per sheet.
    let e = s.execute("tracker.setColumn", json!({"column": "C", "type": "free", "key": true})).unwrap_err().to_string();
    assert!(e.contains("already has a Key column"), "{e}");
}

#[test]
fn the_public_api_names_the_key_and_the_status_lists() {
    let mut s = tracker();
    guard_status(&mut s);
    s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let key = key_column(&wb, "Sheet1").unwrap();
    assert_eq!((key.letter().as_str(), key.header.as_str()), ("A", "Doc No"));
    let st = status_columns(&wb, None);
    assert_eq!(st.len(), 1);
    assert_eq!((st[0].column, st[0].values.clone()), (1, vec!["Open".to_string(), "In progress".into(), "IFC".into()]));
    assert!(key_column(&wb, "Other").is_none());
}

#[test]
fn a_status_list_can_come_from_a_range_read_live() {
    let mut s = tracker();
    s.execute("range.setValues", json!({"range": "H1", "values": [["Open"], ["Closed"]]})).unwrap();
    s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "source": "H1:H2"})).unwrap();
    s.execute("cell.set", json!({"cell": "B2", "input": "closed"})).unwrap();
    assert_eq!(text(&s, "B2"), "Closed");
    s.execute("cell.set", json!({"cell": "H2", "input": "On hold"})).unwrap();
    s.execute("cell.set", json!({"cell": "B3", "input": "on hold"})).unwrap();
    assert_eq!(text(&s, "B3"), "On hold", "a value added to the list is allowed at once");
}

fn edit_of(at: &str, v: Value) -> Edit {
    Edit { sheet: "Sheet1".into(), at: CellRef::parse(at).unwrap(), value: v, formula: false, num_fmt: String::new(), old: Value::Empty }
}

fn verdicts(kind: &str, extra: Json, cases: &[(Value, bool)]) -> Vec<bool> {
    let mut s = tracker();
    let mut p = json!({"column": "C", "type": kind});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    s.execute("tracker.setColumn", p).unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let edits: Vec<Edit> = cases.iter().enumerate().map(|(i, (v, _))| edit_of(&format!("C{}", i + 2), v.clone())).collect();
    check_edits(&wb, &edits, None, None).iter().map(|o| !matches!(o, Outcome::Refuse(_))).collect()
}

#[test]
fn each_type_accepts_its_values_and_refuses_the_rest() {
    let want = |c: &[(Value, bool)]| c.iter().map(|x| x.1).collect::<Vec<_>>();
    let t = Value::text;
    let pattern = [(t("P12513-ABC-0042"), true), (t("p12513-abc-0042"), false), (t("P12513-0042"), false), (t(""), true)];
    assert_eq!(verdicts("pattern", json!({"pattern": r"P12513-\w+-\d{4}"}), &pattern), want(&pattern));
    let revision = [(t("a"), true), (t("0"), true), (Value::number(12.0), true), (t("AA"), false), (Value::number(100.0), false)];
    assert_eq!(verdicts("revision", json!({}), &revision), want(&revision));
    let number = [(Value::number(2.5), true), (t("12 mm"), true), (t("12 in"), false), (t("abc"), false)];
    assert_eq!(verdicts("number", json!({"unit": "mm"}), &number), want(&number));
    let free = [(t("anything"), true), (Value::number(3.0), true)];
    assert_eq!(verdicts("free", json!({}), &free), want(&free));
}

#[test]
fn a_date_column_refuses_text_and_plain_numbers() {
    let mut s = tracker();
    s.execute("tracker.setColumn", json!({"column": "C", "type": "date"})).unwrap();
    s.execute("cell.set", json!({"cell": "C2", "input": "2026-12-01"})).unwrap();
    assert!(notes(&mut s).is_empty(), "typed dates are numbers in a date format");
    s.execute("cell.set", json!({"cell": "C3", "input": "next Tuesday"})).unwrap();
    s.execute("cell.set", json!({"cell": "C4", "input": "7"})).unwrap();
    assert_eq!(notes(&mut s).len(), 2);
    assert_eq!(text(&s, "C3"), "");
}

#[test]
fn only_the_named_editors_may_edit_and_a_sort_is_not_an_edit() {
    let mut s = tracker();
    s.execute(
        "tracker.setColumn",
        json!({"column": "B", "type": "status", "values": ["Open", "IFC"], "editors": [{"user": r"DDS\anita", "name": "Anita"}]}),
    )
    .unwrap();
    let wb = s.doc().unwrap().wb.clone();
    let cols = tracker_columns(&wb);
    assert!(cols[0].editors.is_restricted());
    let e = edit_of("B2", Value::text("IFC"));
    let mut e = e;
    e.old = Value::text("Open");
    let out = |user: &str| check_edits(&wb, std::slice::from_ref(&e), Some(&Actor { user, admin: false }), None).remove(0);
    match out(r"DDS\ravi") {
        Outcome::Refuse(r) => assert!(r.rule.contains("Only Anita may edit Status") && r.kind == "editors", "{}", r.rule),
        o => panic!("{o:?}"),
    }
    assert_eq!(out(r"dds\ANITA"), Outcome::Accept);
    // Swapping two statuses (what a sort or an inserted row does) makes no new value.
    let swap = [
        Edit { old: Value::text("Open"), ..edit_of("B2", Value::text("IFC")) },
        Edit { old: Value::text("IFC"), ..edit_of("B4", Value::text("Open")) },
    ];
    let who = Actor { user: r"DDS\ravi", admin: false };
    assert!(check_edits(&wb, &swap, Some(&who), None).iter().all(|o| *o == Outcome::Accept));
}

#[test]
fn a_bad_setting_is_an_error_and_existing_data_is_reported_not_changed() {
    let mut s = tracker();
    let e = |p: Json| s_err(&mut tracker(), p);
    assert!(e(json!({"column": "B", "type": "status"})).contains("values"));
    assert!(e(json!({"column": "B", "type": "status", "values": ["A,B"]})).contains("comma"));
    assert!(e(json!({"column": "B", "type": "pattern", "pattern": "("})).contains("pattern"));
    assert!(e(json!({"column": "Nope", "type": "free"})).contains("no column"));
    assert!(e(json!({"column": "B", "type": "wrong"})).contains("type"));
    let r = s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Closed"]})).unwrap();
    assert_eq!(r["existingInvalid"], json!(["B2", "B3", "B4"]));
    assert_eq!(text(&s, "B2"), "Open", "nothing is rewritten");
}

fn s_err(s: &mut Session, p: Json) -> String {
    s.execute("tracker.setColumn", p).unwrap_err().to_string()
}
