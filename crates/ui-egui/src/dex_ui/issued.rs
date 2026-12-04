//! Issued baselines: Review ▸ Versions ▸ Mark as issued…, and Review ▸ Changes Since Issue.
//!
//! The server keeps a version flagged as issued, with who marked it and when
//! (`crates/collab/src/server.rs`, `ClientMsg::MarkIssued`). Changes Since Issue compares the
//! open sheet with such a version, or with a saved file when the workbook is not shared. The
//! engine commands do the comparison (`crates/engine/src/cmd/dex/issued.rs`:
//! `review.changesSinceIssue`, `review.changesSinceIssueSheet`); this module fetches the issued
//! version from the server, hands it over as a file, and shows the three lists with Go to cell.
//!
//! UI commands: `versions.markIssued {label}`, `versions.issued {}` and
//! `review.changesSinceIssue` (a server baseline `{version}` or `"issued"` is fetched here; a
//! file baseline runs straight in the engine).

use std::path::PathBuf;

use egui::{RichText, Ui, vec2};
use gridcraft_collab::proto::{ClientMsg, VersionInfo};
use serde_json::{Value as Json, json};

use super::tools::{link, text};
use crate::SheetApp;

const TITLE: &str = "Changes Since Issue";
const ROWS_SHOWN: usize = 2_000;

/// A server version being fetched for a comparison.
struct Pending {
    version: String,
    params: Json,
}

#[derive(Default)]
pub struct Issued {
    /// The Changes Since Issue form.
    pub form: bool,
    /// The Mark as issued dialog.
    pub mark: bool,
    mark_label: String,
    use_file: bool,
    version: String,
    file: String,
    key: String,
    header_row: String,
    delta: bool,
    pending: Option<Pending>,
    result: Option<Json>,
    /// The parameters of the shown comparison (the Δ copy repeats them).
    last: Option<Json>,
    /// The file an issued version was written to for the comparison.
    temp: Option<PathBuf>,
    tab: u8,
}

impl Issued {
    /// The result of the last comparison, while its window is open.
    pub fn result(&self) -> Option<&Json> {
        self.result.as_ref()
    }

    /// Opens the Mark as issued dialog; a label already typed (in the Versions pane) is kept.
    pub fn open_mark(&mut self, label: &str) {
        self.mark = true;
        if !label.trim().is_empty() {
            self.mark_label = label.trim().to_string();
        }
    }
}

/// `when` for a time stored as milliseconds, in the PC's time zone, with the date: the text that
/// goes into the Δ column header, so it must not depend on today's date.
fn stamp(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map(|t| t.format("%d %b %Y %H:%M").to_string()).unwrap_or_default()
}

/// The issued versions of the active shared workbook, newest first.
fn issued_versions(app: &SheetApp) -> Vec<VersionInfo> {
    let mut v: Vec<VersionInfo> = app.collab.versions.iter().filter(|v| v.issued.is_some()).cloned().collect();
    v.sort_by_key(|v| std::cmp::Reverse(v.issued.as_ref().map_or(v.time, |i| i.time)));
    v
}

fn shared_book(app: &SheetApp) -> Option<(String, bool)> {
    let d = app.session.active()?;
    app.collab.shared(d.uid).map(|sd| (sd.book.id.clone(), sd.read_only))
}

fn online(app: &SheetApp) -> bool {
    app.collab.client.as_ref().is_some_and(|c| c.online())
}

fn issued_json(v: &VersionInfo, app: &SheetApp) -> Json {
    let i = v.issued.as_ref();
    json!({"id": v.id, "label": v.label, "by": i.map(|i| i.by.clone()), "display": i.map(|i| app.collab.display_of(&i.by)),
           "time": i.map_or(v.time, |i| i.time), "timeText": stamp(i.map_or(v.time, |i| i.time)), "seq": v.seq})
}

pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    match id {
        "versions.issued" => Some(list(app)),
        "versions.markIssued" => Some(mark(app, p)),
        "review.changesSinceIssue" => Some(changes(app, p)),
        _ => None,
    }
}

