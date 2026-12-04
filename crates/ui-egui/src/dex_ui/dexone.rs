//! Live Dexterity One data in the desktop app (I1): Data > From Dexterity One, the refresh when a
//! workbook opens, and the status-bar note and banner.
//!
//! The engine owns the table (`gridcraft_engine::cmd::dex::dexone`: locked, protected, aligned by
//! key); `gridcraft_collab::dexone` owns the connection (the person's own token, trust in the
//! office certificate, the 60-second cache). This module only joins them: it fetches on a
//! background thread (the window never waits for the network) and hands the answer to the engine
//! command. The token is read from, and kept in, the person's own folder; it never reaches the
//! engine, a command's parameters, the journal or a workbook.
//!
//! Commands (the engine's, with the fetch added here): `data.fromDexterityOne {address?, project,
//! dataset, from?, to?}` and `data.refreshDexterityOne {table?}`. With neither a project nor a
//! dataset, `data.fromDexterityOne {show: true}` opens the picker. A programmatic call (the control
//! channel, MCP) fetches on the calling thread.
//!
//! When Dexterity One cannot be reached the last copy stays and the status bar says "Dexterity One
//! not reachable, data from <time>". Refreshing on open is tried once per workbook; nothing here
//! retries by itself and an automatic refresh never opens a dialog.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{RichText, Ui, vec2};
use gridcraft_collab::dexone::{self, FetchError, ProjectInfo, Request, Settings};
use gridcraft_engine::cmd::dex::project as tag;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::icons::Icon;
use crate::widgets::{big_button, small_button};

/// A Dexterity One table of the open workbook, as the engine lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub sheet: String,
    pub request: Request,
    /// When Dexterity One built the copy in the sheet (Unix ms).
    pub at: i64,
    pub by: String,
}

/// Why a table could not be refreshed the last time.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Failure {
    text: String,
    unreachable: bool,
}

enum Want {
    Projects,
    Get,
    Refresh { table: Option<String>, manual: bool },
}

type Answers = Vec<(String, Result<Json, FetchError>)>;

enum Task {
    Projects(Receiver<Result<Vec<ProjectInfo>, FetchError>>),
    Get(Receiver<Result<Json, FetchError>>, Request),
    Refresh { rx: Receiver<Answers>, uid: u64, manual: bool },
}

#[derive(Default)]
pub struct DexOneUi {
    open: bool,
    loaded: bool,
    settings: Settings,
    token_input: String,
    projects: Vec<ProjectInfo>,
    project: String,
    dataset: String,
    from: String,
    to: String,
    /// The line under the picker's fields (an error, or what is happening).
    msg: Option<String>,
    want: Option<Want>,
    task: Option<Task>,
    failures: HashMap<(u64, String), Failure>,
    /// Workbooks (by uid) whose tables were already refreshed on open.
    opened: HashSet<u64>,
    cache: Option<(u64, u64, Vec<Table>)>,
}

fn me() -> String {
    gridcraft_collab::identity::windows_account().map(|a| a.account).unwrap_or_default()
}

