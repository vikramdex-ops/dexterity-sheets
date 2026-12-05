//! Result windows for the Dexterity Sheets checking tools: Compare Files, Quality Check,
//! Formula Diagnostics and Explain This Error. The engine commands do the work
//! (`crates/engine/src/cmd/dex/{compare,quality,diagnostics}.rs`); these windows show their
//! results as tables with links to the cells, filters, and (Compare) the report export.

use egui::{RichText, Ui, vec2};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::icons::Icon;
use crate::widgets::small_button;

#[derive(Default)]
pub struct Tools {
    /// The command and its result being shown.
    pub shown: Option<(String, Json)>,
    /// The kinds or checks hidden by the filter.
    hidden: Vec<String>,
    /// Compare Files form: the two sides and where to write the report.
    pub compare_form: bool,
    old: String,
    new: String,
    report: String,
    /// Quality Check rule editor: the open flag and the table rules being written.
    pub rules_form: bool,
    drafts: Vec<RuleDraft>,
    /// Data ▸ Cross-check with Report (`dex_ui/crosscheck.rs`).
    pub crosscheck: super::crosscheck::CrossCheck,
    /// Review ▸ Changes Since Issue and Mark as Issued (`dex_ui/issued.rs`).
    pub issued: super::issued::Issued,
}

/// One table rule being edited. Text boxes hold what the person typed; nothing is checked until Run.
#[derive(Default, Clone)]
struct RuleDraft {
    /// `false`: allowed combination. `true`: lookup must equal.
    lookup: bool,
    /// Allowed combination: the tracker columns ticked.
    columns: Vec<String>,
    /// Lookup: the tracker key column and the column that must equal the table's value.
    key: String,
    column: String,
    table: String,
    /// Empty: the active workbook.
    workbook: String,
    /// Allowed combination: table headers matching the ticked columns, comma-separated (optional).
    table_columns: String,
    table_key: String,
    table_column: String,
}

/// Commands whose result opens a window here. Compare Files with neither side named opens its
/// form for a menu-style call (`show: true`) and is an error for a programmatic one.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    if !matches!(id, "review.compareFiles" | "data.qualityCheck" | "formulas.diagnostics" | "formulas.explainError") {
        return None;
    }
    if id == "review.compareFiles" && p.get("old").is_none() && p.get("new").is_none() {
        if p.get("show").and_then(Json::as_bool) != Some(true) {
            return Some(Err(
                "give `old` and `new` (file paths, or \"active\" for the open workbook), or `show: true` to open the Compare Files form".into(),
            ));
        }
        app.collab.tools.compare_form = true;
        if app.collab.tools.new.is_empty() {
            app.collab.tools.new = "active".into();
        }
        return Some(Ok(Json::Null));
    }
    if id == "data.qualityCheck" && p.get("show").and_then(Json::as_bool) == Some(true) {
        app.collab.tools.rules_form = true;
        if app.collab.tools.drafts.is_empty() {
            app.collab.tools.drafts.push(RuleDraft::default());
        }
        return Some(Ok(Json::Null));
    }
    // Quality Check runs a profile when asked, or the workbook's default one (dex_ui/qc.rs).
    let r = if id == "data.qualityCheck" { super::qc::quality_check(app, p) } else { app.session.run(id, p.clone()) };
    if let Ok(v) = &r {
        app.collab.tools.shown = Some((id.to_string(), v.clone()));
        app.collab.tools.hidden.clear();
    }
    Some(r)
}

/// Review ▸ Compare Files and Quality Check (next to Workbook Statistics).
pub fn review_buttons(app: &mut SheetApp, ui: &mut Ui) {
    ui.vertical(|ui| {
        if small_button(
            ui,
            Icon::Calc,
            "Compare Files",
            "Compare two versions of a spreadsheet: values, formulas, formatting, sheets, rows and columns, names",
            false,
        )
        .clicked()
        {
            app.run_or_alert("review.compareFiles", json!({"show": true}));
        }
        crate::dex_ui::moved::review_button(app, ui);
        if small_button(
            ui,
            Icon::Validation,
            "Quality Check",
            "Find duplicate numbers, blank mandatory fields, invalid dates, inconsistent values, broken or missing formulas",
            false,
        )
        .clicked()
        {
            app.run_or_alert("data.qualityCheck", json!({}));
        }
        if small_button(
            ui,
            Icon::Validation,
            "Quality Rules",
            "Write Quality Check rules that compare the sheet with a table of allowed values (allowed combinations, lookups)",
            false,
        )
        .clicked()
        {
            app.run_or_alert("data.qualityCheck", json!({"show": true}));
        }
    });
    // Issued baselines: a version marked as issued, and what moved since (dex_ui/issued.rs).
    ui.vertical(|ui| super::issued::review_buttons(app, ui));
    // People on the office server and assignments (dex_ui/people.rs).
    ui.vertical(|ui| {
        if small_button(ui, Icon::Share, "People", "Everyone on the office server: who is online and in which spreadsheet", false).clicked() {
            app.run_or_alert("collab.people", json!({}));
        }
        if small_button(ui, Icon::Comment, "Assign To", "Give the selected cells of this shared spreadsheet to someone, with a due date", false)
            .clicked()
        {
            app.run_or_alert("collab.assign", json!({}));
        }
        if small_button(ui, Icon::Check, "Assigned to Me", "What others gave you to look at, in every shared spreadsheet", false).clicked() {
            app.run_or_alert("collab.assigned", json!({}));
        }
        super::watch::review_button(app, ui);
    });
}

