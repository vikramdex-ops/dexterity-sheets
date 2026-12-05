# Shared workbooks on the office network

Dexterity Sheets lets several people edit the same workbook at the same time over the office
LAN. Any workbook can be shared from wherever it is saved (a folder on your PC, a project folder,
the network drive), and that file keeps everyone's edits. One PC runs **Dexterity Sheets
Server**, which passes edits between PCs and keeps the history. Each person's app connects to it
on its own, as their Windows account: nobody creates an account or types a password.

## What you get

- **Live editing.** Everyone sees everyone else's edits as they happen (typically well under a
  tenth of a second on a LAN). Other people's selected cells are outlined in their colour with
  their name; "(typing)" shows while they are editing a cell.
- **Named people only.** You are who Windows says you are (`DOMAIN\user`), on a PC the server
  knows. There is no anonymous or guest access. Every edit is stored with the person who made it.
- **Who changed what.** The status bar shows who last changed the active cell and when; click it
  (or Review › Edit History, also reached as Excel's Review › Show Changes) for the full history of that cell, or of the whole workbook,
  filterable by person: old value → new value, time, user.
- **Guarded tracker columns.** Data › Tracker Column… (also on a column's header menu) makes a
  column of a tracker take only what it is meant to hold: a status from a list (typed or taken
  from a range; typing `ifc` is stored as `IFC`), a date, a revision such as `0, A-Z, 1-99`, a
  person from the People list, a pattern such as `P12513-\w+-\d{4}`, or a number with its unit.
  *Who may edit* can be everyone, administrators or named people. The server checks every edit in
  the same step that orders it, so two people cannot both get past it. A refused edit goes back
  to what the cell held on every PC, the author sees a red note under the cell that names the
  rule, a pasted block applies what is valid and reports the rest once, and Edit History lists
  each refusal as *Refused*. Edits queued while offline are checked when they arrive and refused
  ones are reported to their author. One column per sheet can be the **Key column**: its values
  must be unique and filled, and the flag is refused, with the rows listed, while they are not.
  **Review › What Moved** (`review.whatMoved {from?, to?, export?}`) counts, per guarded Status
  column, the changes in a period (default: since Monday, this PC's week) from the server's audit
  file: `14 → IFC, 3 IFC → Open (reopened), 5 newly overdue`. Refused edits are not changes; an
  edit undone in the period shows as two. Each count lists its rows (cell, Key, who, when);
  changes made before the column was guarded are kept and marked *before guard* (for columns
  guarded with this version or later). *Newly overdue* needs a guarded Date column on the same
  sheet: a row whose date fell in the period and whose status is not the last value of the list.
  Export writes the rows into a new sheet. The server works it out per request and keeps the
  answer ten minutes per workbook and period; `Server::status_transitions(book, from, to)`
  is the function other features reuse. An unshared workbook gets a note that it needs sharing.
  The settings live in the workbook (hidden names, kept in the .xlsx), plus ordinary Data
  Validation so Excel shows the drop-downs; Excel ignores *who may edit*. In a workbook that is
  not shared the types are checked on your PC but *who may edit* is not enforced (there is no
  sign-in), and the dialog says so. Update every PC before relying on it: an older app does not
  understand the server's refusal and reloads the workbook. Commands: `tracker.setColumn`,
  `tracker.clearColumn`, `tracker.columns`. For features built on it, the engine and the server
  expose the sheet's Key column and the guarded Status-list columns with their allowed values
  (`gridcraft_engine::cmd::dex::tracker::{key_column, status_columns}`,
  `Server::{tracker_key_column, tracker_status_columns}`).
- **Nothing to save, nothing to lose.** Every edit is written to the server's disk (and flushed)
  before anyone else sees it. If the network drops, edits are kept and sent when it comes back
  (the status bar says "Offline · N edit(s) waiting"). Ctrl+S on a shared workbook keeps a named
  version on the server.
- **Versions.** The server keeps a version every hour while a workbook is being edited, whenever
  someone presses Save, on request (Review › Versions › Keep version), and before any restore.
  Any version can be opened as a separate copy or restored for everyone.
- **Issued versions.** Review › Versions › Mark as issued… keeps the workbook as it is now with a label
  such as *Rev B · IFC · 4 Dec*. The server records who marked it and when, and the Versions pane shows
  it to everyone; view-only accounts cannot mark one, and an automatic clean-up never removes it.
  Review › Changes Since Issue compares the sheet with an issued version (the newest unless you pick
  another) on a key column and lists the rows added, removed and changed with Go to cell. A workbook
  that is not shared is compared with a saved file instead. The comparison runs on your PC against a
  copy fetched from the server; nothing is locked. A key that changed shows as one removed and one added
  row with a "possibly renamed" hint when every other column matches, never as a change. *Also write a
  copy with a Δ column* makes a sheet copy marked New, Changed: <columns> or Deleted (rows removed since
  the baseline follow the last row), whose header states the baseline's label and time, for the client
  export. Commands: `versions.markIssued`, `versions.issued`, `review.changesSinceIssue`,
  `review.changesSinceIssueSheet`.
- **Projects.** A workbook can carry a project (job number, File › Info). The server keeps it in
  the shared workbook's metadata and can list the shared workbooks of one project; a change of the
  tag is recorded in the Edit History as a change to the whole workbook (the last one saved wins).
- **Dexterity One data.** A table from Dexterity One (Data › From Dexterity One) is part of the shared
  workbook. Each person refreshes it with their own Dexterity One token; the status bar shows who
  refreshed it last and when. Someone without rights keeps seeing the shared copy.
- **Undo is yours.** Undo takes back your own edits, never someone else's.
- **The status bar says where your edits are.** *Shared · saved on the server* only once the server has
  written every edit of yours to its disk; *saving N edit(s)* while they are on their way; *Offline · N
  edit(s) not on the server yet* while the connection is down (they are sent when it is back); *out of
  step, reloading* when the server refused an edit or this copy missed one and it is fetched again;
  *Sharing · uploading* for a workbook being shared, until the server's copy is back.
- **Two people, one cell, same moment.** The edit the server receives later is kept, on every PC alike,
  and both people are told who changed the cell and which value was kept. The replaced value stays in
  the cell's Edit History. Edits to different cells never conflict.
- **Roles.** `admin` (everything, including deleting any shared workbook), `editor` (edit, create,
  share; delete only their own workbooks), `viewer` (read only).
- **Who may open it.** Share › Share… (or Who has access…) chooses: **everyone at the office**
  or **specific people**, each as an **Editor** or a **Viewer**; an optional end date after which
  only the creator and administrators can open it; and whether viewers may save a copy or export
  it. The server checks access on every open and every edit; a person removed while it is open
  sees it close. A view-only account never edits, whatever a workbook allows. "Allow downloading"
  is enforced by the app (Save As and Export are refused for a viewer); nothing stops someone
  copying cells by hand or taking a screenshot.
- **Dexterity Connect.** Share › Share to Dexterity Connect (Windows, shared spreadsheets) opens the
  office messenger's share dialog (`dexconnect://share?…`) with the spreadsheet's name and its
  `dexterity://` link filled in; the person picks who it is for and sends it there, where the link
  shows as an "Open in Dexterity Sheets" chip. Only that scheme is handed to Windows
  (`collab.shareToConnect`, `{open?: false}` returns the link without opening anything); if the
  messenger is not installed, the message says so.
- **Links.** Share › Copy link gives `dexterity://open/<server>/<id>`: paste it in a chat or an
  e-mail; clicking it opens the workbook in Dexterity Sheets (installed with the app), which
  checks the reader's own access, so the link itself grants nothing. A second copy of the app hands
  the link to the one already running. In a browser, `http://<server>:47810/open/<id>` opens the
  app or offers the installer from the office server (plain HTTP on the office network; it names
  no workbook). Links work whether the workbook was shared from a PC's own disk or from a network
  drive: the content comes from the office server, so the reader needs no access to the folder.
- **Notifications.** Windows tells you, under the Dexterity Sheets name and icon, when a
  spreadsheet is shared with you (with your permission), when your access changes or is removed,
  when others changed a shared spreadsheet while you were away (one summary per workbook at
  sign-in, never one per edit), when a new version is ready, and when unsaved work can be
  recovered. Clicking one opens the spreadsheet. Notices for someone who is not signed in wait on
  the server (`notices/<user>.jsonl`). The status bar's **Notifications** lists them; its
  settings turn notifications off, pick the kinds, mute single workbooks, or collect them into one
  summary an hour.
- **Morning digest.** Notifications › Settings › **Morning digest** (off by default, per person,
  kept on the server in `digest.json`) sends one notice a day at the time you choose (default
  09:30 on the **office server's clock**, which the setting says). It lists what is overdue:
  assigned cells (due date before today, not done) in the workbooks you created or assigned from,
  plus the "overdue items" step of the automation rules of workbooks you created, grouped by
  assignee (rule findings, which belong to nobody, are listed last), each with **Go to cell**. No
  notice when nothing is overdue. The server records the day before it sends, so a restart never
  sends a second one; turning it on after the day's time has passed starts the next morning. Each
  group has **Nudge**, which opens Dexterity Connect's share dialog (`dexconnect://share?...`)
  with that person's list and a link to their first cell; nothing is sent until you press Share
  in Connect. Without Connect on the PC, Nudge is greyed out and says why. Commands:
  `collab.digest` (`{enabled?, time?}`), `collab.nudge` (`{user, open?: false}` returns the link
  without opening it).
- **People.** Review › People lists everyone on the office server: the name they chose, their
  Windows account, their colour, online or offline, and the shared spreadsheets they have open
  (only those you may open yourself; nobody sees anyone's devices or keys). The server sends the
  list at sign-in and again whenever someone comes, goes, opens or closes a spreadsheet. It is
  also the list @mentions and Assign To pick from.
- **@mentions.** Typing `@` in a comment (Review › New Comment), a reply in the Comments pane, a
  note, or the text of a cell (in the cell or the formula bar; never in a formula) lists the people
  on the office server; picking one writes `@Display Name` (↑/↓, Enter or Tab, or a click; Esc
  closes the list). Mentions are plain text, so they survive saving as .xlsx. The
  server finds mentions that are new in an edit (a new comment, reply or note, a cell whose text
  names someone, or a name added to an edited one; moving, copying, resolving or deleting tells
  nobody again) and sends each person a
  notice with the sheet, cell and text (`crates/collab/src/mention.rs`). Clicking it (or the
  notification's **Go to cell**) opens
  the workbook at that cell with the Comments pane, through a link that carries the cell:
  `dexterity://open/<server>/<id>?at=<sheet>!<cell>`. Someone signed out is told at sign-in.
  Nobody hears about their own comment, and a person who can't open the workbook is not told:
  the author gets a notice naming them instead, so they can share it. Mentions only reach people
  from a shared workbook; in one that isn't shared, the suggestion list says nobody will be told.
  Each mention is also kept for the person in `mentions/<user>.jsonl` (the newest 500 to 1,000),
  which the read API below answers from.
- **Assign To.** Review › Assign To gives the selected cell or range of a shared workbook to
  someone (anyone who may edit it may assign; the person must be able to open it), with an
  optional due date (YYYY-MM-DD), a note of what to do and a status (open or done). The server
  keeps them in `books/<id>/assignments.json`. The person gets a notice and a Windows notification
  with **Go to cell**; **Review › Assigned to Me** lists their items in every shared workbook
  (open first, overdue in red) with Go to cell and Mark done (or Reopen). Whoever assigned it is
  told when it is done. Only the assignee, who assigned it, the workbook's creator or an
  administrator changes its status.
- **Watch a row.** Right-click a row of a shared tracker › **Watch this item** (the menu item is
  disabled, with the reason, when the sheet has no Key column: set one in Data › Tracker Column).
  The server keeps `watches/<user>.json` (workbook id, sheet, the item's Key value) and indexes
  the watches by workbook. In the step that orders each edit, where mentions are found, it looks
  up each watched key in the workbook before and after the edit, only for sheets that have a watch
  and that the edit touches, and compares the row with itself, so a sort (the row only moved)
  says nothing. Someone else changing the row sends one notice per edit,
  `Line 6"-P-1023 · Status Open → IFC by Anita`, with **Go to cell**; your own edits never notify;
  an offline watcher gets it at the next sign-in (`notices/<user>.jsonl`). A changed Key value is
  itself notified and the watch follows it; a deleted row (or sheet) is one "item removed" notice
  and the watch ends. A person who can no longer open the workbook is told nothing and the list
  shows the watch as "no longer accessible" (it resumes if access returns). Anyone who may open
  the workbook may watch; up to 500 items each. **Review › Watched items** lists them with Go to
  item and Unwatch. Commands: `watch.add {sheet?, key?}` (the active row by default),
  `watch.remove`, `watch.list`. The notices are kind "Watched items" in the Notification
  settings and follow the hourly summary and mute.
- **My trackers.** File › Home shows **My trackers** above Recent: four cards the server builds
  for the signed-in person on request (`ClientMsg::MyTrackers` → `ServerMsg::MyTrackers`,
  `mytrackers.rs`), cached per person for a minute and cleared for that person when they open a
  workbook. (a) Their open assignments due within seven days or overdue, the Assigned to Me list
  narrowed. (b) Watched items other people changed since the person last opened the workbook: the
  server keeps no history of its watch notices, so this is read from the workbook's edit history
  (`audit.jsonl`) at the item's row found by its Key value now (a row moved by a sort since the
  edit may not match). (c) The last Quality Check (`qc-last.json`) of workbooks they created.
  (d) Workbooks they have opened with the number of edits by others since: `opens/<user>.json`
  holds when each was last opened, and the count is the history lines by other people after that
  time, without ones a guarded column refused: it equals Edit History by others for the same
  period. Only workbooks the person may open appear. Every line carries the workbook, sheet and
  cell, so it opens there; a card holds 50 lines and says "+N more" (Assigned to Me, Watched
  items). Signed out, the page says so and links to File › Shared; a person with nothing to show
  gets one line instead of four empty cards. **Open My trackers at start-up** (off by default, kept
  in `%APPDATA%\Dexterity Sheets\updates.json` with the other Dexterity settings). Command:
  `home.myTrackers {show?, refresh?}` returns `{signedIn, summary}`. Out of scope: the management
  view (Dexterity One). Budget: `my_trackers_40_ms` in `perf-budget.json`, checked by the
  in-process test `forty_summaries_stay_inside_the_budget`.
- **Connect quick panel.** The **Connect** button at the left of the status bar (with the number
  of open assignments) shows your recent mentions and assignments with Go to cell, opens People
  and Assigned to Me, and has **Discuss in Connect**: it opens Dexterity Connect's share dialog
  (`dexconnect://share?from=Dexterity%20Sheets&title=<book>&text=<Sheet>!<Cell> in <book>&link=<link>`)
  with a `dexterity://open/<server>/<id>?at=<Sheet>!<Cell>` link to the current cell. Nothing is
  sent until you press Share in Connect.
- **Templates.** File › New lists the office's approved templates (from the server's
  `templates/` folder) and your own (`%APPDATA%\Dexterity Sheets\Templates`). Creating from a
  template makes a new, unsaved copy; a template's next version never changes it. Administrators
  publish (Templates window › Save as template › Office library), give a category, a description
  and optionally what it is required for and a default Quality Check profile, and remove
  templates (kept in `trash/templates`).
- **Quality Check profiles.** Administrators publish named lists of checks (Quality Check ›
  Manage profiles › Office library); everyone can run them. They are in the server's
  `qc-profiles/` folder, each publish of a name is its next version, and removed ones are kept in
  `trash/qc-profiles`. A shared workbook made from a template with a default profile runs that
  profile when an automation rule runs a quality check.
- **Automation rules.** Share › Automation rules… on a shared workbook (its creator or an
  administrator). The server keeps them in `books/<id>/automation.json` and runs them itself:
  on a schedule (every day or one weekday, at a time on the server's clock, checked every half
  minute) or when a cell in a column of the first sheet becomes a value. Steps: Quality Check,
  overdue items (a date column past today while a status column is not the "done" value), a
  report (a new shared workbook only the notified people and the creator can open), a completion
  time written in the changed row (an edit by "automation", which never triggers rules), and
  notifying people. Run now tries a rule at once.
- **Share a file from where it is.** Open it and click Share › Share…. The file is
  not moved: the sharer's app saves everyone's edits into it about a second after each change
  (Ctrl+S saves at once and keeps a version), so the file in the folder is always the team's
  latest. `.xlsx`, `.xlsm`, `.csv` and `.tsv` are written back; an `.xls` or `.ods` can be shared
  but is left untouched (Save As .xlsx keeps the edits as a file).
- **Opening a shared file joins it.** Someone who opens the same file (the same path on the same
  PC, or the same file on a network share, whichever drive letter it is mapped to) joins the
  live workbook instead of editing a copy. The sharer reopening their file rejoins it and the
  file catches up with what the team did meanwhile.
- **Stop sharing.** Share › Stop sharing (keep my file) writes every edit to the file and ends
  the sharing; the server's copy goes to its trash folder, and everyone else is told and keeps a
  copy in their window.
- **Your file is never overwritten by surprise.** If another program saves over a shared file,
  the app stops writing to it and says so; everyone's edits stay in the shared workbook. The
  app remembers what it last wrote (`%APPDATA%\Dexterity Sheets\linked-files.json`), so a file
  changed while it was closed is not replaced on rejoining either: both are opened side by side.
- **Excel files in and out.** Use File › Save As to send an .xlsx copy to a client.

## Setting up the server (once, by IT)

No commands are needed; anyone comfortable installing a program can do it.

1. Pick an always-on PC on the office network. Download **`DexSheetsServer-Setup.exe`** from the
   latest release and run it (Windows asks for administrator rights once). It installs:
   - the server as the Windows service **Dexterity Sheets Server**: starts with Windows, runs in
     the background without anyone signed in, and restarts itself if it ever stops;
   - Windows Firewall rules for TCP 47810 (workbooks), TCP 47812 (the read API for Dexterity
     Connect, below) and UDP 47811 (finding the server), for the Domain and Private profiles only,
     never Public;
   - the **Dexterity Sheets Server Manager** (Start menu), which opens when setup finishes;
   - the data folder `C:\ProgramData\Dexterity Sheets\Server`, readable only by SYSTEM and
     Administrators because it holds the people and their PCs' device keys.
   An older script-based install (`Install-Server.ps1`) is replaced cleanly, data included.
2. There are no accounts to create. Open Dexterity Sheets on your own PC first: the first person
   to connect to a new server becomes its administrator. Everyone after that is an editor until
   an administrator changes their role.
3. When someone uses a second PC (a laptop, a new desktop), that PC waits for approval. Their app
   shows "Waiting for an administrator to approve this PC — device code ABCD-EFGH"; the Server
   Manager's **People and devices** page lists it, highlighted. Approve it when the person tells
   you the same code. Revoke a PC that is lost, sold or no longer theirs: it is disconnected within
   half a minute and can't connect again.
4. Keep backups: **Backup and restore › Back up** writes one `.zip` with everything. Restoring
   stops the server for a moment and keeps the data it replaces beside it.

The Server Manager also starts, stops and restarts the server, shows its log, the addresses
teammates can type, the firewall state (with a button to open it), lists everyone who has
connected with their PCs (device code, PC name, last seen; approved, waiting or revoked), changes
roles, approves and revokes PCs, removes people (never the last administrator), and manages app
updates (below). Unattended installs: `DexSheetsServer-Setup.exe /quiet` or
`msiexec /i DexSheetsServer-<version>-x64.msi /qn`; setup asks for no account. The same people
commands are available for scripts: `DexSheetsServer.exe profile list`,
`profile role DOMAIN\user admin|editor|viewer` (also before the person has connected),
`profile approve CODE`, `profile revoke CODE` and `profile remove DOMAIN\user` (run `--help`).
A running server applies them within half a minute.

**Moving from user names and passwords.** A server that had accounts (`users.json`) carries them
over at its first start with this version and keeps the old file as `users.json.bak`. Each old
account passes, with its name, role, colour, workbooks, access lists and waiting notices, to the
first Windows account with the same user name that connects (any domain, any case: `vikram`
becomes `DDS\Vikram`). A disabled account stays out. **An administrator's account is not taken
over by name alone:** any domain's account with that user name would match it, so that person's
PC waits for approval (the app shows its device code) and signs in as the administrator only
once it is approved. Approve it in the Server Manager's **People and devices** on the server PC,
which edits `profiles.json` directly and so works even when no administrator is signed in (the
Server page says an administrator is waiting), or from another administrator's app. Refuse it if
the code does not match, and remove that person. Carried-over editors and viewers are let in at
once, as before. Until then the Server Manager lists them
under *Carried over from the old accounts list*. Apps older than this version can't sign in any
more: they are told "This server needs Dexterity Sheets X.Y.Z or newer — update from Help ›
Updates", and Help › Updates still brings them the new version from the server.

### What is on the server's disk

```
profiles.json                 people (Windows account, name shown, role, colour) and their PCs'
                              public device keys, codes and approval; no passwords
users.json.bak                an older server's accounts list, kept after it was carried over
server.log                    sign-ins, workbooks opened/created/deleted, errors
books/<id>/book.json          name, creator, dates
books/<id>/snapshot-<n>.xlsx  the workbook as of edit n (ordinary .xlsx files Excel opens)
books/<id>/log.jsonl          every edit, in order (replayed after the newest snapshot)
books/<id>/audit.jsonl        one line per changed cell: who, when, old → new
books/<id>/versions/*.xlsx    kept versions (ordinary .xlsx files)
books/<id>/automation.json    the workbook's automation rules
books/<id>/assignments.json   cells and ranges assigned to people (due date, open or done)
mentions/<user>.jsonl         where each person was mentioned (the read API's answers)
api-tokens.json               read-API tokens: name, dates and SHA-256 only, never the token
connect.json                  the Dexterity Connect hub, its integration token and certificate
connect-outbox.json           notices waiting to be posted to Connect
trash/                        deleted workbooks
updates/                      app installers offered to the PCs, their notes, releases.json
update-source.json            where new versions are fetched from (absent = the official releases)
templates/                    the office's approved templates
qc-profiles/                  the office's Quality Check profiles (one file each)
notices/<user>.jsonl          notifications waiting for people who were offline
clients.json  feedback/  health.jsonl  adoption.json   the Server Manager's dashboard data
```

### App updates and releases

- From the moment it runs, the server fetches each new release of Dexterity Sheets from the
  official GitHub releases (`vikramdex-ops/dexterity-sheets`), checks it against the release's
  checksums and puts the installer in `updates/`. Every connected app hears of it at once (and asks
  every four hours); the status bar shows **Update to X.Y.Z**. The Server Manager's **App updates**
  page changes the repository (a private one needs a token), turns fetching off, or takes an
  `.msi` added by hand for a server without internet.
- **Releases** (Server Manager › Dashboard) gives each version a channel (stable or testing) and a
  status (OK, known issue, deprecated, blocked) with a note, and sets the policy: **Offer** (the
  default), **Install on their own** when nothing is unsaved, or **Never offer** (people use
  Automate › Check for Updates). `docs/dexterity-admin-data.md` has the file formats.
- A PC that is not connected to any server reads the GitHub releases page itself: a few seconds
  after it starts, once a day, and on Check for Updates. Only that repository is read and every
  download is checksummed; the switch is in the updates dialog.
- **Roll back**: Automate › Roll Back Version lists the earlier versions the server holds and those
  on the releases page; installing one never touches workbooks, shared workbooks or their versions.

### Dexterity Connect

Server Manager › **Dexterity Connect** has two optional parts.

**Read access for Connect (Nib).** *Make a token* shows a new token once (copy it into Connect:
Control room › Integrations › Dexterity Sheets, then Test); the server keeps only its SHA-256 in
`api-tokens.json`. *Revoke* stops a token at once. The read-only API answers plain HTTP with JSON
on TCP **47812** (all interfaces; the installer's firewall rule opens it for the office network;
`DEXSHEETS_API_PORT` moves it), with `Authorization: Bearer <token>` on every request:

| Request | Answer |
| --- | --- |
| `GET /api/v1/health` | `{name, version}` |
| `GET /api/v1/people/{user}/assigned` | `[{book, sheet, cell, title, status, due, link}]` (`due` is `YYYY-MM-DD` or null; `status` open or done) |
| `GET /api/v1/people/{user}/mentions?since=<ISO 8601 or ms>` | `[{book, sheet, cell, from, text, at, link}]` (`at` in ISO 8601, oldest first) |
| `GET /api/v1/books` | `[{id, name, sharer, online: [user], link}]` |
| `GET /api/v1/trackers?project=<job>` | `{project, at, books: [{id, name, link, sharer, lastChange, statusColumns: [{sheet, column, counts: {value: n}}], overdue, qc: {at, profile, findings} or null}], restricted}` |

`{user}` is `DOMAIN\user` URL-encoded (`dex%5Cpriya`), matched without regard to case; someone the
server doesn't know gets `[]`. `book` is the workbook's name, `from` the name the mentioning person
shows, `sharer` and `online` Windows accounts. `link` is
`dexterity://open/<server>:<port>/<id>?at=<Sheet>!<Cell>` (the server's computer name and
workbook port). A missing or refused token gets `401`, any other path `404`, a `since` that is not
a time `400`. Requests are read with hard limits (16 KB of headers, no body, 5 seconds), on one
thread per connection, at most 32 at once (`503` past that); at most 500 rows per answer.

**Tracker roll-up for Dexterity One.** `GET /api/v1/trackers?project=P12513` is what Dexterity One's
project card reads. It lists the shared workbooks tagged with that project (File > Info, case and
spaces ignored), each with: `statusColumns`, one entry per guarded Status-list column with the
number of cells holding each allowed value (a value not on the list counts as `(other)`, blanks
are not counted); `overdue`, the open assignments in the workbook whose due date is before today;
`qc`, the last Quality Check a server automation rule ran on it (`at`, `profile` which is null
today, `findings`) or null when none has run; `lastChange`, when it was last edited (ms since
1970, or null). Counts are taken from the server's current copy and `at` stamps the moment.
A workbook limited to named people (or past its expiry date) is **not named**: it is only counted
in `restricted`, because a token names no person whose access could be judged. No cell value
leaves except those counts. No `project` gets `400`; a revoked token `401`; an untagged project
gives `books: []`. The same hard limits apply, and at most 500 workbooks are listed.

**Send notices to Connect.** With the hub's address (`https://<hub>:47900`), an integration token
from Connect (Control room › Integrations) and, for a hub with its own certificate, that
certificate's SHA-256 fingerprint, the server also sends each mention and assignment to the person
in Connect as a notice (`POST /api/bot/notify`, matched by Windows account), with the
`dexterity://…?at=` link in the text. It arrives in their conversation with Nib, Connect's companion,
marked **Dexterity Sheets** · Mention or Task (Connect writes that line itself). Each notice carries
its own key (`sheets:<id>`), so Connect shows it once however often the server sends it again. A hub
from before notices answers `404`; the same words then go as a Direct message
(`POST /api/bot/message`), and the server asks again on its next round, so nothing has to be changed
when the hub is updated. An administrator of Connect can switch *Notices through Nib* off for the
integration; they then arrive as Direct messages from it. The contract is Connect's
`docs/TOOL-NOTICES.md`. The server also keeps a **Sheets pulse** card on everyone's Pulse up to
date (`POST /api/bot/widget`, key `sheets-pulse`: workbooks, people connected, open and overdue
assignments, the busiest workbooks; sent when it changes and at least every five minutes). The
settings are in `connect.json` (readable only by SYSTEM and Administrators, like the rest of the
data folder; the token is never logged). With a fingerprint set, the server checks the hub's
certificate before the token is sent and sends nothing to a hub showing another one. Notices wait in
`connect-outbox.json` while the hub is away, refuses the token, asks the server to wait or could not
write the notice, and are tried again (from 30 seconds up to an hour apart; dropped after three days,
or at once when Connect knows nobody with that account). Posting runs on its own thread and never holds up the server. *Turn off* stops it
and forgets the token.

## Using it (everyone)

1. Open Dexterity Sheets. A moment after the window is up it connects by itself, as your Windows
   account, to the server it used last time, or to the only one on the network. Nothing to type.
2. If there are several servers, **File › Shared** (or Review › Shared Workbooks) lists them:
   click **Connect** beside yours (or type its computer name). The app remembers it.
3. File › Shared says "Signed in as *name* (*DOMAIN\user*) on *server*" and shows this PC's
   **device code**. Change the name others see there; **Change server** picks another one.
4. On a PC you haven't used with the server before, it shows "Waiting for an administrator to
   approve this PC — device code ABCD-EFGH". Tell your administrator the code; the app connects
   by itself once they approve it.
5. Open a workbook from the list, create a new one, or share the workbook you have open.

## Security notes

- There are no passwords to steal or reuse. Each PC makes its own Ed25519 key the first time
  (`%LOCALAPPDATA%\Dexterity Sheets\device-key`, protected with Windows data protection for the
  signed-in Windows user; if that is not available, a plain file in the same per-user folder, and
  the app's log says so). At sign-in the server sends a fresh challenge and the app signs it with
  that key; the private key never leaves the PC.
- A person's first PC is trusted the first time it connects; every further PC waits for an
  administrator, who compares its device code with the one the person reads out. The name comes
  from Windows (`USERDOMAIN\USERNAME`), so approve PCs, and make administrators, only for people
  you recognise.
- Workbook contents travel unencrypted on the LAN (like an SMB share without encryption). Do not
  expose port 47810 to the internet. Encrypting the link (TLS) is a possible follow-up.
- The read API (TCP 47812) is plain HTTP too: its token and its answers (names, workbook names,
  assignment and mention texts) cross the office network unencrypted. Keep it off the internet,
  give each consumer its own token and revoke one that may have leaked.
- An administrator account carried over from `users.json` is never adopted by user name alone:
  the PC waits for approval (see *Moving from user names and passwords*).
- The server delays its answer to every refused sign-in and logs it in `server.log`, as it does
  each PC waiting for approval.

## How it works (for maintainers)

Code: `crates/collab` (protocol, patches, client, server; `api.rs` the read API, `tasks.rs`
assignments and the mention log, `connect.rs` the Connect settings and outbox),
`crates/ui-egui/src/collab_ui.rs` (window integration; `dex_ui/people.rs` People, Assign To,
Assigned to Me and the Connect panel), `apps/gridcraft-server` (the server executable;
`connect.rs` posts to the hub).

- **Sharing a workbook.** Share first enters whatever is being typed in a cell, then uploads the
  workbook (.xlsx, with its SHA-256; the server refuses a damaged upload). The server writes it as
  `snapshot-0.xlsx` and sends its own copy back (with the snapshot's SHA-256, checked on arrival). The
  sharer's app compares that copy with what it uploaded, sheet by sheet and cell by cell (constants and
  formulas); only if nothing is missing does the shared workbook take the window's place, with anything
  typed meanwhile carried over as an edit. A download that is not a workbook is reported, never opened
  as a blank one. Regression tests: `crates/collab/src/tests.rs` (server files read back from disk, a
  second person, both-way edits, concurrent edits, a crash and restart, viewers, no sign-in) and the
  blank-share flow with real windows in `packaging/dexterity/tests/lan_e2e.py`.
- Each client compares its workbook with the last state it synchronised and sends the difference
  as a **patch** of absolute assignments: cells (value, formula, the style itself), top-level
  sheet and workbook fields (object fields such as column widths key by key), and the sheet list.
  Because patches are found by comparing workbooks, every way of changing a workbook (commands,
  paste, undo, fill, sort, the control channel) is shared without per-command code.
- The server gives every patch a sequence number, appends it to `log.jsonl` (fsync), records the
  audit lines, then broadcasts it. Each client shows "server state + its own unacknowledged
  patches", so all replicas converge on the server's order; a conflicting edit to the same cell
  is resolved last-writer-wins in that order. Each patch carries the sequence number the client had
  seen (`base`); a cell another client changed after it is reported as a conflict to both, in the
  broadcast edit itself.
- Remote patches are also applied to each client's undo/redo snapshots, so Undo never reverts
  someone else's edit.
- Values that are only recalculated are not attributed to anyone in the audit trail.
- A snapshot (.xlsx) is written every 300 edits and on version saves; the server's own copy is
  re-read from the snapshot so that "snapshot + later edits" is exactly what every client has.