fn spawn<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("dexsheets-dexone".into()).spawn(move || {
        let _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

fn load_settings(app: &mut SheetApp) {
    let d = &mut app.collab.dexone;
    if !d.loaded {
        d.loaded = true;
        d.settings = dexone::load_settings();
        if d.dataset.is_empty() {
            d.dataset = "lines".into();
        }
    }
}

fn save_settings(app: &SheetApp) {
    if super::desktop() {
        let _ = dexone::save_settings(&app.collab.dexone.settings);
    }
}

// ---------------------------------------------------------------- the tables of the workbook

/// The Dexterity One tables of the active workbook (looked up again only when it changed).
pub fn tables(app: &mut SheetApp) -> Vec<Table> {
    let Some((uid, rev)) = app.session.active().map(|d| (d.uid, d.revision)) else { return Vec::new() };
    if let Some((u, r, t)) = &app.collab.dexone.cache
        && (*u, *r) == (uid, rev)
    {
        return t.clone();
    }
    let list = app
        .session
        .run("data.dexterityOneTables", json!({}))
        .ok()
        .and_then(|v| v.get("tables").and_then(Json::as_array).cloned())
        .unwrap_or_default();
    let text = |j: &Json, k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let found: Vec<Table> = list
        .iter()
        .map(|j| Table {
            name: text(j, "table"),
            sheet: text(j, "sheet"),
            request: Request {
                address: text(j, "address"),
                project: text(j, "project"),
                dataset: text(j, "dataset"),
                from: text(j, "from"),
                to: text(j, "to"),
            },
            at: j.get("refreshedAt").and_then(Json::as_i64).unwrap_or(0),
            by: text(j, "refreshedBy"),
        })
        .collect();
    app.collab.dexone.cache = Some((uid, rev, found.clone()));
    found
}

// ---------------------------------------------------------------- fetching (any thread)

/// Reads each table's dataset, with the token saved for its address (read once per address).
fn fetch_tables(reqs: Vec<(String, Request)>, force: bool) -> Answers {
    let mut tokens: HashMap<String, Option<String>> = HashMap::new();
    reqs.into_iter()
        .map(|(table, req)| {
            let token = tokens.entry(req.address.clone()).or_insert_with(|| dexone::load_token(&req.address)).clone();
            let got = match token {
                Some(t) => dexone::fetch(&req, &t, force).map(|f| f.reply),
                None => Err(FetchError::NoToken),
            };
            (table, got)
        })
        .collect()
}

fn reply_time(reply: &Json) -> String {
    dexone::local_time_text(reply.get("at").and_then(Json::as_i64).unwrap_or(0))
}

/// The engine's refresh of one table with an answer already read.
fn apply_refresh(app: &mut SheetApp, table: &str, reply: Json) -> Result<Json, String> {
    let time = reply_time(&reply);
    app.session.run("data.refreshDexterityOne", json!({"table": table, "reply": reply, "by": me(), "time": time}))
}

fn note_result(app: &mut SheetApp, uid: u64, table: &str, r: &Result<Json, FetchError>) {
    let d = &mut app.collab.dexone;
    match r {
        // No token on this PC is not a fault: the shared copy is shown as it is, with who refreshed it.
        Ok(_) | Err(FetchError::NoToken) => {
            d.failures.remove(&(uid, table.to_string()));
        }
        Err(e) => {
            d.failures.insert((uid, table.to_string()), Failure { text: e.to_string(), unreachable: e.is_unreachable() });
        }
    }
}

// ---------------------------------------------------------------- commands

pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    match id {
        "data.fromDexterityOne" => Some(from_command(app, p)),
        "data.refreshDexterityOne" => Some(refresh_command(app, p)),
        _ => None,
    }
}

fn str_of<'a>(p: &'a Json, k: &str) -> &'a str {
    p.get(k).and_then(Json::as_str).map_or("", str::trim)
}

fn from_command(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    load_settings(app);
    if p.get("reply").is_none() && str_of(p, "project").is_empty() && str_of(p, "dataset").is_empty() {
        if p.get("show").and_then(Json::as_bool) != Some(true) {
            return Err(
                "give `project` and `dataset` (and `address` unless one is remembered), or `show: true` to open the Dexterity One picker".into()
            );
        }
        open_picker(app);
        return Ok(Json::Null);
    }
    let mut p = p.clone();
    let address = if str_of(&p, "address").is_empty() { app.collab.dexone.settings.address.clone() } else { str_of(&p, "address").to_string() };
    let address = dexone::normalize_address(&address).map_err(|e| e.to_string())?;
    p["address"] = json!(address);
    if p.get("reply").is_none() {
        let req = Request {
            address: address.clone(),
            project: str_of(&p, "project").into(),
            dataset: str_of(&p, "dataset").into(),
            from: str_of(&p, "from").into(),
            to: str_of(&p, "to").into(),
        };
        let token = dexone::load_token(&address).ok_or_else(|| FetchError::NoToken.to_string())?;
        let force = p.get("force").and_then(Json::as_bool) == Some(true);
        p["reply"] = dexone::fetch(&req, &token, force).map_err(|e| e.to_string())?.reply;
    }
    p["by"] = json!(me());
    p["time"] = json!(reply_time(&p["reply"]));
    let r = app.session.run("data.fromDexterityOne", p)?;
    app.collab.dexone.settings.address = address;
    save_settings(app);
    Ok(r)
}