fn list(app: &mut SheetApp) -> Result<Json, String> {
    let Some((book, _)) = shared_book(app) else {
        return Ok(json!({"shared": false, "issued": []}));
    };
    // The list is the server's; ask again so the next call is current.
    if online(app) {
        app.collab.send(ClientMsg::Versions { book });
    }
    let v: Vec<Json> = issued_versions(app).iter().map(|v| issued_json(v, app)).collect();
    Ok(json!({"shared": true, "issued": v}))
}

fn mark(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    let label = p.get("label").and_then(Json::as_str).unwrap_or("").trim().to_string();
    if label.is_empty() {
        if p.get("show").and_then(Json::as_bool) != Some(true) {
            return Err("give `label` (for example \"Rev B · IFC · 4 Dec\"), or `show: true` to open the Mark as issued dialog".into());
        }
        app.collab.tools.issued.open_mark("");
        return Ok(Json::Null);
    }
    send_mark(app, &label)?;
    Ok(json!({"sent": true, "label": label}))
}

fn send_mark(app: &mut SheetApp, label: &str) -> Result<(), String> {
    let Some((book, read_only)) = shared_book(app) else {
        return Err("Mark as issued is for shared workbooks: share this workbook first (File › Shared). A workbook that is not shared is compared with a saved file instead".into());
    };
    if read_only {
        return Err("this workbook is open view-only: only someone who can edit it can mark it as issued".into());
    }
    if !online(app) {
        return Err("Not connected to the office server right now: try again when it is back".into());
    }
    if !app.collab.try_send(ClientMsg::MarkIssued { book, label: label.to_string() }) {
        return Err("the request could not be sent to the office server".into());
    }
    Ok(())
}

fn changes(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    let Some(base) = p.get("baseline").filter(|b| !b.is_null()) else {
        if p.get("show").and_then(Json::as_bool) != Some(true) {
            return Err("give `baseline` (a saved file, an issued version's id, or \"issued\" for the newest) and `key`, or `show: true` to open the Changes Since Issue form".into());
        }
        open_form(app);
        return Ok(Json::Null);
    };
    // A version on the server: fetched here, compared when it arrives.
    let wanted = match base {
        Json::String(s) if matches!(s.trim().to_lowercase().as_str(), "issued" | "newest" | "latest") => Some(String::new()),
        Json::Object(o) if o.contains_key("version") && !o.contains_key("file") => {
            Some(o.get("version").and_then(Json::as_str).unwrap_or("").to_string())
        }
        _ => None,
    };
    if let Some(want) = wanted {
        let list = issued_versions(app);
        if shared_book(app).is_none() {
            return Err("this workbook is not shared, so there is no issued version on the server: give `baseline` as a saved file".into());
        }
        let v = if want.is_empty() || want.eq_ignore_ascii_case("newest") { list.first() } else { list.iter().find(|v| v.id == want) }
            .cloned()
            .ok_or_else(|| "no issued version of this workbook: use Mark as issued… when you issue it".to_string())?;
        let (book, _) = shared_book(app).ok_or("this workbook is not shared")?;
        if p.get("key").is_none_or(Json::is_null) {
            return Err("key is missing: name the key column's header (for example \"Tag No\")".into());
        }
        let i = v.issued.clone().ok_or("that version is not marked as issued")?;
        let mut params = p.clone();
        params["baselineLabel"] = json!(v.label);
        params["baselineTime"] = json!(stamp(i.time));
        if !app.collab.try_send(ClientMsg::GetVersion { book, version: v.id.clone() }) {
            return Err("Not connected to the office server right now: try again when it is back".into());
        }
        app.collab.tools.issued.pending = Some(Pending { version: v.id.clone(), params });
        return Ok(
            json!({"pending": true, "version": v.id, "label": v.label, "note": "the issued version is being fetched; the comparison opens in the Changes Since Issue window"}),
        );
    }
    run_compare(app, p.clone(), None)
}

