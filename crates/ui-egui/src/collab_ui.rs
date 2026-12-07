//! Dexterity Sheets LAN co-authoring in the window: connecting to the office server (with the
//! Windows account and this PC's device key, found and connected on its own), sharing any
//! workbook wherever it is saved (its file keeps everyone's edits), the shared workbook list
//! (File › Shared), other people's selections on the grid, who last changed the active cell
//! (status bar), and the Edit History and Versions panes.
//!
//! The engine knows nothing of sharing: each frame [`tick`] sends what the person changed in a
//! shared workbook and applies what others changed, through `gridcraft_collab::sync`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use egui::{Color32, FontId, Painter, RichText, Stroke, StrokeKind, Ui, pos2, vec2};
use gridcraft_collab::auth::DeviceKey;
use gridcraft_collab::client::{Client, Config, Event};
use gridcraft_collab::discovery::{self, Found};
use gridcraft_collab::identity;
use gridcraft_collab::proto::{self, BookInfo, Change, ClientMsg, Peer, Role, ServerMsg, UpdateInfo, UserInfo, VersionInfo};
use gridcraft_collab::sync::SharedDoc;
use gridcraft_engine::core::{CellRef, RangeRef};
use gridcraft_engine::model::{Sheet, Workbook};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::grid::Geo;
use crate::theme::{self, Tokens};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    SignedOut,
    Connecting,
    /// This PC waits for an administrator's approval (its device code); the client asks again.
    Pending(String),
    Online,
    Reconnecting(String),
}

/// Who this PC signs in as: the Windows account and the device key.
#[derive(Clone, Debug)]
pub struct Identity {
    /// `DOMAIN\user` as Windows spells it.
    pub account: String,
    /// The name others see (the person may change it).
    pub display: String,
    pub key: Arc<DeviceKey>,
    /// `ABCD-EFGH`: what an administrator compares before approving this PC.
    pub code: String,
    /// The key is a plain file (Windows data protection was not available).
    pub plain: bool,
}

/// What a history list was asked for: (book, sheet, cell, user).
type HistoryQuery = (String, Option<String>, Option<String>, Option<String>);
/// A background save in flight: the workbook being written and its result.
type PendingWrite = (Arc<Workbook>, Receiver<Result<Stamp, String>>);

/// What the app remembers between runs: the office server it connected to and the name the
/// person chose to show (empty: their Windows user name).
#[derive(Default, Serialize, Deserialize)]
struct Remembered {
    #[serde(default)]
    server: String,
    #[serde(default)]
    display: String,
}

#[derive(Default)]
pub struct HistoryPane {
    /// Only the active cell's edits (otherwise the whole workbook's).
    pub this_cell: bool,
    pub user: Option<String>,
    pub changes: Vec<Change>,
    /// What the shown list was asked for: (book, sheet, cell, user).
    asked: Option<HistoryQuery>,
}

#[derive(Default)]
pub struct Collab {
    /// Copies of unsaved work kept for crash recovery (`dex_ui::recovery`).
    pub recovery: crate::dex_ui::recovery::Recovery,
    /// What's New, problem reports, rollback and the update channel (`dex_ui::releases`).
    pub releases: crate::dex_ui::releases::Releases,
    /// The Share dialog, links and notifications (`dex_ui::share`).
    pub share: crate::dex_ui::share::Share,
    /// Connect, Slate, Sleuth, Project Opener: links, notes (`dex_ui::suite`).
    pub suite: crate::dex_ui::suite::Suite,
    /// Compare Files, Quality Check, Formula Diagnostics results (`dex_ui::tools`).
    pub tools: crate::dex_ui::tools::Tools,
    /// Review ▸ What Moved: the period, the server's answer (`dex_ui::moved`).
    pub moved: crate::dex_ui::moved::MovedUi,
    /// Guarded tracker columns: the dialog and the notes under refused cells (`dex_ui::tracker`).
    pub tracker: crate::dex_ui::tracker::TrackerUi,
    /// The template library (`dex_ui::templates`).
    pub templates: crate::dex_ui::templates::Templates,
    /// The project tag and the server's list of workbooks by project (`dex_ui::project`).
    pub project: crate::dex_ui::project::ProjectUi,
    /// Quality Check profiles and the required-template check (`dex_ui::qc`).
    pub qc: crate::dex_ui::qc::QcUi,
    /// Live Dexterity One data: the picker, the refresh and the status (`dex_ui::dexone`).
    pub dexone: crate::dex_ui::dexone::DexOneUi,
    /// Automation rules of the shared workbook (`dex_ui::automation`).
    pub automation: crate::dex_ui::automation::Automation,
    /// Highlight Row/Column's remembered setting (`dex_ui::highlight`).
    pub highlight: crate::dex_ui::highlight::Highlight,
    /// People, assignments and the Connect panel (`dex_ui::people`).
    pub people: crate::dex_ui::people::People,
    /// Items watched by key and the Watched items window (`dex_ui::watch`).
    pub watch: crate::dex_ui::watch::Watches,
    /// The My trackers start page (`dex_ui::mytrackers`).
    pub my: crate::dex_ui::mytrackers::State,
    pub client: Option<Client>,
    pub status: Status,
    pub me: Option<UserInfo>,
    pub users: Vec<UserInfo>,
    pub server_name: String,
    pub books: Vec<BookInfo>,
    pub docs: Vec<SharedDoc>,
    pub error: Option<String>,
    form_server: String,
    form_loaded: bool,
    found: Vec<Found>,
    finding: Option<Receiver<Vec<Found>>>,
    new_name: String,
    /// The Windows account and device key, once loaded (off the UI thread: it may start
    /// PowerShell for Windows data protection).
    pub identity: Option<Identity>,
    identity_rx: Option<Receiver<Result<Identity, String>>>,
    /// The server to connect to as soon as the identity is ready.
    want_server: Option<String>,
    /// Connect by itself to the only server found (at start, and after Change server).
    auto_pick: bool,
    /// The start-up connection was begun.
    auto_started: bool,
    /// The name-others-see field.
    display_edit: String,
    /// A request that could not be sent (not connected), shown as a toast by `tick`.
    dropped: Option<String>,
    /// Workbooks asked for and not yet arrived.
    opening: Vec<String>,
    /// The last presence sent.
    presence: Option<Presence>,
    presence_at: f64,
    pub history: HistoryPane,
    pub versions: Vec<VersionInfo>,
    version_label: String,
    /// A version asked for to open as a copy: (book, version) → title.
    want_copy: Option<String>,
    confirm_restore: Option<String>,
    /// A newer Dexterity Sheets the server offers.
    pub update: Option<UpdateInfo>,
    /// The update dialog is open.
    update_dialog: bool,
    /// Downloading or installing: what the dialog says.
    pub(crate) update_state: Option<String>,
    last_update_check: f64,
    /// Shared workbooks that are files on this PC, kept saved with everyone's edits.
    pub links: Vec<LinkedFile>,
    joining: Vec<Joining>,
    /// Share this window's workbook once signed in.
    share_after_sign_in: Option<u64>,
    /// Open files' keys (window uid → key; `None`: not a file that exists).
    keys: HashMap<u64, Option<String>>,
    /// Windows already compared with the shared files: not joined or told again.
    told: HashSet<u64>,
}

fn remembered_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(std::path::PathBuf::from(base).join("Dexterity Sheets").join("shared.json"))
}

fn load_remembered() -> Remembered {
    remembered_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_remembered(r: &Remembered) {
    if let Some(p) = remembered_path() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(b) = serde_json::to_vec_pretty(r) {
            let _ = std::fs::write(p, b);
        }
    }
}

fn color(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn when(ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms).single() {
        Some(t) => {
            let today = chrono::Local::now().date_naive();
            if t.date_naive() == today { t.format("%H:%M").to_string() } else { t.format("%d %b %Y %H:%M").to_string() }
        }
        None => String::new(),
    }
}

impl Collab {
    pub fn display_of(&self, user: &str) -> String {
        self.users.iter().find(|u| u.user == user).map(|u| u.display.clone()).unwrap_or_else(|| user.to_string())
    }
    pub fn shared(&self, uid: u64) -> Option<&SharedDoc> {
        self.docs.iter().find(|d| d.doc_uid == uid)
    }
    /// Sends a request to the server. While not connected, a request that is a person's action
    /// (keep a version, change who has access, restore, delete…) would
    /// vanish: the connection drops its queue when it comes back. Such a request is refused
    /// here, the person is told (a toast), and `false` comes back. Edits, presence and the
    /// requests the reconnect repeats on its own are handed over whatever the state.
    pub(crate) fn send(&mut self, m: ClientMsg) {
        self.try_send(m);
    }
    /// [`send`](Self::send), saying whether the request went out.
    pub(crate) fn try_send(&mut self, m: ClientMsg) -> bool {
        let Some(c) = &self.client else { return false };
        let repeated = matches!(
            m,
            ClientMsg::Patch { .. }
                | ClientMsg::Presence { .. }
                | ClientMsg::Ping
                | ClientMsg::OpenBook { .. }
                | ClientMsg::CloseBook { .. }
                | ClientMsg::ListBooks
                | ClientMsg::CheckUpdate { .. }
                | ClientMsg::Health { .. }
                | ClientMsg::Usage { .. }
        );
        if !repeated && !c.online() {
            self.dropped = Some(offline_note(&self.status));
            return false;
        }
        c.send(m);
        true
    }
    /// The office server as `host:port`, for links: the one this app is signed in to, else the
    /// one in the sign-in form or remembered from last time.
    pub(crate) fn server_address(&self) -> String {
        let s = match &self.client {
            Some(c) if self.me.is_some() => c.config.server.trim().to_string(),
            _ if self.form_server.trim().is_empty() => load_remembered().server,
            _ => self.form_server.trim().to_string(),
        };
        if s.contains(':') { s } else { format!("{s}:{}", proto::DEFAULT_PORT) }
    }
    /// Connects to `server` (a link named it) as soon as this PC's identity is ready.
    pub(crate) fn set_form_server(&mut self, server: &str) {
        self.form_server = server.trim_end_matches(&format!(":{}", proto::DEFAULT_PORT)).to_string();
        self.form_loaded = true;
        if self.client.is_none() {
            self.want_server = Some(self.form_server.clone());
            load_identity(self);
        }
    }
    /// Opens a shared workbook by id (the server checks the person's access).
    pub(crate) fn open_book(&mut self, id: &str) {
        if !self.opening.iter().any(|b| b == id) {
            self.opening.push(id.to_string());
            self.send(ClientMsg::OpenBook { book: id.to_string() });
        }
    }
    pub fn signed_in(&self) -> bool {
        self.client.is_some() && self.me.is_some()
    }
}

/// What a person is told when a request could not be sent.
fn offline_note(status: &Status) -> String {
    match status {
        Status::Reconnecting(why) => format!("Not connected to the office server ({why}): nothing was sent. Try again once you are back online."),
        Status::Connecting => "Still connecting to the office server: nothing was sent. Try again in a moment.".into(),
        Status::Pending(code) => {
            format!("This PC waits for an administrator's approval (device code {code}): nothing was sent.")
        }
        _ => "Not connected to the office server: nothing was sent.".into(),
    }
}

/// The shared workbook shown in the active window, if any.
pub fn active_shared(app: &SheetApp) -> Option<&SharedDoc> {
    let uid = app.session.active()?.uid;
    app.collab.shared(uid)
}

/// Loads this PC's identity in the background (once).
fn load_identity(c: &mut Collab) {
    if c.identity.is_some() || c.identity_rx.is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    c.identity_rx = Some(rx);
    let display = load_remembered().display;
    let spawned = std::thread::Builder::new().name("dexsheets-identity".into()).spawn(move || {
        let r = (|| {
            let who = identity::windows_account().ok_or("Windows did not say who is signed in to this PC (USERNAME is not set).")?;
            let path = identity::default_key_path().ok_or("There is no folder for this PC's device key (LOCALAPPDATA is not set).")?;
            let (key, how) = identity::load_or_create(&path).map_err(|e| format!("This PC's device key could not be read or made: {e}"))?;
            Ok(Identity {
                display: if display.trim().is_empty() { who.display } else { display },
                account: who.account,
                code: key.code(),
                key: Arc::new(key),
                plain: how == identity::Protection::Plain,
            })
        })();
        let _ = tx.send(r);
    });
    if let Err(e) = spawned {
        c.identity_rx = None;
        c.error = Some(format!("could not start: {e}"));
    }
}

/// Connects to `server` as this PC's Windows account. The identity must be loaded.
fn connect(c: &mut Collab, ctx: &egui::Context, server: &str) {
    let server = server.trim().to_string();
    let Some(me) = c.identity.clone() else {
        c.want_server = Some(server);
        load_identity(c);
        return;
    };
    if server.is_empty() {
        c.error = Some("Pick the office server, or type its computer name or IP address.".into());
        return;
    }
    save_remembered(&Remembered { server: server.clone(), display: load_remembered().display });
    c.form_server = server.clone();
    let ctx = ctx.clone();
    let waker: gridcraft_collab::client::Waker = Arc::new(move || ctx.request_repaint());
    let machine = std::env::var("COMPUTERNAME").unwrap_or_default();
    let cfg = Config {
        server,
        user: me.account,
        display: me.display,
        key: me.key,
        app: format!("Dexterity Sheets {}", gridcraft_collab::APP_VERSION.trim()),
        machine,
    };
    c.client = Some(Client::connect(cfg, waker));
    c.status = Status::Connecting;
    c.error = None;
}