fn refresh_command(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    let uid = app.session.active().map(|d| d.uid).ok_or("There is no workbook open.")?;
    if let Some(reply) = p.get("reply") {
        let mut q = p.clone();
        q["by"] = json!(me());
        q["time"] = json!(reply_time(reply));
        return app.session.run("data.refreshDexterityOne", q);
    }
    let all = tables(app);
    let named = str_of(p, "table").to_string();
    let wanted: Vec<Table> = if named.is_empty() { all } else { all.into_iter().filter(|t| t.name.eq_ignore_ascii_case(&named)).collect() };
    if wanted.is_empty() {
        return Err(if named.is_empty() {
            "This workbook has no table from Dexterity One.".to_string()
        } else {
            format!("`{named}` is not a Dexterity One table in this workbook.")
        });
    }
    // A person's own request asks Dexterity One again; `force: false` may use the 60 s copy.
    let force = p.get("force").and_then(Json::as_bool) != Some(false);
    let answers = fetch_tables(wanted.iter().map(|t| (t.name.clone(), t.request.clone())).collect(), force);
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (table, got) in answers {
        note_result(app, uid, &table, &got);
        match got {
            Ok(reply) => match apply_refresh(app, &table, reply) {
                Ok(v) => done.push(v),
                Err(e) => failed.push(json!({"table": table, "error": e})),
            },
            Err(e) => failed.push(json!({"table": table, "error": e.to_string(), "unreachable": e.is_unreachable()})),
        }
    }
    if named.is_empty() {
        return Ok(json!({"refreshed": done, "failed": failed}));
    }
    match (done.pop(), failed.pop()) {
        (Some(v), _) => Ok(v),
        (None, Some(f)) => Err(f["error"].as_str().unwrap_or("could not refresh").to_string()),
        (None, None) => Err("nothing was refreshed".into()),
    }
}

// ---------------------------------------------------------------- the picker and the background work

fn open_picker(app: &mut SheetApp) {
    load_settings(app);
    let d = &mut app.collab.dexone;
    d.open = true;
    d.msg = None;
    if !d.settings.address.is_empty() && d.projects.is_empty() && dexone::has_token(&d.settings.address) {
        d.want = Some(Want::Projects);
    }
}

/// Each frame: finished fetches go to the engine, wanted ones start, and a workbook that was just
/// opened refreshes its Dexterity One tables once.
pub fn tick(app: &mut SheetApp, ctx: &egui::Context) {
    poll(app);
    start_wanted(app, ctx);
    refresh_on_open(app);
}

fn refresh_on_open(app: &mut SheetApp) {
    if !super::desktop() || app.collab.dexone.task.is_some() || app.collab.dexone.want.is_some() {
        return;
    }
    let Some(uid) = app.session.active().map(|d| d.uid) else { return };
    if app.collab.dexone.opened.contains(&uid) {
        return;
    }
    load_settings(app);
    app.collab.dexone.opened.insert(uid);
    if !app.collab.dexone.settings.refresh_on_open || tables(app).is_empty() {
        return;
    }
    // A shared workbook this person may only read keeps the copy it was shared with.
    if app.collab.shared(uid).is_some() && !app.collab.me.as_ref().is_some_and(|m| m.role.can_edit()) {
        return;
    }
    app.collab.dexone.want = Some(Want::Refresh { table: None, manual: false });
}

fn start_wanted(app: &mut SheetApp, ctx: &egui::Context) {
    if app.collab.dexone.task.is_some() {
        return;
    }
    let Some(want) = app.collab.dexone.want.take() else { return };
    match want {
        Want::Projects => {
            let (address, typed) = (app.collab.dexone.settings.address.clone(), std::mem::take(&mut app.collab.dexone.token_input));
            app.collab.dexone.msg = Some("Connecting\u{2026}".into());
            let rx = spawn(ctx, move || connect(&address, &typed));
            app.collab.dexone.task = Some(Task::Projects(rx));
        }
        Want::Get => {
            let d = &app.collab.dexone;
            let req = Request {
                address: d.settings.address.clone(),
                project: d.project.clone(),
                dataset: d.dataset.clone(),
                from: d.from.trim().into(),
                to: d.to.trim().into(),
            };
            app.collab.dexone.msg = Some("Getting the data\u{2026}".into());
            let r2 = req.clone();
            let rx = spawn(ctx, move || match dexone::load_token(&r2.address) {
                Some(t) => dexone::fetch(&r2, &t, false).map(|f| f.reply),
                None => Err(FetchError::NoToken),
            });
            app.collab.dexone.task = Some(Task::Get(rx, req));
        }
        Want::Refresh { table, manual } => {
            let Some(uid) = app.session.active().map(|d| d.uid) else { return };
            let reqs: Vec<(String, Request)> = tables(app)
                .into_iter()
                .filter(|t| table.as_ref().is_none_or(|n| t.name.eq_ignore_ascii_case(n)))
                .map(|t| (t.name.clone(), t.request.clone()))
                .collect();
            if reqs.is_empty() {
                return;
            }
            let rx = spawn(ctx, move || fetch_tables(reqs, manual));
            app.collab.dexone.task = Some(Task::Refresh { rx, uid, manual });
        }
    }
}