/// Runs the comparison and opens its window; `temp` is the file an issued version was written to.
fn run_compare(app: &mut SheetApp, p: Json, temp: Option<PathBuf>) -> Result<Json, String> {
    let r = app.session.run("review.changesSinceIssue", p.clone());
    let mut r = match r {
        Ok(r) => r,
        Err(e) => {
            if let Some(t) = temp {
                let _ = std::fs::remove_file(t);
            }
            return Err(e);
        }
    };
    if p.get("delta").and_then(Json::as_bool) == Some(true) {
        match app.run("review.changesSinceIssueSheet", p.clone()) {
            Ok(d) => r["delta"] = d,
            Err(e) => r["delta"] = json!({"error": e}),
        }
    }
    let c = &mut app.collab.tools.issued;
    if let Some(old) = c.temp.take() {
        let _ = std::fs::remove_file(old);
    }
    c.temp = temp;
    c.result = Some(r.clone());
    c.last = Some(p);
    c.tab = 0;
    Ok(r)
}

/// An issued version has arrived from the server. `true` when it was the one a comparison waits
/// for (the caller then does not open it as a copy).
pub fn on_version(app: &mut SheetApp, version: &str, xlsx: &str) -> bool {
    let waiting = app.collab.tools.issued.pending.as_ref().is_some_and(|p| p.version == version);
    if !waiting {
        return false;
    }
    let Some(pending) = app.collab.tools.issued.pending.take() else { return true };
    let bytes = match gridcraft_collab::proto::unb64(xlsx) {
        Ok(b) => b,
        Err(e) => {
            app.message = Some((TITLE.into(), format!("Could not read the issued version: {e}")));
            return true;
        }
    };
    let name = format!("dexsheets-issued-{}-{}.xlsx", std::process::id(), version.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
    let path = std::env::temp_dir().join(name);
    if let Err(e) = std::fs::write(&path, bytes) {
        app.message = Some((TITLE.into(), format!("Could not keep the issued version for the comparison: {e}")));
        return true;
    }
    let mut p = pending.params;
    p["baseline"] = json!({"file": path.to_string_lossy()});
    if let Err(e) = run_compare(app, p, Some(path)) {
        app.message = Some((TITLE.into(), e));
    }
    true
}

fn open_form(app: &mut SheetApp) {
    let newest = issued_versions(app).first().map(|v| v.id.clone());
    let shared = shared_book(app).is_some();
    if shared
        && online(app)
        && let Some((book, _)) = shared_book(app)
    {
        app.collab.send(ClientMsg::Versions { book });
    }
    let c = &mut app.collab.tools.issued;
    c.form = true;
    if c.version.is_empty() {
        c.version = newest.unwrap_or_default();
    }
    // Nothing on the server to compare with (not shared, or nothing issued yet): a file.
    c.use_file = !shared;
}

/// Review ▸ Changes: Changes Since Issue and Mark as Issued.
pub fn review_buttons(app: &mut SheetApp, ui: &mut Ui) {
    use crate::icons::Icon;
    use crate::widgets::small_button;
    if small_button(
        ui,
        Icon::Duplicates,
        "Changes Since Issue",
        "Rows added, removed and changed since an issued baseline: a version marked as issued, or a saved file",
        false,
    )
    .clicked()
    {
        app.run_or_alert("review.changesSinceIssue", json!({"show": true}));
    }
    if small_button(
        ui,
        Icon::Book,
        "Mark as Issued",
        "Keep this shared workbook as an issued version with a label such as Rev B · IFC · 4 Dec",
        false,
    )
    .clicked()
    {
        app.run_or_alert("versions.markIssued", json!({"show": true}));
    }
}

fn header_row_number(s: &str) -> Option<u32> {
    s.trim().parse::<u32>().ok().filter(|n| *n >= 1)
}

/// The headers of the active sheet's table (its used range, from the header row).
fn current_headers(app: &SheetApp, header_row: Option<u32>) -> Vec<String> {
    use gridcraft_engine::core::CellRef;
    let Some(d) = app.session.active() else { return Vec::new() };
    let Some(sh) = d.wb.active() else { return Vec::new() };
    let Some(used) = sh.used_range() else { return Vec::new() };
    let row = header_row.map_or(used.start.row, |n| n - 1);
    (used.start.col..=used.end.col).map(|c| sh.value(CellRef::new(row, c)).display().trim().to_string()).filter(|h| !h.is_empty()).collect()
}

pub fn windows(app: &mut SheetApp, ctx: &egui::Context) {
    mark_dialog(app, ctx);
    form(app, ctx);
    results(app, ctx);
}

fn mark_dialog(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.tools.issued.mark {
        return;
    }
    let mut open = true;
    let mut go = false;
    let why = match shared_book(app) {
        None => Some("Share this workbook first (File › Shared)"),
        Some((_, true)) => Some("This workbook is open view-only"),
        Some(_) if !online(app) => Some("Not connected to the office server right now"),
        _ => None,
    };
    egui::Window::new("Mark as issued").collapsible(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
        ui.set_max_width(460.0);
        ui.label("The server keeps this workbook as it is now and records that you marked it as issued, and when. Later, Changes Since Issue lists what moved since then.");
        let c = &mut app.collab.tools.issued;
        ui.horizontal(|ui| {
            ui.label("Label");
            ui.add(egui::TextEdit::singleline(&mut c.mark_label).hint_text("Rev B · IFC · 4 Dec").desired_width(300.0));
        });
        let ready = !c.mark_label.trim().is_empty() && why.is_none();
        let reason = why.unwrap_or("Give the issue a label, for example Rev B · IFC · 4 Dec");
        if ui.add_enabled(ready, egui::Button::new("Mark as issued")).on_disabled_hover_text(reason).clicked() {
            go = true;
        }
        if let Some(w) = why {
            ui.label(RichText::new(w).weak());
        }
    });
    if go {
        let label = app.collab.tools.issued.mark_label.trim().to_string();
        match send_mark(app, &label) {
            Ok(()) => {
                app.toast = Some((format!("Marked as issued: {label}"), crate::now_ms()));
                open = false;
            }
            Err(e) => app.message = Some(("Mark as issued".into(), e)),
        }
    }
    if !open {
        app.collab.tools.issued.mark = false;
    }
}