/// At start (the desktop app only, never in tests): load the identity, then connect to the
/// remembered server or the only one found on the network. With several and none remembered,
/// File › Shared offers them with one click each.
fn start_up(app: &mut SheetApp, ctx: &egui::Context) {
    let c = &mut app.collab;
    if !c.auto_started && crate::dex_ui::desktop() {
        c.auto_started = true;
        let r = load_remembered();
        load_identity(c);
        if r.server.trim().is_empty() {
            c.auto_pick = true;
            start_finding(c);
        } else if c.client.is_none() && c.want_server.is_none() {
            c.want_server = Some(r.server);
        }
    }
    if let Some(rx) = &c.identity_rx
        && let Ok(r) = rx.try_recv()
    {
        c.identity_rx = None;
        match r {
            Ok(me) => {
                if me.plain {
                    log::warn!("this PC's device key is kept as a plain file: Windows data protection was not available");
                }
                c.display_edit = me.display.clone();
                c.identity = Some(me);
            }
            Err(e) => {
                c.want_server = None;
                c.error = Some(e);
            }
        }
    }
    if let Some(rx) = &c.finding
        && let Ok(found) = rx.try_recv()
    {
        c.finding = None;
        if c.auto_pick && c.client.is_none() && c.want_server.is_none() && found.len() == 1 {
            c.want_server = found.first().map(|f| f.address.clone());
        }
        c.auto_pick = false;
        c.found = found;
    }
    if c.identity.is_some()
        && c.client.is_none()
        && let Some(server) = c.want_server.take()
    {
        connect(c, ctx, &server);
    }
    if c.identity_rx.is_some() || c.finding.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}

fn sign_out(app: &mut SheetApp) {
    // A shared file gets its last edits and its window is the file again.
    let linked: Vec<(String, u64)> =
        app.collab.links.iter().filter_map(|l| app.collab.docs.iter().find(|d| d.book.id == l.book).map(|d| (l.book.clone(), d.doc_uid))).collect();
    for (book, uid) in linked {
        if let Some((path, None)) = unlink(app, &book) {
            app.collab.docs.retain(|d| d.book.id != book);
            back_to_file(app, uid, &path);
        }
    }
    app.collab.links.clear();
    app.collab.joining.clear();
    let c = &mut app.collab;
    // Shared workbooks stay open as unsaved local copies.
    for d in c.docs.drain(..) {
        if let Some(doc) = app.session.document_mut(d.doc_uid) {
            doc.title = format!("{} (offline copy)", d.book.name);
            doc.saved = Arc::new(gridcraft_engine::model::Workbook::new());
        }
    }
    c.client = None;
    c.me = None;
    c.status = Status::SignedOut;
    c.books.clear();
}

/// Disconnects and offers the servers on the network again (File › Shared › Change server).
fn change_server(app: &mut SheetApp) {
    sign_out(app);
    app.collab.want_server = None;
    app.collab.error = None;
    start_finding(&mut app.collab);
}

/// Each frame: network events in, the person's edits and position out.
pub fn tick(app: &mut SheetApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    crate::dex_ui::recovery::tick(app);
    crate::dex_ui::tracker::tick(app);
    crate::dex_ui::releases::tick(app);
    crate::dex_ui::share::tick(app);
    crate::dex_ui::highlight::tick(app, ctx);
    crate::dex_ui::dexone::tick(app, ctx);
    crate::dex_ui::mention::publish(app, ctx);
    start_up(app, ctx);
    if app.collab.client.is_none() && app.collab.docs.is_empty() {
        return;
    }
    // The person's edits first, so they are pending before anyone else's are applied.
    send_local(app);
    let events: Vec<Event> = match &app.collab.client {
        Some(c) => c.events.try_iter().collect(),
        None => Vec::new(),
    };
    for e in events {
        handle(app, e);
    }
    keep_files(app);
    if let Some(note) = app.collab.dropped.take() {
        app.toast = Some((note, crate::now_ms()));
    }
    // Workbooks that need to be fetched again (a missed edit, a restored version).
    let reload: Vec<String> = app.collab.docs.iter().filter(|d| d.needs_reload.is_some()).map(|d| d.book.id.clone()).collect();
    for id in reload {
        if !app.collab.opening.contains(&id) {
            app.collab.opening.push(id.clone());
            app.collab.send(ClientMsg::OpenBook { book: id });
        }
    }
    send_presence(app, ctx);
    // Ask again every four hours, so a long-running window still hears of new versions.
    if app.collab.client.as_ref().is_some_and(Client::online) && crate::now_ms() - app.collab.last_update_check > 4.0 * 3600.0 * 1000.0 {
        app.collab.last_update_check = crate::now_ms();
        app.collab.send(crate::dex_ui::releases::check_msg(app));
    }
    // A shared file waiting to be written needs a frame even when nobody touches the window.
    if app.collab.client.as_ref().is_some_and(|c| !c.online())
        || !app.collab.opening.is_empty()
        || app.collab.links.iter().any(|l| !l.up_to_date() && !l.blocked)
    {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

fn send_local(app: &mut SheetApp) {
    let open: Vec<u64> = app.session.documents().iter().map(|d| d.uid).collect();
    let closed: Vec<String> = app.collab.docs.iter().filter(|d| !open.contains(&d.doc_uid)).map(|d| d.book.id.clone()).collect();
    for id in closed {
        // A shared file's window closed: the file gets the last edits.
        let _ = unlink(app, &id);
        app.collab.send(ClientMsg::CloseBook { book: id.clone() });
        app.collab.docs.retain(|d| d.book.id != id);
    }
    let online = app.collab.client.as_ref().is_some_and(Client::online);
    let mut out = Vec::new();
    let mut denied = None;
    for sd in app.collab.docs.iter_mut() {
        let Some(doc) = app.session.document_mut(sd.doc_uid) else { continue };
        match sd.local_changes(doc) {
            Ok(Some((cseq, patch))) => out.push(ClientMsg::Patch { book: sd.book.id.clone(), cseq, patch, base: sd.base_of(cseq) }),
            Ok(None) => {}
            Err(e) => denied = Some(e.to_string()),
        }
    }
    if let Some(e) = denied {
        app.toast = Some((e, crate::now_ms()));
    }
    // Offline edits stay pending and are sent after the reconnect.
    if online {
        for m in out {
            app.collab.send(m);
        }
    }
}

/// Where this person is and, while they type in a cell, what they have typed so far: sent on
/// each keystroke (bursts within [`PRESENCE_MS`] go as one), so the others watch the text being
/// written live, as in Slate, rather than seeing it only after Enter.
fn send_presence(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(d) = app.session.active() else { return };
    let Some(sd) = app.collab.shared(d.uid) else { return };
    let sheet = d.wb.active().map(|s| s.name.clone()).unwrap_or_default();
    let range = d.selection.ranges.iter().map(RangeRef::a1).collect::<Vec<_>>().join(",");
    let draft = match &app.editor {
        // A Python cell's code stays private to the person writing it until it is entered.
        Some(e) if e.doc == d.uid && !e.py_cell && !e.python => (e.cell.a1(), e.text.clone()),
        _ => (String::new(), String::new()),
    };
    let now = (d.uid, sheet, range, app.editor.is_some(), draft);
    if app.collab.presence.as_ref() == Some(&now) {
        return;
    }
    let wait = PRESENCE_MS - (crate::now_ms() - app.collab.presence_at);
    if wait > 0.0 {
        // The last keystroke of a burst still goes out.
        ctx.request_repaint_after(std::time::Duration::from_millis(wait.ceil() as u64));
        return;
    }
    let book = sd.book.id.clone();
    app.collab.presence_at = crate::now_ms();
    app.collab.send(ClientMsg::Presence {
        book,
        sheet: now.1.clone(),
        range: now.2.clone(),
        editing: now.3,
        draft_cell: now.4.0.clone(),
        draft: now.4.1.clone(),
    });
    app.collab.presence = Some(now);
}

/// What a presence message said: (doc uid, sheet, range, editing, (draft cell, draft text)).
type Presence = (u64, String, String, bool, (String, String));

/// The shortest gap between two presence messages (ms): about one per keystroke.
const PRESENCE_MS: f64 = 40.0;

fn handle(app: &mut SheetApp, e: Event) {
    match e {
        Event::Pending { code, message } => {
            if !matches!(app.collab.status, Status::Pending(_)) {
                app.toast = Some((message, crate::now_ms()));
            }
            app.collab.status = Status::Pending(code);
            app.collab.error = None;
        }
        Event::Connected { me, users, server } => {
            app.collab.status = Status::Online;
            app.collab.me = Some(me);
            app.collab.users = users;
            app.collab.server_name = server;
            app.collab.error = None;
            app.collab.presence = None;
            app.collab.send(ClientMsg::ListBooks);
            app.collab.send(crate::dex_ui::releases::check_msg(app));
            app.collab.last_update_check = crate::now_ms();
            crate::dex_ui::people::on_connected(app);
            // After a reconnect: fetch every open shared workbook again and resend what the
            // server never ordered.
            let ids: Vec<String> = app.collab.docs.iter().map(|d| d.book.id.clone()).collect();
            for id in ids {
                if !app.collab.opening.contains(&id) {
                    app.collab.opening.push(id.clone());
                }
                app.collab.send(ClientMsg::OpenBook { book: id });
            }
        }
        Event::Disconnected(why) => {
            app.collab.status = Status::Reconnecting(why);
            app.collab.opening.clear();
        }
        Event::Failed(why) => {
            app.collab.client = None;
            app.collab.me = None;
            app.collab.status = Status::SignedOut;
            app.collab.error = Some(why);
        }
        Event::Message(m) => message(app, m),
    }
}

fn message(app: &mut SheetApp, m: ServerMsg) {
    let instance = app.collab.client.as_ref().map(|c| c.instance.clone()).unwrap_or_default();
    match m {
        ServerMsg::Books { books } => {
            app.collab.books = books;
            crate::dex_ui::project::on_books(app);
            if let Some(uid) = app.collab.share_after_sign_in.take()
                && let Err(e) = share_doc(app, uid, None)
            {
                app.message = Some(("Dexterity Sheets".into(), e));
            }
        }
        ServerMsg::Opened { book, snapshot_seq, xlsx, log, last_edits, peers, sha256 } => {
            app.collab.opening.retain(|b| *b != book.id);
            // Never a blank window in its place: a download that is not the workbook is said so,
            // and a window waiting to become it keeps its content.
            let bytes = match proto::unb64_checked(&xlsx, &sha256) {
                Ok(b) => b,
                Err(e) => {
                    app.message = Some((
                        "Dexterity Sheets".into(),
                        format!(
                            "Could not open the shared workbook \"{}\": {e}. Nothing was changed; open it again from File › Shared to retry.",
                            book.name
                        ),
                    ));
                    return;
                }
            };
            // A view-only account, or a workbook shared with this person as a viewer.
            let read_only = app.collab.me.as_ref().is_some_and(|m| !m.role.can_edit()) || book.permission == "viewer";
            if let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book.id) {
                let mine: Vec<u64> = log.iter().filter_map(|l| proto::own_cseq(l.origin.as_deref(), &instance)).collect();
                let Some(doc) = app.session.document_mut(sd.doc_uid) else { return };
                sd.peers = peers;
                for e in last_edits {
                    sd.last_edits.insert((e.sheet, CellRef::new(e.r, e.c)), (e.user, e.time));
                }
                // The reload is over either way (`resync` clears `needs_reload`): a failure is
                // said once, never asked of the server again every frame.
                match sd.resync(doc, snapshot_seq, &bytes, &log, book, &mine, read_only) {
                    Ok(resend) => {
                        for (cseq, patch) in resend {
                            let id = sd.book.id.clone();
                            if let Some(c) = &app.collab.client {
                                c.send(ClientMsg::Patch { book: id, cseq, patch, base: sd.base_of(cseq) });
                            }
                        }
                    }
                    Err(e) => {
                        app.message = Some((
                            "Dexterity Sheets".into(),
                            format!(
                                "Could not bring \"{}\" up to date: {e}. Your window keeps what it shows; close and open it again from File › Shared to retry.",
                                sd.book.name
                            ),
                        ));
                    }
                }
                return;
            }
            match SharedDoc::open(book, snapshot_seq, &bytes, &log, last_edits, peers, read_only) {
                Ok((sd, mut doc)) => {
                    doc.title = sd.book.name.clone();
                    let book = sd.book.clone();
                    arrived(app, &book, &mut doc);
                    crate::dex_ui::share::opened(app, &book);
                    // Replace an untouched blank Book1, as opening a file does.
                    if app.session.documents().len() == 1
                        && app.collab.docs.is_empty()
                        && app.session.active().is_some_and(|d| {
                            d.path.is_none() && !d.is_dirty() && d.undo.is_empty() && d.wb.sheets.iter().all(|sh| sh.cells.is_empty())
                        })
                    {
                        app.session.close_document(0);
                    }
                    app.session.add_document(doc);
                    app.collab.docs.push(sd);
                    app.backstage = None;
                    app.presence_reset();
                }
                Err(e) => app.message = Some(("Dexterity Sheets".into(), format!("Could not open the shared workbook: {e}"))),
            }
        }
        ServerMsg::Patched { book, seq, time, user, origin, patch, conflicts } => {
            let cseq = proto::own_cseq(origin.as_deref(), &instance);
            if let Some(note) = conflict_note(app, &user, cseq.is_some(), &conflicts) {
                app.toast = Some((note, crate::now_ms()));
            }
            let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) else { return };
            let Some(doc) = app.session.document_mut(sd.doc_uid) else { return };
            let mut outgoing = None;
            match sd.ordered(doc, seq, &user, time, cseq, &patch) {
                Ok(fx) => outgoing = fx.outgoing,
                Err(e) => sd.rejected(None, &e.to_string()),
            }
            if let Some((cseq, patch)) = outgoing {
                let base = app.collab.docs.iter().find(|d| d.book.id == book).and_then(|d| d.base_of(cseq));
                app.collab.send(ClientMsg::Patch { book: book.clone(), cseq, patch, base });
            }
            if cseq.is_none() && app.collab.history.asked.as_ref().is_some_and(|a| a.0 == book) {
                // The pane refreshes with the new edit.
                app.collab.history.asked = None;
            }
        }
        ServerMsg::Rejected { book, cseq, reason } => {
            // The refused edit is dropped for good: sending it again after the reload would
            // only be refused again, for ever.
            if let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) {
                sd.rejected(Some(cseq), &reason);
            }
            app.toast = Some((format!("The server refused an edit ({reason}); it was taken back and the workbook reloaded."), crate::now_ms()));
        }
        ServerMsg::Refused { book, cseq, dropped, refused, adjusted: _ } => {
            crate::dex_ui::tracker::on_refused(app, &book, cseq, dropped, &refused);
        }
        ServerMsg::PeerMoved { book, peer } => {
            if let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) {
                sd.peers.retain(|p| p.conn != peer.conn);
                sd.peers.push(peer);
            }
        }
        ServerMsg::PeerLeft { book, conn } => {
            if let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) {
                sd.peers.retain(|p| p.conn != conn);
            }
        }
        ServerMsg::History { changes, .. } => app.collab.history.changes = changes,
        ServerMsg::WhatMoved { book, moved } => crate::dex_ui::moved::on_moved(app, book, moved),
        ServerMsg::Versions { versions, .. } => app.collab.versions = versions,
        ServerMsg::Version { version, xlsx, .. } => {
            // An issued version fetched for Changes Since Issue is compared, not opened.
            if crate::dex_ui::issued::on_version(app, &version, &xlsx) {
                return;
            }
            let title = app.collab.want_copy.take().unwrap_or_else(|| "Earlier version".into());
            match proto::unb64(&xlsx)
                .map_err(|e| e.to_string())
                .and_then(|b| gridcraft_engine::io::open_bytes("version.xlsx", &b).map_err(|e| e.to_string()))
            {
                Ok((wb, _)) => {
                    let doc = gridcraft_engine::DocState::new(wb, None, title, gridcraft_engine::Trust::FromFile);
                    app.session.add_document(doc);
                }
                Err(e) => app.message = Some(("Dexterity Sheets".into(), format!("Could not open that version: {e}"))),
            }
        }
        ServerMsg::Reload { book, reason } => {
            app.toast = Some((reason, crate::now_ms()));
            if let Some(sd) = app.collab.docs.iter_mut().find(|d| d.book.id == book) {
                sd.needs_reload = Some("reload".into());
            }
        }
        ServerMsg::BookGone { book, by, stopped } => {
            let file = unlink(app, &book);
            if let Some(i) = app.collab.docs.iter().position(|d| d.book.id == book) {
                let sd = app.collab.docs.remove(i);
                let by = by.unwrap_or_else(|| "Someone".into());
                if let Some((path, None)) = &file {
                    // This PC's file has every edit: the window is that file again.
                    back_to_file(app, sd.doc_uid, path);
                    app.message = Some((
                        "Dexterity Sheets".into(),
                        format!("{by} stopped sharing \"{}\". {} has everyone's edits up to now.", sd.book.name, file_name(path)),
                    ));
                } else {
                    if let Some(doc) = app.session.document_mut(sd.doc_uid) {
                        doc.title = format!("{} ({})", sd.book.name, if stopped { "no longer shared" } else { "deleted on server" });
                        doc.saved = Arc::new(gridcraft_engine::model::Workbook::new());
                    }
                    app.message = Some((
                        "Dexterity Sheets".into(),
                        if stopped {
                            format!(
                                "{by} stopped sharing \"{}\"; their file has everyone's edits. Your window keeps a copy: save it with Save As if you need it.",
                                sd.book.name
                            )
                        } else {
                            format!("{by} deleted \"{}\" on the server. Your window keeps a copy: save it with Save As if you need it.", sd.book.name)
                        },
                    ));
                }
            }
            save_record(&book, None);
        }
        ServerMsg::Update { update, current, older, policy } => {
            let update = update.filter(|u| proto::version_newer(&u.version, gridcraft_collab::APP_VERSION.trim()));
            // Policy "manual": the administrator wants no prompting; a newer version is shown
            // only when the person asked (Check for Updates).
            let asked = std::mem::take(&mut app.collab.releases.asked);
            let update = if policy == "manual" && !asked { None } else { update };
            crate::dex_ui::releases::on_update(app, update.as_ref(), current, older, policy);
            match update {
                // The server's installer wins over a GitHub release of the same version.
                Some(u) => offer_update(app, u),
                // Nothing newer on the server; an offer from GitHub stands.
                None => {
                    if app.collab.update.as_ref().is_some_and(|o| o.url.is_empty()) {
                        app.collab.update = None;
                    }
                }
            }
        }
        ServerMsg::UpdateFile { info, data } => match proto::unb64(&data) {
            Ok(bytes) => install_update(app, &info, bytes),
            Err(e) => {
                app.collab.update_state = None;
                app.message = Some(("Dexterity Sheets".into(), format!("The update could not be installed: {e}")));
            }
        },
        ServerMsg::Notice { notice } => crate::dex_ui::share::notice(app, notice),
        ServerMsg::Templates { templates } => crate::dex_ui::templates::on_list(app, templates),
        ServerMsg::QcProfiles { profiles } => crate::dex_ui::qc::on_profiles(app, profiles),
        ServerMsg::ProjectBooks { project, books } => crate::dex_ui::project::on_project_books(app, project, books),
        ServerMsg::People { people } => crate::dex_ui::people::on_people(app, people),
        ServerMsg::Assigned { items } => crate::dex_ui::people::on_assigned(app, items),
        ServerMsg::Digest { enabled, time } => {
            app.collab.share.digest_time = time.clone();
            app.collab.share.digest = Some(proto::DigestSettings { enabled, time });
        }
        ServerMsg::Watches { items } => crate::dex_ui::watch::on_watches(app, items),
        ServerMsg::MyTrackers { summary } => crate::dex_ui::mytrackers::on_summary(app, summary),
        ServerMsg::Rules { book, rules } => crate::dex_ui::automation::on_rules(app, book, rules),
        ServerMsg::Template { info, xlsx, sha256 } => crate::dex_ui::templates::on_template(app, info, &xlsx, &sha256),
        ServerMsg::Ok { what } => {
            app.toast = Some((what, crate::now_ms()));
        }
        ServerMsg::Error { message, book } => {
            // A refused open or share: the window stops waiting ("Opening…", "Sharing ·
            // uploading…") for a workbook that is not coming.
            if let Some(b) = &book {
                app.collab.opening.retain(|id| id != b);
                app.collab.joining.retain(|j| j.name != *b);
            }
            app.message = Some(("Dexterity Sheets".into(), message));
        }
        // Administrators manage people and devices in the Server Manager.
        ServerMsg::Challenge { .. } | ServerMsg::Welcome { .. } | ServerMsg::Pending { .. } | ServerMsg::Profiles { .. } | ServerMsg::Pong => {}
    }
}

