//! Dexterity Sheets UI for the Excel features added after the 2026-10-28 parity audit
//! (`docs/dexterity-parity-audit.md`): Focus Cell and validation circles on the grid, and the
//! ribbon controls for Focus Cell, Remove Arrows, Auto / Clear Outline and Clear Validation
//! Circles. Upstream files only call in here (hooks listed in
//! `packaging/dexterity/check_overlay.py`), so GridCraft merges stay clean.

use egui::{Color32, Painter, Stroke, Ui, vec2};
use gridcraft_engine::model::Sheet;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::grid::Geo;

/// Set by the desktop app's `main` only: the side effects that belong to a person's own PC (crash
/// recovery copies, settings files, the local port links arrive on, Windows notifications) run
/// only then, so tests and other hosts of `SheetApp` never touch the user's folders or desktop.
static DESKTOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The desktop app is running (called once from `apps/gridcraft`'s `main`).
pub fn enable_desktop() {
    DESKTOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn desktop() -> bool {
    DESKTOP.load(std::sync::atomic::Ordering::Relaxed)
}

pub mod automation;
pub mod crosscheck;
pub mod dexone;
pub mod highlight;
pub mod issued;
pub mod mention;
pub mod moved;
pub mod mytrackers;
pub mod people;
pub mod project;
pub mod qc;
pub mod recovery;
pub mod releases;
pub mod share;
pub mod suite;
pub mod templates;
pub mod tools;
pub mod tracker;
pub mod watch;
use crate::icons::Icon;
use crate::widgets::{small_button, small_split_button};

/// Validation circles are red, as in Excel.
const CIRCLE: Color32 = Color32::from_rgb(0xE0, 0x1B, 0x24);

/// Paints Highlight Row/Column (`highlight`) and the validation circles on one quadrant of the
/// grid. Called from the grid painter after the cells and before the selection.
pub fn paint(p: &Painter, geo: &Geo, sh: &Sheet, app: &SheetApp, rows: (u32, u32), cols: (u32, u32)) {
    let dex = &app.session.dex;
    let Some(d) = app.session.active() else { return };
    if d.wb.active().is_none_or(|a| a.name != sh.name) {
        return;
    }
    highlight::paint(p, geo, sh, app, rows, cols);
    tracker::paint(p, geo, sh, app, rows, cols);
    if dex.circles.is_empty() {
        return;
    }
    for c in gridcraft_engine::cmd::dex::validation_circles(&app.session) {
        if c.row < rows.0 || c.row > rows.1 || c.col < cols.0 || c.col > cols.1 {
            continue;
        }
        let r = geo.cell_rect(sh, c).expand2(vec2(4.0, 2.0) * geo.z.max(0.5));
        p.add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2.0, Stroke::new(1.5, CIRCLE)));
    }
}

/// View ▸ Show ▸ Highlight (the hook keeps Excel's name, Focus Cell): see [`highlight::ribbon_button`].
pub fn focus_cell_button(app: &mut SheetApp, ui: &mut Ui) {
    highlight::ribbon_button(app, ui);
}

/// Formulas ▸ Formula Auditing ▸ Remove Arrows, with Remove Precedent / Dependent Arrows.
pub fn remove_arrows_button(app: &mut SheetApp, ui: &mut Ui) {
    let (main, arrow) = small_split_button(ui, Icon::Close, "Remove Arrows", "Remove Arrows");
    if main.clicked() {
        app.run_or_alert("formulas.removeArrows", json!({}));
    }
    egui::Popup::menu(&arrow).show(|ui| {
        let lang = app.ui.language;
        for (label, id) in [
            ("Remove Arrows", "formulas.removeArrows"),
            ("Remove Precedent Arrows", "formulas.removePrecedentArrows"),
            ("Remove Dependent Arrows", "formulas.removeDependentArrows"),
        ] {
            if ui.button(lang.tr(label)).clicked() {
                app.run_or_alert(id, json!({}));
            }
        }
    });
}

