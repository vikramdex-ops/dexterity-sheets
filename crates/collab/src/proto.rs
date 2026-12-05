//! Messages between Dexterity Sheets clients and the server, and how they are framed on TCP.
//!
//! Frame: 4-byte big-endian length, 1 flag byte (1 = deflate), then the JSON body.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::patch::WbPatch;
use crate::{Error, Result};

/// 2: Windows identity and device keys (no passwords). 1: user accounts with passwords.
pub const PROTOCOL: u32 = 2;
pub const DEFAULT_PORT: u16 = 47810;
pub const DISCOVERY_PORT: u16 = 47811;
/// Frames past this size are refused (a corrupt length must not allocate gigabytes).
pub const MAX_FRAME: usize = 256 * 1024 * 1024;
/// Bodies past this size are compressed.
const COMPRESS_OVER: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    Editor,
    Viewer,
}

impl Role {
    pub fn can_edit(self) -> bool {
        !matches!(self, Role::Viewer)
    }
    pub fn parse(s: &str) -> Option<Role> {
        match s.to_ascii_lowercase().as_str() {
            "admin" => Some(Role::Admin),
            "editor" => Some(Role::Editor),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ClientMsg {
    /// The first message. `user`: the Windows account (`DOMAIN\user`); `display`: the name to
    /// show others; `key`: the device's Ed25519 public key (hex). Clients of protocol 1 send no
    /// `display` or `key` (they default to empty) and are told to update.
    Hello {
        protocol: u32,
        user: String,
        app: String,
        machine: String,
        instance: String,
        #[serde(default)]
        display: String,
        #[serde(default)]
        key: String,
    },
    /// The answer to `Challenge`: an Ed25519 signature (hex) over
    /// [`auth::login_message`](crate::auth::login_message)`(nonce, user, key)`.
    Login {
        signature: String,
    },
    /// Changes the name others see for the signed-in person.
    SetDisplay {
        display: String,
    },
    /// Administrators: everyone the server has seen, with their devices.
    ListProfiles,
    /// Administrators: approve or revoke a device by its code (`ABCD-EFGH`). `user` narrows it
    /// to one person's device when given.
    SetDevice {
        code: String,
        status: DeviceStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
    /// Administrators: a person's role.
    SetRole {
        user: String,
        role: Role,
    },
    /// Administrators: forget a person and their devices (their next connection starts them
    /// again as someone new).
    RemoveProfile {
        user: String,
    },
    ListBooks,
    /// A new shared workbook, from an .xlsx (base64) or empty. `source`: the file on someone's
    /// PC or network drive it was shared from, which that person's app keeps saving to.
    CreateBook {
        name: String,
        #[serde(default)]
        xlsx: Option<String>,
        #[serde(default)]
        source: Option<FileSource>,
        /// [`sha256_hex`] of the .xlsx: the server refuses an upload that arrived damaged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
        /// Who may open it, chosen in the Share dialog (everyone at the office as editors when
        /// absent). Set with the workbook, so everyone it is shared with is told once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<Access>,
    },
    OpenBook {
        book: String,
    },
    CloseBook {
        book: String,
    },
    RenameBook {
        book: String,
        name: String,
    },
    /// Records the workbook's project tag (job number; empty clears it) in the server's copy of
    /// its metadata. Anyone who may edit the workbook; the last writer wins and it is logged in
    /// the workbook's edit history.
    SetProject {
        book: String,
        project: String,
    },
    /// The workbooks the person may open that are tagged with this project (reply: `ProjectBooks`).
    BooksForProject {
        project: String,
    },
    /// A shared workbook's automation rules.
    GetRules {
        book: String,
    },
    /// Replaces them (its creator or an administrator).
    SetRules {
        book: String,
        rules: Vec<Rule>,
    },
    /// Runs one rule now, whatever its trigger (to try it).
    RunRule {
        book: String,
        id: String,
    },
    /// The person's own morning digest setting.
    GetDigest,
    /// Turns the morning digest on or off and sets its time (`HH:MM`, the server's clock).
    SetDigest {
        enabled: bool,
        time: String,
    },
    /// The office's approved templates.
    ListTemplates,
    /// One template's workbook, to create a new spreadsheet from (a copy: never linked to it).
    GetTemplate {
        id: String,
    },
    /// Adds or replaces (same `id`) an approved template: administrators only.
    PublishTemplate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        name: String,
        #[serde(default)]
        category: String,
        #[serde(default)]
        description: String,
        /// Workflows this template is required for ("Document register for client submissions").
        #[serde(default)]
        mandatory: String,
        /// The Quality Check profile (by name) a workbook made from this template runs by default.
        #[serde(default)]
        default_profile: String,
        xlsx: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
    },
    DeleteTemplate {
        id: String,
    },
    /// The office's Quality Check profiles (`qc-profiles/`).
    ListQcProfiles,
    /// Adds or replaces (same `id`) an office Quality Check profile: administrators only. `rules`
    /// are the ordinary `rules` of `data.qualityCheck`, stored as given.
    PublishQcProfile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        name: String,
        #[serde(default)]
        description: String,
        rules: serde_json::Value,
    },
    DeleteQcProfile {
        id: String,
    },
    /// Who may open a shared workbook and what they may do (its creator or an administrator).
    SetAccess {
        book: String,
        access: Access,
    },
    /// Deletes a shared workbook (kept in the server's trash folder). `stopped`: its file was
    /// shared and the person stops sharing it; the file stays where it is.
    DeleteBook {
        book: String,
        #[serde(default)]
        stopped: bool,
    },
    Patch {
        book: String,
        cseq: u64,
        patch: WbPatch,
        /// The last edit the client had when it made this one: a cell someone else changed after
        /// it is a conflict, reported to both people (the later edit still wins).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<u64>,
    },
    Presence {
        book: String,
        sheet: String,
        range: String,
        #[serde(default)]
        editing: bool,
        /// While `editing`: the cell being typed in (A1) and what is typed so far, sent on each
        /// keystroke so the others watch it being written, before Enter.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        draft_cell: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        draft: String,
    },
    /// Edits of one cell (`cell` given) or of the workbook, newest first.
    History {
        book: String,
        #[serde(default)]
        sheet: Option<String>,
        #[serde(default)]
        cell: Option<String>,
        #[serde(default)]
        user: Option<String>,
        limit: usize,
    },
    /// What moved in `[from, to)` (ms since 1970): status changes of guarded columns, newly
    /// overdue rows (Review ▸ What Moved).
    WhatMoved {
        book: String,
        from: i64,
        to: i64,
    },
    Versions {
        book: String,
    },
    SaveVersion {
        book: String,
        label: String,
    },
    /// Keep the workbook as it is now as an issued version (Review ▸ Versions ▸ Mark as issued…),
    /// with a label such as "Rev B · IFC · 4 Dec". The server records who marked it and when.
    /// Needs a label and an account that can edit. An older server does not know this message.
    MarkIssued {
        book: String,
        label: String,
    },
    GetVersion {
        book: String,
        version: String,
    },
    RestoreVersion {
        book: String,
        version: String,
    },
    /// Is there a newer Dexterity Sheets than `version` on `channel` (stable when not given)?
    /// The answer also says whether `version` itself is known to be broken, and which older
    /// versions it can be rolled back to.
    CheckUpdate {
        version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
    },
    /// A problem report about this app version (Help › Report a Problem).
    Feedback {
        report: Feedback,
    },
    /// An update that failed, or a start after a run that did not end normally.
    Health {
        version: String,
        kind: String,
        detail: String,
    },
    /// How many times each command ran since the last report (command ids only).
    Usage {
        version: String,
        counts: std::collections::BTreeMap<String, u64>,
    },
    /// The installer for `version`.
    GetUpdate {
        version: String,
    },
    /// Everyone on the server: name, account, colour, whether they are connected and which of
    /// the asker's shared workbooks they have open. Answered with `People` (also sent unasked
    /// whenever someone comes, goes, opens or closes a workbook).
    ListPeople,
    /// Assigns a cell or range of a shared workbook to a person (anyone who may edit it). `due`:
    /// `YYYY-MM-DD`; `status`: `open` (the default) or `done`.
    Assign {
        book: String,
        sheet: String,
        cell: String,
        user: String,
        #[serde(default)]
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
    },
    /// Marks an assignment `open` or `done` (its assignee, who assigned it, the workbook's creator
    /// or an administrator). Answered with `Assigned`.
    SetAssignment {
        book: String,
        id: String,
        status: String,
    },
    /// The asker's own assignments across every shared workbook they may open (`Assigned`).
    ListAssigned,
    /// Watches the item whose Key value is `key` on `sheet` of a shared workbook (anyone who may
    /// open it): the person is told when someone else changes that row. Answered with `Watches`.
    Watch {
        book: String,
        sheet: String,
        key: String,
    },
    /// Stops watching an item. Answered with `Watches`.
    Unwatch {
        book: String,
        sheet: String,
        key: String,
    },
    /// The asker's own watches (`Watches`).
    ListWatches,
    /// The asker's My trackers summary (`MyTrackers`): what is due, what changed, what to look at.
    /// The server reuses one it built in the last minute unless `refresh` is set.
    MyTrackers {
        #[serde(default)]
        refresh: bool,
    },
    Ping,
}

/// A person on the server as everyone may see them: no devices or keys (administrators get
/// those from `ListProfiles`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PersonInfo {
    /// The account in lower case (`dds\vikram`).
    pub user: String,
    /// The account as Windows spells it (`DDS\Vikram`).
    pub account: String,
    pub display: String,
    pub color: [u8; 3],
    pub role: String,
    /// Connected now (from any PC).
    pub online: bool,
    /// The shared workbooks they have open, among those the asker may open: (id, name).
    pub books: Vec<(String, String)>,
}

/// An item (a row, found by its Key value) a person watches.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WatchInfo {
    pub book: String,
    /// The workbook's name (empty when it no longer exists).
    pub book_name: String,
    pub sheet: String,
    /// The item's Key value, as the sheet spells it now.
    pub key: String,
    /// When it was watched (ms since 1970).
    pub since: i64,
    /// False when the person can no longer open the workbook (access removed, or it was deleted):
    /// the server sends nothing for it until they can, and the list says so.
    pub accessible: bool,
}

