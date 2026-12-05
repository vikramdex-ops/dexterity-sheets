//! Review ▸ What Moved: what changed status this week in the open shared workbook. The office
//! server counts the changes (`Server::status_transitions`, `crates/collab/src/moved.rs`); this
//! window asks it, shows the counts with their rows (Go to cell, who, when), and exports the rows
//! to a new sheet.

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use egui::{RichText, Ui};
use gridcraft_collab::moved::{Group, Moved, MovedColumn, stamp};
use gridcraft_collab::proto::ClientMsg;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::icons::Icon;
use crate::theme::Tokens;
use crate::widgets::small_button;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Period {
    #[default]
    SinceMonday,
    Last7,
    Last30,
    /// Given by a command: (from, to) in ms.
    Custom(i64, i64),
}

#[derive(Default)]
pub struct MovedUi {
    open: bool,
    period: Period,
    /// The report for the period asked: (book, from, to, report).
    report: Option<(String, i64, i64, Moved)>,
    /// What was asked of the server: (book, from, to).
    asked: Option<(String, i64, i64)>,
    /// Export as soon as the report arrives (a command asked for it).
    export_pending: bool,
    /// The sheet the last export made, shown under the buttons.
    note: Option<String>,
}

fn midnight(d: NaiveDate) -> i64 {
    d.and_hms_opt(0, 0, 0).and_then(|t| Local.from_local_datetime(&t).earliest()).map_or(0, |t| t.timestamp_millis())
}

/// `[from, to)` in ms: today ends the period, so a change made now is in it.
fn range_of(p: Period) -> (i64, i64) {
    let today = Local::now().date_naive();
    let end = midnight(today + Duration::days(1));
    match p {
        Period::SinceMonday => (midnight(today - Duration::days(i64::from(today.weekday().num_days_from_monday()))), end),
        Period::Last7 => (midnight(today - Duration::days(6)), end),
        Period::Last30 => (midnight(today - Duration::days(29)), end),
        Period::Custom(f, t) => (f, t),
    }
}

/// `from`/`to` of a command: ms since 1970, or `YYYY-MM-DD` (a `to` day is in the period).
fn parse_bound(v: &Json, is_to: bool) -> Result<Option<i64>, String> {
    match v {
        Json::Null => Ok(None),
        Json::Number(n) => n.as_i64().map(Some).ok_or_else(|| "from and to are whole milliseconds since 1970, or YYYY-MM-DD".to_string()),
        Json::String(s) => {
            let d = NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| format!("\"{s}\" is not a date: use YYYY-MM-DD"))?;
            Ok(Some(midnight(if is_to { d + Duration::days(1) } else { d })))
        }
        _ => Err("from and to are whole milliseconds since 1970, or YYYY-MM-DD".into()),
    }
}

/// The book the active document is shared as.
fn shared_book(app: &SheetApp) -> Option<String> {
    let d = app.session.active()?;
    app.collab.shared(d.uid).map(|sd| sd.book.id.clone())
}

const NEEDS_SHARED: &str = "What Moved needs a shared workbook: it counts the changes the office server has kept. Open one from File › Shared, or share this workbook there.";

/// `review.whatMoved {from?, to?, export?}`: opens the window, asks the server, and returns the
/// report once it is here (the first call returns `{requested: true}`; call again).
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    if id != "review.whatMoved" {
        return None;
    }
    Some(run(app, p))
}

fn run(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    let from = parse_bound(p.get("from").unwrap_or(&Json::Null), false)?;
    let to = parse_bound(p.get("to").unwrap_or(&Json::Null), true)?;
    let export = p.get("export").and_then(Json::as_bool).unwrap_or(false);
    app.collab.moved.open = true;
    let Some(book) = shared_book(app) else { return Err(NEEDS_SHARED.into()) };
    if !app.collab.signed_in() {
        return Err("Connect to the office server first (File › Shared).".into());
    }
    if from.is_some() || to.is_some() {
        let (f, t) = range_of(Period::SinceMonday);
        let (f, t) = (from.unwrap_or(f), to.unwrap_or(t));
        if t <= f {
            return Err("`to` must be after `from`.".into());
        }
        app.collab.moved.period = Period::Custom(f, t);
    }
    let (f, t) = range_of(app.collab.moved.period);
    app.session.run("review.whatMoved", json!({})).map_err(|e| e.to_string())?;
    ask(app, &book, f, t);
    match &app.collab.moved.report {
        Some((b, rf, rt, m)) if *b == book && (*rf, *rt) == (f, t) => {
            let m = m.clone();
            if export {
                let n = export_rows(app, &m)?;
                return Ok(json!({"report": m, "exported": n}));
            }
            Ok(serde_json::to_value(&m).unwrap_or(Json::Null))
        }
        _ => {
            app.collab.moved.export_pending = export;
            Ok(json!({"requested": true, "note": "The office server is working it out; run review.whatMoved again for the answer"}))
        }
    }
}