/// Saves a typed token (when there is one) and lists the projects the token's owner may see.
fn connect(address: &str, typed: &str) -> Result<Vec<ProjectInfo>, FetchError> {
    let address = dexone::normalize_address(address)?;
    if !typed.trim().is_empty() {
        dexone::save_token(&address, typed).map_err(|e| FetchError::BadAddress(e.to_string()))?;
        dexone::clear_cache();
    }
    let token = dexone::load_token(&address).ok_or(FetchError::NoToken)?;
    let got = dexone::list_projects(&address, &token, true);
    if matches!(got, Err(FetchError::BadToken)) {
        dexone::forget_token(&address);
    }
    got
}

enum Polled<T> {
    Waiting,
    Gone,
    Got(T),
}

fn recv<T>(rx: &Receiver<T>) -> Polled<T> {
    match rx.try_recv() {
        Ok(v) => Polled::Got(v),
        Err(TryRecvError::Empty) => Polled::Waiting,
        Err(TryRecvError::Disconnected) => Polled::Gone,
    }
}

const STOPPED: &str = "The connection stopped before Dexterity One answered.";

fn poll(app: &mut SheetApp) {
    let Some(task) = app.collab.dexone.task.take() else { return };
    match task {
        Task::Projects(rx) => match recv(&rx) {
            Polled::Waiting => app.collab.dexone.task = Some(Task::Projects(rx)),
            Polled::Gone => app.collab.dexone.msg = Some(STOPPED.into()),
            Polled::Got(r) => projects_done(app, r),
        },
        Task::Get(rx, req) => match recv(&rx) {
            Polled::Waiting => app.collab.dexone.task = Some(Task::Get(rx, req)),
            Polled::Gone => app.collab.dexone.msg = Some(STOPPED.into()),
            Polled::Got(r) => get_done(app, &req, r),
        },
        Task::Refresh { rx, uid, manual } => match recv(&rx) {
            Polled::Waiting => app.collab.dexone.task = Some(Task::Refresh { rx, uid, manual }),
            Polled::Gone => {}
            Polled::Got(answers) => refresh_done(app, uid, manual, answers),
        },
    }
}

fn projects_done(app: &mut SheetApp, r: Result<Vec<ProjectInfo>, FetchError>) {
    let tagged = app.session.active().and_then(|d| tag::job_of(&d.wb));
    let d = &mut app.collab.dexone;
    match r {
        Ok(list) => {
            d.msg = None;
            // The workbook's project tag (I4) is the one chosen first; nothing else is guessed.
            if d.project.is_empty()
                && let Some(t) = &tagged
                && let Some(p) = list.iter().find(|p| tag::same_job(&p.job_no, t))
            {
                d.project = p.job_no.clone();
            }
            d.projects = list;
        }
        Err(e) => {
            d.msg = Some(e.to_string());
            d.projects.clear();
        }
    }
}

fn get_done(app: &mut SheetApp, req: &Request, r: Result<Json, FetchError>) {
    let reply = match r {
        Ok(v) => v,
        Err(e) => {
            app.collab.dexone.msg = Some(e.to_string());
            return;
        }
    };
    let time = reply_time(&reply);
    let params = json!({"reply": reply, "address": req.address, "project": req.project, "dataset": req.dataset, "from": req.from, "to": req.to, "by": me(), "time": time});
    match app.session.run("data.fromDexterityOne", params) {
        Ok(v) => {
            app.collab.dexone.open = false;
            app.collab.dexone.msg = None;
            save_settings(app);
            let warn = v["warnings"].as_array().and_then(|w| w.first()).and_then(Json::as_str).map(str::to_string);
            let said = warn.unwrap_or_else(|| format!("Dexterity One: {} rows on a new read-only sheet", v["rows"]));
            app.toast = Some((said, crate::now_ms()));
        }
        Err(e) => app.collab.dexone.msg = Some(e),
    }
}