/// Data ▸ Outline: Auto Outline and Clear Outline, next to Group and Ungroup.
pub fn outline_buttons(app: &mut SheetApp, ui: &mut Ui) {
    ui.vertical(|ui| {
        if small_button(ui, Icon::Group, "Auto Outline", "Auto Outline: group the detail next to summary formulas", false).clicked() {
            app.run_or_alert("data.autoOutline", json!({}));
        }
        if small_button(ui, Icon::Ungroup, "Clear Outline", "Clear Outline: remove every outline group on the sheet", false).clicked() {
            app.run_or_alert("data.clearOutline", json!({}));
        }
        crosscheck::button(app, ui);
        tracker::ribbon_button(app, ui);
    });
}

/// Front-end side of commands whose effect is on screen: the trace arrows live in the grid.
/// Returns `None` for every other command.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    match id {
        // The engine command is the catalogue entry; the copies and the dialog are the window's.
        "file.recoverUnsaved" => return Some(recovery::run_command(app, p)),
        // GridCraft's own row-highlight option is the row part of Highlight Row/Column.
        "options.highlightActiveRow" => return Some(highlight::upstream_option(app, p)),
        _ if id.starts_with("suite.") => return suite::run_command(app, id, p),
        "automate.rules" => return Some(automation::run_command(app, p)),
        "tracker.setColumn" => return tracker::run_command(app, id, p),
        "file.newFromTemplate" | "file.saveAsTemplate" => return templates::run_command(app, id, p),
        "data.keyedCompare" => return crosscheck::run_command(app, p),
        "versions.markIssued" | "versions.issued" | "review.changesSinceIssue" => return issued::run_command(app, id, p),
        "review.whatMoved" => return moved::run_command(app, id, p),
        "workbook.project" | "workbook.setProject" | "workbook.booksForProject" => return project::run_command(app, id, p),
        "qc.profiles" | "qc.saveProfile" | "qc.deleteProfile" => return qc::run_command(app, id, p),
        "data.fromDexterityOne" | "data.refreshDexterityOne" => return dexone::run_command(app, id, p),
        "review.compareFiles" | "data.qualityCheck" | "formulas.diagnostics" | "formulas.explainError" => return tools::run_command(app, id, p),
        "help.whatsNew" | "help.reportProblem" | "help.rollBack" | "help.updateChannel" => return releases::run_command(app, id, p),
        // The panes these open are UI state the ribbon buttons set; from the command search, a
        // key tip or the control channel the command alone left nothing on screen.
        "formulas.watchWindow" => {
            let r = app.session.run(id, p.clone());
            if r.is_ok() {
                app.grid.pane = Some("watch".into());
            }
            return Some(r);
        }
        "review.showComments" => {
            let r = app.session.run(id, p.clone());
            if app.session.comments_pane {
                app.grid.pane = None;
            }
            return Some(r);
        }
        _ => {}
    }
    let remove = match id {
        "formulas.removeArrows" => true,
        "formulas.removePrecedentArrows" => trace_is(app, true),
        "formulas.removeDependentArrows" => trace_is(app, false),
        _ => return None,
    };
    if remove {
        app.grid.trace = None;
    }
    // The engine command still runs, so it is journaled and recorded like any other.
    Some(app.session.run(id, json!({})))
}