/// One line of a My trackers card: where it is (so the window can open it at the cell) and what
/// to say about it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackerLine {
    pub book: String,
    pub book_name: String,
    /// Empty when the line is about the whole workbook.
    pub sheet: String,
    pub cell: String,
    /// The assignment's title, the watched item's key, the Quality Check profile, or the workbook.
    pub title: String,
    /// What to add: who changed it, which cells.
    pub detail: String,
    /// Changes by others (cards b and d); findings (card c); 0 where it means nothing.
    pub count: u32,
    /// Assignments: the due date `YYYY-MM-DD`; otherwise empty.
    pub due: String,
    /// The time of the last change or check (ms since 1970); 0 for an assignment.
    pub time: i64,
    /// Assignments: the due date has passed.
    pub overdue: bool,
}

/// The four cards of the My trackers page. Each holds at most 50 lines; `*_more` counts the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MyTrackers {
    /// When the server built it (ms since 1970).
    pub at: i64,
    /// My open assignments due within 7 days or overdue.
    pub assigned: Vec<TrackerLine>,
    pub assigned_more: u32,
    /// Watched items others changed since I last opened the workbook.
    pub watched: Vec<TrackerLine>,
    pub watched_more: u32,
    /// The last Quality Check of workbooks I created.
    pub qc: Vec<TrackerLine>,
    pub qc_more: u32,
    /// Workbooks I have opened, with the edits by others since.
    pub changes: Vec<TrackerLine>,
    pub changes_more: u32,
}

