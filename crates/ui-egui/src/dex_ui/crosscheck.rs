//! Data ▸ Cross-check with Report: the form that pairs a tracker range with a design-tool
//! report (CSV or XLSX from PDS, E3D, SP3D) and the result window. The engine commands do the
//! work (`crates/engine/src/cmd/dex/keyed.rs`: `data.keyedCompare`, `data.keyedCompareToSheet`,
//! `data.crossCheckMap`, `data.crossCheckMaps`); this window collects the parameters, shows the
//! three lists with a Go to cell on every tracker cell, and exports to a sheet.

use egui::{RichText, Ui, vec2};
use serde_json::{Value as Json, json};

use super::tools::{link, text};
use crate::SheetApp;

const NOT_COMPARED: &str = "(not compared)";
const ROWS_SHOWN: usize = 2_000;

#[derive(Default)]
pub struct CrossCheck {
    pub form: bool,
    tracker: String,
    report: String,
    report_sheet: String,
    report_type: String,
    header_left: String,
    header_right: String,
    /// The headers of both sides, read by the preview; the pairing below applies to them.
    read: Option<Json>,
    key_left: String,
    key_right: String,
    /// Every tracker column with the report column it pairs with (empty = not compared).
    pairs: Vec<(String, String)>,
    remember: bool,
    /// The parameters of the last comparison (Export to sheet repeats them), and its result.
    last: Option<Json>,
    result: Option<Json>,
    tab: u8,
}

impl CrossCheck {
    /// The result of the last comparison, while its window is open.
    pub fn result(&self) -> Option<&Json> {
        self.result.as_ref()
    }
}

/// `data.keyedCompare` from a menu or the command search opens this form (`show: true`); a call
/// with its tables runs in the engine and its result opens in the window.
pub fn run_command(app: &mut SheetApp, p: &Json) -> Option<Result<Json, String>> {
    if p.get("left").is_none() && p.get("right").is_none() {
        if p.get("show").and_then(Json::as_bool) != Some(true) {
            return Some(Err("give `left`, `right` and `key` (see the command's parameters), or `show: true` to open the Cross-check form".into()));
        }
        open(app);
        return Some(Ok(Json::Null));
    }
    let r = app.session.run("data.keyedCompare", p.clone());
    if let Ok(v) = &r
        && p.get("preview").and_then(Json::as_bool) != Some(true)
    {
        let c = &mut app.collab.tools.crosscheck;
        c.result = Some(v.clone());
        c.last = Some(p.clone());
        c.tab = 0;
    }
    Some(r)
}

fn open(app: &mut SheetApp) {
    let mut at = String::new();
    let mut header = String::new();
    if let Some(d) = app.session.active() {
        let sheet = d.wb.active().map(|s| s.name.clone()).unwrap_or_default();
        let sel = d.selection.current();
        let range = if sel.is_single() { d.wb.active().and_then(|s| s.used_range()) } else { Some(sel) };
        if let Some(r) = range {
            at = format!("{}!{}", gridcraft_engine::core::quote_sheet(&sheet), r.a1());
            header = (r.start.row + 1).to_string();
        }
    }
    let c = &mut app.collab.tools.crosscheck;
    c.form = true;
    if c.tracker.is_empty() {
        c.tracker = at;
        c.header_left = header;
    }
}

/// Data ▸ Outline: the button next to Auto Outline and Clear Outline.
pub fn button(app: &mut SheetApp, ui: &mut Ui) {
    if crate::widgets::small_button(
        ui,
        crate::icons::Icon::Duplicates,
        "Cross-check",
        "Cross-check with Report…: compare a tracker range with a CSV or XLSX report from PDS, E3D or SP3D, row by row on a key column",
        false,
    )
    .clicked()
    {
        app.run_or_alert("data.keyedCompare", json!({"show": true}));
    }
}

fn row_number(s: &str) -> Option<u32> {
    s.trim().parse::<u32>().ok().filter(|n| *n >= 1)
}

fn right_side(c: &CrossCheck) -> Json {
    let mut o = json!({"file": c.report.trim().trim_matches('"')});
    if !c.report_sheet.trim().is_empty() {
        o["sheet"] = json!(c.report_sheet.trim());
    }
    o
}

fn header_param(c: &CrossCheck) -> Json {
    json!({"left": row_number(&c.header_left), "right": row_number(&c.header_right)})
}

