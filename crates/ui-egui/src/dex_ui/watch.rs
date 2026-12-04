//! Watch a row (Dexterity Sheets): follow one item of a shared tracker by its Key value.
//!
//! - **Watch this item** (cell menu, `watch.add`): the row of the active cell, found by the sheet's
//!   Key column (Data > Tracker Column). Without a Key column the item is disabled and says to set
//!   one. The office server keeps the watch (`gridcraft_collab::watch`) and tells you when someone
//!   else changes that row, with Go to cell. Sorting or inserting rows does not matter: it follows
//!   the key, not the row number.
//! - **Watched items** (Review, `watch.list`): your watches with Go to item and Unwatch. One whose
//!   spreadsheet you can no longer open is listed as "no longer accessible".
//! - `watch.remove` stops one. The notices use the notification settings (kind "Watched items"),
//!   the hourly summary and mute (`dex_ui::share`).

use egui::{RichText, Ui, vec2};
use gridcraft_collab::proto::{ClientMsg, WatchInfo};
use gridcraft_collab::tracker::key_column;
use gridcraft_engine::core::CellRef;
use serde_json::{Value as Json, json};

use crate::SheetApp;

#[derive(Default)]
pub struct Watches {
    /// The signed-in person's watched items, as the server last said.
    pub items: Vec<WatchInfo>,
    pub panel: bool,
}

/// The server's list of this person's watches.
pub fn on_watches(app: &mut SheetApp, items: Vec<WatchInfo>) {
    app.collab.watch.items = items;
}

/// Signed in: ask for the list.
pub fn on_connected(app: &mut SheetApp) {
    app.collab.send(ClientMsg::ListWatches);
}

/// The item the active cell's row stands for: (book id, book name, sheet, key value).
struct Item {
    book: String,
    name: String,
    sheet: String,
    key: String,
}

/// The active row's item, or why there is none (shown as the disabled reason).
fn active_item(app: &SheetApp) -> Result<Item, String> {
    let d = app.session.active().ok_or("Open a spreadsheet first.")?;
    let sd = app.collab.shared(d.uid).ok_or("Share the spreadsheet first (File \u{203a} Share): watches live on the office server.")?;
    let sh = d.wb.active().ok_or("Open a spreadsheet first.")?;
    let kc = key_column(&d.wb, &sh.name).ok_or("This sheet has no Key column: set one in Data \u{203a} Tracker Column to watch its items.")?;
    let row = d.selection.active.row;
    if row <= kc.header_row {
        return Err("Select a row below the header: the item is found by its Key value.".into());
    }
    let key = sh.cell(CellRef::new(row, kc.column)).map(|c| c.value.display()).unwrap_or_default();
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err("The Key cell of this row is empty, so the item has nothing to be found by.".into());
    }
    Ok(Item { book: sd.book.id.clone(), name: sd.book.name.clone(), sheet: sh.name.clone(), key })
}

/// The watch of the item, if the person has one.
fn is_watched(app: &SheetApp, it: &Item) -> bool {
    app.collab
        .watch
        .items
        .iter()
        .any(|w| w.book == it.book && w.sheet.eq_ignore_ascii_case(&it.sheet) && w.key.trim().eq_ignore_ascii_case(it.key.trim()))
}

/// The watch commands. `None` = not one of them.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    Some(match id {
        // {sheet?, key?}: the active row unless a key is given.
        "watch.add" | "watch.remove" => change(app, id == "watch.add", p),
        // {show?: true} also opens the Watched items window.
        "watch.list" => {
            if p.get("show").and_then(Json::as_bool).unwrap_or(false) {
                app.collab.watch.panel = true;
            }
            if app.collab.signed_in() {
                app.collab.send(ClientMsg::ListWatches);
            }
            Ok(serde_json::to_value(&app.collab.watch.items).unwrap_or(Json::Null))
        }
        _ => return None,
    })
}