fn ask(app: &mut SheetApp, book: &str, from: i64, to: i64) {
    let key = (book.to_string(), from, to);
    if app.collab.moved.asked.as_ref() != Some(&key) {
        app.collab.send(ClientMsg::WhatMoved { book: key.0.clone(), from, to });
        app.collab.moved.asked = Some(key);
    }
}

/// The server's answer.
pub fn on_moved(app: &mut SheetApp, book: String, moved: Moved) {
    if app.collab.moved.asked.as_ref() != Some(&(book.clone(), moved.from, moved.to)) {
        return;
    }
    let (f, t) = (moved.from, moved.to);
    let pending = std::mem::take(&mut app.collab.moved.export_pending);
    app.collab.moved.report = Some((book, f, t, moved.clone()));
    if pending {
        match export_rows(app, &moved) {
            Ok(_) => {}
            Err(e) => app.message = Some(("Dexterity Sheets".into(), e)),
        }
    }
}

/// Writes the report's rows into a new sheet. Returns how many rows (without the header).
pub fn export_rows(app: &mut SheetApp, m: &Moved) -> Result<usize, String> {
    let table = m.table();
    if table.len() < 2 {
        return Err("Nothing moved in this period, so there is nothing to export.".into());
    }
    let r = app.run("home.insertSheet", json!({"name": "What Moved"})).or_else(|_| app.run("home.insertSheet", json!({})))?;
    app.run("range.setValues", json!({"range": "A1", "values": table, "parse": false}))?;
    let _ = app.run("home.autofitColumnWidth", json!({"cols": "A:J"}));
    let name = r.get("name").and_then(Json::as_str).unwrap_or("What Moved").to_string();
    app.collab.moved.note = Some(format!("Exported {} row(s) to the new sheet \"{name}\".", table.len() - 1));
    Ok(table.len() - 1)
}

/// Review ▸ What Moved.
pub fn review_button(app: &mut SheetApp, ui: &mut Ui) {
    if small_button(
        ui,
        Icon::Clock,
        "What Moved",
        "Status changes of this shared workbook's guarded columns this week, and what became overdue",
        false,
    )
    .clicked()
    {
        app.run_or_alert("review.whatMoved", json!({}));
    }
}

fn count_line(c: &MovedColumn) -> String {
    let mut parts: Vec<String> =
        c.groups.iter().map(|g| format!("{} {} → {}{}", g.rows.len(), g.shown_from(), g.to, if g.reopened { " (reopened)" } else { "" })).collect();
    if let Some(o) = &c.overdue
        && !o.rows.is_empty()
    {
        parts.push(format!("{} newly overdue", o.rows.len()));
    }
    if parts.is_empty() { "nothing moved".into() } else { parts.join(", ") }
}

trait Label {
    fn shown_from(&self) -> String;
}
impl Label for Group {
    fn shown_from(&self) -> String {
        if self.from.is_empty() { "(blank)".into() } else { self.from.clone() }
    }
}