impl SheetApp {
    fn presence_reset(&mut self) {
        self.collab.presence = None;
    }
}

/// Commands the window handles for sharing. `None` = not a sharing command.
pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    if let Some(r) = crate::dex_ui::share::run_command(app, id, p) {
        return Some(r);
    }
    if let Some(r) = crate::dex_ui::people::run_command(app, id, p) {
        return Some(r);
    }
    if let Some(r) = crate::dex_ui::mytrackers::run_command(app, id, p) {
        return Some(r);
    }
    if let Some(r) = crate::dex_ui::watch::run_command(app, id, p) {
        return Some(r);
    }
    let r = match id {
        "collab.shared" => {
            app.open_backstage(crate::backstage::Page::Shared);
            Ok(Json::Null)
        }
        // {cell?: true} shows the active cell's history, otherwise the whole workbook's. Excel's
        // Review › Show Changes is the same list.
        "collab.history" | "review.showChanges" => {
            if let Some(c) = p.get("cell").and_then(Json::as_bool) {
                app.collab.history.this_cell = c;
            }
            app.grid.pane = Some("history".into());
            app.collab.history.asked = None;
            // Excel's name is an engine command too, so it is journaled and recorded.
            if id == "review.showChanges" { app.session.run(id, json!({})) } else { Ok(Json::Null) }
        }
        "collab.versions" => {
            app.grid.pane = Some("versions".into());
            if let Some(sd) = active_shared(app) {
                let book = sd.book.id.clone();
                app.collab.send(ClientMsg::Versions { book });
            }
            Ok(Json::Null)
        }
        "collab.share" => share_active(app, p.get("name").and_then(Json::as_str)),
        "collab.stopSharing" => stop_sharing(app),
        // Check for Updates asks the office server (when signed in) and the GitHub releases page
        // (unless turned off); the dialog shows what each said.
        "collab.checkUpdate" | "app.checkForUpdates" | "help.checkForUpdates" => {
            if app.collab.signed_in() {
                app.collab.releases.asked = true;
                app.collab.send(crate::dex_ui::releases::check_msg(app));
                app.collab.last_update_check = crate::now_ms();
            }
            crate::updates_ui::start(app, true);
            app.collab.update_dialog = true;
            Ok(json!({
                "current": gridcraft_collab::APP_VERSION.trim(),
                "available": app.collab.update.as_ref().map(|u| u.version.clone()),
                "sources": {"server": app.collab.signed_in(), "github": app.collab.releases.prefs.github_updates},
            }))
        }
        "collab.installUpdate" => match app.collab.update.clone() {
            Some(u) => crate::dex_ui::releases::request_install(app, &u.version).map(|()| Json::Null),
            None => Err("No update is available.".into()),
        },
        // Connects to the office server as this PC's Windows account: {server?} (otherwise the
        // remembered one, or the only one on the network). For the control channel and tests.
        "collab.connect" => {
            let server = p.get("server").and_then(Json::as_str).map(str::to_string).unwrap_or_else(|| load_remembered().server);
            let ctx = app.collab_ctx.clone();
            match ctx {
                Some(ctx) => {
                    if server.trim().is_empty() {
                        app.collab.auto_pick = true;
                        load_identity(&mut app.collab);
                        start_finding(&mut app.collab);
                        Ok(json!({"status": "looking"}))
                    } else {
                        app.collab.client = None;
                        connect(&mut app.collab, &ctx, &server);
                        match app.collab.error.clone() {
                            Some(e) => Err(e),
                            None => Ok(json!({"status": if app.collab.identity.is_some() { "connecting" } else { "preparing" }})),
                        }
                    }
                }
                None => Err("the window is not ready yet".into()),
            }
        }
        // The name others see: {display}.
        "collab.setDisplay" => {
            let shown = p.get("display").and_then(Json::as_str).unwrap_or("").trim().to_string();
            set_display(app, &shown).map(|()| json!({"display": shown}))
        }
        "collab.signOut" => {
            sign_out(app);
            Ok(Json::Null)
        }
        // Opens a shared workbook by name or id.
        "collab.open" => {
            let want = p.get("book").and_then(Json::as_str).unwrap_or("").to_string();
            match app.collab.books.iter().find(|b| b.id == want || b.name.eq_ignore_ascii_case(&want)).map(|b| b.id.clone()) {
                Some(id) => {
                    if !app.collab.opening.contains(&id) {
                        app.collab.opening.push(id.clone());
                        app.collab.send(ClientMsg::OpenBook { book: id.clone() });
                    }
                    Ok(json!({"book": id}))
                }
                None => Err(format!("no shared workbook \"{want}\" (the list has {})", app.collab.books.len())),
            }
        }
        "collab.create" => {
            let name = p.get("name").and_then(Json::as_str).unwrap_or("").to_string();
            app.collab.send(ClientMsg::CreateBook { name, xlsx: None, source: None, sha256: None, access: None });
            Ok(Json::Null)
        }
        "collab.status" => {
            let c = &app.collab;
            let docs: Vec<Json> = c
                .docs
                .iter()
                .map(|d| {
                    json!({
                        "book": d.book.name, "id": d.book.id, "seq": d.seq, "pending": d.pending_len(), "state": sync_state(c, d).key(),
                        "peers": d.peers.iter().map(|p| json!({"user": p.user, "sheet": p.sheet, "range": p.range, "editing": p.editing, "draftCell": p.draft_cell, "draft": p.draft})).collect::<Vec<_>>(),
                        "active": app.session.active().is_some_and(|a| a.uid == d.doc_uid),
                        // Where that window is: the active sheet and cell.
                        "at": app.session.documents().iter().find(|x| x.uid == d.doc_uid).and_then(|x| x.wb.active().map(|s| format!("{}!{}", s.name, x.selection.active.a1()))),
                        "source": d.book.source.as_ref().map(|s| json!({"path": s.path, "user": s.user, "machine": s.machine})),
                        "file": c.links.iter().find(|l| l.book == d.book.id).map(|l| json!({
                            "path": l.path, "saved": l.up_to_date() && l.error.is_none(), "error": l.error,
                        })),
                    })
                })
                .collect();
            Ok(json!({
                "status": format!("{:?}", c.status),
                "me": c.me.as_ref().map(|m| m.user.clone()),
                "account": c.identity.as_ref().map(|i| i.account.clone()),
                "device": c.identity.as_ref().map(|i| i.code.clone()),
                "books": c.books.iter().map(|b| json!({"name": b.name, "id": b.id, "openBy": b.open_by, "file": b.source.as_ref().map(|s| s.path.clone())})).collect::<Vec<_>>(),
                "docs": docs,
                "sharing": c.joining.iter().map(|j| j.name.clone()).collect::<Vec<_>>(),
                "commentsPane": app.session.comments_pane || app.grid.pane.as_deref() == Some("comments"),
                "error": c.error,
            }))
        }
        // Who last changed a cell of the active shared workbook: {cell?: "A1", sheet?}.
        "collab.lastEdit" => {
            let Some(d) = app.session.active() else { return Some(Err("no workbook".into())) };
            let Some(sd) = app.collab.shared(d.uid) else { return Some(Err("not a shared workbook".into())) };
            let sheet =
                p.get("sheet").and_then(Json::as_str).map(str::to_string).or_else(|| d.wb.active().map(|s| s.name.clone())).unwrap_or_default();
            let at = p.get("cell").and_then(Json::as_str).and_then(CellRef::parse).unwrap_or(d.selection.active);
            Ok(match sd.last_edit(&sheet, at) {
                Some((u, t)) => json!({"user": u, "time": t}),
                None => Json::Null,
            })
        }
        // Save on a shared workbook keeps a version on the server: every edit is already saved.
        // A shared file is also written to its file now.
        "file.save" if active_shared(app).is_some() && p.get("path").is_none() => {
            let book = active_shared(app).map(|s| s.book.id.clone()).unwrap_or_default();
            let who = app.collab.me.as_ref().map(|m| m.display.clone()).unwrap_or_default();
            let kept = app.collab.try_send(ClientMsg::SaveVersion { book: book.clone(), label: format!("Saved by {who}") });
            app.collab.dropped = None;
            let wb = app.session.active().map(|d| d.wb.clone());
            let pending = active_shared(app).map_or(0, SharedDoc::pending_len);
            // The truth about where the edits are: while offline nothing reached the server, and
            // no version was kept.
            let mut note = if kept {
                "Every change is saved on the server as you work. A version was kept as well.".to_string()
            } else {
                format!(
                    "Not connected to the office server: {pending} edit(s) are not on the server yet and no version was kept. They are sent when the connection is back."
                )
            };
            if let Some(l) = app.collab.links.iter_mut().find(|l| l.book == book)
                && let Some(wb) = wb
            {
                l.step(&wb);
                l.flush();
                note = match &l.error {
                    Some(e) => e.clone(),
                    None if kept => format!("Saved to {} and kept a version on the server.", l.path),
                    None => format!(
                        "Saved to {}. Not connected to the office server: {pending} edit(s) are not there yet, and no version was kept.",
                        l.path
                    ),
                };
            }
            app.toast = Some((note, crate::now_ms()));
            Ok(Json::Null)
        }
        _ => return None,
    };
    Some(r)
}