fn change(app: &mut SheetApp, add: bool, p: &Json) -> Result<Json, String> {
    let g = |k: &str| p.get(k).and_then(Json::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let item = match (g("key"), active_item(app)) {
        (Some(key), Ok(it)) => Item { sheet: g("sheet").unwrap_or(it.sheet.clone()), key, ..it },
        (Some(key), Err(_)) => {
            // Without an active item the workbook and sheet must be named; a shared active
            // spreadsheet or the `book` parameter says which workbook.
            let d = app.session.active().ok_or("Open a spreadsheet first.")?;
            let (book, name) = match (g("book"), app.collab.shared(d.uid)) {
                (Some(b), _) => (b, String::new()),
                (None, Some(sd)) => (sd.book.id.clone(), sd.book.name.clone()),
                (None, None) => return Err("Share the spreadsheet first (File \u{203a} Share): watches live on the office server.".into()),
            };
            let sheet = g("sheet").or_else(|| d.wb.active().map(|s| s.name.clone())).unwrap_or_default();
            Item { book, name, sheet, key }
        }
        (None, r) => r?,
    };
    if !app.collab.signed_in() {
        return Err("Connect to the office server first (File \u{203a} Shared).".into());
    }
    let (book, sheet, key) = (item.book.clone(), item.sheet.clone(), item.key.clone());
    app.collab.send(if add { ClientMsg::Watch { book, sheet, key } } else { ClientMsg::Unwatch { book, sheet, key } });
    Ok(json!({"book": item.book, "name": item.name, "sheet": item.sheet, "key": item.key}))
}

/// The cell menu's **Watch this item** (or **Stop watching this item**). Only in a shared
/// spreadsheet; disabled, with the reason, when the row cannot be watched.
pub fn cell_menu(app: &mut SheetApp, ui: &mut Ui) -> bool {
    let Some(d) = app.session.active() else { return false };
    if app.collab.shared(d.uid).is_none() {
        return false;
    }
    let item = active_item(app);
    let watching = item.as_ref().is_ok_and(|it| is_watched(app, it));
    let label = if watching { "Stop watching this item" } else { "Watch this item" };
    let (ok, why) = match &item {
        Ok(it) => (true, format!("Be told when someone else changes the item {}", it.key)),
        Err(e) => (false, e.clone()),
    };
    ui.separator();
    let r = ui.add_enabled(ok, egui::Button::new(label).frame_when_inactive(false).min_size(vec2(190.0, 20.0)));
    let clicked = if ok { r.on_hover_text(why).clicked() } else { r.on_disabled_hover_text(why).clicked() };
    if !clicked {
        return false;
    }
    app.run_or_alert(if watching { "watch.remove" } else { "watch.add" }, json!({}));
    true
}

/// Review > Watched items.
pub fn review_button(app: &mut SheetApp, ui: &mut Ui) {
    let n = app.collab.watch.items.len();
    let label = if n > 0 { format!("Watched items \u{b7} {n}") } else { "Watched items".to_string() };
    if crate::widgets::small_button(ui, crate::icons::Icon::Check, &label, "The items you watch in shared spreadsheets, with Unwatch", false).clicked() {
        app.run_or_alert("watch.list", json!({"show": true}));
    }
}

/// Where the item is now in a spreadsheet that is open here (`B4`).
fn locate(app: &SheetApp, w: &WatchInfo) -> Option<String> {
    let sd = app.collab.docs.iter().find(|s| s.book.id == w.book)?;
    let d = app.session.documents().iter().find(|d| d.uid == sd.doc_uid)?;
    let sh = d.wb.sheet(d.wb.sheet_index(&w.sheet)?)?;
    let kc = key_column(&d.wb, &sh.name)?;
    let last = sh.used_range()?.end.row;
    (kc.header_row + 1..=last)
        .find(|r| sh.cell(CellRef::new(*r, kc.column)).is_some_and(|c| c.value.display().trim().eq_ignore_ascii_case(w.key.trim())))
        .map(|r| CellRef::new(r, kc.column).to_string())
}

/// The Watched items window.
pub fn window(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.watch.panel {
        return;
    }
    let t = crate::theme::Tokens::get(ctx);
    let mut open = true;
    let mut go: Option<(String, String, String)> = None;
    let mut stop: Option<WatchInfo> = None;
    let signed_in = app.collab.signed_in();
    let cells: Vec<Option<String>> = app.collab.watch.items.iter().map(|w| locate(app, w)).collect();
    egui::Window::new("Watched items").collapsible(false).open(&mut open).default_width(520.0).show(ctx, |ui| {
        if !signed_in {
            ui.label(RichText::new("Connect to the office server (File \u{203a} Shared) to see the items you watch.").weak());
            return;
        }
        let items = &app.collab.watch.items;
        if items.is_empty() {
            ui.label(RichText::new("You are not watching anything. Right-click a row of a shared tracker and choose Watch this item.").weak());
            return;
        }
        ui.label(RichText::new("You are told when someone else changes one of these items.").weak());
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (w, cell) in items.iter().zip(&cells) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&w.key).strong());
                    let name = if w.book_name.is_empty() { w.book.as_str() } else { w.book_name.as_str() };
                    ui.label(format!("{name} \u{b7} {}", w.sheet));
                    if !w.accessible {
                        ui.label(RichText::new("no longer accessible").color(t.warning));
                    } else if ui
                        .small_button("Go to item")
                        .on_hover_text("Open the spreadsheet at this item")
                        .clicked()
                    {
                        go = Some((w.book.clone(), w.sheet.clone(), cell.clone().unwrap_or_default()));
                    }
                    if ui.small_button("Unwatch").on_hover_text("Stop being told about this item").clicked() {
                        stop = Some(w.clone());
                    }
                });
            }
        });
    });
    if let Some((b, s, c)) = go {
        crate::dex_ui::share::go_to(app, &b, &s, &c);
    }
    if let Some(w) = stop {
        app.collab.send(ClientMsg::Unwatch { book: w.book, sheet: w.sheet, key: w.key });
    }
    if !open {
        app.collab.watch.panel = false;
    }
}