fn refresh_done(app: &mut SheetApp, uid: u64, manual: bool, answers: Answers) {
    // The person moved to another workbook meanwhile: its tables are tried when it is opened again.
    if app.session.active().map(|d| d.uid) != Some(uid) {
        return;
    }
    let mut problems: Vec<String> = Vec::new();
    let mut note: Option<String> = None;
    for (table, got) in answers {
        note_result(app, uid, &table, &got);
        match got {
            Ok(reply) => match apply_refresh(app, &table, reply) {
                Ok(v) => note = note.or_else(|| v["warnings"].as_array().and_then(|w| w.first()).and_then(Json::as_str).map(str::to_string)),
                Err(e) => problems.push(e),
            },
            Err(FetchError::NoToken) if manual => problems.push(FetchError::NoToken.to_string()),
            Err(e) if manual && !e.is_unreachable() => problems.push(e.to_string()),
            Err(_) => {}
        }
    }
    // A person who asked gets one message; an automatic refresh only changes the status bar.
    if let Some(first) = problems.into_iter().next() {
        app.message = Some(("Dexterity One".into(), first));
    } else if let Some(n) = note.filter(|_| manual) {
        app.toast = Some((n, crate::now_ms()));
    }
}

// ---------------------------------------------------------------- windows and buttons

/// Data > Get Data: From Dexterity One, and Refresh.
pub fn get_data_buttons(app: &mut SheetApp, ui: &mut Ui) {
    let tip = "Put a Dexterity One dataset (line list, MDR, registers, tracksheet, hours) in a read-only table, refreshed on demand";
    if big_button(ui, Icon::Table, "From Dexterity\nOne", tip, false).clicked() {
        app.run_or_alert("data.fromDexterityOne", json!({"show": true}));
    }
    let any = !tables(app).is_empty();
    ui.vertical(|ui| {
        let tip = "Read the Dexterity One tables of this workbook again, with your own token";
        let r = ui.add_enabled_ui(any, |ui| small_button(ui, Icon::Redo, "Refresh Dex One", tip, false)).inner;
        if r.clicked() {
            app.collab.dexone.want = Some(Want::Refresh { table: None, manual: true });
        }
    });
}

fn dataset_needs_project(id: &str) -> bool {
    dexone::DATASETS.iter().find(|x| x.0 == id).is_some_and(|x| x.2)
}

/// What the picker's buttons asked for in one frame.
#[derive(Default)]
struct Clicked {
    connect: bool,
    get: bool,
    forget: bool,
    settings: bool,
}

fn token_row(ui: &mut Ui, d: &mut DexOneUi, c: &mut Clicked) {
    ui.horizontal(|ui| {
        if !d.settings.address.trim().is_empty() && dexone::has_token(&d.settings.address) && d.token_input.is_empty() {
            ui.label("Saved on this PC for your Windows account");
            if ui.button("Forget").on_hover_text("Remove the saved token from this PC").clicked() {
                c.forget = true;
            }
        } else {
            ui.add(
                egui::TextEdit::singleline(&mut d.token_input).password(true).hint_text("Make it in Dexterity One > Account").desired_width(300.0),
            );
        }
    });
}

fn choose_row(ui: &mut Ui, d: &mut DexOneUi, connected: bool) {
    ui.label("Dataset");
    let name = dexone::DATASETS.iter().find(|x| x.0 == d.dataset).map_or("Choose", |x| x.1);
    craft_ui::ComboBox::from_id_salt("dexone_dataset").selected_text(name).width(300.0).show_ui(ui, |ui| {
        for (id, label, _) in dexone::DATASETS {
            ui.selectable_value(&mut d.dataset, (*id).to_string(), *label);
        }
    });
    ui.end_row();
    let needs = dataset_needs_project(&d.dataset);
    ui.label("Project");
    ui.add_enabled_ui(connected && (needs || d.dataset == "tracksheet"), |ui| {
        let none = if needs { "Choose a project" } else { "All open projects" };
        let shown = d.projects.iter().find(|p| p.job_no == d.project).map_or_else(|| none.to_string(), |p| format!("{} {}", p.job_no, p.name));
        craft_ui::ComboBox::from_id_salt("dexone_project").selected_text(shown).width(300.0).show_ui(ui, |ui| {
            if !needs {
                ui.selectable_value(&mut d.project, String::new(), "All open projects");
            }
            for p in &d.projects {
                ui.selectable_value(&mut d.project, p.job_no.clone(), format!("{} {}", p.job_no, p.name));
            }
        });
    });
    ui.end_row();
    if d.dataset == "hours" {
        ui.label("From (YYYY-MM-DD)");
        ui.add(egui::TextEdit::singleline(&mut d.from).desired_width(120.0));
        ui.end_row();
        ui.label("To (YYYY-MM-DD)");
        ui.add(egui::TextEdit::singleline(&mut d.to).desired_width(120.0));
        ui.end_row();
    }
}

