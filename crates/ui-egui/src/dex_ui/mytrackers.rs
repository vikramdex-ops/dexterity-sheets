//! My trackers (Dexterity Sheets): the start page's summary of what needs the person.
//!
//! - **File > Home > My trackers** (`home_section`, above Recent) shows four cards the office server
//!   builds for the signed-in person (`gridcraft_collab::mytrackers`): (a) my assigned items due in
//!   a week or overdue, (b) watched items others changed since I last opened the workbook, (c) the
//!   last Quality Check of workbooks I created, (d) workbooks I use with the changes by others
//!   since I last opened them. Every line opens the workbook at its cell.
//! - Signed out, the page says so and how to connect; with nothing to show it gives one line
//!   instead of four empty cards.
//! - `home.myTrackers {show?, refresh?}` returns the summary (`show` opens the page). The setting
//!   **Open My trackers at start-up** (off by default) lives with the other Dexterity settings.

use egui::{RichText, Ui};
use gridcraft_collab::proto::{ClientMsg, MyTrackers, TrackerLine};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::backstage::Page;

/// Ask again after this long (the server reuses its own answer for a minute).
const REASK_MS: i64 = 60_000;

#[derive(Default)]
pub struct State {
    /// The server's last answer.
    pub summary: Option<MyTrackers>,
    /// When it was last asked for (ms), so a page that stays open does not ask every frame.
    asked_at: i64,
    /// The start-up opening has been done (once per run).
    started: bool,
}

/// The server's answer.
pub fn on_summary(app: &mut SheetApp, summary: MyTrackers) {
    app.collab.my.summary = Some(summary);
}

fn ask(app: &mut SheetApp, refresh: bool) {
    if app.collab.signed_in() {
        app.collab.my.asked_at = gridcraft_collab::now_ms();
        app.collab.send(ClientMsg::MyTrackers { refresh });
    }
}

/// Signed in: ask for the page, and open it when the person wants it at start-up.
pub fn on_connected(app: &mut SheetApp) {
    ask(app, false);
    if app.collab.releases.prefs.open_my_trackers && !app.collab.my.started {
        app.collab.my.started = true;
        app.open_backstage(Page::Home);
    }
}

/// `home.myTrackers {show?, refresh?}`: the summary as last received (a fresh one follows when
/// signed in). `None` = not this command.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    if id != "home.myTrackers" {
        return None;
    }
    if p.get("show").and_then(Json::as_bool).unwrap_or(false) {
        app.open_backstage(Page::Home);
    }
    ask(app, p.get("refresh").and_then(Json::as_bool).unwrap_or(true));
    let signed_in = app.collab.signed_in();
    Some(Ok(
        json!({"signedIn": signed_in, "summary": if signed_in { serde_json::to_value(&app.collab.my.summary).unwrap_or(Json::Null) } else { Json::Null }}),
    ))
}

fn all_empty(s: &MyTrackers) -> bool {
    s.assigned.is_empty() && s.watched.is_empty() && s.qc.is_empty() && s.changes.is_empty()
}

fn when(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map(|t| t.format("%d %b %H:%M").to_string()).unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Assigned,
    Watched,
    Qc,
    Changes,
}

enum Pick {
    Line(TrackerLine),
    /// "+N more": the full list (Assigned to Me, Watched items).
    List(Kind),
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Assigned => "Due soon or overdue",
            Kind::Watched => "Watched items that changed",
            Kind::Qc => "Quality Check of my workbooks",
            Kind::Changes => "Changed since you last opened",
        }
    }
    /// The full list "+N more" points to; none for the cards that have no list of their own.
    fn list(self) -> Option<&'static str> {
        match self {
            Kind::Assigned => Some("Assigned to Me"),
            Kind::Watched => Some("Watched items"),
            _ => None,
        }
    }
}

