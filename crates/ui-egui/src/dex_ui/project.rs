//! The project tag in the desktop app (I4): File › Info shows the workbook's project with the
//! job numbers its folder path and Project Opener suggest, the status bar shows the tag, and the
//! office server mirrors it in the shared workbook's metadata so other features can ask for "the
//! workbooks of project P12513".
//!
//! Nothing is ever set by looking: a suggestion becomes the tag only when a person confirms it
//! (`workbook.setProject`). Two candidates are listed side by side and neither is chosen. The
//! engine owns the tag itself (`gridcraft_engine::cmd::dex::project`); this module adds what
//! only the app knows: Project Opener's workspace and the connection to the server.
//!
//! Commands: `workbook.project` and `workbook.setProject` (the engine's, with the app's extras
//! added) and `workbook.booksForProject {project}` (asks the server; UI-only).

use std::collections::HashMap;

use egui::{RichText, Ui};
use gridcraft_collab::proto::{BookInfo, ClientMsg};
use gridcraft_engine::cmd::dex::project as engine;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::dex_ui::suite::{self, Project};

#[derive(Default)]
pub struct ProjectUi {
    /// Book id → the project last sent to the server for it (so a tag is not sent twice).
    sent: HashMap<String, String>,
    /// The server's last answer to `workbook.booksForProject`.
    pub listed: Option<(String, Vec<BookInfo>)>,
    /// The File › Info field for typing another job number.
    edit: String,
}

/// A job number that could be this workbook's project, and where it was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub job: String,
    /// The Project Opener project it came from (empty for a number only the path names).
    pub name: String,
    /// `path`, `projectOpener` or `path and Project Opener`.
    pub source: &'static str,
}

fn norm(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Whether `file` is the item `item` or sits inside it (an item is a file or a folder).
fn inside(file: &str, item: &str) -> bool {
    let (f, i) = (norm(file), norm(item));
    !i.is_empty() && (f == i || f.strip_prefix(&i).is_some_and(|rest| rest.starts_with('/')))
}

/// Whether `token` is a word of its own in `path` (case ignored).
fn has_token(path: &str, token: &str) -> bool {
    let t = token.trim().to_lowercase();
    !t.is_empty() && path.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == t)
}

/// The job number a Project Opener project stands for: its `job_number`, else a job number in
/// its name, else the name itself (a person confirms it; nothing is set from it).
fn job_of_project(p: &Project) -> String {
    let n = p.job_number.trim();
    if !n.is_empty() {
        return n.to_string();
    }
    engine::suggest_from_path(&p.name).into_iter().next().unwrap_or_else(|| p.name.trim().to_string())
}

/// The candidates for a workbook at `path`: job numbers in the path, and the Project Opener
/// projects whose job number the path names or one of whose files or folders holds the workbook.
/// Each number once, in the order found.
pub fn candidates_for(path: &str, projects: &[Project]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> =
        engine::suggest_from_path(path).into_iter().map(|job| Candidate { job, name: String::new(), source: "path" }).collect();
    for p in projects {
        let named = !p.job_number.trim().is_empty() && has_token(path, &p.job_number);
        if !(named || p.paths.iter().any(|ip| inside(path, ip))) {
            continue;
        }
        let job = job_of_project(p);
        if job.is_empty() {
            continue;
        }
        match out.iter_mut().find(|c| engine::same_job(&c.job, &job)) {
            Some(c) => {
                c.source = if c.source == "path" { "path and Project Opener" } else { c.source };
                if c.name.is_empty() {
                    c.name.clone_from(&p.name);
                }
            }
            None => out.push(Candidate { job, name: p.name.clone(), source: "projectOpener" }),
        }
    }
    out
}

/// The active workbook's file, saved here or linked to a shared workbook.
fn file_of(app: &SheetApp) -> Option<String> {
    let d = app.session.active()?;
    d.path.clone().or_else(|| crate::collab_ui::linked_file(app, d.uid).map(|l| l.path.clone()))
}

/// The active workbook's suggestions (never set by themselves).
pub fn suggestions(app: &mut SheetApp) -> Vec<Candidate> {
    let Some(path) = file_of(app) else { return Vec::new() };
    let projects = suite::projects(app);
    candidates_for(&path, &projects)
}

/// The tag stored in the active workbook.
pub fn tag(app: &SheetApp) -> Option<String> {
    engine::job_of(&app.session.active()?.wb)
}