/// A cell or range of a shared workbook assigned to a person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Assignment {
    pub id: String,
    pub book: String,
    /// The workbook's name (filled in when listed).
    pub book_name: String,
    pub sheet: String,
    /// `B4` or `B4:D9`.
    pub cell: String,
    /// The assignee's account in lower case.
    pub user: String,
    /// Who assigned it (account in lower case) and their name.
    pub by: String,
    pub by_display: String,
    pub title: String,
    /// `YYYY-MM-DD`, or empty.
    pub due: String,
    /// `open` or `done`.
    pub status: String,
    pub created: i64,
    pub updated: i64,
}

/// A newer app version the server can hand out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    /// What changed (Markdown or plain text).
    pub notes: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    /// `stable` or `testing` (see `docs/dexterity-admin-data.md`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub channel: String,
    /// `ok`, `knownIssue`, `deprecated` or `blocked`, as the administrator marked it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    /// The administrator's note for people running this version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Where the app downloads the installer itself (a GitHub release asset). Empty: the office
    /// server sends it (`GetUpdate`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
}

/// A problem report: what the person ticked and typed in Report a Problem.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feedback {
    pub version: String,
    pub os: String,
    /// `opening`, `saving`, `formulas`, `formatting`, `importExport`, `sharing`,
    /// `notifications`, `startup`, `performance`, `other`.
    pub features: Vec<String>,
    pub description: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub actual: String,
    /// `low`, `medium`, `high`, `blocking`.
    pub severity: String,
    #[serde(default)]
    pub after_update: bool,
    #[serde(default)]
    pub rolled_back: bool,
    /// The end of the app's log, only when the person agreed to send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logs: Option<String>,
}

