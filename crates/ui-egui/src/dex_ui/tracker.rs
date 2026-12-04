//! Guarded tracker columns, on screen: Data ▸ Tracker Column… (and the column header menu), the
//! shield on guarded header cells, and the red notes under cells an edit was refused in. The
//! engine commands (`tracker.setColumn`, `tracker.clearColumn`, `tracker.columns`,
//! `crates/engine/src/cmd/dex/tracker.rs`) do the work; the office server enforces the editors
//! (`crates/collab/src/tracker.rs`).

use std::sync::{Arc, Mutex};

use egui::{Color32, Painter, Pos2, RichText, Stroke, Ui, vec2};
use gridcraft_collab::proto::PersonInfo;
use gridcraft_collab::tracker::{ColumnType, Editors, Refusal, TrackerColumn, tracker_columns};
use gridcraft_engine::core::CellRef;
use gridcraft_engine::model::Sheet;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::grid::Geo;
use crate::icons::Icon;
use crate::theme::Tokens;
use crate::widgets::small_button;

/// How long the red note under a refused cell stays.
const NOTE_MS: f64 = 12_000.0;
/// The most notes kept (a paste can be refused on thousands of cells; one summary says so).
const MAX_NOTES: usize = 200;

#[derive(Default)]
pub struct TrackerUi {
    /// The Tracker Column dialog.
    pub form: Option<Form>,
    notes: Vec<Note>,
    /// The guarded columns of the active workbook, by (document, revision).
    cache: Mutex<Option<CachedColumns>>,
}

/// (document, revision, columns).
type CachedColumns = (u64, u64, Arc<Vec<TrackerColumn>>);

struct Note {
    sheet: String,
    cell: CellRef,
    rule: String,
    at: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Everyone,
    Admins,
    People,
}

/// The dialog's state.
pub struct Form {
    sheet: String,
    /// The header cell, `C5`.
    header: String,
    /// What the column is called now (its header text).
    name: String,
    kind: ColumnType,
    /// One value per line.
    values: String,
    source: String,
    pattern: String,
    unit: String,
    who: Who,
    /// People who may edit: (account, name).
    people: Vec<(String, String)>,
    key: bool,
    /// The column is already guarded: the dialog edits it and can remove the guard.
    existing: bool,
    error: Option<String>,
}

fn columns_of(app: &SheetApp) -> Arc<Vec<TrackerColumn>> {
    let Some(d) = app.session.active() else { return Arc::default() };
    let Ok(mut cache) = app.collab.tracker.cache.lock() else { return Arc::default() };
    if let Some((uid, rev, cols)) = cache.as_ref()
        && *uid == d.uid
        && *rev == d.revision
    {
        return cols.clone();
    }
    let cols = Arc::new(tracker_columns(&d.wb));
    *cache = Some((d.uid, d.revision, cols.clone()));
    cols
}

/// Data ▸ Data Tools: the Tracker Column button.
pub fn ribbon_button(app: &mut SheetApp, ui: &mut Ui) {
    let on = app.session.active().is_some();
    let tip = if on {
        "Tracker Column: make the selected column take only a status from a list, a date, a revision, a person or a document number, and say who may edit it"
    } else {
        "Tracker Column needs an open workbook"
    };
    if ui.add_enabled_ui(on, |ui| small_button(ui, Icon::Lock, "Tracker Column", tip, false)).inner.clicked() {
        app.run_or_alert("tracker.setColumn", json!({"show": true}));
    }
}

/// `tracker.setColumn` and `tracker.clearColumn`. A call that says what to guard (`type`) runs;
/// the menu's call (no `type`) opens the dialog on the selected column.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    if id != "tracker.setColumn" || p.get("type").is_some() {
        return None;
    }
    open_form(app, p);
    Some(Ok(Json::Null))
}