/// The server's record of the active workbook's project (when it is shared).
fn server_project(app: &SheetApp) -> Option<(String, String)> {
    let d = app.session.active()?;
    let sd = app.collab.shared(d.uid)?;
    let listed = app.collab.books.iter().find(|b| b.id == sd.book.id).map_or(&sd.book.project, |b| &b.project);
    Some((sd.book.id.clone(), listed.clone()))
}

/// Tells the server the active workbook's tag, when it is shared and signed in.
fn mirror(app: &mut SheetApp, job: &str) {
    let Some((book, _)) = server_project(app) else { return };
    if app.collab.signed_in() && app.collab.me.as_ref().is_some_and(|m| m.role.can_edit()) {
        app.collab.project.sent.insert(book.clone(), job.to_string());
        app.collab.send(ClientMsg::SetProject { book, project: job.to_string() });
    }
}

/// After the server's list of workbooks arrives: a shared workbook that carries a tag the
/// server does not know yet (it was just shared) gets it recorded. A value the server already
/// holds is never overwritten here: only `workbook.setProject` does that.
pub fn on_books(app: &mut SheetApp) {
    let docs: Vec<(u64, String)> = app.collab.docs.iter().map(|d| (d.doc_uid, d.book.id.clone())).collect();
    for (uid, book) in docs {
        let Some(job) = app.session.document_index(uid).and_then(|i| app.session.documents().get(i)).and_then(|d| engine::job_of(&d.wb)) else {
            continue;
        };
        let known = app.collab.books.iter().find(|b| b.id == book).map(|b| b.project.clone());
        let Some(known) = known else { continue };
        if known.is_empty() && app.collab.project.sent.get(&book) != Some(&job) && app.collab.signed_in() {
            app.collab.project.sent.insert(book.clone(), job.clone());
            app.collab.send(ClientMsg::SetProject { book, project: job });
        }
    }
}

/// The server's answer to `BooksForProject`.
pub fn on_project_books(app: &mut SheetApp, project: String, books: Vec<BookInfo>) {
    app.collab.project.listed = Some((project, books));
}

pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    Some(match id {
        // The engine's answer, plus Project Opener's candidates and, for a shared workbook
        // without a tag of its own, the one the server holds.
        "workbook.project" => {
            let mut r = match app.session.run(id, p.clone()) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };
            let found = suggestions(app);
            r["suggestions"] = json!(found.iter().map(|c| json!({"job": c.job, "name": c.name, "source": c.source})).collect::<Vec<_>>());
            if r["job"].is_null()
                && let Some((_, server)) = server_project(app)
                && !server.trim().is_empty()
            {
                r["job"] = json!(server.trim());
                r["confirmed"] = json!(true);
                r["source"] = json!("server");
            }
            Ok(r)
        }
        "workbook.setProject" => {
            let r = app.session.run(id, p.clone());
            if let Ok(v) = &r {
                let job = v["job"].as_str().unwrap_or("").to_string();
                mirror(app, &job);
                app.collab.project.edit.clear();
            }
            r
        }
        // {project} → asks the office server; the answer is `{project, books: [{id, name, project}]}` as last received
        // (ask again after a moment: the server answers on its own).
        "workbook.booksForProject" => {
            let Some(job) = p.get("project").and_then(Json::as_str).map(str::trim).filter(|j| !j.is_empty()) else {
                return Some(Err("give the job number as `project`".into()));
            };
            if !app.collab.signed_in() {
                return Some(Err("Connect to the office server first (File › Shared): it keeps the list of workbooks by project.".into()));
            }
            app.collab.send(ClientMsg::BooksForProject { project: job.to_string() });
            let books: Vec<Json> = match &app.collab.project.listed {
                Some((asked, books)) if engine::same_job(asked, job) => {
                    books.iter().map(|b| json!({"id": b.id, "name": b.name, "project": b.project})).collect()
                }
                _ => Vec::new(),
            };
            Ok(json!({"project": job, "books": books}))
        }
        _ => return None,
    })
}