fn share_active(app: &mut SheetApp, name: Option<&str>) -> Result<Json, String> {
    // What is being typed in a cell is part of the workbook being shared, as Enter would make
    // it: without this the upload would miss it and the window holding it would close.
    app.settle_drafts()?;
    let uid = app.session.active().ok_or("no workbook open")?.uid;
    if !app.collab.signed_in() {
        // Connect first; the workbook is shared right after.
        app.collab.share_after_sign_in = Some(uid);
        app.open_backstage(crate::backstage::Page::Shared);
        app.toast = Some(("Connecting to the office server: the workbook is shared as soon as you are in.".into(), crate::now_ms()));
        return Ok(json!({"after": "connect"}));
    }
    share_doc(app, uid, name)
}

/// Shares the workbook in window `uid`. A saved file stays linked: this app keeps writing
/// everyone's edits to it, wherever it is (a project folder, a network drive).
fn share_doc(app: &mut SheetApp, uid: u64, name: Option<&str>) -> Result<Json, String> {
    let d = app.session.documents().iter().find(|d| d.uid == uid).ok_or("that workbook is no longer open")?;
    if app.collab.shared(uid).is_some() {
        return Err("This workbook is already shared.".into());
    }
    if app.collab.me.as_ref().is_some_and(|m| !m.role.can_edit()) {
        return Err("Your account is view-only: ask your administrator to share it, or for edit access.".into());
    }
    let path = d.path.clone().filter(|p| std::path::Path::new(p).is_file());
    let key = path.as_deref().and_then(key_of);
    // The file is already shared (by someone else, or before): join it.
    if let Some(k) = &key
        && let Some(book) = app.collab.books.iter().find(|b| b.source.as_ref().is_some_and(|s| &s.key == k)).cloned()
    {
        join_file(app, uid, &book, true);
        return Ok(json!({"joined": book.name}));
    }
    let title = d.title.clone();
    let stem = path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| title.trim_end_matches(".xlsx").to_string());
    let name = name.map(str::to_string).filter(|n| !n.trim().is_empty()).unwrap_or(stem);
    let bytes = gridcraft_engine::io::save_bytes(&d.wb, "share.xlsx").map_err(|e| e.to_string())?;
    let wb = d.wb.clone();
    let me = app.collab.me.as_ref().map(|m| m.user.clone()).unwrap_or_default();
    let (source, link, note) = match (&path, &key) {
        (Some(p), Some(k)) if can_write_back(p) => (
            Some(proto::FileSource { path: p.clone(), key: k.clone(), user: me, machine: machine() }),
            Some((p.clone(), stamp_of(p))),
            format!("Sharing {}… your file keeps everyone's edits.", file_name(p)),
        ),
        (Some(p), Some(k)) => (
            // A format this app can't write (.xls, .ods): shared, and the file is left alone.
            Some(proto::FileSource { path: p.clone(), key: k.clone(), user: me, machine: machine() }),
            None,
            format!("Sharing {}… it can't be written back in its format: use Save As .xlsx to keep the team's edits as a file.", file_name(p)),
        ),
        _ => (None, None, "Sharing… tip: save the workbook in a folder first, and that file keeps everyone's edits.".to_string()),
    };
    app.collab.joining.push(Joining { key: source.as_ref().map(|s| s.key.clone()), name: name.clone(), doc_uid: uid, wb, link, uploaded: true });
    let sha256 = Some(proto::sha256_hex(&bytes));
    // Who it is for (the Share dialog) goes with it, so each of them is told once.
    let access = crate::dex_ui::share::take_pending_access(app);
    app.collab.send(ClientMsg::CreateBook { name, xlsx: Some(proto::b64(&bytes)), source, sha256, access });
    app.toast = Some((note, crate::now_ms()));
    Ok(Json::Null)
}

// ---------------------------------------------------------------------------------------------
// Files: a workbook shared from a folder stays that file
//
// Sharing a saved workbook links the shared workbook to its file: the app of the person who
// shared it keeps the file saved with everyone's edits, so the file in their folder (or on the
// network drive) is always the team's latest. Opening a file that is being shared joins it
// instead of starting a second copy. Stop sharing hands the file back with every edit in it.

/// The file as it was last written here: (size, modified in ms since 1970).
type Stamp = (u64, i64);

/// A shared workbook that is a file this app keeps saved.
pub struct LinkedFile {
    pub book: String,
    pub path: String,
    /// The workbook as last written to the file.
    written: Arc<Workbook>,
    /// The newest content, and when it last changed.
    latest: Arc<Workbook>,
    changed_at: f64,
    /// What the file looked like after our last write: a different file means another program
    /// changed it, and it is then never overwritten.
    stamp: Option<Stamp>,
    writing: Option<PendingWrite>,
    retry_at: f64,
    /// The file was changed outside: writes stopped.
    blocked: bool,
    pub saved_at: Option<i64>,
    pub error: Option<String>,
}

/// A workbook on its way to being shared or joined; when it arrives it takes this window's place.
struct Joining {
    /// The file's key, or for a workbook that is no file, its name.
    key: Option<String>,
    name: String,
    doc_uid: u64,
    /// The window's content when asked: if the person typed in it meanwhile, it is kept.
    wb: Arc<Workbook>,
    /// This app keeps the file saved: (path, the file's stamp now).
    link: Option<(String, Option<Stamp>)>,
    /// `wb` was uploaded as the new shared workbook (not a join): what arrives must hold it.
    uploaded: bool,
}

/// Files this PC wrote for shared workbooks (book id → key and stamp), kept across restarts so
/// that reopening a file can tell whether something else changed it meanwhile.
#[derive(Default, Serialize, Deserialize)]
struct LinkRecords {
    books: std::collections::BTreeMap<String, LinkRecord>,
}

#[derive(Clone, Serialize, Deserialize)]
struct LinkRecord {
    key: String,
    path: String,
    size: u64,
    modified: i64,
}

fn records_path() -> Option<std::path::PathBuf> {
    remembered_path().map(|p| p.with_file_name("linked-files.json"))
}

fn load_records() -> LinkRecords {
    records_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_record(book: &str, rec: Option<LinkRecord>) {
    let Some(p) = records_path() else { return };
    let mut all = load_records();
    match rec {
        Some(r) => all.books.insert(book.to_string(), r),
        None => all.books.remove(book),
    };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(b) = serde_json::to_vec_pretty(&all) {
        let _ = gridcraft_engine::io::write_file(&p.display().to_string(), &b);
    }
}

fn machine() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// The key that identifies the file at `path` on every PC, if it exists.
fn key_of(path: &str) -> Option<String> {
    let canonical = std::fs::canonicalize(path).ok()?;
    Some(proto::file_key(&machine(), &canonical.display().to_string()))
}

fn stamp_of(path: &str) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    let modified = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some((m.len(), i64::try_from(modified).unwrap_or(i64::MAX)))
}