/// Whether the arrows on the grid are precedent arrows (`precedents`) or dependent arrows: the
/// arrows of Trace Precedents all end in the traced cell, those of Trace Dependents all start
/// from it. A single arrow is both shapes; the end the active cell sits on then says which it is
/// (the traced cell is where the arrows were asked for), and when it sits on neither the arrow
/// counts as the kind asked about. Trace Error's arrows are neither.
fn trace_is(app: &SheetApp, precedents: bool) -> bool {
    let Some(t) = app.grid.trace.as_ref() else { return false };
    if t.arrows.iter().any(|a| a.error) {
        return false;
    }
    let shared = |a: &crate::grid::TraceArrow| if precedents { a.to } else { a.from };
    let Some(first) = t.arrows.first().map(shared) else { return false };
    if !t.arrows.iter().all(|a| shared(a) == first) {
        return false;
    }
    if let [only] = t.arrows.as_slice() {
        let other = if precedents { only.from } else { only.to };
        let active =
            app.session.active().map(|d| (d.wb.active_sheet(), gridcraft_engine::core::RangeRef::new(d.selection.active, d.selection.active)));
        if other != first && active == Some(other) {
            return false;
        }
    }
    true
}

/// Dialogs the engine asks for under another name than the UI's: Conditional Formatting run with
/// no rule (from the command search or a key tip) asks for "newFormattingRule", which is the New
/// Rule dialog the ribbon's Conditional Formatting ▸ New Rule… opens.
pub fn dialog_alias(name: &str) -> Option<(&'static str, Json)> {
    match name {
        "newFormattingRule" => Some(("cfQuick", json!({"type": "expression", "title": "New Formatting Rule"}))),
        _ => None,
    }
}

/// A worksheet value from a command result as Excel shows it in a dialog.
fn value_text(v: &Json) -> String {
    match v {
        Json::Null => "(empty)".into(),
        Json::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Json::Number(n) => n.to_string(),
        Json::String(s) => format!("\"{s}\""),
        Json::Array(rows) => format!("{{array, {} row(s)}}", rows.len()),
        Json::Object(o) => o.get("error").and_then(Json::as_str).unwrap_or("?").to_string(),
    }
}

/// A sheet cell link that selects the cell when clicked.
fn cell_link(app: &mut SheetApp, ui: &mut Ui, sheet: &str, cell: &str) {
    let label = if sheet.is_empty() { cell.to_string() } else { format!("{sheet}!{cell}") };
    if ui.link(label).clicked() {
        if !sheet.is_empty() {
            let _ = app.run("sheet.activate", json!({"sheet": sheet}));
        }
        let _ = app.run("selection.set", json!({"range": cell}));
        app.grid.ensure_visible = true;
    }
}