/// Where a shared workbook lives as a file: shared from a folder on someone's PC or a network
/// drive, it stays that file. The person who shared it keeps it saved there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSource {
    /// The path as the person who shared it sees it (`D:\Projects\Line list.xlsx`).
    pub path: String,
    /// Identifies the file across PCs: the network (UNC) path for a file on a network drive,
    /// otherwise the PC's name and the path. Lower case. See [`file_key`].
    pub key: String,
    /// The account that shared it; that person's app writes the file.
    pub user: String,
    pub machine: String,
}

/// [`FileSource::key`] of a file: `\\server\share\dir\file.xlsx` for a network file (a mapped
/// drive letter resolved to its network path, so every PC agrees), `machine|d:\dir\file.xlsx`
/// for a file on this PC's own disk. `canonical` is the path as `std::fs::canonicalize` gives it.
pub fn file_key(machine: &str, canonical: &str) -> String {
    let p = canonical.replace('/', "\\");
    let p = if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p
    };
    if p.starts_with(r"\\") { p.to_lowercase() } else { format!("{}|{}", machine.to_lowercase(), p.to_lowercase()) }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BookInfo {
    pub id: String,
    pub name: String,
    pub created: i64,
    pub created_by: String,
    pub modified: i64,
    pub modified_by: String,
    pub seq: u64,
    /// Display names of the people who have it open.
    pub open_by: Vec<String>,
    /// The file it was shared from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Box<FileSource>>,
    /// Who may open it.
    #[serde(default)]
    pub access: Access,
    /// What the person this list is for may do: `editor` or `viewer`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permission: String,
    /// The project (job number) the workbook is tagged with, as the workbook's own property says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
}

/// Who may open a shared workbook. Its creator and administrators always may, as editors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Access {
    /// `office`: everyone signed in to this server; `people`: only those in `people`.
    pub mode: String,
    /// With `office`: what everyone may do, `editor` or `viewer`.
    pub everyone: String,
    /// With `people`: user name → `editor` or `viewer`.
    pub people: std::collections::BTreeMap<String, String>,
    /// After this (ms since 1970) only the creator and administrators may open it.
    pub expires: Option<i64>,
    /// Viewers may save a copy or export it. Enforced by the app (Save As, Export, copy out).
    pub download: bool,
}

impl Default for Access {
    fn default() -> Access {
        Access { mode: "office".into(), everyone: "editor".into(), people: Default::default(), expires: None, download: true }
    }
}

/// An automation rule of a shared workbook, run by the office server (so nobody needs to have
/// the workbook open). Only these fixed, deterministic steps exist: no macros or scripts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    pub actions: Vec<Action>,
    /// When it last ran (ms since 1970), kept by the server.
    pub last_run: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// `every`: `daily` or `weekly` (`day`: 0 = Monday … 6 = Sunday) at `time` ("09:00", the
    /// server's clock).
    Schedule {
        every: String,
        #[serde(default)]
        day: u8,
        time: String,
    },
    /// A cell of `column` (first sheet) changes to `equals` (case and spaces ignored).
    Change { column: String, equals: String },
}