fn form(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.tools.issued.form {
        return;
    }
    let mut open = true;
    let (mut go, mut browse) = (false, false);
    let can_browse = app.services.pick_open.is_some();
    let versions = issued_versions(app);
    let shared = shared_book(app).is_some();
    let can_server = shared && !versions.is_empty();
    // How each issued version is listed: label, who marked it, when.
    let shown: Vec<(String, String)> = versions
        .iter()
        .map(|v| match &v.issued {
            Some(i) => (v.id.clone(), format!("{} · {} · {}", v.label, app.collab.display_of(&i.by), stamp(i.time))),
            None => (v.id.clone(), v.label.clone()),
        })
        .collect();
    let headers = current_headers(app, header_row_number(&app.collab.tools.issued.header_row));
    let waiting = app.collab.tools.issued.pending.is_some();
    egui::Window::new(TITLE).collapsible(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
        ui.set_max_width(640.0);
        ui.label("Compare this sheet with an issued baseline. Rows are matched on a key column; values are compared as written, never converted.");
        let c = &mut app.collab.tools.issued;
        ui.horizontal(|ui| {
            ui.radio_value(&mut c.use_file, false, "Issued version on the server").on_hover_text("A version of this shared workbook someone marked as issued");
            ui.radio_value(&mut c.use_file, true, "Saved file");
        });
        if !c.use_file {
            if !shared {
                ui.label(RichText::new("This workbook is not shared, so the server has no issued version of it. Pick a saved file.").weak());
            } else if versions.is_empty() {
                ui.label(RichText::new("Nobody has marked this workbook as issued yet. Use Mark as Issued when you issue it, or pick a saved file.").weak());
            } else {
                let current = shown.iter().find(|(id, _)| *id == c.version).or(shown.first()).map(|(_, t)| t.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label("Baseline");
                    craft_ui::ComboBox::from_id_salt("dex_issued_version").selected_text(current).width(440.0).show_ui(ui, |ui| {
                        for (id, text) in &shown {
                            if ui.selectable_label(c.version == *id, text).clicked() {
                                c.version = id.clone();
                            }
                        }
                    });
                });
            }
        } else {
            ui.horizontal(|ui| {
                ui.label("Baseline file");
                ui.add(egui::TextEdit::singleline(&mut c.file).hint_text(r"Q:\Issued\Rev B.xlsx or .csv").desired_width(380.0));
                if can_browse && ui.button("Browse…").on_hover_text("Pick the saved copy that was issued (CSV or XLSX)").clicked() {
                    browse = true;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("Header row");
            ui.add(egui::TextEdit::singleline(&mut c.header_row).hint_text("first row").desired_width(60.0));
            ui.label(RichText::new("sheet row number; the baseline uses the same row").weak());
        });
        ui.horizontal(|ui| {
            ui.label("Key column");
            craft_ui::ComboBox::from_id_salt("dex_issued_key").selected_text(if c.key.is_empty() { "Pick the key column".to_string() } else { c.key.clone() }).width(220.0).show_ui(
                ui,
                |ui| {
                    for h in &headers {
                        if ui.selectable_label(&c.key == h, h).clicked() {
                            c.key = h.clone();
                        }
                    }
                },
            );
            ui.label(RichText::new("the column whose value names a row, such as a tag or line number").weak());
        });
        ui.checkbox(&mut c.delta, "Also write a copy of the sheet with a Δ column")
            .on_hover_text("The copy marks each row New or Changed: <columns>; rows removed since the baseline follow, marked Deleted. The header names the baseline and its time.");
        let base_ok = if c.use_file { !c.file.trim().is_empty() } else { can_server };
        let ready = base_ok && !c.key.is_empty() && !waiting;
        let why = if waiting {
            "Fetching the issued version from the server"
        } else if !base_ok {
            "Choose a baseline first"
        } else {
            "Pick the key column first"
        };
        if ui.add_enabled(ready, egui::Button::new("Compare")).on_disabled_hover_text(why).clicked() {
            go = true;
        }
        if waiting {
            ui.label("Fetching the issued version…");
        }
    });
    if browse
        && let Some(pick) = &app.services.pick_open
        && let Some(path) = pick()
    {
        app.collab.tools.issued.file = path;
    }
    if go {
        let c = &app.collab.tools.issued;
        let mut p = json!({"key": c.key, "delta": c.delta});
        if let Some(n) = header_row_number(&c.header_row) {
            p["headerRow"] = json!(n);
        }
        if c.use_file {
            let file = c.file.trim().trim_matches('"').to_string();
            // A file's time is when it was last saved: the Δ column header states it.
            let stamp_of = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            p["baseline"] = json!({"file": file});
            p["baselineLabel"] = json!(std::path::Path::new(&file).file_name().and_then(|n| n.to_str()).unwrap_or("saved file"));
            if let Some(d) = stamp_of {
                p["baselineTime"] = json!(stamp(d.as_millis() as i64));
            }
        } else {
            p["baseline"] = json!({"version": if c.version.is_empty() { "newest" } else { c.version.as_str() }});
        }
        match changes(app, &p) {
            Ok(_) => open = false,
            Err(e) => app.message = Some((TITLE.into(), e)),
        }
    }
    if !open {
        app.collab.tools.issued.form = false;
    }
}