fn picker_body(ui: &mut Ui, d: &mut DexOneUi, busy: bool) -> Clicked {
    let mut c = Clicked::default();
    ui.label("Get a Dexterity One dataset as a read-only table. It acts with your own rights; nothing is written back.");
    egui::Grid::new("dexone_picker").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| {
        ui.label("Dexterity One address");
        ui.add(egui::TextEdit::singleline(&mut d.settings.address).hint_text("https://192.168.0.12:8443").desired_width(360.0));
        ui.end_row();
        ui.label("Your token");
        token_row(ui, d, &mut c);
        ui.end_row();
    });
    let can_connect = !busy && !d.settings.address.trim().is_empty();
    c.connect = ui.add_enabled(can_connect, egui::Button::new("Connect")).on_disabled_hover_text("Type the Dexterity One address first").clicked();
    ui.separator();
    let connected = !d.projects.is_empty();
    egui::Grid::new("dexone_pick2").num_columns(2).spacing(vec2(10.0, 8.0)).show(ui, |ui| choose_row(ui, d, connected));
    let ready = connected && (!dataset_needs_project(&d.dataset) || !d.project.is_empty());
    let get = ui.add_enabled(ready && !busy, egui::Button::new("Get data"));
    c.get = if !connected {
        get.on_disabled_hover_text("Connect first")
    } else if !ready {
        get.on_disabled_hover_text("Choose a project for this dataset")
    } else {
        get
    }
    .clicked();
    c.settings = ui.checkbox(&mut d.settings.refresh_on_open, "Refresh Dexterity One tables when a workbook opens").changed();
    if let Some(m) = &d.msg {
        ui.label(RichText::new(m).color(crate::theme::Tokens::get(ui.ctx()).danger));
    }
    if busy {
        ui.spinner();
    }
    c
}

pub fn windows(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.collab.dexone.open {
        return;
    }
    load_settings(app);
    let mut open = true;
    let busy = app.collab.dexone.task.is_some();
    let mut clicked = Clicked::default();
    egui::Window::new("From Dexterity One")
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(560.0);
            clicked = picker_body(ui, &mut app.collab.dexone, busy);
        });
    if clicked.forget {
        dexone::forget_token(&app.collab.dexone.settings.address);
        dexone::clear_cache();
        app.collab.dexone.projects.clear();
    }
    if clicked.connect {
        app.collab.dexone.want = Some(Want::Projects);
    }
    if clicked.get {
        app.collab.dexone.want = Some(Want::Get);
    }
    if clicked.settings {
        save_settings(app);
    }
    if !open {
        app.collab.dexone.open = false;
    }
}

/// The status bar: when this workbook has Dexterity One tables, who refreshed them and when, or
/// the reason they could not be refreshed.
pub fn status(app: &mut SheetApp, ui: &mut Ui, t: &crate::theme::Tokens) {
    let list = tables(app);
    let Some(uid) = app.session.active().map(|d| d.uid) else { return };
    let Some(first) = list.first() else { return };
    let failure = list.iter().find_map(|x| app.collab.dexone.failures.get(&(uid, x.name.clone())).map(|f| (f.clone(), x.at)));
    let newest = list.iter().max_by_key(|x| x.at).unwrap_or(first);
    ui.add_space(8.0);
    let (text, color) = match &failure {
        Some((f, at)) if f.unreachable => (format!("Dexterity One not reachable, data from {}", dexone::short_time_text(*at)), t.warning),
        Some((f, _)) => (f.text.clone(), t.warning),
        None if newest.by.is_empty() => (format!("Dexterity One data from {}", dexone::short_time_text(newest.at)), t.text_dim),
        None => (format!("Dexterity One data from {}, refreshed by {}", dexone::short_time_text(newest.at), newest.by), t.text_dim),
    };
    ui.add(egui::Label::new(RichText::new(text).font(crate::theme::ui_font(12.5)).color(color)).selectable(false));
    if ui.link("Refresh").on_hover_text("Read the Dexterity One tables of this workbook again with your own token").clicked() {
        app.collab.dexone.want = Some(Want::Refresh { table: None, manual: true });
    }
}