/// Formats this app can write back to the file a workbook was shared from.
fn can_write_back(path: &str) -> bool {
    use gridcraft_engine::io::FileKind;
    matches!(FileKind::from_path(path), Some(FileKind::Xlsx | FileKind::Csv | FileKind::Tsv))
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// Writes the workbook to its file (temporary file, then rename) and returns the new stamp.
fn write_workbook(wb: &Workbook, path: &str) -> Result<Stamp, String> {
    let bytes = gridcraft_engine::io::save_file_bytes(wb, path).map_err(|e| e.to_string())?;
    gridcraft_engine::io::write_file(path, &bytes).map_err(|e| e.to_string())?;
    stamp_of(path).ok_or_else(|| format!("{path}: written, but it can't be read back"))
}

impl LinkedFile {
    fn new(book: &str, path: &str, wb: &Arc<Workbook>, stamp: Option<Stamp>) -> LinkedFile {
        LinkedFile {
            book: book.to_string(),
            path: path.to_string(),
            // Nothing written yet: the file is brought up to date at once.
            written: Arc::new(Workbook::new()),
            latest: wb.clone(),
            changed_at: 0.0,
            stamp,
            writing: None,
            retry_at: 0.0,
            blocked: false,
            saved_at: None,
            error: None,
        }
    }

    pub fn up_to_date(&self) -> bool {
        Arc::ptr_eq(&self.written, &self.latest) && self.writing.is_none()
    }

    /// The file is still what this app last wrote (or is gone, which a write recreates).
    fn unchanged_outside(&mut self) -> bool {
        if self.blocked {
            return false;
        }
        let now = stamp_of(&self.path);
        if self.stamp.is_some() && now.is_some() && now != self.stamp {
            self.blocked = true;
            self.error = Some(format!(
                "{} was changed by another program, so it is no longer overwritten. Everyone's edits are safe in the shared workbook: use Save As to keep them as a file.",
                file_name(&self.path)
            ));
            return false;
        }
        true
    }

    fn wrote(&mut self, wb: Arc<Workbook>, r: Result<Stamp, String>) {
        match r {
            Ok(stamp) => {
                self.written = wb;
                self.stamp = Some(stamp);
                self.saved_at = Some(crate::now_ms() as i64);
                self.error = None;
                if let Some(key) = key_of(&self.path) {
                    save_record(&self.book, Some(LinkRecord { key, path: self.path.clone(), size: stamp.0, modified: stamp.1 }));
                }
            }
            Err(e) => {
                // Locked (open in another program), the drive offline: try again shortly.
                self.error = Some(format!("{} could not be saved: {e}. Trying again…", file_name(&self.path)));
                self.retry_at = crate::now_ms() + 10_000.0;
            }
        }
    }

    /// Writes now, waiting for it: for a window that closes and for the app quitting.
    fn flush(&mut self) {
        if let Some((wb, rx)) = self.writing.take()
            && let Ok(r) = rx.recv()
        {
            self.wrote(wb, r);
        }
        if Arc::ptr_eq(&self.written, &self.latest) || !self.unchanged_outside() {
            return;
        }
        let wb = self.latest.clone();
        let r = write_workbook(&wb, &self.path);
        self.wrote(wb, r);
    }

    /// Each frame: notices new content and writes it a moment after the last change, in the
    /// background so a large workbook never stalls typing.
    fn step(&mut self, wb: &Arc<Workbook>) {
        let now = crate::now_ms();
        if !Arc::ptr_eq(wb, &self.latest) {
            self.latest = wb.clone();
            self.changed_at = now;
        }
        if let Some((_, rx)) = &self.writing
            && let Ok(r) = rx.try_recv()
            && let Some((done, _)) = self.writing.take()
        {
            self.wrote(done, r);
        }
        if self.writing.is_some() || Arc::ptr_eq(&self.written, &self.latest) || now < self.retry_at || now - self.changed_at < 1000.0 {
            return;
        }
        if !self.unchanged_outside() {
            return;
        }
        let wb = self.latest.clone();
        let path = self.path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let job = wb.clone();
        match std::thread::Builder::new().name("dexsheets-save-file".into()).spawn(move || {
            let _ = tx.send(write_workbook(&job, &path));
        }) {
            Ok(_) => self.writing = Some((wb, rx)),
            Err(_) => {
                let r = write_workbook(&wb, &self.path);
                self.wrote(wb, r);
            }
        }
    }
}

impl Drop for Collab {
    /// Quitting: every shared file gets its last edits.
    fn drop(&mut self) {
        for l in &mut self.links {
            l.flush();
        }
    }
}

/// Keeps every linked file saved, and joins open files that are being shared.
fn keep_files(app: &mut SheetApp) {
    let mut told = None;
    for l in app.collab.links.iter_mut() {
        let Some(sd) = app.collab.docs.iter().find(|d| d.book.id == l.book) else { continue };
        let Some(doc) = app.session.documents().iter().find(|d| d.uid == sd.doc_uid) else { continue };
        let was_blocked = l.blocked;
        l.step(&doc.wb);
        if l.blocked && !was_blocked {
            told = l.error.clone();
        }
    }
    if let Some(m) = told {
        app.message = Some(("Dexterity Sheets".into(), m));
    }
    if matches!(app.collab.status, Status::Online) && app.collab.me.is_some() {
        join_open_files(app);
    }
}

/// An open file that is also a shared workbook joins it, so nobody edits a copy of their own.
fn join_open_files(app: &mut SheetApp) {
    let mut found = Vec::new();
    for d in app.session.documents() {
        if app.collab.shared(d.uid).is_some() || app.collab.told.contains(&d.uid) || app.collab.joining.iter().any(|j| j.doc_uid == d.uid) {
            continue;
        }
        let Some(path) = d.path.clone() else { continue };
        let key = app.collab.keys.entry(d.uid).or_insert_with(|| key_of(&path)).clone();
        let Some(key) = key else { continue };
        if let Some(b) = app.collab.books.iter().find(|b| b.source.as_ref().is_some_and(|s| s.key == key)) {
            found.push((d.uid, b.clone()));
        }
    }
    for (uid, book) in found {
        app.collab.told.insert(uid);
        join_file(app, uid, &book, false);
    }
}

/// Joins `book`, the shared workbook of the file open in window `uid`.
fn join_file(app: &mut SheetApp, uid: u64, book: &BookInfo, asked: bool) {
    let Some(d) = app.session.documents().iter().find(|d| d.uid == uid) else { return };
    let Some(src) = book.source.clone() else { return };
    let path = d.path.clone().unwrap_or_default();
    let by = app.collab.display_of(&src.user);
    let me = app.collab.me.as_ref().map(|m| m.user.clone()).unwrap_or_default();
    let mine = src.user == me && src.machine.eq_ignore_ascii_case(&machine());
    if d.is_dirty() {
        app.message = Some((
            "Dexterity Sheets".into(),
            format!(
                "{} is shared with the team as \"{}\" (shared by {by}). This window has changes that are not in it, so it was left as it is.\n\nSave your changes under another name (Save As), then open the file again to work with the team.",
                file_name(&path),
                book.name
            ),
        ));
        return;
    }
    // Only the person who shared the file saves it, and only if nothing else changed it since.
    let link = if mine {
        let rec = load_records().books.get(&book.id).cloned();
        let now = stamp_of(&path);
        match rec {
            Some(r) if now == Some((r.size, r.modified)) => Some((path.clone(), now)),
            _ => {
                app.message = Some((
                    "Dexterity Sheets".into(),
                    format!(
                        "{} changed since it was last saved from the shared workbook \"{}\", so it was not replaced.\n\nBoth are open: your file in this window, the team's shared workbook in another. Copy what you need into the shared one; then Share › Stop sharing writes it to your file.",
                        file_name(&path),
                        book.name
                    ),
                ));
                app.collab.opening.push(book.id.clone());
                app.collab.send(ClientMsg::OpenBook { book: book.id.clone() });
                return;
            }
        }
    } else {
        None
    };
    app.collab.joining.push(Joining { key: Some(src.key.clone()), name: book.name.clone(), doc_uid: uid, wb: d.wb.clone(), link, uploaded: false });
    app.collab.opening.push(book.id.clone());
    app.collab.send(ClientMsg::OpenBook { book: book.id.clone() });
    if !asked {
        app.toast = Some((
            if mine {
                format!("{} is shared with your team: you are back in it, with everyone's edits.", file_name(&path))
            } else {
                format!("{} is being edited live by the team (shared by {by}): you joined them.", file_name(&path))
            },
            crate::now_ms(),
        ));
    }
}

/// A shared workbook arrived: if it is one this app asked to share or join from a window, it
/// takes that window's place (and its file stays linked).
///
/// A workbook this app uploaded is checked first: the copy the server sent back must hold every
/// sheet, constant and formula that was uploaded, or the window it came from stays open with
/// its content and the person is told. Whatever was typed in that window while the workbook was
/// on its way is carried into the shared workbook (and sent as an edit), never left behind in a
/// window that is no longer shared.
fn arrived(app: &mut SheetApp, book: &BookInfo, doc: &mut gridcraft_engine::DocState) {
    let me = app.collab.me.as_ref().map(|m| m.user.clone()).unwrap_or_default();
    let Some(i) = app.collab.joining.iter().position(|j| match &j.key {
        Some(k) => book.source.as_ref().is_some_and(|s| &s.key == k),
        None => book.source.is_none() && book.created_by == me && book.name == j.name,
    }) else {
        return;
    };
    let j = app.collab.joining.remove(i);
    if j.uploaded {
        let missing = gridcraft_collab::sync::content_differences(&j.wb, &doc.wb, 5);
        if !missing.is_empty() {
            log::error!("\"{}\": the server's copy differs from the upload ({})", book.name, missing.join("; "));
            app.message = Some((
                "Dexterity Sheets".into(),
                format!(
                    "The server's copy of \"{}\" does not hold everything that was shared ({}).\n\nYour window was left as it is, with all its content; the server's copy opened beside it. Copy what is missing into the shared workbook, or stop sharing it and share it again.",
                    book.name,
                    missing.join("; ")
                ),
            ));
            return;
        }
    }
    let at = app.session.document_index(j.doc_uid);
    let now = at.and_then(|at| app.session.documents().get(at)).map(|d| d.wb.clone());
    if let Some(now) = &now
        && !Arc::ptr_eq(now, &j.wb)
    {
        // Typed while the workbook was on its way: those edits go into the shared one.
        let carried = gridcraft_collab::patch::diff(&j.wb, now, &mut gridcraft_collab::patch::DiffCache::default()).and_then(|p| {
            let mut w = (*doc.wb).clone();
            gridcraft_collab::patch::apply(&mut w, &p)?;
            Ok(w)
        });
        match carried {
            Ok(mut w) => {
                doc.calc.rebuild(&w);
                doc.calc.recalc_all(&mut w);
                doc.wb = Arc::new(w);
                doc.revision += 1;
            }
            Err(e) => {
                app.message = Some((
                    "Dexterity Sheets".into(),
                    format!(
                        "\"{}\" is shared, but what you typed while it was being shared could not be added to it ({e}). Your window was left open with it.",
                        book.name
                    ),
                ));
                return;
            }
        }
    }
    if let Some((path, stamp)) = &j.link {
        app.collab.links.retain(|l| l.book != book.id);
        app.collab.links.push(LinkedFile::new(&book.id, path, &doc.wb, *stamp));
    }
    // The window it came from closes: everything in it is in the shared workbook now.
    if let Some(at) = at {
        app.session.close_document(at);
    }
}

/// What to tell the person about same-cell conflicts in an edit by `user` (`mine`: their own).
fn conflict_note(app: &SheetApp, user: &str, mine: bool, conflicts: &[proto::Conflict]) -> Option<String> {
    let me = app.collab.me.as_ref().map(|m| m.user.as_str()).unwrap_or_default();
    let first = conflicts.first()?;
    if mine {
        let more = if conflicts.len() > 1 { format!(" and {} other cell(s)", conflicts.len() - 1) } else { String::new() };
        return Some(format!(
            "{} changed {}!{}{more} at the same time (to {:?}); your edit replaced it. Their value is in Review › Edit History.",
            first.display, first.sheet, first.cell, first.theirs
        ));
    }
    let c = conflicts.iter().find(|c| c.user == me)?;
    Some(format!(
        "{} changed {}!{} at the same time as you, and their edit ({:?}) replaced yours. Yours is in Review › Edit History.",
        app.collab.display_of(user),
        c.sheet,
        c.cell,
        c.yours
    ))
}

/// The window's linked file (path), when this app keeps it saved.
pub fn linked_file(app: &SheetApp, uid: u64) -> Option<&LinkedFile> {
    let sd = app.collab.shared(uid)?;
    app.collab.links.iter().find(|l| l.book == sd.book.id)
}

/// A shared workbook stops being shared here (closed, signed out, stopped, deleted): its file
/// gets the last edits. Returns the file's path.
fn unlink(app: &mut SheetApp, book: &str) -> Option<(String, Option<String>)> {
    let i = app.collab.links.iter().position(|l| l.book == book)?;
    let mut l = app.collab.links.remove(i);
    if let Some(sd) = app.collab.docs.iter().find(|d| d.book.id == book)
        && let Some(doc) = app.session.documents().iter().find(|d| d.uid == sd.doc_uid)
    {
        l.step(&doc.wb);
    }
    l.flush();
    let ok = l.up_to_date() && !l.blocked;
    Some((l.path.clone(), (!ok).then(|| l.error.clone().unwrap_or_else(|| "the file could not be saved".into()))))
}

/// Turns a shared window back into its file, after [`unlink`].
fn back_to_file(app: &mut SheetApp, uid: u64, path: &str) {
    if let Some(doc) = app.session.document_mut(uid) {
        doc.path = Some(path.to_string());
        doc.title = file_name(path);
        doc.saved = doc.wb.clone();
    }
    app.collab.told.insert(uid);
}

/// The Share menu's sharing entries (title bar).
pub fn share_menu(app: &mut SheetApp, ui: &mut Ui) {
    let uid = app.session.active().map(|d| d.uid);
    let shared = active_shared(app).is_some();
    let linked = uid.and_then(|u| linked_file(app, u)).is_some();
    if ui
        .button(if shared { "Who has access…" } else { "Share…" })
        .on_hover_text("Everyone at the office or specific people, as editors or viewers; a saved file keeps everyone's edits")
        .clicked()
    {
        app.run_or_alert("collab.shareDialog", json!({}));
    }
    if shared && ui.button("Copy link").on_hover_text("A link that opens this spreadsheet in Dexterity Sheets").clicked() {
        match app.run("collab.copyLink", json!({})) {
            Ok(_) => app.toast = Some(("Link copied: paste it in a chat or e-mail.".into(), crate::now_ms())),
            Err(e) => app.message = Some(("Dexterity Sheets".into(), e)),
        }
    }
    if shared
        && ui
            .button("Share to Dexterity Connect")
            .on_hover_text("Opens Dexterity Connect, the office messenger, with a link to this spreadsheet: choose who it is for and send")
            .clicked()
    {
        match app.run("collab.shareToConnect", json!({})) {
            Ok(_) => app.toast = Some(("Dexterity Connect is open: choose who to share it with.".into(), crate::now_ms())),
            Err(e) => app.message = Some(("Dexterity Sheets".into(), e)),
        }
    }
    if ui.button("Notifications…").clicked() {
        app.run_or_alert("collab.notifications", json!({}));
    }
    if shared
        && ui
            .button("Automation rules…")
            .on_hover_text("Scheduled checks and reports, and what happens when a status changes, run by the office server")
            .clicked()
    {
        app.run_or_alert("automate.rules", json!({"show": true}));
    }
    if linked && ui.button("Stop sharing (keep my file)").clicked() {
        app.run_or_alert("collab.stopSharing", json!({}));
    }
    if ui.button("Shared workbooks…").clicked() {
        app.run_or_alert("collab.shared", json!({}));
    }
    crate::dex_ui::suite::share_menu(app, ui);
}

/// Stops sharing the active workbook: its file gets every edit, the server's copy goes to its
/// trash folder, and everyone else keeps a copy in their window.
fn stop_sharing(app: &mut SheetApp) -> Result<Json, String> {
    let d = app.session.active().ok_or("no workbook open")?;
    let uid = d.uid;
    let sd = app.collab.shared(uid).ok_or("This workbook is not shared.")?;
    let book = sd.book.clone();
    if linked_file(app, uid).is_none() {
        return Err("Only the person who shared this file can stop sharing it, from the PC it was shared from.".into());
    }
    if let Some(l) = app.collab.links.iter().find(|l| l.book == book.id)
        && l.blocked
    {
        return Err(l.error.clone().unwrap_or_default());
    }
    let (path, err) = unlink(app, &book.id).ok_or("not linked")?;
    if let Some(e) = err {
        // Nothing is lost: the workbook stays shared until its file can be written.
        if let Some(sd) = app.collab.docs.iter().find(|d| d.book.id == book.id)
            && let Some(doc) = app.session.documents().iter().find(|d| d.uid == sd.doc_uid)
        {
            let stamp = stamp_of(&path);
            app.collab.links.push(LinkedFile::new(&book.id, &path, &doc.wb, stamp));
        }
        return Err(format!("Still shared: {e}"));
    }
    app.collab.send(ClientMsg::DeleteBook { book: book.id.clone(), stopped: true });
    app.collab.docs.retain(|d| d.book.id != book.id);
    save_record(&book.id, None);
    back_to_file(app, uid, &path);
    app.toast = Some((format!("Stopped sharing. {} has everyone's edits.", file_name(&path)), crate::now_ms()));
    Ok(json!({"file": path}))
}

// ---------------------------------------------------------------------------------------------
// File › Shared

pub fn shared_page(app: &mut SheetApp, ui: &mut Ui, close: &mut bool) {
    let t = Tokens::get(ui.ctx());
    if !app.collab.form_loaded {
        app.collab.form_server = load_remembered().server;
        app.collab.form_loaded = true;
        load_identity(&mut app.collab);
        if app.collab.client.is_none() && app.collab.finding.is_none() && app.collab.found.is_empty() {
            start_finding(&mut app.collab);
        }
    }
    if let Some(err) = app.collab.error.clone() {
        ui.label(RichText::new(err).color(t.danger));
        ui.add_space(8.0);
    }
    match (app.collab.status.clone(), app.collab.me.clone()) {
        (Status::SignedOut, _) => server_picker(app, ui, &t),
        (Status::Connecting, _) => {
            ui.horizontal(|ui| {
                ui.spinner();
                let who = app.collab.identity.as_ref().map(|i| format!(" as {} ({})", i.display, i.account)).unwrap_or_default();
                ui.label(format!("Connecting to {}{who}…", app.collab.client.as_ref().map(|c| c.config.server.clone()).unwrap_or_default()));
            });
            if ui.button("Cancel").clicked() {
                app.collab.client = None;
                app.collab.status = Status::SignedOut;
            }
        }
        (Status::Pending(code), _) => {
            ui.label(RichText::new(format!("Waiting for an administrator to approve this PC — device code {code}")).font(theme::ui_bold(15.0)));
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "You have used the office server from another PC before, so this one needs approval. Tell your administrator the device code above; they approve it in the Server Manager (People and devices). This window connects by itself once it is approved.",
                )
                .color(t.text_dim),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Asking again every few seconds…").color(t.text_dim).small());
            });
            ui.add_space(10.0);
            if ui.button("Change server").clicked() {
                change_server(app);
            }
            ui.add_space(14.0);
            account_section(app, ui, &t);
        }
        (_, Some(me)) => books_list(app, ui, &t, &me, close),
        (_, None) => {
            ui.spinner();
        }
    }
}