/// File › Info: the project, with what the folder path and Project Opener suggest.
pub fn info_row(app: &mut SheetApp, ui: &mut Ui) {
    if app.session.active().is_none() {
        return;
    }
    let current = tag(app);
    let found = suggestions(app);
    let server = server_project(app).map(|(_, p)| p).filter(|p| !p.trim().is_empty());
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Project").strong());
        match (&current, &server) {
            (Some(j), _) => {
                ui.label(RichText::new(j).strong());
            }
            (None, Some(s)) => {
                ui.label(RichText::new(s).strong());
                ui.label(RichText::new("(recorded on the office server; not in this file yet)").weak());
            }
            (None, None) => {
                ui.label(RichText::new("not set").weak());
            }
        }
    });
    let offer: Vec<&Candidate> = found.iter().filter(|c| current.as_deref().is_none_or(|t| !engine::same_job(t, &c.job))).collect();
    if current.is_none() && found.is_empty() {
        ui.label(
            RichText::new("No job number was found in this file's folder path, and Project Opener has no project for it. Type one below.").weak(),
        );
    }
    if !offer.is_empty() {
        let lead = match (current.is_some(), offer.len()) {
            (true, _) => "This file's folder names another job number:",
            (false, 1) => "Suggested from this file's location (nothing is set until you confirm):",
            (false, _) => "More than one job number fits this file's location. Choose one (none is chosen for you):",
        };
        ui.label(RichText::new(lead).weak());
        let mut chosen: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            for c in &offer {
                let label = if c.name.is_empty() { format!("Confirm {}", c.job) } else { format!("Confirm {} ({})", c.job, c.name) };
                if ui.button(label).on_hover_text(format!("Seen in: {}", c.source)).clicked() {
                    chosen = Some(c.job.clone());
                }
            }
        });
        if let Some(job) = chosen {
            app.run_or_alert("workbook.setProject", json!({"job": job}));
        }
    }
    let mut set: Option<String> = None;
    ui.horizontal(|ui| {
        let edit = &mut app.collab.project.edit;
        let r = ui.add(egui::TextEdit::singleline(edit).hint_text("Job number, e.g. P12513").desired_width(180.0));
        let typed = edit.trim().to_string();
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.add_enabled(!typed.is_empty(), egui::Button::new("Change")).on_disabled_hover_text("Type a job number first").clicked() || enter)
            && !typed.is_empty()
        {
            set = Some(typed);
        }
        if current.is_some() && ui.button("Clear").on_hover_text("Remove the project from this workbook").clicked() {
            set = Some(String::new());
        }
    });
    if let Some(job) = set {
        app.run_or_alert("workbook.setProject", json!({"job": job}));
    }
    // The kind of tracker, the template it came from and its default Quality Check profile.
    crate::dex_ui::qc::info_rows(app, ui);
}

/// The status bar's job number, when the active workbook has a project.
pub fn status(app: &SheetApp, ui: &mut Ui, t: &crate::theme::Tokens) {
    let Some(job) = tag(app) else { return };
    ui.add_space(8.0);
    let r = ui.add(egui::Label::new(RichText::new(format!("Project {job}")).font(crate::theme::ui_font(12.5)).color(t.text_dim)).selectable(false));
    r.on_hover_text("This workbook's project (File › Info)");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn po(name: &str, job: &str, paths: &[&str]) -> Project {
        Project { id: "x".into(), name: name.into(), job_number: job.into(), paths: paths.iter().map(|p| (*p).to_string()).collect() }
    }

    #[test]
    fn path_and_project_opener_candidates_merge_and_never_guess() {
        let file = r"Q:\Jobs\P12513 As-built isometrics\Trackers\Lines.xlsx";
        let c = candidates_for(file, &[]);
        assert_eq!(c.iter().map(|c| c.job.as_str()).collect::<Vec<_>>(), ["P12513"]);
        // The same project in Project Opener: one candidate, both sources.
        let c = candidates_for(file, &[po("P12513 As-built isometrics", "", &["Q:/Jobs/P12513 As-built isometrics"])]);
        assert_eq!((c.len(), c[0].source), (1, "path and Project Opener"));
        // A project whose folder holds the file and has its own job number: a second candidate.
        let c = candidates_for(file, &[po("Isometrics", "J77", &["q:/jobs"])]);
        assert_eq!(c.iter().map(|c| c.job.as_str()).collect::<Vec<_>>(), ["P12513", "J77"]);
        // A project that does not hold the file adds nothing.
        assert!(candidates_for(r"C:\Temp\x.xlsx", &[po("Other", "J1", &["Z:/other"])]).is_empty());
        assert!(candidates_for("", &[po("Other", "J1", &[""])]).is_empty());
    }
}