impl Default for Trigger {
    fn default() -> Trigger {
        Trigger::Schedule { every: "weekly".into(), day: 0, time: "09:00".into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    /// Tell these people (user names) what the rule found.
    Notify { people: Vec<String> },
    /// Run the Quality Check and count the issues.
    QualityCheck,
    /// Rows whose date in `date_column` has passed while `status_column` is not `done`.
    #[serde(rename_all = "camelCase")]
    Overdue { date_column: String, status_column: String, done: String },
    /// Write what was found as a new shared report workbook the notified people can open.
    Report,
    /// With a change trigger: write the date and time in this column of the changed row.
    Stamp { column: String },
}

/// An approved template in the office library.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// Required for these workflows (empty: optional).
    pub mandatory: String,
    /// The Quality Check profile (by name) a workbook made from it runs by default.
    pub default_profile: String,
    /// Each publish of the same template counts up.
    pub version: u32,
    pub updated: i64,
    pub updated_by: String,
    pub size: u64,
}

/// A Quality Check profile in the office library: a named list of the rules `data.qualityCheck`
/// takes, kept as given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct QcProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub rules: serde_json::Value,
    /// Each publish of the same profile counts up.
    pub version: u32,
    pub updated: i64,
    pub updated_by: String,
}

/// Something worth telling a person about: a workbook shared with them, their access changed,
/// changes made while they were away, a new app version, unsaved work to recover.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notice {
    pub id: String,
    pub time: i64,
    /// `shared`, `permission`, `revoked`, `mention`, `mentionNoAccess`, `assigned`,
    /// `assignmentDone`, `watch`, `changed`, `update`, `recovery`, `digest`.
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub book: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Display name of who did it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub permission: String,
    pub text: String,
    /// Where it happened (a mention: the comment's sheet and cell), opened with the workbook.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sheet: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cell: String,
    /// A mention: where it was written, `comment`, `note` or `cell` (empty: a comment).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// A `digest` notice: the overdue items, grouped by who they are assigned to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<DigestGroup>,
}

/// One person's overdue items in a morning digest (`user` empty: items found by an automation
/// rule, which are not assigned to anyone).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DigestGroup {
    /// The assignee's account in lower case.
    pub user: String,
    pub display: String,
    /// How many items are overdue (`items` holds at most the first [`DIGEST_ITEMS`]).
    pub total: usize,
    pub items: Vec<DigestItem>,
}

/// One overdue item of a digest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DigestItem {
    pub book: String,
    pub book_name: String,
    pub sheet: String,
    pub cell: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub due: String,
}

/// Most items one person's group lists in a digest.
pub const DIGEST_ITEMS: usize = 50;

/// A person's morning digest setting, kept on the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DigestSettings {
    pub enabled: bool,
    /// `HH:MM` on the server's clock.
    pub time: String,
}

impl Default for DigestSettings {
    fn default() -> DigestSettings {
        DigestSettings { enabled: false, time: DIGEST_TIME.into() }
    }
}

/// When the morning digest comes unless the person picks another time (server clock).
pub const DIGEST_TIME: &str = "09:30";

/// A `dexterity://` link to a shared workbook on `server` (`host:port`), which opens it in the
/// app after the person's own permissions are checked. It carries no secret.
pub fn link(server: &str, book: &str) -> String {
    format!("dexterity://open/{server}/{book}")
}

/// A [`link`] that also goes to a cell once the workbook is open:
/// `dexterity://open/<server>/<book>?at=<sheet>!<cell>`, the sheet name percent-encoded.
pub fn link_at(server: &str, book: &str, sheet: &str, cell: &str) -> String {
    if cell.is_empty() {
        return link(server, book);
    }
    let enc: String = sheet
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect();
    format!("{}?at={enc}!{cell}", link(server, book))
}

/// A sheet and a cell a link goes to.
pub type LinkTarget = (String, String);

/// `(server, book, (sheet, cell))` of a [`link`] or [`link_at`].
pub fn parse_link_at(s: &str) -> Option<(String, String, Option<LinkTarget>)> {
    let (base, at) = match s.trim().split_once("?at=") {
        Some((b, a)) => (b, Some(a)),
        None => (s, None),
    };
    let (server, book) = parse_link(base)?;
    let at = at.and_then(|a| {
        let (sheet, cell) = a.trim().trim_end_matches('/').rsplit_once('!')?;
        let bytes = sheet.as_bytes();
        let mut raw = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while let Some(&b) = bytes.get(i) {
            if b == b'%' {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                raw.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            } else {
                raw.push(b);
                i += 1;
            }
        }
        let sheet = String::from_utf8(raw).ok()?;
        let ok = !sheet.is_empty()
            && sheet.chars().count() <= 31
            && !cell.is_empty()
            && cell.len() <= 12
            && cell.chars().all(|c| c.is_ascii_alphanumeric() || c == '$');
        ok.then(|| (sheet, cell.to_string()))
    });
    Some((server, book, at))
}