/// Formulas ▸ Formula Auditing: Diagnostics and Explain This Error.
pub fn auditing_buttons(app: &mut SheetApp, ui: &mut Ui) {
    if small_button(
        ui,
        Icon::Validation,
        "Diagnostics",
        "Formula diagnostics: errors, broken references, inconsistent formulas, values typed over formulas, circular and external references",
        false,
    )
    .clicked()
    {
        app.run_or_alert("formulas.diagnostics", json!({}));
    }
    if small_button(
        ui,
        Icon::Calc,
        "Explain Error",
        "Explain the error in the active cell: what it means, why it happened here, how to fix it",
        false,
    )
    .clicked()
    {
        app.run_or_alert("formulas.explainError", json!({}));
    }
}

pub(super) fn link(app: &mut SheetApp, ui: &mut Ui, at: &str) {
    let (sheet, cell) = match at.rsplit_once('!') {
        Some((s, c)) => (s.trim_matches('\'').to_string(), c.to_string()),
        None => (String::new(), at.to_string()),
    };
    if ui.link(at).clicked() {
        if !sheet.is_empty() {
            let _ = app.run("sheet.activate", json!({"sheet": sheet}));
        }
        if gridcraft_engine::core::CellRef::parse(&cell).is_some() {
            let _ = app.run("selection.set", json!({"range": cell}));
            app.grid.ensure_visible = true;
        }
    }
}

pub(super) fn text(v: &Json, k: &str) -> String {
    match v.get(k) {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub fn windows(app: &mut SheetApp, ctx: &egui::Context) {
    compare_form(app, ctx);
    rules_form(app, ctx);
    results(app, ctx);
    super::crosscheck::windows(app, ctx);
    super::issued::windows(app, ctx);
}

fn compare_form(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.tools.compare_form {
        return;
    }
    let mut open = true;
    let mut go = false;
    // Which side a Browse… button asks a file for: 0 = earlier, 1 = later.
    let mut browse: Option<u8> = None;
    let can_browse = app.services.pick_open.is_some();
    egui::Window::new("Compare Files").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(
        ctx,
        |ui| {
            ui.set_max_width(600.0);
            let t = &mut app.collab.tools;
            ui.label("Compare an earlier version (Rev A) with a later one (Rev B). Type a file path, or \"active\" for the workbook open now.");
            egui::Grid::new("dex_cmp").num_columns(3).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                ui.label("Earlier (Rev A)");
                ui.add(egui::TextEdit::singleline(&mut t.old).hint_text(r"D:\Jobs\Project_Tracker_Rev_A.xlsx").desired_width(380.0));
                if can_browse && ui.button("Browse…").on_hover_text("Pick the earlier version").clicked() {
                    browse = Some(0);
                }
                ui.end_row();
                ui.label("Later (Rev B)");
                ui.add(egui::TextEdit::singleline(&mut t.new).hint_text("active").desired_width(380.0));
                if can_browse && ui.button("Browse…").on_hover_text("Pick the later version").clicked() {
                    browse = Some(1);
                }
                ui.end_row();
                ui.label("Report (optional)");
                ui.add(egui::TextEdit::singleline(&mut t.report).hint_text(r"D:\Jobs\Comparison.xlsx or .csv").desired_width(380.0));
                ui.end_row();
            });
            if ui.add_enabled(!t.old.trim().is_empty() && !t.new.trim().is_empty(), egui::Button::new("Compare")).clicked() {
                go = true;
            }
        },
    );
    if let Some(side) = browse
        && let Some(pick) = &app.services.pick_open
        && let Some(path) = pick()
    {
        if side == 0 {
            app.collab.tools.old = path;
        } else {
            app.collab.tools.new = path;
        }
    }
    if go {
        let t = &app.collab.tools;
        let mut p = json!({"old": t.old.trim().trim_matches('"'), "new": t.new.trim().trim_matches('"')});
        if !t.report.trim().is_empty() {
            p["report"] = json!(t.report.trim().trim_matches('"'));
        }
        match run_command(app, "review.compareFiles", &p) {
            Some(Ok(_)) => open = false,
            Some(Err(e)) => app.message = Some(("Compare Files".into(), e)),
            None => {}
        }
    }
    if !open {
        app.collab.tools.compare_form = false;
    }
}