fn start_finding(c: &mut Collab) {
    let (tx, rx) = std::sync::mpsc::channel();
    c.finding = Some(rx);
    let _ = std::thread::Builder::new().name("dexsheets-discover".into()).spawn(move || {
        let _ = tx.send(discovery::find(std::time::Duration::from_millis(900)));
    });
}

/// Not connected: the servers on the network, one click each, or one typed in. No user name or
/// password: everyone connects as their Windows account.
fn server_picker(app: &mut SheetApp, ui: &mut Ui, t: &Tokens) {
    ui.label(RichText::new("Share any workbook with your team, wherever it is saved, and edit it together live. A file you share keeps everyone's edits; the office server also keeps every change with the name and time, so you can always see who changed what.").color(t.text_dim));
    ui.add_space(14.0);
    let ctx = ui.ctx().clone();
    let c = &mut app.collab;
    ui.label(RichText::new("Office servers on this network").font(theme::ui_bold(13.5)));
    ui.horizontal(|ui| {
        if c.finding.is_some() {
            ui.spinner();
            ui.label("Looking…");
        } else if c.found.is_empty() {
            ui.label(RichText::new("None answered. Type the server's computer name or IP address below.").color(t.text_dim));
        }
        if c.finding.is_none() && ui.small_button("Look again").clicked() {
            start_finding(c);
        }
    });
    let mut go: Option<String> = None;
    for f in c.found.clone() {
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("Connect").color(t.on_accent)).fill(t.accent)).clicked() {
                go = Some(f.address.clone());
            }
            ui.label(RichText::new(&f.name).strong());
            ui.label(RichText::new(&f.address).color(t.text_dim));
        });
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label("Server");
        let r = ui.add(egui::TextEdit::singleline(&mut c.form_server).hint_text("computer name or IP, e.g. DDS-SERVER").desired_width(260.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Connect").clicked() || enter) && !c.form_server.trim().is_empty() {
            go = Some(c.form_server.trim().to_string());
        }
    });
    if let Some(server) = go {
        connect(c, &ctx, &server);
    }
    ui.add_space(12.0);
    match (&c.identity, &c.identity_rx) {
        (Some(me), _) => {
            ui.label(
                RichText::new(format!("You connect as {} ({}), from this PC (device code {}).", me.display, me.account, me.code))
                    .color(t.text_dim)
                    .small(),
            );
        }
        (None, Some(_)) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Getting this PC ready…").color(t.text_dim).small());
            });
        }
        (None, None) => {}
    }
    ui.label(
        RichText::new("There are no accounts or passwords: you connect with your Windows account. Your first PC is trusted at once; another PC waits for an administrator to approve it.")
            .color(t.text_dim)
            .small(),
    );
}

/// The Windows account, this PC's device code and the name others see (which the person may
/// change).
fn account_section(app: &mut SheetApp, ui: &mut Ui, t: &Tokens) {
    let Some(me) = app.collab.identity.clone() else { return };
    ui.label(RichText::new("You").font(theme::ui_bold(13.5)));
    egui::Grid::new("collab_me").num_columns(2).spacing(vec2(14.0, 6.0)).show(ui, |ui| {
        ui.label("Windows account");
        ui.label(&me.account);
        ui.end_row();
        ui.label("This PC's device code");
        ui.label(RichText::new(&me.code).monospace().strong())
            .on_hover_text("An administrator compares this code before approving a new PC in the Server Manager.");
        ui.end_row();
        ui.label("Name others see");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.collab.display_edit).desired_width(220.0));
            let changed = app.collab.display_edit.trim() != me.display && !app.collab.display_edit.trim().is_empty();
            if ui.add_enabled(changed, egui::Button::new("Save")).on_disabled_hover_text("Type a different name first.").clicked() {
                let shown = app.collab.display_edit.trim().to_string();
                if let Err(e) = set_display(app, &shown) {
                    app.collab.error = Some(e);
                }
            }
        });
        ui.end_row();
    });
    if me.plain {
        ui.label(
            RichText::new("Windows data protection was not available, so this PC's device key is kept as a plain file in your own app-data folder.")
                .color(t.text_dim)
                .small(),
        );
    }
}

/// Changes the name others see: remembered on this PC, and sent to the server when connected.
fn set_display(app: &mut SheetApp, shown: &str) -> Result<(), String> {
    let shown = shown.trim();
    if shown.is_empty() || shown.chars().count() > 80 {
        return Err("Type the name others should see (up to 80 characters).".into());
    }
    let r = load_remembered();
    save_remembered(&Remembered { server: r.server, display: shown.to_string() });
    if let Some(i) = app.collab.identity.as_mut() {
        i.display = shown.to_string();
    }
    app.collab.display_edit = shown.to_string();
    if let Some(c) = app.collab.client.as_mut() {
        c.config.display = shown.to_string();
    }
    if app.collab.signed_in() {
        app.collab.send(ClientMsg::SetDisplay { display: shown.to_string() });
        if let Some(m) = app.collab.me.as_mut() {
            m.display = shown.to_string();
        }
    } else {
        app.toast = Some((format!("Others will see you as {shown} from your next connection."), crate::now_ms()));
    }
    Ok(())
}

fn books_list(app: &mut SheetApp, ui: &mut Ui, t: &Tokens, me: &UserInfo, close: &mut bool) {
    let online = matches!(app.collab.status, Status::Online);
    ui.horizontal(|ui| {
        ui.label(RichText::new("●").color(if online { Color32::from_rgb(0x2c, 0xa0, 0x2c) } else { t.danger }));
        let role = match me.role {
            Role::Admin => "administrator",
            Role::Editor => "editor",
            Role::Viewer => "view only",
        };
        let account = app.collab.identity.as_ref().map_or_else(|| me.user.clone(), |i| i.account.clone());
        ui.label(format!("Signed in as {} ({account}, {role}) on {}", me.display, app.collab.server_name));
        if let Status::Reconnecting(why) = &app.collab.status {
            ui.label(RichText::new(format!("— reconnecting ({why})")).color(t.danger));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Change server").on_hover_text("Disconnect and pick another office server").clicked() {
                change_server(app);
            }
            if ui.button("Refresh").clicked() {
                app.collab.send(ClientMsg::ListBooks);
            }
        });
    });
    ui.add_space(14.0);
    if me.role.can_edit() {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.collab.new_name).hint_text("Name of a new shared workbook").desired_width(300.0));
            if ui.button("New shared workbook").clicked() && !app.collab.new_name.trim().is_empty() {
                let name = std::mem::take(&mut app.collab.new_name);
                app.collab.send(ClientMsg::CreateBook { name, xlsx: None, source: None, sha256: None, access: None });
            }
            let can_share = app.session.active().is_some_and(|d| app.collab.shared(d.uid).is_none());
            if ui
                .add_enabled(can_share, egui::Button::new("Share the current workbook"))
                .on_hover_text(
                    "Shares the workbook in the active window. If it is a saved file, the file stays where it is and keeps everyone's edits.",
                )
                .clicked()
            {
                let name = (!app.collab.new_name.trim().is_empty()).then(|| std::mem::take(&mut app.collab.new_name));
                let r = share_active(app, name.as_deref());
                if let Err(e) = r {
                    app.collab.error = Some(e);
                }
            }
        });
        ui.add_space(12.0);
    }
    ui.label(RichText::new("Shared workbooks").font(theme::ui_bold(15.0)));
    ui.add_space(6.0);
    if app.collab.books.is_empty() {
        ui.label(RichText::new("No shared workbooks yet.").color(t.text_dim));
    }
    let mut open = None;
    let mut delete = None;
    egui::Grid::new("collab_books").num_columns(4).striped(true).spacing(vec2(18.0, 8.0)).show(ui, |ui| {
        ui.label(RichText::new("Name").strong());
        ui.label(RichText::new("Last change").strong());
        ui.label(RichText::new("Open now by").strong());
        ui.label("");
        ui.end_row();
        let mut books = app.collab.books.clone();
        books.sort_by_key(|b| std::cmp::Reverse(b.modified));
        for b in books {
            ui.vertical(|ui| {
                let one_line = |r: RichText| egui::Label::new(r).wrap_mode(egui::TextWrapMode::Extend);
                ui.add(one_line(RichText::new(&b.name).font(theme::ui_bold(13.5))));
                if let Some(src) = &b.source {
                    // The folder and the file name; the whole path on hover.
                    let p = std::path::Path::new(&src.path);
                    let short = match p.parent().and_then(|f| f.file_name()) {
                        Some(folder) => format!("{}\\{}", folder.to_string_lossy(), file_name(&src.path)),
                        None => file_name(&src.path),
                    };
                    ui.add(one_line(RichText::new(format!("{}'s file · {short}", app.collab.display_of(&src.user))).color(t.text_dim).small()))
                        .on_hover_text(format!("Shared from {} on {}. Opening that file joins this workbook.", src.path, src.machine));
                }
            });
            ui.label(format!("{} by {}", when(b.modified), app.collab.display_of(&b.modified_by)));
            ui.label(if b.open_by.is_empty() { "—".to_string() } else { b.open_by.join(", ") });
            ui.horizontal(|ui| {
                if ui.button("Open").clicked() {
                    open = Some(b.id.clone());
                }
                if (me.role == Role::Admin || b.created_by == me.user) && ui.small_button("Delete…").clicked() {
                    delete = Some((b.id.clone(), b.name.clone()));
                }
            });
            ui.end_row();
        }
    });
    if let Some(id) = open {
        if let Some(sd) = app.collab.docs.iter().find(|d| d.book.id == id) {
            if let Some(i) = app.session.document_index(sd.doc_uid) {
                app.session.set_active(i);
            }
            *close = true;
        } else if !app.collab.opening.contains(&id) {
            app.collab.opening.push(id.clone());
            app.collab.send(ClientMsg::OpenBook { book: id });
        }
    }
    if let Some((id, name)) = delete {
        app.collab.confirm_restore = Some(format!("delete:{id}:{name}"));
    }
    if let Some(c) = app.collab.confirm_restore.clone()
        && let Some(rest) = c.strip_prefix("delete:")
    {
        let (id, name) = rest.split_once(':').unwrap_or((rest, ""));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Delete \"{name}\" for everyone? The server keeps it in its trash folder.")).color(t.danger));
            if ui.button("Delete").clicked() {
                app.collab.send(ClientMsg::DeleteBook { book: id.to_string(), stopped: false });
                app.collab.confirm_restore = None;
            }
            if ui.button("Cancel").clicked() {
                app.collab.confirm_restore = None;
            }
        });
    }
    if !app.collab.opening.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Opening…");
        });
    }
    ui.add_space(22.0);
    account_section(app, ui, t);
}

// ---------------------------------------------------------------------------------------------
// Grid: other people's selections