/// The browser fallback for [`link`]: a page on the office server that opens the app or offers
/// the installer.
pub fn web_link(server: &str, book: &str) -> String {
    format!("http://{server}/open/{book}")
}

/// `(server, book)` of a `dexterity://open/<server>/<book>` link.
pub fn parse_link(s: &str) -> Option<(String, String)> {
    let rest = s.trim().trim_end_matches('/').strip_prefix("dexterity://open/").or_else(|| s.trim().strip_prefix("dexterity:open/"))?;
    let (server, book) = rest.rsplit_once('/')?;
    let ok = |x: &str| !x.is_empty() && x.len() <= 200 && x.chars().all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c));
    (ok(server) && ok(book)).then(|| (server.to_string(), book.to_string()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Peer {
    pub user: String,
    pub display: String,
    pub color: [u8; 3],
    pub sheet: String,
    pub range: String,
    #[serde(default)]
    pub editing: bool,
    /// The cell being typed in and the text so far ([`ClientMsg::Presence`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft_cell: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft: String,
    /// One entry per connection, so the same person on two machines shows twice.
    pub conn: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Logged {
    pub seq: u64,
    pub time: i64,
    pub user: String,
    /// `<client instance>:<client sequence>` of the edit, so a client that reconnects can tell
    /// which of its edits the server already ordered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub patch: WbPatch,
}

/// Who last changed a cell's content.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LastEdit {
    pub sheet: String,
    pub r: u32,
    pub c: u32,
    pub user: String,
    pub time: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub seq: u64,
    pub time: i64,
    pub user: String,
    pub display: String,
    pub sheet: String,
    /// A1 address, or "" for a change that is not one cell (a sheet added, a column width).
    pub cell: String,
    pub old: String,
    pub new: String,
    /// Set when a guarded tracker column turned the edit down: the rule that refused it. `new`
    /// is then what was turned down, and the cell kept `old`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// Set on the line the server writes when an edit made a column a guarded tracker column:
    /// the column's id. `new` says it in words; What Moved reads it to mark earlier changes
    /// "before guard".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
}

/// A same-cell conflict: `user` changed the cell (to `theirs`) after the editor last saw it,
/// and the editor's edit replaced that. The replaced value stays in the cell's history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conflict {
    pub sheet: String,
    pub cell: String,
    pub user: String,
    pub display: String,
    pub theirs: String,
    pub yours: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionInfo {
    pub id: String,
    pub seq: u64,
    pub time: i64,
    pub user: String,
    pub label: String,
    pub size: u64,
    /// Set when someone marked this version as issued. Left out of the record when it is not, and
    /// read as `None` when absent, so an older server's versions and an older app both still work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued: Option<Issued>,
}

/// Who marked a version as issued, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    /// The person's account (as in `VersionInfo::user`).
    pub by: String,
    /// The name to show for them.
    pub display: String,
    /// When it was marked, in milliseconds since 1970.
    pub time: i64,
}

/// Whether a device may sign in for its person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceStatus {
    Approved,
    /// Waiting for an administrator (another PC for someone the server already knows).
    Pending,
    Revoked,
}

/// One PC a person signs in from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// The Ed25519 public key, hex.
    pub key: String,
    /// `ABCD-EFGH`, see [`auth::device_code`](crate::auth::device_code).
    pub code: String,
    pub machine: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub status: DeviceStatus,
}