fn results(app: &mut SheetApp, ctx: &egui::Context) {
    let Some((id, r)) = app.collab.tools.shown.clone() else { return };
    let title = match id.as_str() {
        "review.compareFiles" => format!("Compare: {} with {}", text(&r, "old"), text(&r, "new")),
        "data.qualityCheck" => "Spreadsheet Quality Check".into(),
        "formulas.diagnostics" => "Formula Diagnostics".into(),
        _ => "Explain This Error".into(),
    };
    let mut open = true;
    let mut rerun: Option<String> = None;
    egui::Window::new(title).collapsible(false).open(&mut open).default_width(640.0).show(ctx, |ui| {
        if id == "formulas.explainError" {
            explain(app, ui, &r);
            return;
        }
        if id == "data.qualityCheck" {
            rerun = super::qc::picker(app, ui, &r);
        }
        let (rows_key, kind_key, place) = if id == "review.compareFiles" { ("changes", "kind", "cell") } else { ("issues", "check", "cell") };
        let counts: Vec<(String, u64)> = r
            .get("counts")
            .and_then(Json::as_object)
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect())
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.label("Show:");
            for (k, n) in &counts {
                let mut on = !app.collab.tools.hidden.contains(k);
                if ui.checkbox(&mut on, format!("{k} ({n})")).changed() {
                    app.collab.tools.hidden.retain(|x| x != k);
                    if !on {
                        app.collab.tools.hidden.push(k.clone());
                    }
                }
            }
        });
        if r.get("truncated").and_then(Json::as_bool) == Some(true) {
            ui.label(
                RichText::new(format!(
                    "Showing the first {} of {} found.",
                    r.get(rows_key).and_then(Json::as_array).map_or(0, Vec::len),
                    text(&r, "total")
                ))
                .weak(),
            );
        }
        if let Some(note) = r.get("note").and_then(Json::as_str) {
            ui.label(RichText::new(note).weak());
        }
        if let Some(path) = r.get("report").and_then(Json::as_str) {
            ui.label(format!("Report written to {path}"));
        }
        rule_table_notes(ui, &r);
        let rows: Vec<Json> = r.get(rows_key).and_then(Json::as_array).cloned().unwrap_or_default();
        let hidden = app.collab.tools.hidden.clone();
        let rows: Vec<&Json> = rows.iter().filter(|x| !hidden.contains(&text(x, kind_key))).collect();
        if rows.is_empty() {
            ui.label(if id == "review.compareFiles" {
                "No differences: the two versions hold the same content."
            } else {
                "Nothing found: no issues in what was checked."
            });
            return;
        }
        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            egui::Grid::new("dex_tool_rows").num_columns(4).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                if id == "review.compareFiles" {
                    for h in ["Kind", "Where", "Previous", "New"] {
                        ui.strong(h);
                    }
                } else {
                    for h in ["Check", "Where", "Issue", "Suggested action"] {
                        ui.strong(h);
                    }
                }
                ui.end_row();
                for row in rows.into_iter().take(5000) {
                    ui.label(text(row, kind_key));
                    let at = if id == "review.compareFiles" {
                        let (s, c) = (text(row, "sheet"), text(row, place));
                        if s.is_empty() { c } else { format!("{s}!{c}") }
                    } else {
                        text(row, place)
                    };
                    if at.is_empty() {
                        ui.label("—");
                    } else {
                        link(app, ui, &at);
                    }
                    if id == "review.compareFiles" {
                        ui.label(text(row, "old"));
                        ui.label(text(row, "new"));
                    } else {
                        ui.label(text(row, "message"));
                        let s = text(row, "suggestion");
                        ui.label(if s.is_empty() { text(row, "detail") } else { s });
                    }
                    ui.end_row();
                }
            });
        });
    });
    if let Some(name) = rerun
        && let Some(Err(e)) = run_command(app, "data.qualityCheck", &json!({"profile": name}))
    {
        app.message = Some(("Quality Check".into(), e));
    }
    if !open {
        app.collab.tools.shown = None;
    }
}