pub fn paint_peers(p: &Painter, geo: &Geo, sh: &Sheet, app: &SheetApp, rows: (u32, u32), cols: (u32, u32)) {
    let Some(sd) = active_shared(app) else { return };
    let me = app.collab.client.as_ref().map(|c| c.instance.clone());
    let _ = me;
    // Teammates' row/column bands first (Highlight Row/Column's option), under every outline.
    for peer in sd.peers.iter().filter(|peer| peer.sheet == sh.name) {
        let ranges: Vec<RangeRef> = peer.range.split(',').filter_map(|part| RangeRef::parse(part.trim())).collect();
        crate::dex_ui::highlight::paint_peer(p, geo, sh, app, &ranges, color(peer.color), rows, cols);
    }
    for peer in &sd.peers {
        if peer.sheet != sh.name {
            continue;
        }
        let c = color(peer.color);
        for (i, part) in peer.range.split(',').enumerate() {
            let Some(r) = RangeRef::parse(part.trim()) else { continue };
            let visible = r.start.row <= rows.1 && r.end.row >= rows.0 && r.start.col <= cols.1 && r.end.col >= cols.0;
            if !visible {
                continue;
            }
            let rect = geo.range_rect(sh, r);
            p.rect_filled(rect, 0.0, c.gamma_multiply(0.10));
            p.rect_stroke(rect, 0.0, Stroke::new(2.0, c), StrokeKind::Inside);
            if i == 0 {
                let label = if peer.editing { format!("{} (typing)", peer.display) } else { peer.display.clone() };
                let font = FontId::proportional(11.0);
                let galley = p.layout_no_wrap(label, font, Color32::WHITE);
                let tag = egui::Rect::from_min_size(pos2(rect.left(), rect.top() - galley.size().y - 2.0), galley.size() + vec2(8.0, 2.0));
                p.rect_filled(tag, 2.0, c);
                p.galley(tag.min + vec2(4.0, 1.0), galley, Color32::WHITE);
            }
        }
        paint_draft(p, geo, sh, peer, c, rows, cols);
    }
}

/// What a teammate is typing, live in the cell they type in (as in Slate): the text so far on
/// the cell's background, widening to the right as a long entry would, with a caret in their
/// colour. It goes when they press Enter (the edit itself then arrives) or Esc.
fn paint_draft(p: &Painter, geo: &Geo, sh: &Sheet, peer: &proto::Peer, c: Color32, rows: (u32, u32), cols: (u32, u32)) {
    if !peer.editing || peer.draft_cell.is_empty() {
        return;
    }
    let Some(at) = CellRef::parse(&peer.draft_cell) else { return };
    if at.row < rows.0 || at.row > rows.1 || at.col < cols.0 || at.col > cols.1 {
        return;
    }
    let t = Tokens::get(p.ctx());
    let cell = geo.cell_rect(sh, at);
    let line = peer.draft.lines().last().unwrap_or("");
    let galley = p.layout_no_wrap(line.to_string(), FontId::proportional(13.0), t.text);
    let w = (galley.size().x + 10.0).clamp(cell.width(), cell.width().max(480.0));
    let h = cell.height().max(galley.size().y + 4.0);
    let rect = egui::Rect::from_min_size(cell.min, vec2(w, h));
    p.rect_filled(rect, 0.0, t.grid_bg);
    p.rect_stroke(rect, 0.0, Stroke::new(2.0, c), StrokeKind::Inside);
    let clip = p.with_clip_rect(rect.shrink(2.0).intersect(p.clip_rect()));
    let text_at = pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0);
    let caret_x = (text_at.x + galley.size().x + 1.0).min(rect.right() - 3.0);
    clip.galley(text_at, galley, t.text);
    clip.line_segment([pos2(caret_x, rect.top() + 3.0), pos2(caret_x, rect.bottom() - 3.0)], Stroke::new(2.0, c));
}

// ---------------------------------------------------------------------------------------------
// Status bar

/// Where a shared workbook's edits are. "Synced" only when the server has ordered (and so
/// written to its disk) every edit made here.
#[derive(Debug, PartialEq)]
pub enum SyncState {
    Synced,
    /// Edits sent, not yet confirmed by the server.
    Uploading(usize),
    /// Not connected: edits wait here and are sent on reconnecting.
    Offline(usize),
    /// The server refused an edit or this copy missed one: it is being fetched again.
    Reloading,
    SignedOut(usize),
}

pub fn sync_state(c: &Collab, sd: &SharedDoc) -> SyncState {
    if sd.needs_reload.is_some() || c.opening.contains(&sd.book.id) {
        return SyncState::Reloading;
    }
    let n = sd.pending_len();
    match &c.status {
        Status::Online if n > 0 => SyncState::Uploading(n),
        Status::Online => SyncState::Synced,
        Status::Reconnecting(_) => SyncState::Offline(n),
        _ => SyncState::SignedOut(n),
    }
}

impl SyncState {
    fn key(&self) -> &'static str {
        match self {
            SyncState::Synced => "synced",
            SyncState::Uploading(_) => "uploading",
            SyncState::Offline(_) => "offline",
            SyncState::Reloading => "reloading",
            SyncState::SignedOut(_) => "signedOut",
        }
    }
}

pub fn status(app: &mut SheetApp, ui: &mut Ui, t: &Tokens) {
    let Some(d) = app.session.active() else { return };
    let small = |s: String, c: Color32| RichText::new(s).font(theme::ui_font(12.5)).color(c);
    let amber = Color32::from_rgb(0xe0, 0xa0, 0x00);
    if app.collab.shared(d.uid).is_none() {
        // On its way to the server: not shared (nor safe there) until the server's copy is back.
        if app.collab.joining.iter().any(|j| j.doc_uid == d.uid) {
            ui.add_space(12.0);
            ui.add(egui::Label::new(small("●".into(), amber)).selectable(false));
            ui.add(egui::Label::new(small("Sharing · uploading…".into(), t.text_dim)).selectable(false));
        }
        return;
    }
    let Some(sd) = app.collab.shared(d.uid) else { return };
    ui.add_space(12.0);
    let (dot, text) = match sync_state(&app.collab, sd) {
        SyncState::Synced => (Color32::from_rgb(0x2c, 0xa0, 0x2c), "Shared · saved on the server".to_string()),
        SyncState::Uploading(n) => (amber, format!("Shared · saving {n} edit(s)…")),
        SyncState::Offline(n) => (t.danger, format!("Offline · {n} edit(s) not on the server yet")),
        SyncState::Reloading => (t.danger, "Shared · out of step, reloading from the server…".to_string()),
        SyncState::SignedOut(n) => (t.danger, format!("Not connected · {n} edit(s) not on the server")),
    };
    ui.add(egui::Label::new(small("●".into(), dot)).selectable(false));
    ui.add(egui::Label::new(small(text, t.text_dim)).selectable(false));
    if sd.read_only {
        ui.add(egui::Label::new(small(" · view only".into(), t.danger)).selectable(false));
    }
    if let Some(l) = app.collab.links.iter().find(|l| l.book == sd.book.id) {
        let (txt, c) = match &l.error {
            Some(_) => (format!(" · {} not updated", file_name(&l.path)), t.danger),
            None if l.up_to_date() => (format!(" · in {}", file_name(&l.path)), t.text_dim),
            None => (format!(" · saving to {}…", file_name(&l.path)), t.text_dim),
        };
        let hover = l.error.clone().unwrap_or_else(|| format!("Everyone's edits are saved to your file: {}", l.path));
        ui.add(egui::Label::new(small(txt, c)).selectable(false)).on_hover_text(hover);
    } else if let Some(src) = &sd.book.source {
        ui.add(egui::Label::new(small(format!(" · {}'s file", app.collab.display_of(&src.user)), t.text_dim)).selectable(false))
            .on_hover_text(format!("Shared from {} on {}; it keeps everyone's edits.", src.path, src.machine));
    }
    // Who else is here.
    let mut seen: Vec<String> = Vec::new();
    for p in &sd.peers {
        if seen.contains(&p.user) {
            continue;
        }
        seen.push(p.user.clone());
        ui.add_space(6.0);
        let r = ui.add(egui::Label::new(small(format!("● {}", p.display), color(p.color))).selectable(false).sense(egui::Sense::click()));
        let r = r.on_hover_text(format!("{} is on {}!{}{}", p.display, p.sheet, p.range, if p.editing { " (typing)" } else { "" }));
        if r.clicked() {
            go_to_peer(app, p.clone());
            return;
        }
    }
    // Who last changed the active cell.
    let sheet = d.wb.active().map(|s| s.name.clone()).unwrap_or_default();
    if let Some((user, time)) = sd.last_edit(&sheet, d.selection.active) {
        ui.add_space(12.0);
        let txt = format!("{}: last changed by {}, {}", d.selection.active.a1(), app.collab.display_of(user), when(*time));
        let r =
            ui.add(egui::Label::new(small(txt, t.text_dim)).selectable(false).sense(egui::Sense::click())).on_hover_text("Show this cell's history");
        if r.clicked() {
            app.collab.history.this_cell = true;
            app.collab.history.asked = None;
            app.grid.pane = Some("history".into());
        }
    }
}

fn go_to_peer(app: &mut SheetApp, p: Peer) {
    let _ = app.run("sheet.activate", json!({"sheet": p.sheet}));
    let first = p.range.split(',').next().unwrap_or("").to_string();
    if !first.is_empty() {
        let _ = app.run("selection.set", json!({"range": first}));
        app.grid.ensure_visible = true;
    }
}

// ---------------------------------------------------------------------------------------------
// Panes

pub fn history_pane(app: &mut SheetApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(d) = app.session.active() else { return };
    let Some(sd) = app.collab.shared(d.uid) else {
        ui.label(RichText::new("Edit history is kept for shared workbooks. Open one from File › Shared, or share this workbook there.").italics());
        return;
    };
    let book = sd.book.id.clone();
    let sheet = d.wb.active().map(|s| s.name.clone()).unwrap_or_default();
    let cell = d.selection.active.a1();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut app.collab.history.this_cell, true, format!("This cell ({cell})"));
        ui.selectable_value(&mut app.collab.history.this_cell, false, "Whole workbook");
    });
    let mut user = app.collab.history.user.clone();
    egui::ComboBox::from_id_salt("collab_history_user")
        .selected_text(user.as_deref().map(|u| app.collab.display_of(u)).unwrap_or_else(|| "Everyone".into()))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut user, None, "Everyone");
            for u in &app.collab.users {
                ui.selectable_value(&mut user, Some(u.user.clone()), &u.display);
            }
        });
    app.collab.history.user = user;
    let want = (
        book.clone(),
        app.collab.history.this_cell.then(|| sheet.clone()),
        app.collab.history.this_cell.then(|| cell.clone()),
        app.collab.history.user.clone(),
    );
    if app.collab.history.asked.as_ref() != Some(&want) {
        app.collab.send(ClientMsg::History { book, sheet: want.1.clone(), cell: want.2.clone(), user: want.3.clone(), limit: 500 });
        app.collab.history.asked = Some(want);
    }
    ui.separator();
    if app.collab.history.changes.is_empty() {
        ui.label(RichText::new("No changes recorded yet.").color(t.text_dim));
    }
    let mut go = None;
    for c in app.collab.history.changes.clone() {
        egui::Frame::NONE.inner_margin(4).show(ui, |ui| {
            ui.horizontal(|ui| {
                let u = app.collab.users.iter().find(|u| u.user == c.user).map(|u| color(u.color)).unwrap_or(t.text);
                ui.label(RichText::new(&c.display).color(u).strong());
                ui.label(RichText::new(when(c.time)).color(t.text_dim).small());
            });
            let place = if c.cell.is_empty() { c.sheet.clone() } else { format!("{}!{}", c.sheet, c.cell) };
            if !c.cell.is_empty() {
                if ui.link(&place).clicked() {
                    go = Some((c.sheet.clone(), c.cell.clone()));
                }
            } else if !place.is_empty() {
                ui.label(&place);
            }
            if c.cell.is_empty() {
                // A sheet- or workbook-level change: there is no old value to show.
                ui.label(RichText::new(&c.new).italics().size(11.5));
            } else {
                let old = if c.old.is_empty() { "(empty)".to_string() } else { c.old.clone() };
                let new = if c.new.is_empty() { "(empty)".to_string() } else { c.new.clone() };
                ui.label(RichText::new(format!("{old}  →  {new}")).monospace().size(11.5));
            }
            if let Some(rule) = &c.refused {
                ui.label(RichText::new(format!("Refused: {rule}")).color(t.danger).size(11.5));
            }
        });
        ui.separator();
    }
    if let Some((sheet, cell)) = go {
        let _ = app.run("sheet.activate", json!({"sheet": sheet}));
        let _ = app.run("selection.set", json!({"range": cell}));
        app.grid.ensure_visible = true;
    }
}