/// Reads both headers and pairs the columns by name (or by the saved map of the report type).
fn read_headers(app: &mut SheetApp) -> Result<(), String> {
    let c = &app.collab.tools.crosscheck;
    let mut p = json!({"left": c.tracker.trim(), "right": right_side(c), "preview": true, "headerRow": header_param(c)});
    let saved = c.report_type.trim().to_string();
    let has_saved = !saved.is_empty()
        && app
            .session
            .run("data.crossCheckMaps", json!({"type": saved}))
            .ok()
            .and_then(|m| m.get("maps").and_then(Json::as_array).map(|a| !a.is_empty()))
            .unwrap_or(false);
    if has_saved {
        p["reportType"] = json!(saved);
        // The saved header rows apply unless the person typed their own.
        let c = &app.collab.tools.crosscheck;
        if c.header_left.trim().is_empty() && c.header_right.trim().is_empty() {
            p.as_object_mut().map(|o| o.remove("headerRow"));
        }
    }
    let r = app.session.run("data.keyedCompare", p)?;
    let saved_key = if has_saved {
        app.session.run("data.crossCheckMaps", json!({"type": saved})).ok().and_then(|m| m.pointer("/maps/0/key").cloned())
    } else {
        None
    };
    let c = &mut app.collab.tools.crosscheck;
    let headers = |side: &str| -> Vec<String> {
        r.pointer(&format!("/{side}/headers"))
            .and_then(Json::as_array)
            .map(|a| a.iter().filter_map(Json::as_str).filter(|h| !h.is_empty()).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let (hl, hr) = (headers("left"), headers("right"));
    let key = |k: &str, side: &Json, fallback: &[String]| {
        side.get(k).and_then(Json::as_str).filter(|t| !t.is_empty()).map(str::to_string).or_else(|| fallback.first().cloned()).unwrap_or_default()
    };
    let none = Json::Null;
    let sk = saved_key.as_ref().unwrap_or(&none);
    c.key_left = key("left", sk, &hl);
    c.key_right = key("right", sk, &hr);
    let pairs = r.get("pairs").and_then(Json::as_array).cloned().unwrap_or_default();
    let partner = |h: &str| pairs.iter().find(|p| text(p, "left").eq_ignore_ascii_case(h)).map(|p| text(p, "right")).unwrap_or_default();
    c.pairs = hl.iter().map(|h| (h.clone(), partner(h))).collect();
    c.read = Some(r);
    Ok(())
}

fn compare(app: &mut SheetApp) -> Result<(), String> {
    let c = &app.collab.tools.crosscheck;
    let map: serde_json::Map<String, Json> = c
        .pairs
        .iter()
        .filter(|(l, _)| !l.eq_ignore_ascii_case(c.key_left.trim()))
        .map(|(l, r)| (l.clone(), if r.is_empty() { Json::Null } else { json!(r) }))
        .collect();
    let p = json!({
        "left": c.tracker.trim(),
        "right": right_side(c),
        "key": {"left": c.key_left, "right": c.key_right},
        "map": Json::Object(map),
        "headerRow": header_param(c),
    });
    if c.remember && !c.report_type.trim().is_empty() {
        let mut save = json!({"type": c.report_type.trim(), "key": p["key"], "map": p["map"]});
        let hr = header_param(c);
        if hr["left"].is_number() || hr["right"].is_number() {
            save["headerRow"] = hr;
        }
        app.run("data.crossCheckMap", save)?;
    }
    let r = app.session.run("data.keyedCompare", p.clone())?;
    let c = &mut app.collab.tools.crosscheck;
    c.result = Some(r);
    c.last = Some(p);
    c.tab = 0;
    Ok(())
}

pub fn windows(app: &mut SheetApp, ctx: &egui::Context) {
    form(app, ctx);
    results(app, ctx);
}

fn form(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.tools.crosscheck.form {
        return;
    }
    let mut open = true;
    let (mut read, mut go, mut browse) = (false, false, false);
    let can_browse = app.services.pick_open.is_some();
    egui::Window::new("Cross-check with Report").collapsible(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
        ui.set_max_width(680.0);
        let saved: Vec<String> = app
            .session
            .run("data.crossCheckMaps", json!({}))
            .ok()
            .and_then(|m| m.get("maps").and_then(Json::as_array).map(|a| a.iter().map(|x| text(x, "type")).collect()))
            .unwrap_or_default();
        let c = &mut app.collab.tools.crosscheck;
        ui.label("Compare a tracker range with a report exported from the design tool. Rows are matched on a key column; values are compared as written, never converted.");
        egui::Grid::new("dex_xc_form").num_columns(3).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
            ui.label("Tracker range");
            ui.add(egui::TextEdit::singleline(&mut c.tracker).hint_text("Sheet1!A3:K400").desired_width(380.0));
            ui.label("");
            ui.end_row();
            ui.label("Report file");
            ui.add(egui::TextEdit::singleline(&mut c.report).hint_text(r"Q:\Reports\pds_lines.csv or .xlsx").desired_width(380.0));
            if can_browse && ui.button("Browse…").on_hover_text("Pick the report file (CSV or XLSX)").clicked() {
                browse = true;
            }
            ui.end_row();
            ui.label("Sheet in the report");
            ui.add(egui::TextEdit::singleline(&mut c.report_sheet).hint_text("first sheet (XLSX only)").desired_width(380.0));
            ui.label("");
            ui.end_row();
            ui.label("Header row");
            ui.horizontal(|ui| {
                ui.label("tracker");
                ui.add(egui::TextEdit::singleline(&mut c.header_left).desired_width(50.0));
                ui.label("report");
                ui.add(egui::TextEdit::singleline(&mut c.header_right).hint_text("1").desired_width(50.0));
            });
            ui.label(RichText::new("sheet row numbers").weak());
            ui.end_row();
            ui.label("Report type");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.report_type).hint_text("e.g. PDS line list").desired_width(250.0));
                craft_ui::ComboBox::from_id_salt("dex_xc_saved").selected_text("Saved…").show_ui(ui, |ui| {
                    for t in &saved {
                        if ui.selectable_label(c.report_type == *t, t).clicked() {
                            c.report_type = t.clone();
                        }
                    }
                    if saved.is_empty() {
                        ui.label("No saved pairings in this spreadsheet yet.");
                    }
                });
            });
            ui.label("");
            ui.end_row();
        });
        let ready = !c.tracker.trim().is_empty() && !c.report.trim().is_empty();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, egui::Button::new("Read headers"))
                .on_disabled_hover_text("Give the tracker range and the report file first")
                .on_hover_text("Read both header rows and pair the columns by name (or by the saved pairing of the report type)")
                .clicked()
            {
                read = true;
            }
        });
        if let Some(r) = c.read.clone() {
            ui.separator();
            let hl: Vec<String> = headers_of(&r, "left");
            let hr: Vec<String> = headers_of(&r, "right");
            ui.horizontal(|ui| {
                ui.label("Key column: tracker");
                pick(ui, "dex_xc_kl", &hl, &mut c.key_left);
                ui.label("report");
                pick(ui, "dex_xc_kr", &hr, &mut c.key_right);
            });
            ui.label("Columns to compare (paired by header name; change a pairing here):");
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                egui::Grid::new("dex_xc_pairs").num_columns(2).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                    ui.strong("Tracker column");
                    ui.strong("Report column");
                    ui.end_row();
                    let key = c.key_left.clone();
                    for (i, (l, rt)) in c.pairs.iter_mut().enumerate() {
                        if l.eq_ignore_ascii_case(key.trim()) {
                            continue;
                        }
                        ui.label(l.as_str());
                        let shown = if rt.is_empty() { NOT_COMPARED.to_string() } else { rt.clone() };
                        craft_ui::ComboBox::from_id_salt(("dex_xc_pair", i)).selected_text(shown).width(260.0).show_ui(ui, |ui| {
                            if ui.selectable_label(rt.is_empty(), NOT_COMPARED).clicked() {
                                rt.clear();
                            }
                            for h in &hr {
                                if ui.selectable_label(rt == h, h).clicked() {
                                    *rt = h.clone();
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            });
            ui.checkbox(&mut c.remember, "Remember this pairing for the report type")
                .on_hover_text("Saved in this spreadsheet, so next week's report of the same type needs no pairing");
            let can = !c.key_left.is_empty() && !c.key_right.is_empty();
            let why = "Pick the key column on both sides";
            if ui.add_enabled(can, egui::Button::new("Compare")).on_disabled_hover_text(why).clicked() {
                go = true;
            }
            if c.remember && c.report_type.trim().is_empty() {
                ui.label(RichText::new("Give the report type a name to remember the pairing.").weak());
            }
        }
    });
    if browse
        && let Some(pick) = &app.services.pick_open
        && let Some(path) = pick()
    {
        app.collab.tools.crosscheck.report = path;
        app.collab.tools.crosscheck.read = None;
    }
    if read && let Err(e) = read_headers(app) {
        app.message = Some(("Cross-check with Report".into(), e));
    }
    if go {
        match compare(app) {
            Ok(()) => open = false,
            Err(e) => app.message = Some(("Cross-check with Report".into(), e)),
        }
    }
    if !open {
        app.collab.tools.crosscheck.form = false;
    }
}