fn explain(app: &mut SheetApp, ui: &mut Ui, r: &Json) {
    if r.get("error").is_none_or(Json::is_null) {
        ui.label(format!("{} has no error (its value is {}).", text(r, "cell"), text(r, "value")));
        return;
    }
    ui.heading(format!("{}  {}", text(r, "error"), text(r, "title")));
    ui.horizontal(|ui| {
        let at = format!("{}!{}", text(r, "sheet"), text(r, "cell"));
        link(app, ui, &at);
        ui.monospace(text(r, "formula"));
    });
    ui.label(text(r, "explanation"));
    for (k, label) in [("evidence", "In this formula"), ("likelyCauses", "Likely causes"), ("fixes", "How to fix it")] {
        let items: Vec<String> =
            r.get(k).and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).map(str::to_string).collect()).unwrap_or_default();
        if items.is_empty() {
            continue;
        }
        ui.add_space(4.0);
        ui.strong(label);
        for i in items {
            ui.label(format!("- {i}"));
        }
    }
}

/// The header texts of the active sheet's first non-empty row (the tracker's columns).
fn tracker_headers(app: &SheetApp) -> Vec<String> {
    let Some(sh) = app.session.active().and_then(|d| d.wb.active()) else { return Vec::new() };
    let Some(used) = sh.cells.used_range() else { return Vec::new() };
    let Some(row) = sh.cells.iter_range(used).find(|(_, c)| !c.value.scalar().display().trim().is_empty()).map(|(at, _)| at.row) else {
        return Vec::new();
    };
    (used.start.col..=used.end.col)
        .map(|c| sh.value(gridcraft_engine::core::CellRef::new(row, c)).scalar().display().trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

/// The selection as `Sheet!A1:C400`, ready to be a rule's table.
fn selection_as_table(app: &SheetApp) -> Option<String> {
    let doc = app.session.active()?;
    let sh = doc.wb.active()?;
    let r = doc.selection.ranges.first()?;
    Some(format!("{}!{}", gridcraft_engine::formula::quote_sheet(&sh.name), r.a1()))
}

fn split_list(t: &str) -> Vec<String> {
    t.split(',').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

/// The rule as the engine takes it, or why it is not complete yet.
fn rule_json(d: &RuleDraft) -> Result<Json, String> {
    if d.table.trim().is_empty() {
        return Err("Name the table: a range such as Rules!A1:C400, or a table name".into());
    }
    let mut r = if d.lookup {
        for (v, what) in [
            (&d.key, "the key column"),
            (&d.column, "the column to check"),
            (&d.table_key, "the table's key header"),
            (&d.table_column, "the table's value header"),
        ] {
            if v.trim().is_empty() {
                return Err(format!("Choose {what}"));
            }
        }
        json!({"check": "lookupEquals", "key": d.key, "column": d.column, "table": d.table.trim(), "tableKey": d.table_key.trim(), "tableColumn": d.table_column.trim()})
    } else {
        if d.columns.is_empty() {
            return Err("Tick the tracker columns to check together".into());
        }
        let mut r = json!({"check": "allowedCombination", "columns": d.columns, "table": d.table.trim()});
        let tc = split_list(&d.table_columns);
        if !tc.is_empty() {
            if tc.len() != d.columns.len() {
                return Err("Table headers must list one header for each ticked column, or be left empty to use the same names".into());
            }
            r["tableColumns"] = json!(tc);
        }
        r
    };
    if !d.workbook.trim().is_empty() {
        r["tableWorkbook"] = json!(d.workbook.trim());
    }
    Ok(r)
}

fn rules_form(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.tools.rules_form {
        return;
    }
    let headers = tracker_headers(app);
    let selection = selection_as_table(app);
    let books: Vec<String> = app.session.documents().iter().map(|d| d.display_title()).collect();
    let mut drafts = app.collab.tools.drafts.clone();
    let mut open = true;
    let mut remove: Option<usize> = None;
    let mut add = false;
    let mut run = false;
    let problems: Vec<String> = drafts.iter().enumerate().filter_map(|(i, d)| rule_json(d).err().map(|e| format!("Rule {}: {e}", i + 1))).collect();
    egui::Window::new("Quality Check rules").collapsible(false).open(&mut open).default_width(620.0).show(ctx, |ui| {
        ui.label("Check the rows of this sheet against a table of allowed values that you keep in a sheet. Texts are compared exactly after trimming; a blank cell is reported as not checked.");
        if headers.is_empty() {
            ui.label(RichText::new("This sheet has no header row to pick columns from.").weak());
        }
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (i, d) in drafts.iter_mut().enumerate() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(format!("Rule {}", i + 1));
                    egui::ComboBox::from_id_salt(("qc_kind", i))
                        .selected_text(if d.lookup { "Lookup must equal" } else { "Allowed combination" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.lookup, false, "Allowed combination");
                            ui.selectable_value(&mut d.lookup, true, "Lookup must equal");
                        });
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                if d.lookup {
                    egui::Grid::new(("qc_lookup", i)).num_columns(2).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
                        for (label, value) in [("Key column", &mut d.key), ("Column that must equal the table", &mut d.column)] {
                            ui.label(label);
                            egui::ComboBox::from_id_salt((label, i)).selected_text(value.as_str()).show_ui(ui, |ui| {
                                for h in &headers {
                                    ui.selectable_value(value, h.clone(), h);
                                }
                            });
                            ui.end_row();
                        }
                        ui.label("Table: key header");
                        ui.text_edit_singleline(&mut d.table_key);
                        ui.end_row();
                        ui.label("Table: value header");
                        ui.text_edit_singleline(&mut d.table_column);
                        ui.end_row();
                    });
                } else {
                    ui.label("Tracker columns checked together:");
                    ui.horizontal_wrapped(|ui| {
                        for h in &headers {
                            let mut on = d.columns.contains(h);
                            if ui.checkbox(&mut on, h).changed() {
                                d.columns.retain(|c| c != h);
                                if on {
                                    d.columns.push(h.clone());
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Table headers (optional, same order):");
                        ui.add(egui::TextEdit::singleline(&mut d.table_columns).hint_text("empty = the same names").desired_width(260.0));
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Table");
                    ui.add(egui::TextEdit::singleline(&mut d.table).hint_text("Rules!A1:C400 (first row = headers) or a table name").desired_width(320.0));
                    let pick = ui.add_enabled(selection.is_some(), egui::Button::new("Use selection"));
                    if pick.on_hover_text("Use the cells selected now as the table, first row as headers").clicked()
                        && let Some(t) = &selection
                    {
                        d.table = t.clone();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("In workbook");
                    egui::ComboBox::from_id_salt(("qc_book", i))
                        .selected_text(if d.workbook.is_empty() { "This workbook" } else { d.workbook.as_str() })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.workbook, String::new(), "This workbook");
                            for b in &books {
                                ui.selectable_value(&mut d.workbook, b.clone(), b);
                            }
                        });
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("Add rule").clicked() {
                add = true;
            }
            let ready = !drafts.is_empty() && problems.is_empty();
            let go = ui.add_enabled(ready, egui::Button::new("Run Quality Check"));
            let go = if ready { go } else { go.on_disabled_hover_text(problems.first().cloned().unwrap_or_else(|| "Add a rule first".into())) };
            if go.clicked() {
                run = true;
            }
        });
        if let Some(p) = problems.first() {
            ui.label(RichText::new(p).weak());
        }
    });
    if let Some(i) = remove {
        drafts.remove(i);
    }
    if add {
        drafts.push(RuleDraft::default());
    }
    if run {
        let rules: Vec<Json> = drafts.iter().filter_map(|d| rule_json(d).ok()).collect();
        match run_command(app, "data.qualityCheck", &json!({"rules": rules})) {
            Some(Ok(_)) => open = false,
            Some(Err(e)) => app.message = Some(("Quality Check".into(), e)),
            None => {}
        }
    }
    app.collab.tools.drafts = drafts;
    if !open {
        app.collab.tools.rules_form = false;
    }
}

/// Table-rule lines of a Quality Check result: where each table was read and when, rules that did
/// not run, and the rows not checked because a cell was blank.
fn rule_table_notes(ui: &mut Ui, r: &Json) {
    for t in r.get("ruleTables").and_then(Json::as_array).into_iter().flatten() {
        let line = if text(t, "status") == "ran" {
            format!(
                "{}: table {} read {}; {} finding(s), {} row(s) not checked (blank)",
                text(t, "check"),
                text(t, "range"),
                text(t, "readAt"),
                text(t, "findings"),
                text(t, "notChecked")
            )
        } else {
            format!("{}: {}", text(t, "check"), text(t, "reason"))
        };
        ui.label(RichText::new(line).weak());
    }
    let total = r.get("notCheckedTotal").and_then(Json::as_u64).unwrap_or(0);
    if total > 0 {
        ui.collapsing(format!("Not checked: {total} row(s) with a blank cell"), |ui| {
            for n in r.get("notChecked").and_then(Json::as_array).into_iter().flatten() {
                ui.label(format!("{}  {}  {}", text(n, "check"), text(n, "cell"), text(n, "message")));
            }
        });
    }
}