/// Readable body of the result dialogs (Workbook Statistics, Accessibility, Error Checking,
/// Evaluate Formula, the comments list) in place of the command's raw JSON.
pub fn result_view(app: &mut SheetApp, ui: &mut Ui, name: &str, r: &Json) {
    let lang = app.ui.language;
    let get = |o: &Json, k: &str| {
        o.get(k).map(|v| {
            if let Some(s) = v.as_str() {
                s.to_string()
            } else if v.is_null() {
                "—".into()
            } else {
                v.to_string()
            }
        })
    };
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| match name {
        "statistics" => {
            let sheet = r.get("sheet").cloned().unwrap_or_default();
            let wb = r.get("workbook").cloned().unwrap_or_default();
            ui.strong(format!("{}: {}", lang.tr("Current sheet"), get(&sheet, "name").unwrap_or_default()));
            egui::Grid::new("dex_stats_sheet").num_columns(2).striped(true).show(ui, |ui| {
                for (k, label) in [
                    ("endOfSheet", "End of sheet"),
                    ("cellsWithData", "Cells with data"),
                    ("tables", "Tables"),
                    ("formulas", "Formulas"),
                    ("charts", "Charts"),
                    ("comments", "Comments"),
                ] {
                    ui.label(lang.tr(label));
                    ui.label(get(&sheet, k).unwrap_or_default());
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.strong(lang.tr("Workbook"));
            egui::Grid::new("dex_stats_book").num_columns(2).striped(true).show(ui, |ui| {
                for (k, label) in [
                    ("sheets", "Sheets"),
                    ("cellsWithData", "Cells with data"),
                    ("tables", "Tables"),
                    ("charts", "Charts"),
                    ("names", "Defined names"),
                ] {
                    ui.label(lang.tr(label));
                    ui.label(get(&wb, k).unwrap_or_default());
                    ui.end_row();
                }
            });
        }
        "accessibility" => {
            let issues = r.as_array().cloned().unwrap_or_default();
            if issues.is_empty() {
                ui.label(lang.tr("No accessibility issues found."));
            }
            for i in &issues {
                let what = [get(i, "object"), i.get("count").map(|c| format!("{c}"))].into_iter().flatten().collect::<Vec<_>>().join(", ");
                let sheet = get(i, "sheet").unwrap_or_default();
                let issue = get(i, "issue").unwrap_or_default();
                ui.label(if what.is_empty() { format!("{sheet}: {issue}") } else { format!("{sheet}: {issue} ({what})") });
            }
        }
        "errorChecking" => {
            let errors = r.get("errors").and_then(Json::as_array).cloned().unwrap_or_default();
            let circular = r.get("circular").and_then(Json::as_array).cloned().unwrap_or_default();
            if errors.is_empty() && circular.is_empty() {
                ui.label(lang.tr("No errors found in this workbook."));
            }
            if !errors.is_empty() {
                egui::Grid::new("dex_errors").num_columns(3).striped(true).show(ui, |ui| {
                    ui.strong(lang.tr("Cell"));
                    ui.strong(lang.tr("Error"));
                    ui.strong(lang.tr("Formula"));
                    ui.end_row();
                    for e in &errors {
                        cell_link(app, ui, &get(e, "sheet").unwrap_or_default(), &get(e, "cell").unwrap_or_default());
                        ui.label(get(e, "error").unwrap_or_default());
                        ui.monospace(get(e, "formula").unwrap_or_default());
                        ui.end_row();
                    }
                });
            }
            if !circular.is_empty() {
                ui.add_space(6.0);
                ui.strong(lang.tr("Circular references"));
                for c in circular.iter().filter_map(Json::as_str) {
                    let (sheet, cell) = c.rsplit_once('!').map_or(("", c), |(s, c)| (s.trim_matches('\''), c));
                    cell_link(app, ui, sheet, cell);
                }
            }
        }
        "evaluateFormula" if r.get("formula").is_none() => {
            ui.label(lang.tr("Select a cell that contains a formula, then choose Evaluate Formula."));
        }
        "evaluateFormula" => {
            ui.monospace(get(r, "formula").unwrap_or_default());
            ui.add_space(4.0);
            egui::Grid::new("dex_eval").num_columns(2).striped(true).show(ui, |ui| {
                ui.strong(lang.tr("Part"));
                ui.strong(lang.tr("Value"));
                ui.end_row();
                for st in r.get("steps").and_then(Json::as_array).cloned().unwrap_or_default() {
                    ui.monospace(get(&st, "expression").unwrap_or_default());
                    ui.label(value_text(st.get("value").unwrap_or(&Json::Null)));
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.strong(format!("{} {}", lang.tr("Result:"), value_text(r.get("result").unwrap_or(&Json::Null))));
        }
        _ => {
            // The comments list: cell, author and text.
            let list = r.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                ui.label(lang.tr("No comments on this sheet."));
            }
            for c in &list {
                ui.horizontal_wrapped(|ui| {
                    cell_link(app, ui, "", &get(c, "cell").unwrap_or_default());
                    ui.strong(get(c, "author").unwrap_or_default());
                    ui.label(get(c, "text").unwrap_or_default());
                });
            }
        }
    });
}

/// Conditional Formatting Rules Manager: New Rule…, as in Excel (the list alone could only reorder
/// and delete rules).
pub fn new_rule_button(app: &mut SheetApp, ui: &mut Ui) {
    if ui.button(app.ui.language.tr("New Rule…")).clicked() {
        app.open_dialog("cfQuick", json!({"type": "expression", "title": "New Formatting Rule"}));
    }
    ui.separator();
}