/// A person the server knows: their Windows account, the name others see, role and devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    /// The account in lower case (`dds\vikram`): the key everything else refers to.
    pub user: String,
    /// The account as Windows spells it (`DDS\Vikram`).
    #[serde(default)]
    pub account: String,
    pub display: String,
    pub role: Role,
    pub color: [u8; 3],
    #[serde(default)]
    pub devices: Vec<DeviceInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserInfo {
    pub user: String,
    pub display: String,
    pub role: Role,
    pub color: [u8; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ServerMsg {
    /// `nonce`: hex, to be signed with the client's device key.
    Challenge {
        nonce: String,
        server: String,
    },
    /// This device is known but waits for an administrator's approval; the connection ends and
    /// the client tries again later.
    Pending {
        code: String,
        message: String,
    },
    /// Administrators: everyone the server has seen (after `ListProfiles` and each change).
    Profiles {
        profiles: Vec<ProfileInfo>,
    },
    Welcome {
        me: UserInfo,
        conn: u64,
        users: Vec<UserInfo>,
    },
    Books {
        books: Vec<BookInfo>,
    },
    /// A workbook as of `snapshot_seq` (an .xlsx, base64) plus the edits since, up to `seq`.
    Opened {
        book: BookInfo,
        snapshot_seq: u64,
        xlsx: String,
        log: Vec<Logged>,
        last_edits: Vec<LastEdit>,
        peers: Vec<Peer>,
        /// [`sha256_hex`] of the decoded snapshot, so a damaged download is never opened as the
        /// workbook. Empty from servers older than this field.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        sha256: String,
    },
    Patched {
        book: String,
        seq: u64,
        time: i64,
        user: String,
        #[serde(default)]
        origin: Option<String>,
        patch: WbPatch,
        /// Cells this edit changed after someone else had changed them since the editor last
        /// saw the workbook. The edit is applied (the later one wins); both people are told.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        conflicts: Vec<Conflict>,
    },
    /// The server could not take a patch; the client reloads the workbook.
    Rejected {
        book: String,
        cseq: u64,
        reason: String,
    },
    /// A guarded tracker column turned down (or corrected) cells of the person's edit
    /// (`tracker.rs`). The rest of the edit was ordered as usual; the replica puts its view back
    /// to what the server holds. `dropped`: nothing was left of the edit, so it was not ordered.
    Refused {
        book: String,
        cseq: u64,
        #[serde(default)]
        dropped: bool,
        #[serde(default)]
        refused: Vec<crate::tracker::Refusal>,
        /// Cells stored in the list's spelling instead of the one typed.
        #[serde(default)]
        adjusted: usize,
    },
    PeerMoved {
        book: String,
        peer: Peer,
    },
    PeerLeft {
        book: String,
        conn: u64,
    },
    History {
        book: String,
        changes: Vec<Change>,
    },
    WhatMoved {
        book: String,
        moved: crate::moved::Moved,
    },
    Versions {
        book: String,
        versions: Vec<VersionInfo>,
    },
    Version {
        book: String,
        version: String,
        xlsx: String,
    },
    /// The workbook was replaced (a version restored): reopen it.
    Reload {
        book: String,
        reason: String,
    },
    /// The workbook was deleted, or its sharing stopped (`by`: who, as a display name).
    BookGone {
        book: String,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        stopped: bool,
    },
    Notice {
        notice: Notice,
    },
    Templates {
        templates: Vec<TemplateInfo>,
    },
    /// The office's Quality Check profiles (after `ListQcProfiles`, and whenever one changes).
    QcProfiles {
        profiles: Vec<QcProfile>,
    },
    /// After `BooksForProject`.
    ProjectBooks {
        project: String,
        books: Vec<BookInfo>,
    },
    /// Everyone on the server (after `ListPeople`, and whenever who is here changes).
    People {
        people: Vec<PersonInfo>,
    },
    /// The person's own assignments, open ones first.
    Assigned {
        items: Vec<Assignment>,
    },
    /// The person's own watched items.
    Watches {
        items: Vec<WatchInfo>,
    },
    /// The My trackers start page for the person (`mytrackers.rs`).
    MyTrackers {
        summary: MyTrackers,
    },
    Rules {
        book: String,
        rules: Vec<Rule>,
    },
    /// The person's morning digest setting.
    Digest {
        enabled: bool,
        time: String,
    },
    Template {
        info: TemplateInfo,
        xlsx: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        sha256: String,
    },
    /// Sent after `CheckUpdate`, and to everyone when the server gets a newer version. `None`:
    /// the app is up to date.
    Update {
        update: Option<UpdateInfo>,
        /// The asking app's own version as the server knows it (its status and note).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current: Option<UpdateInfo>,
        /// Older versions it can roll back to, newest first (none blocked).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        older: Vec<UpdateInfo>,
        /// `prompt`, `auto` or `manual` (the administrator's update policy).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        policy: String,
    },
    /// The installer, base64.
    UpdateFile {
        info: UpdateInfo,
        data: String,
    },
    Ok {
        what: String,
    },
    Error {
        message: String,
        /// The shared workbook the refused request concerned, when the server knows it: its id,
        /// or for `CreateBook` the name asked for. Absent from servers older than this field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        book: Option<String>,
    },
    Pong,
}

pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    let (flag, body) = if body.len() > COMPRESS_OVER {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::with_capacity(body.len() / 4), flate2::Compression::fast());
        enc.write_all(&body)?;
        (1u8, enc.finish()?)
    } else {
        (0u8, body)
    };
    if body.len() > MAX_FRAME {
        return Err(Error::Protocol("message too large".into()));
    }
    let len = u32::try_from(body.len()).map_err(|_| Error::Protocol("message too large".into()))?;
    let mut buf = Vec::with_capacity(body.len() + 5);
    buf.extend_from_slice(&len.to_be_bytes());
    buf.push(flag);
    buf.extend_from_slice(&body);
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}