/// File > Home: the My trackers section. `page` and `close` are the backstage's own outcome:
/// a line closes it after opening the workbook, Connect goes to File > Shared.
pub fn home_section(app: &mut SheetApp, ui: &mut Ui, page: &mut Option<Page>, close: &mut bool) {
    let t = crate::theme::Tokens::get(ui.ctx());
    ui.add_space(6.0);
    ui.label(RichText::new("My trackers").font(crate::theme::ui_bold(15.0)).color(t.text));
    ui.add_space(8.0);
    if !app.collab.signed_in() {
        ui.label(
            RichText::new("You are not signed in to the office server, so your assigned items, watched items and changes cannot be listed.")
                .color(t.text_dim),
        );
        if ui.link("Connect to the office server (File \u{203a} Shared)").clicked() {
            *page = Some(Page::Shared);
        }
        ui.add_space(22.0);
        return;
    }
    if gridcraft_collab::now_ms() - app.collab.my.asked_at > REASK_MS {
        ask(app, false);
    }
    let Some(s) = app.collab.my.summary.clone() else {
        ui.label(RichText::new("Loading from the office server\u{2026}").color(t.text_dim));
        ui.add_space(22.0);
        return;
    };
    let mut pick: Option<Pick> = None;
    if all_empty(&s) {
        ui.label(
            RichText::new(
                "Nothing to show yet. Items assigned to you with a due date, items you watch, Quality Check results of workbooks you created, and changes to shared workbooks you have opened appear here.",
            )
            .color(t.text_dim),
        );
    } else {
        card(ui, Kind::Assigned, &s.assigned, s.assigned_more, &mut pick);
        card(ui, Kind::Watched, &s.watched, s.watched_more, &mut pick);
        card(ui, Kind::Qc, &s.qc, s.qc_more, &mut pick);
        card(ui, Kind::Changes, &s.changes, s.changes_more, &mut pick);
    }
    ui.horizontal(|ui| {
        if ui.small_button("Refresh").on_hover_text("Ask the office server again").clicked() {
            ask(app, true);
        }
        let mut on = app.collab.releases.prefs.open_my_trackers;
        if ui
            .checkbox(&mut on, "Open My trackers at start-up")
            .on_hover_text("Show this page when Dexterity Sheets starts and you are signed in")
            .changed()
        {
            app.collab.releases.prefs.open_my_trackers = on;
            crate::dex_ui::releases::save_prefs(&app.collab.releases.prefs);
        }
    });
    ui.add_space(22.0);
    let Some(pick) = pick else { return };
    *close = true;
    match pick {
        Pick::Line(l) => crate::dex_ui::share::go_to(app, &l.book, &l.sheet, &l.cell),
        Pick::List(Kind::Assigned) => app.run_or_alert("collab.assigned", json!({"show": true})),
        Pick::List(_) => app.run_or_alert("watch.list", json!({"show": true})),
    }
}

/// One card: a title, its lines (each opens at its cell), and "+N more" when the server cut it.
fn card(ui: &mut Ui, kind: Kind, lines: &[TrackerLine], more: u32, pick: &mut Option<Pick>) {
    if lines.is_empty() {
        return;
    }
    let t = crate::theme::Tokens::get(ui.ctx());
    ui.label(RichText::new(format!("{} \u{b7} {}", kind.title(), lines.len() as u32 + more)).font(crate::theme::ui_bold(13.0)).color(t.text));
    for l in lines {
        let (text, tip) = describe(kind, l);
        let color = if l.overdue { t.warning } else { t.text };
        if ui.link(RichText::new(text).color(color)).on_hover_text(tip).clicked() {
            *pick = Some(Pick::Line(l.clone()));
        }
    }
    if more > 0 {
        match kind.list() {
            Some(list) => {
                if ui.link(format!("+{more} more in {list}")).clicked() {
                    *pick = Some(Pick::List(kind));
                }
            }
            None => {
                ui.label(RichText::new(format!("+{more} more")).color(t.text_dim));
            }
        }
    }
    ui.add_space(10.0);
}

/// The line's text and what the hover says it opens.
fn describe(kind: Kind, l: &TrackerLine) -> (String, String) {
    let place = if l.cell.is_empty() { l.book_name.clone() } else { format!("{} \u{203a} {}!{}", l.book_name, l.sheet, l.cell) };
    let text = match kind {
        Kind::Assigned => {
            let what = if l.title.is_empty() { l.cell.clone() } else { l.title.clone() };
            format!("{what} \u{b7} {} \u{b7} due {}{}", l.book_name, l.due, if l.overdue { " (overdue)" } else { "" })
        }
        Kind::Watched => format!("{} \u{b7} {} \u{b7} {} change(s), last by {}", l.title, l.book_name, l.count, l.detail),
        Kind::Qc => {
            let profile = if l.title.is_empty() { String::new() } else { format!(" \u{b7} {}", l.title) };
            format!("{} \u{b7} {} finding(s){profile} \u{b7} {}", l.book_name, l.count, when(l.time))
        }
        Kind::Changes => format!("{} \u{b7} {} change(s) by others, last by {} {}", l.book_name, l.count, l.detail, when(l.time)),
    };
    (text, format!("Open {place}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_with_no_lines_is_empty_and_one_with_a_line_is_not() {
        assert!(all_empty(&MyTrackers::default()));
        let s = MyTrackers { qc: vec![TrackerLine::default()], ..MyTrackers::default() };
        assert!(!all_empty(&s));
    }
}