fn open_form(app: &mut SheetApp, p: &Json) {
    let Some(d) = app.session.active() else { return };
    let Some(sh) = d.wb.active() else { return };
    let sel = d.selection.active;
    let at = match p.get("column").and_then(Json::as_str).and_then(CellRef::parse) {
        Some(c) => c,
        None => CellRef::new(
            // The header: the selected cell when it is a header of a guarded column, else the first
            // filled row of the sheet.
            columns_of(app)
                .iter()
                .find(|c| c.sheet == sh.name && c.column == sel.col)
                .map(|c| c.header_row)
                .or_else(|| sh.cells.used_range().and_then(|u| sh.cells.iter_range(u).map(|(a, _)| a.row).min()))
                .unwrap_or(sel.row),
            sel.col,
        ),
    };
    let name = sh.cell(at).map(|c| c.value.display()).unwrap_or_default();
    let mut f = Form {
        sheet: sh.name.clone(),
        header: at.a1(),
        name,
        kind: ColumnType::Status,
        values: String::new(),
        source: String::new(),
        pattern: String::new(),
        unit: String::new(),
        who: Who::Everyone,
        people: Vec::new(),
        key: false,
        existing: false,
        error: None,
    };
    if let Some(c) = columns_of(app).iter().find(|c| c.sheet == f.sheet && c.column == at.col) {
        f.existing = true;
        f.kind = c.kind;
        f.values = c.values.join("\n");
        f.source = c.source.clone().unwrap_or_default();
        f.pattern = c.pattern.clone().unwrap_or_default();
        f.unit = c.unit.clone().unwrap_or_default();
        f.key = c.key;
        match &c.editors {
            Editors::Everyone => {}
            Editors::Roles(_) => f.who = Who::Admins,
            Editors::People(p) => {
                f.who = Who::People;
                f.people = p.iter().map(|x| (x.user.clone(), if x.name.is_empty() { x.user.clone() } else { x.name.clone() })).collect();
            }
        }
        if c.source.is_some() {
            f.values.clear();
        }
    }
    app.collab.tracker.form = Some(f);
}

fn params(f: &Form) -> Json {
    let mut p = json!({"sheet": f.sheet, "column": f.header, "type": f.kind.name(), "key": f.key});
    match f.kind {
        ColumnType::Status => {
            if f.source.trim().is_empty() {
                p["values"] = json!(f.values.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>());
            } else {
                p["source"] = json!(f.source.trim());
            }
        }
        ColumnType::Pattern | ColumnType::Revision => p["pattern"] = json!(f.pattern.trim()),
        ColumnType::Number => p["unit"] = json!(f.unit.trim()),
        _ => {}
    }
    p["editors"] = match f.who {
        Who::Everyone => json!("everyone"),
        Who::Admins => json!(["admin"]),
        Who::People => json!(f.people.iter().map(|(u, n)| json!({"user": u, "name": n})).collect::<Vec<_>>()),
    };
    p
}