pub fn window(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.moved.open {
        return;
    }
    let mut open = true;
    let mut go: Option<(String, String)> = None;
    let mut export = false;
    egui::Window::new("What Moved").open(&mut open).default_width(560.0).show(ctx, |ui| {
        let t = Tokens::get(ui.ctx());
        let Some(book) = shared_book(app) else {
            ui.label(RichText::new(NEEDS_SHARED).italics());
            return;
        };
        let before = app.collab.moved.period;
        ui.horizontal(|ui| {
            ui.label("Period");
            ui.selectable_value(&mut app.collab.moved.period, Period::SinceMonday, "Since Monday");
            ui.selectable_value(&mut app.collab.moved.period, Period::Last7, "Last 7 days");
            ui.selectable_value(&mut app.collab.moved.period, Period::Last30, "Last 30 days");
            if matches!(app.collab.moved.period, Period::Custom(..)) {
                ui.label(RichText::new("Custom").strong());
            }
        });
        let (from, to) = range_of(app.collab.moved.period);
        if before != app.collab.moved.period {
            app.collab.moved.report = None;
        }
        ask(app, &book, from, to);
        ui.label(
            RichText::new(format!("{} to {}", stamp(from).split(' ').next().unwrap_or(""), stamp(to - 1).split(' ').next().unwrap_or("")))
                .color(t.text_dim)
                .small(),
        );
        let report = app.collab.moved.report.as_ref().filter(|(b, f, tt, _)| *b == book && (*f, *tt) == (from, to)).map(|r| r.3.clone());
        ui.horizontal(|ui| {
            let ready = report.is_some();
            ui.add_enabled_ui(ready, |ui| {
                if small_button(ui, Icon::Share, "Export", "Write these rows into a new sheet of this workbook", false).clicked() {
                    export = true;
                }
            });
            if !ready {
                ui.label(RichText::new("Asking the office server…").color(t.text_dim));
            } else if small_button(ui, Icon::Clock, "Refresh", "Ask again (the server keeps an answer for ten minutes)", false).clicked() {
                app.collab.moved.asked = None;
            }
        });
        if let Some(n) = &app.collab.moved.note {
            ui.label(RichText::new(n).color(t.text_dim).small());
        }
        let Some(m) = report else { return };
        ui.label(RichText::new(&m.rule).color(t.text_dim).small());
        ui.label(RichText::new(format!("Worked out at {}.", stamp(m.computed))).color(t.text_dim).small());
        ui.separator();
        if m.columns.is_empty() {
            ui.label(RichText::new("This workbook has no guarded Status column. Data › Tracker Column… makes one.").italics());
        }
        egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
            for (ci, c) in m.columns.iter().enumerate() {
                let name = if c.header.is_empty() { format!("column {}", c.column) } else { c.header.clone() };
                ui.label(RichText::new(format!("{} · {name}", c.sheet)).strong());
                ui.label(RichText::new(count_line(c)).color(t.text_dim));
                for (gi, g) in c.groups.iter().enumerate() {
                    let title = format!("{} {} → {}{}", g.rows.len(), g.shown_from(), g.to, if g.reopened { " (reopened)" } else { "" });
                    egui::CollapsingHeader::new(title).id_salt(("moved", ci, gi)).show(ui, |ui| {
                        for r in &g.rows {
                            ui.horizontal(|ui| {
                                if ui.link(&r.cell).clicked() {
                                    go = Some((c.sheet.clone(), r.cell.clone()));
                                }
                                if !r.key.is_empty() {
                                    ui.label(&r.key);
                                }
                                ui.label(RichText::new(format!("{} · {}", r.display, stamp(r.time))).color(t.text_dim).small());
                                if r.before_guard {
                                    ui.label(RichText::new("before guard").italics().small());
                                }
                            });
                        }
                    });
                }
                if let Some(o) = c.overdue.as_ref().filter(|o| !o.rows.is_empty()) {
                    let title = format!(
                        "{} newly overdue (date in {}, status not {})",
                        o.rows.len(),
                        if o.date_header.is_empty() { o.date_column.clone() } else { o.date_header.clone() },
                        o.done
                    );
                    egui::CollapsingHeader::new(title).id_salt(("overdue", ci)).show(ui, |ui| {
                        for r in &o.rows {
                            ui.horizontal(|ui| {
                                if ui.link(&r.cell).clicked() {
                                    go = Some((c.sheet.clone(), r.cell.clone()));
                                }
                                if !r.key.is_empty() {
                                    ui.label(&r.key);
                                }
                                let status = if r.status.is_empty() { "no status".to_string() } else { r.status.clone() };
                                ui.label(RichText::new(format!("due {} · {status}", r.due)).color(t.text_dim).small());
                                if r.time > 0 {
                                    ui.label(RichText::new(format!("date set by {} · {}", r.display, stamp(r.time))).color(t.text_dim).small());
                                }
                            });
                        }
                    });
                }
                ui.separator();
            }
        });
    });
    if !open {
        app.collab.moved.open = false;
    }
    if let Some((sheet, cell)) = go {
        let _ = app.run("sheet.activate", json!({"sheet": sheet}));
        let _ = app.run("selection.set", json!({"range": cell}));
        app.grid.ensure_visible = true;
    }
    if export {
        let m = app.collab.moved.report.as_ref().map(|r| r.3.clone());
        if let Some(m) = m
            && let Err(e) = export_rows(app, &m)
        {
            app.message = Some(("Dexterity Sheets".into(), e));
        }
    }
}