fn headers_of(r: &Json, side: &str) -> Vec<String> {
    r.pointer(&format!("/{side}/headers"))
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_str).filter(|h| !h.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

fn pick(ui: &mut Ui, id: &str, items: &[String], value: &mut String) {
    craft_ui::ComboBox::from_id_salt(id).selected_text(value.clone()).width(180.0).show_ui(ui, |ui| {
        for h in items {
            if ui.selectable_label(value == h, h).clicked() {
                *value = h.clone();
            }
        }
    });
}

fn results(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(r) = app.collab.tools.crosscheck.result.clone() else { return };
    let mut open = true;
    let mut export = false;
    let title = format!("Cross-check: {} with {}", text(&r["left"], "label"), text(&r["right"], "label"));
    egui::Window::new(title).collapsible(false).open(&mut open).default_width(720.0).show(ctx, |ui| {
        let n = |k: &str| r.pointer(&format!("/counts/{k}")).and_then(Json::as_u64).unwrap_or(0);
        let tabs = [
            ("In tracker only", n("onlyLeft")),
            ("In report only", n("onlyRight")),
            ("Different", n("changedCells")),
        ];
        ui.horizontal(|ui| {
            for (i, (label, count)) in tabs.iter().enumerate() {
                let on = usize::from(app.collab.tools.crosscheck.tab) == i;
                if ui.selectable_label(on, format!("{label} ({count})")).clicked() {
                    app.collab.tools.crosscheck.tab = i as u8;
                }
            }
            ui.separator();
            ui.label(RichText::new(format!("{} rows agree", n("unchanged"))).weak());
            if ui.button("Export to sheet").on_hover_text("Write all three lists to a new sheet of this spreadsheet").clicked() {
                export = true;
            }
        });
        ui.label(
            RichText::new(format!(
                "Matched on {} (tracker) and {} (report). Values are shown as written in each file; nothing is converted, and which side is right is for you to decide.",
                text(&r["key"], "left"),
                text(&r["key"], "right")
            ))
            .weak(),
        );
        if r.get("truncated").and_then(Json::as_bool) == Some(true) {
            ui.label(RichText::new("Some lists are cut short here; Export to sheet writes every row.").weak());
        }
        let unpaired = |side: &str| -> Vec<String> {
            r.pointer(&format!("/unpaired/{side}")).and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).map(str::to_string).collect()).unwrap_or_default()
        };
        let (ul, ur) = (unpaired("left"), unpaired("right"));
        if !ul.is_empty() || !ur.is_empty() {
            ui.label(RichText::new(format!("Not compared: tracker {} / report {}.", join_or_none(&ul), join_or_none(&ur))).weak());
        }
        ui.separator();
        let tab = app.collab.tools.crosscheck.tab;
        let rows_key = ["onlyLeft", "onlyRight", "changed"].get(usize::from(tab)).copied().unwrap_or("changed");
        let rows: Vec<Json> = r.get(rows_key).and_then(Json::as_array).cloned().unwrap_or_default();
        if rows.is_empty() {
            ui.label(match tab {
                0 => "Every key in the tracker is in the report.",
                1 => "Every key in the report is in the tracker.",
                _ => "No differences in the compared columns.",
            });
            return;
        }
        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            let cols = if tab == 2 { 5 } else { 3 };
            egui::Grid::new(("dex_xc_rows", tab)).num_columns(cols).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                let heads: &[&str] = if tab == 2 { &["Key", "Column", "Tracker", "Report", "Where"] } else { &["Key", "Row", "Go to"] };
                for h in heads {
                    ui.strong(*h);
                }
                ui.end_row();
                for row in rows.iter().take(ROWS_SHOWN) {
                    ui.label(text(row, "key"));
                    if tab == 2 {
                        let col = if text(row, "column") == text(row, "rightColumn") { text(row, "column") } else { format!("{} / {}", text(row, "column"), text(row, "rightColumn")) };
                        ui.label(col);
                        ui.label(text(row, "left"));
                        ui.label(text(row, "right"));
                        let at = text(row, "leftCell");
                        if at.is_empty() {
                            ui.label(format!("row {}", text(row, "leftRow")));
                        } else {
                            link(app, ui, &at);
                        }
                    } else {
                        ui.label(text(row, "row"));
                        let at = text(row, "cell");
                        if at.is_empty() {
                            ui.label("in the report file");
                        } else {
                            link(app, ui, &at);
                        }
                    }
                    ui.end_row();
                }
            });
            if rows.len() > ROWS_SHOWN {
                ui.label(RichText::new(format!("Showing the first {ROWS_SHOWN}. Export to sheet writes them all.")).weak());
            }
        });
    });
    if export && let Some(p) = app.collab.tools.crosscheck.last.clone() {
        match app.run("data.keyedCompareToSheet", p) {
            Ok(v) => {
                app.message = Some(("Cross-check with Report".into(), format!("Written to sheet {}: {} rows.", text(&v, "sheet"), text(&v, "rows"))))
            }
            Err(e) => app.message = Some(("Cross-check with Report".into(), e)),
        }
    }
    if !open {
        app.collab.tools.crosscheck.result = None;
    }
}

fn join_or_none(v: &[String]) -> String {
    if v.is_empty() { "none".into() } else { v.join(", ") }
}