/// The Tracker Column dialog.
pub fn window(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(mut f) = app.collab.tracker.form.take() else { return };
    let shared = crate::collab_ui::active_shared(app).is_some_and(|sd| !sd.read_only);
    let people: Vec<PersonInfo> = app.collab.people.people.clone();
    let t = Tokens::get(ctx);
    let (mut open, mut apply, mut remove, mut cancel) = (true, false, false, false);
    egui::Window::new("Tracker Column").collapsible(false).resizable(false).open(&mut open).default_width(460.0).show(ctx, |ui| {
        ui.label(RichText::new(format!("{} — {}!{}", if f.name.is_empty() { "Column".into() } else { f.name.clone() }, f.sheet, f.header)).strong());
        ui.label(RichText::new("Everything below the header is checked when it is edited. A value that is refused goes back to what it was, with a note that says why.").weak());
        ui.add_space(4.0);
        egui::Grid::new("dex_tracker_form").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
            ui.label("Type");
            craft_ui::ComboBox::from_id_salt("dex_tracker_type").selected_text(f.kind.label()).show_ui(ui, |ui| {
                for k in ColumnType::ALL {
                    ui.selectable_value(&mut f.kind, k, k.label());
                }
            });
            ui.end_row();
            match f.kind {
                ColumnType::Status => {
                    ui.label("Values");
                    ui.vertical(|ui| {
                        ui.add_enabled(
                            f.source.trim().is_empty(),
                            egui::TextEdit::multiline(&mut f.values).desired_rows(4).desired_width(260.0).hint_text("Open\nIn progress\nIFC"),
                        )
                        .on_disabled_hover_text("The values come from the range below");
                        ui.label(RichText::new("One per line. Typing ifc is stored as IFC.").weak().small());
                    });
                    ui.end_row();
                    ui.label("Or values from a range");
                    ui.add(egui::TextEdit::singleline(&mut f.source).desired_width(260.0).hint_text("Lists!A2:A9"));
                    ui.end_row();
                }
                ColumnType::Pattern => {
                    ui.label("Pattern");
                    ui.add(egui::TextEdit::singleline(&mut f.pattern).desired_width(260.0).hint_text(r"P12513-\w+-\d{4}"));
                    ui.end_row();
                }
                ColumnType::Revision => {
                    ui.label("Revisions");
                    ui.add(egui::TextEdit::singleline(&mut f.pattern).desired_width(260.0).hint_text("0, A-Z, 1-99"));
                    ui.end_row();
                }
                ColumnType::Number => {
                    ui.label("Unit");
                    ui.add(egui::TextEdit::singleline(&mut f.unit).desired_width(120.0).hint_text("mm"));
                    ui.end_row();
                }
                ColumnType::Person => {
                    ui.label("");
                    ui.label(RichText::new("Takes a person from the office server's People list.").weak());
                    ui.end_row();
                }
                ColumnType::Date | ColumnType::Free => {}
            }
            ui.label("Who may edit");
            ui.vertical(|ui| {
                ui.add_enabled_ui(shared, |ui| {
                    ui.radio_value(&mut f.who, Who::Everyone, "Everyone");
                    ui.radio_value(&mut f.who, Who::Admins, "Administrators");
                    ui.radio_value(&mut f.who, Who::People, "These people");
                });
                if !shared {
                    f.who = Who::Everyone;
                    ui.label(RichText::new("This workbook is not shared. Its types are checked here, but who may edit needs the office server, so it is not enforced until the workbook is shared.").color(t.warning_ink).small());
                }
                if f.who == Who::People {
                    for p in &people {
                        let mut on = f.people.iter().any(|(u, _)| u.eq_ignore_ascii_case(&p.user));
                        if ui.checkbox(&mut on, &p.display).changed() {
                            f.people.retain(|(u, _)| !u.eq_ignore_ascii_case(&p.user));
                            if on {
                                f.people.push((p.user.clone(), p.display.clone()));
                            }
                        }
                    }
                    if people.is_empty() {
                        ui.label(RichText::new("The People list is empty: sign in to the office server.").weak());
                    }
                }
            });
            ui.end_row();
            ui.label("Key column");
            ui.vertical(|ui| {
                ui.checkbox(&mut f.key, "Every row has its own value here");
                ui.label(RichText::new("One per sheet. It is refused, with the rows listed, while a value repeats or is blank.").weak().small());
            });
            ui.end_row();
        });
        if let Some(e) = &f.error {
            ui.add_space(4.0);
            ui.label(RichText::new(e).color(t.danger));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let ready = match f.kind {
                ColumnType::Status => !f.values.trim().is_empty() || !f.source.trim().is_empty(),
                ColumnType::Pattern => !f.pattern.trim().is_empty(),
                _ => true,
            } && (f.who != Who::People || !f.people.is_empty());
            let why = if f.who == Who::People && f.people.is_empty() { "Choose who may edit" } else { "Give the values or the pattern first" };
            if ui.add_enabled(ready, egui::Button::new("Guard column")).on_disabled_hover_text(why).clicked() {
                apply = true;
            }
            if f.existing && ui.button("Remove guard").clicked() {
                remove = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    if apply {
        match app.session.run("tracker.setColumn", params(&f)) {
            Ok(r) => {
                app.after_engine();
                let bad = r.get("existingInvalid").and_then(Json::as_array).map_or(0, Vec::len);
                if bad > 0 {
                    app.toast = Some((
                        format!("Guarded. {bad} cell(s) already break the rule and were left as they are (Data › Circle Invalid Data shows them)."),
                        crate::now_ms(),
                    ));
                }
                return;
            }
            Err(e) => f.error = Some(crate::clean_error(&e)),
        }
    }
    if remove {
        match app.session.run("tracker.clearColumn", json!({"sheet": f.sheet, "column": f.header})) {
            Ok(_) => {
                app.after_engine();
                return;
            }
            Err(e) => f.error = Some(crate::clean_error(&e)),
        }
    }
    if open && !cancel {
        app.collab.tracker.form = Some(f);
    }
}

/// Takes in what the engine refused locally, once per frame.
pub fn tick(app: &mut SheetApp) {
    if app.session.dex.tracker_notes.is_empty() {
        return;
    }
    let refused = std::mem::take(&mut app.session.dex.tracker_notes);
    show(app, &refused);
}

/// The server turned down cells of the person's edit: put the view back and say why.
pub fn on_refused(app: &mut SheetApp, book: &str, cseq: u64, dropped: bool, refused: &[Refusal]) {
    let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) else { return };
    let Some(doc) = app.session.document_mut(sd.doc_uid) else { return };
    let outgoing = match sd.refused(doc, cseq, dropped) {
        Ok(o) => o,
        Err(e) => {
            sd.rejected(None, &e.to_string());
            None
        }
    };
    if let Some((cseq, patch)) = outgoing {
        let base = app.collab.docs.iter().find(|d| d.book.id == book).and_then(|d| d.base_of(cseq));
        app.collab.send(gridcraft_collab::proto::ClientMsg::Patch { book: book.to_string(), cseq, patch, base });
    }
    show(app, refused);
}

/// One summary for all of them, and a note under each cell.
fn show(app: &mut SheetApp, refused: &[Refusal]) {
    if refused.is_empty() {
        return;
    }
    let now = crate::now_ms();
    for r in refused {
        if let Some(cell) = CellRef::parse(&r.cell) {
            app.collab.tracker.notes.push(Note { sheet: r.sheet.clone(), cell, rule: r.rule.clone(), at: now });
        }
    }
    let n = &mut app.collab.tracker.notes;
    if n.len() > MAX_NOTES {
        n.drain(..n.len() - MAX_NOTES);
    }
    let first = &refused[0];
    let text = if refused.len() == 1 {
        format!("{}!{}: {}", first.sheet, first.cell, first.rule)
    } else {
        let list: Vec<&str> = refused.iter().take(6).map(|r| r.cell.as_str()).collect();
        let more = if refused.len() > list.len() { format!(" and {} more", refused.len() - list.len()) } else { String::new() };
        format!("{} cells refused by Tracker Column ({}{more}). First: {}", refused.len(), list.join(", "), first.rule)
    };
    app.toast = Some((text, now));
}

/// The shield on every guarded header cell, and the notes under refused cells.
pub fn paint(p: &Painter, geo: &Geo, sh: &Sheet, app: &SheetApp, rows: (u32, u32), cols: (u32, u32)) {
    let cols_guarded = columns_of(app);
    let ui = &app.collab.tracker;
    if cols_guarded.is_empty() && ui.notes.is_empty() {
        return;
    }
    let t = Tokens::get(p.ctx());
    let hover = p.ctx().pointer_hover_pos();
    for c in cols_guarded
        .iter()
        .filter(|c| c.sheet == sh.name && c.header_row >= rows.0 && c.header_row <= rows.1 && c.column >= cols.0 && c.column <= cols.1)
    {
        let r = geo.cell_rect(sh, CellRef::new(c.header_row, c.column));
        if r.width() < 14.0 || r.height() < 10.0 {
            continue;
        }
        let side = (r.height() - 4.0).clamp(8.0, 13.0);
        let tl = Pos2::new(r.right() - side - 2.0, r.top() + 2.0);
        shield(p, tl, side, if c.editors.is_restricted() { t.accent_dark } else { t.accent }, t.on_accent);
        let area = egui::Rect::from_min_size(tl, vec2(side, side)).expand(2.0);
        if hover.is_some_and(|h| area.contains(h)) && p.clip_rect().contains(hover.unwrap_or_default()) {
            egui::Tooltip::always_open(
                p.ctx().clone(),
                p.layer_id(),
                egui::Id::unique(("dex_tracker_tip", c.id.as_str())),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(RichText::new(format!("Tracker Column: {}", c.name())).strong());
                ui.label(c.describe());
            });
        }
    }
    let now = crate::now_ms();
    let mut live = false;
    for n in ui.notes.iter().filter(|n| n.sheet == sh.name && now - n.at < NOTE_MS) {
        live = true;
        if n.cell.row < rows.0 || n.cell.row > rows.1 || n.cell.col < cols.0 || n.cell.col > cols.1 {
            continue;
        }
        let r = geo.cell_rect(sh, n.cell);
        let galley = p.layout(n.rule.clone(), egui::FontId::proportional(11.0), t.on_accent, 320.0);
        let box_ = egui::Rect::from_min_size(Pos2::new(r.left(), r.bottom() + 1.0), galley.size() + vec2(8.0, 4.0));
        p.rect_filled(box_, 3.0, t.danger);
        p.galley(box_.min + vec2(4.0, 2.0), galley, t.on_accent);
    }
    if live {
        p.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
}

/// A small shield, drawn from lines so it takes the theme's colours.
fn shield(p: &Painter, tl: Pos2, side: f32, fill: Color32, ink: Color32) {
    let s = side;
    let pts = vec![
        tl + vec2(s * 0.5, 0.0),
        tl + vec2(s, s * 0.18),
        tl + vec2(s, s * 0.55),
        tl + vec2(s * 0.5, s),
        tl + vec2(0.0, s * 0.55),
        tl + vec2(0.0, s * 0.18),
    ];
    p.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
    p.line_segment([tl + vec2(s * 0.28, s * 0.5), tl + vec2(s * 0.45, s * 0.66)], Stroke::new(1.3, ink));
    p.line_segment([tl + vec2(s * 0.45, s * 0.66), tl + vec2(s * 0.74, s * 0.32)], Stroke::new(1.3, ink));
}