pub fn read_frame<R: Read, T: for<'de> Deserialize<'de>>(r: &mut R) -> Result<T> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if len > MAX_FRAME {
        return Err(Error::Protocol(format!("frame of {len} bytes refused")));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let body = if head[4] == 1 {
        let mut out = Vec::new();
        flate2::read::DeflateDecoder::new(body.as_slice()).take(MAX_FRAME as u64 * 4).read_to_end(&mut out)?;
        out
    } else {
        body
    };
    Ok(serde_json::from_slice(&body)?)
}

pub fn b64(bytes: &[u8]) -> String {
    gridcraft_engine::io::base64_encode(bytes)
}

pub fn unb64(s: &str) -> Result<Vec<u8>> {
    gridcraft_engine::io::base64_decode(s).ok_or_else(|| Error::Protocol("bad base64".into()))
}

/// SHA-256 of `bytes` in lower-case hex: the integrity check on workbook uploads and downloads.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    crate::auth::hex(&sha2::Sha256::digest(bytes))
}

/// Decodes a workbook sent as base64 and checks it against its SHA-256 (when one was sent).
pub fn unb64_checked(s: &str, sha256: &str) -> Result<Vec<u8>> {
    let bytes = unb64(s)?;
    if !sha256.is_empty() && !sha256_hex(&bytes).eq_ignore_ascii_case(sha256) {
        return Err(Error::Protocol("the workbook arrived damaged (its checksum does not match)".into()));
    }
    Ok(bytes)
}

/// Distinct, readable colours for people's cursors.
pub const PALETTE: [[u8; 3]; 12] = [
    [0x1f, 0x77, 0xb4],
    [0xd6, 0x27, 0x28],
    [0x2c, 0xa0, 0x2c],
    [0x94, 0x67, 0xbd],
    [0xff, 0x7f, 0x0e],
    [0x17, 0xbe, 0xcf],
    [0x8c, 0x56, 0x4b],
    [0xe3, 0x77, 0xc2],
    [0x7f, 0x7f, 0x00],
    [0x00, 0x6d, 0x77],
    [0xb0, 0x3a, 0x2e],
    [0x3b, 0x4c, 0xc0],
];

/// The client sequence number in `origin` when the edit came from `instance`.
pub fn own_cseq(origin: Option<&str>, instance: &str) -> Option<u64> {
    let (inst, c) = origin?.rsplit_once(':')?;
    (inst == instance).then(|| c.parse().ok()).flatten()
}

/// Compares dotted version numbers ("0.12.10" > "0.12.9"); a pre-release tag sorts before the release.
pub fn version_newer(candidate: &str, current: &str) -> bool {
    fn parts(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match v.split_once('-') {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    }
    let (a, apre) = parts(candidate);
    let (b, bpre) = parts(current);
    let n = a.len().max(b.len());
    for i in 0..n {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    bpre && !apre
}