fn results(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(r) = app.collab.tools.issued.result.clone() else { return };
    let mut open = true;
    let mut delta = false;
    let label = text(&r["baseline"], "label");
    let time = text(&r["baseline"], "time");
    let title = format!("{TITLE}: {label}");
    egui::Window::new(title).collapsible(false).open(&mut open).default_width(720.0).show(ctx, |ui| {
        let n = |k: &str| r.pointer(&format!("/counts/{k}")).and_then(Json::as_u64).unwrap_or(0);
        let tabs = [("Added", n("added")), ("Removed", n("removed")), ("Changed cells", n("changedCells"))];
        ui.horizontal(|ui| {
            for (i, (name, count)) in tabs.iter().enumerate() {
                let on = usize::from(app.collab.tools.issued.tab) == i;
                if ui.selectable_label(on, format!("{name} ({count})")).clicked() {
                    app.collab.tools.issued.tab = i as u8;
                }
            }
            ui.separator();
            ui.label(RichText::new(format!("{} rows in {} changed, {} unchanged", n("changedRows"), n("changedCells"), n("unchanged"))).weak());
            let wrote = r.get("delta").is_some_and(|d| d.get("sheet").is_some());
            if ui
                .add_enabled(!wrote, egui::Button::new("Write Δ copy"))
                .on_hover_text("A copy of the sheet with a Δ column: New, Changed: <columns>, Deleted")
                .on_disabled_hover_text("The Δ copy is already written")
                .clicked()
            {
                delta = true;
            }
        });
        let when = if time.is_empty() { String::new() } else { format!(", {time}") };
        ui.label(
            RichText::new(format!(
                "Baseline: {label}{when}. Matched on {}. Values are compared as written; which side is right is for you to decide.",
                text(&r["key"], "current")
            ))
            .weak(),
        );
        if let Some(d) = r.get("delta") {
            match d.get("sheet") {
                Some(s) => ui.label(format!("Δ copy written to sheet {}: column {}.", s.as_str().unwrap_or(""), text(d, "deltaColumn"))),
                None => ui.label(RichText::new(format!("Δ copy not written: {}", text(d, "error"))).weak()),
            };
        }
        if r.get("truncated").and_then(Json::as_bool) == Some(true) {
            ui.label(RichText::new("Some lists are cut short here; the Δ copy has every row.").weak());
        }
        ui.separator();
        let tab = app.collab.tools.issued.tab;
        let key = ["added", "removed", "changed"].get(usize::from(tab)).copied().unwrap_or("changed");
        let rows: Vec<Json> = r.get(key).and_then(Json::as_array).cloned().unwrap_or_default();
        if rows.is_empty() {
            ui.label(match tab {
                0 => "No rows were added since the baseline.",
                1 => "No rows were removed since the baseline.",
                _ => "No cells changed in the compared columns.",
            });
            return;
        }
        let names = |row: &Json, k: &str| -> String {
            row.get(k).and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default()
        };
        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            let cols = if tab == 2 { 5 } else { 4 };
            egui::Grid::new(("dex_issued_rows", tab)).num_columns(cols).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                let heads: &[&str] = match tab {
                    0 => &["Key", "Row", "Go to", "Note"],
                    1 => &["Key", "Row in baseline", "", "Note"],
                    _ => &["Key", "Column", "Baseline", "Now", "Go to"],
                };
                for h in heads {
                    ui.strong(*h);
                }
                ui.end_row();
                for row in rows.iter().take(ROWS_SHOWN) {
                    ui.label(text(row, "key"));
                    if tab == 2 {
                        ui.label(text(row, "column"));
                        ui.label(text(row, "baseline"));
                        ui.label(text(row, "current"));
                        let at = text(row, "cell");
                        if at.is_empty() {
                            ui.label(format!("row {}", text(row, "row")));
                        } else {
                            link(app, ui, &at);
                        }
                    } else {
                        ui.label(text(row, "row"));
                        if tab == 0 {
                            let at = text(row, "cell");
                            if at.is_empty() {
                                ui.label("");
                            } else {
                                link(app, ui, &at);
                            }
                            let from = names(row, "possiblyRenamedFrom");
                            ui.label(if from.is_empty() { String::new() } else { format!("possibly renamed from {from}") });
                        } else {
                            ui.label("");
                            let to = names(row, "possiblyRenamedTo");
                            ui.label(if to.is_empty() { String::new() } else { format!("possibly renamed to {to}") });
                        }
                    }
                    ui.end_row();
                }
            });
            if rows.len() > ROWS_SHOWN {
                ui.label(RichText::new(format!("Showing the first {ROWS_SHOWN}.")).weak());
            }
        });
        if n("possiblyRenamed") > 0 {
            ui.label(RichText::new("Possibly renamed: every other column matches. The two rows are never merged for you.").weak());
        }
    });
    if delta && let Some(p) = app.collab.tools.issued.last.clone() {
        match app.run("review.changesSinceIssueSheet", p) {
            Ok(d) => {
                if let Some(res) = app.collab.tools.issued.result.as_mut() {
                    res["delta"] = d;
                }
            }
            Err(e) => app.message = Some((TITLE.into(), e)),
        }
    }
    if !open {
        let c = &mut app.collab.tools.issued;
        c.result = None;
        if let Some(t) = c.temp.take() {
            let _ = std::fs::remove_file(t);
        }
    }
}