pub fn versions_pane(app: &mut SheetApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(d) = app.session.active() else { return };
    let Some(sd) = app.collab.shared(d.uid) else {
        ui.label(RichText::new("Versions are kept for shared workbooks.").italics());
        return;
    };
    let (book, name) = (sd.book.id.clone(), sd.book.name.clone());
    let can_edit = !sd.read_only;
    // Keeping and restoring versions are requests to the server: not while it cannot be reached.
    let online = app.collab.client.as_ref().is_some_and(Client::online);
    let offline_hint = "Not connected to the office server right now.";
    ui.label(
        RichText::new("The server keeps a version every hour while people edit, whenever someone presses Save, and before any restore.")
            .color(t.text_dim)
            .small(),
    );
    if !online {
        ui.label(
            RichText::new("Not connected to the office server: versions can be kept and restored once you are back online.").color(t.danger).small(),
        );
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut app.collab.version_label).hint_text("label, e.g. Issued for review Rev B").desired_width(180.0));
        if ui.add_enabled(online, egui::Button::new("Keep version")).on_disabled_hover_text(offline_hint).clicked() {
            let label = std::mem::take(&mut app.collab.version_label);
            app.collab.send(ClientMsg::SaveVersion { book: book.clone(), label });
        }
        if ui
            .add_enabled(online && can_edit, egui::Button::new("Mark as issued…"))
            .on_hover_text("Keep the workbook as it is now as an issued version, with your name and the time. Changes Since Issue compares with it.")
            .on_disabled_hover_text(if can_edit { offline_hint } else { "This workbook is open view-only" })
            .clicked()
        {
            let label = std::mem::take(&mut app.collab.version_label);
            app.collab.tools.issued.open_mark(&label);
        }
    });
    if ui.small_button("Refresh").clicked() {
        app.collab.send(ClientMsg::Versions { book: book.clone() });
    }
    ui.separator();
    for v in app.collab.versions.clone() {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(if v.label.is_empty() { "(no label)".to_string() } else { v.label.clone() }).strong());
                ui.label(RichText::new(format!("{} · {} · edit {}", when(v.time), app.collab.display_of(&v.user), v.seq)).color(t.text_dim).small());
                if let Some(i) = &v.issued {
                    ui.label(
                        RichText::new(format!("Issued: marked by {} on {}", app.collab.display_of(&i.by), when(i.time))).color(t.accent).small(),
                    );
                }
            });
        });
        ui.horizontal(|ui| {
            if ui.small_button("Open a copy").clicked() {
                app.collab.want_copy = Some(format!("{name} ({})", when(v.time)));
                app.collab.send(ClientMsg::GetVersion { book: book.clone(), version: v.id.clone() });
            }
            if can_edit {
                if app.collab.confirm_restore.as_deref() == Some(v.id.as_str()) {
                    ui.label(RichText::new("Replace the workbook for everyone?").color(t.danger));
                    if ui.add_enabled(online, egui::Button::new("Restore").small()).on_disabled_hover_text(offline_hint).clicked() {
                        app.collab.send(ClientMsg::RestoreVersion { book: book.clone(), version: v.id.clone() });
                        app.collab.confirm_restore = None;
                    }
                    if ui.small_button("Cancel").clicked() {
                        app.collab.confirm_restore = None;
                    }
                } else if ui.add_enabled(online, egui::Button::new("Restore…").small()).on_disabled_hover_text(offline_hint).clicked() {
                    app.collab.confirm_restore = Some(v.id.clone());
                }
            }
        });
        ui.separator();
    }
}

// ---------------------------------------------------------------------------------------------
// Updates

/// A newer version became available (from the office server or GitHub): the status bar shows
/// "Update to X", and the person is told once per version.
pub(crate) fn offer_update(app: &mut SheetApp, u: UpdateInfo) {
    if app.collab.update.as_ref().map(|o| &o.version) != Some(&u.version) {
        let from = if u.url.is_empty() { "" } else { " on the GitHub releases page" };
        app.toast =
            Some((format!("Dexterity Sheets {} is available{from}. Click \"Update\" in the status bar to install it.", u.version), crate::now_ms()));
        let text = format!("Dexterity Sheets {} is available", u.version);
        crate::dex_ui::share::local(app, "update", &text);
    }
    app.collab.update = Some(u);
}

/// Dexterity Sheets' MSI UpgradeCode (`packaging/windows/gridcraft.wxs`; never changes).
const UPGRADE_CODE: &str = "FE2AD491-38E3-4E1B-8441-FDF652AB8443";

/// Checks the installer that arrived (from the office server or GitHub), saves it, and asks the
/// app to close: every unsaved workbook is asked about first, as on File › Exit, and the installer
/// starts only once the app really exits (`run_installer`, from `on_exit`). Cancelling the Save
/// dialog cancels the update; the installer file is thrown away.
pub(crate) fn install_update(app: &mut SheetApp, info: &UpdateInfo, bytes: Vec<u8>) {
    use sha2::Digest;
    let fail = |app: &mut SheetApp, why: String| {
        app.collab.update_state = None;
        app.message = Some(("Dexterity Sheets".into(), format!("The update could not be installed: {why}")));
    };
    let got = gridcraft_collab::auth::hex(&sha2::Sha256::digest(&bytes));
    if got != info.sha256 {
        return fail(app, "the download is damaged (checksum mismatch). Try again.".into());
    }
    let dir = std::env::temp_dir().join("DexteritySheets-update");
    let _ = std::fs::create_dir_all(&dir);
    let name: String = info.file.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).collect();
    let path = dir.join(if name.to_ascii_lowercase().ends_with(".msi") { name } else { format!("DexteritySheets-{}.msi", info.version) });
    if let Err(e) = std::fs::write(&path, &bytes) {
        return fail(app, e.to_string());
    }
    for l in &mut app.collab.links {
        l.flush();
    }
    app.collab.releases.installer = Some((info.clone(), path));
    app.collab.update_state = Some(format!("Installing {}... the app closes now and reopens when done.", info.version));
    if let Some(ctx) = app.collab_ctx.clone() {
        app.request_quit(&ctx);
    }
}

/// Starts the saved installer as the app exits (called from `on_exit` through
/// `dex_ui::recovery::clean_exit`); msiexec replaces the installed version and reopens the app.
pub(crate) fn run_installer(app: &mut SheetApp) {
    let Some((info, path)) = app.collab.releases.installer.take() else { return };
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    // msiexec replaces the installed version; afterwards the app opens again.
    let log = path.with_extension("log");
    let install =
        format!("start \"\" /wait msiexec /i \"{}\" /passive /norestart /l*v \"{}\" & start \"\" \"{}\"", path.display(), log.display(), exe);
    // Rolling back: an older installer refuses to go over a newer version, so the installed one
    // (found by the fixed UpgradeCode) is removed first. Only the program files change: the
    // workbooks, settings and recovery copies in the person's folders are not the installer's.
    let rollback = crate::dex_ui::releases::is_rollback(&info.version);
    let script = if rollback {
        format!(
            "powershell -NoProfile -NonInteractive -Command \"$i = New-Object -ComObject WindowsInstaller.Installer; foreach ($p in $i.RelatedProducts('{{{UPGRADE_CODE}}}')) {{ Start-Process msiexec -ArgumentList '/x', $p, '/passive', '/norestart' -Wait }}\" & {install}"
        )
    } else {
        install
    };
    if rollback {
        crate::dex_ui::releases::rolling_back(app, &info.version);
    }
    // cmd.exe doesn't understand the backslash-escaped quotes `arg` would add: pass the line raw.
    // No console window (CREATE_NO_WINDOW); msiexec shows its own progress bar.
    #[cfg(windows)]
    let started = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd").raw_arg(format!("/C \"{script}\"")).creation_flags(0x0800_0000).spawn()
    };
    #[cfg(not(windows))]
    let started: std::io::Result<std::process::Child> =
        Err(std::io::Error::other(format!("automatic install runs on Windows; the installer is at {} ({script})", path.display())));
    if let Err(e) = started {
        log::error!("Dexterity Sheets {}: the installer could not start: {e} (it is at {})", info.version, path.display());
    }
}

/// The update was not installed after all (the person kept a workbook open): forget the
/// installer file.
pub(crate) fn cancel_install(app: &mut SheetApp) {
    if let Some((_, path)) = app.collab.releases.installer.take() {
        let _ = std::fs::remove_file(path);
    }
    app.collab.update_state = None;
}

/// The status-bar badge and the update dialog. Drawn whatever workbook is open.
pub fn update_badge(app: &mut SheetApp, ui: &mut Ui, t: &Tokens) {
    // Shown in the window in front (each window draws a status bar).
    // The window in front draws them; with none in front (the app in the background, the
    // control channel, tests), the main window does.
    let here = ui.ctx().input(|i| i.viewport().focused == Some(true));
    let none_focused = ui.ctx().input(|i| i.raw.viewports.values().all(|v| v.focused != Some(true)));
    if here || (none_focused && ui.ctx().viewport_id() == egui::ViewportId::ROOT) {
        crate::dex_ui::recovery::dialog(app, ui.ctx());
        crate::dex_ui::releases::windows(app, ui.ctx());
        crate::dex_ui::share::windows(app, ui.ctx());
        crate::dex_ui::suite::windows(app, ui.ctx());
        crate::dex_ui::tools::windows(app, ui.ctx());
        crate::dex_ui::moved::window(app, ui.ctx());
        crate::dex_ui::tracker::window(app, ui.ctx());
        crate::dex_ui::qc::windows(app, ui.ctx());
        crate::dex_ui::dexone::windows(app, ui.ctx());
        crate::dex_ui::templates::window(app, ui.ctx());
        crate::dex_ui::automation::window(app, ui.ctx());
        crate::dex_ui::people::windows(app, ui.ctx());
    }
    if app.collab.signed_in() || !app.collab.share.prefs.history.is_empty() {
        ui.add_space(12.0);
        crate::dex_ui::share::bell(app, ui);
    }
    if let Some(u) = app.collab.update.clone() {
        ui.add_space(12.0);
        let r = ui
            .add(
                egui::Label::new(RichText::new(format!("Update to {}", u.version)).font(theme::ui_bold(12.5)).color(t.accent))
                    .selectable(false)
                    .sense(egui::Sense::click()),
            )
            .on_hover_text("A newer Dexterity Sheets is available from the office server");
        if r.clicked() {
            app.collab.update_dialog = true;
        }
    }
    if !app.collab.update_dialog {
        return;
    }
    let mut open = true;
    let mut install = false;
    let mut again = false;
    let mut run: Option<&str> = None;
    let mut prefs_changed = false;
    egui::Window::new("Dexterity Sheets updates").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ui.ctx(), |ui| {
        ui.set_max_width(440.0);
        ui.label(format!("You have version {}.", gridcraft_collab::APP_VERSION.trim()));
        match &app.collab.update {
            Some(u) => {
                let from = if u.url.is_empty() { "from the office server" } else { "from the GitHub releases page" };
                ui.label(RichText::new(format!("Version {} is available {from} ({:.1} MB).", u.version, u.size as f64 / 1_048_576.0)).strong());
                if !u.notes.trim().is_empty() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.label(u.notes.trim());
                    });
                }
                ui.add_space(8.0);
                match &app.collab.update_state {
                    Some(state) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(state);
                        });
                    }
                    None => {
                        ui.label(RichText::new("Shared workbooks are saved on the server, so nothing is lost. Other unsaved workbooks are asked about first, as when you close the app.").color(t.text_dim).small());
                        if ui.button("Update now").clicked() {
                            install = true;
                        }
                    }
                }
            }
            None => {
                // What each source said; never "latest" before an answer came.
                let server = if app.collab.signed_in() {
                    if app.collab.releases.answered {
                        "Office server: nothing newer than this version."
                    } else {
                        "Office server: asking..."
                    }
                } else {
                    "Office server: not connected (File › Shared)."
                };
                ui.label(server);
                let rt = &app.updates_rt;
                if rt.checking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("GitHub releases: checking...");
                    });
                } else if let Some(e) = &rt.error {
                    ui.label(RichText::new(format!("GitHub releases: {e}")).color(t.text_dim));
                } else if let Some(at) = &rt.checked_at {
                    ui.label(format!("GitHub releases: nothing newer than this version (checked at {at})."));
                } else if !app.collab.releases.prefs.github_updates {
                    ui.label("GitHub releases: not checked (turned off below).");
                }
                let up_to_date = (app.collab.signed_in() && app.collab.releases.answered) || (rt.checked_at.is_some() && rt.error.is_none());
                if up_to_date && !rt.checking {
                    ui.add_space(4.0);
                    ui.label(RichText::new("You have the latest version.").strong());
                }
            }
        }
        ui.add_space(8.0);
        ui.separator();
        let p = &mut app.collab.releases.prefs;
        ui.horizontal(|ui| {
            ui.label("Channel");
            let mut testing = p.channel == "testing";
            if ui.selectable_label(!testing, "Stable").clicked() {
                testing = false;
            }
            if ui.selectable_label(testing, "Testing").on_hover_text("Versions the administrator marked for testing, before everyone gets them").clicked() {
                testing = true;
            }
            let want = if testing { "testing" } else { "stable" };
            if p.channel != want && !(p.channel.is_empty() && want == "stable") {
                p.channel = want.into();
                prefs_changed = true;
            }
        });
        if ui.checkbox(&mut p.github_updates, "Also check the GitHub releases page (needs internet)").on_hover_text("Used when there is no office server, or it holds nothing newer. Only the official repository is read, and every download is checked against the release's checksum.").changed() {
            prefs_changed = true;
        }
        ui.horizontal(|ui| {
            if ui.button("Check again").clicked() {
                again = true;
            }
            if ui.link("What's new").clicked() {
                run = Some("help.whatsNew");
            }
            if ui.link("Report a problem").clicked() {
                run = Some("help.reportProblem");
            }
            if ui.link("Roll back to an earlier version").clicked() {
                run = Some("help.rollBack");
            }
        });
    });
    if prefs_changed {
        crate::dex_ui::releases::save_prefs(&app.collab.releases.prefs);
        if app.collab.signed_in() {
            app.collab.send(crate::dex_ui::releases::check_msg(app));
        }
    }
    if install {
        let _ = run_command(app, "collab.installUpdate", &json!({}));
    }
    if again {
        let _ = run_command(app, "collab.checkUpdate", &json!({}));
    }
    if let Some(id) = run {
        let _ = app.run(id, json!({"show": true}));
        app.collab.update_dialog = false;
    }
    if !open {
        app.collab.update_dialog = false;
    }
}
