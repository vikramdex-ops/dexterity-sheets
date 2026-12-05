# Dexterity Sheets UI audit

> **Audited:** 2026-10-28 · **Build:** `main` at `40e3b3d9` (dev profile); fixes in `07a0f893`, `40e3b3d9`, `1f780550` · **Rule:** `RULES.md`
> §1.3, "every screen is real"

Every screen of the app and of the Server Manager was opened and looked at, to find controls that
do nothing, placeholder or "coming soon" text, dummy data, dead ends, and UI that is needed but
missing. Kept current: a change that adds or alters a screen updates its row.

## How it was checked

| Method | What it covers | Re-run |
|---|---|---|
| Control channel driver | Opens each ribbon tab, Backstage page, dialog and task pane in a running app (`--sample sales --control`), reads `ui.inspect`, saves a screenshot of each; the screenshots were then looked at one by one | `python -I D:\GridCraft\ui-audit\drive.py target\debug <out>` (kept outside the repository) |
| Offscreen snapshots | The new ribbon controls, Focus Cell and validation circles with real data | `cargo run -p gridcraft-ui-egui --example snapshot -- --sample sales --tab Data --cmd 'data.circleInvalid={}' out.png` |
| Server Manager `--shot` | Server, People and devices, App updates, Backup and restore, and the dashboard (Installed versions, Releases, Feedback, System health, Feature adoption) with example files, on a throw-away data folder | `python packaging/dexterity/tests/server_manager_shots.py target/release <out>` plus `--shot backup` |
| Static scans | Placeholder wording in shipped UI strings; ribbon buttons whose click is never handled; engine dialog requests the UI does not know; commands fired from controls whose result is thrown away | `docs_check.py` (placeholder words); the scans are described in the findings below |
| UI tests | Each fix below has a test in `crates/ui-egui/tests/it/dex_parity.rs`; key tips are regenerated and tested (`cargo xtask keytips`) | `cargo test -p gridcraft-ui-egui --test it dex_parity` |

Not driven by hand this round: right-click context menus, the status bar's own menus and the
sheet-tab menu (covered by upstream's UI tests, `context_menu_stays_open.rs`, `tabs` tests), the
Draw tab's pen strokes, and printing to a real printer.

## Findings and fixes

| Screen | Checked | Found | Fixed |
|---|---|---|---|
| Ribbon: Home, Insert, Draw, Page Layout, Formulas, Data, Review, View, Automate | each tab opened and photographed; every button's click handled (scan of `ribbon/*.rs`) | no dead buttons; no placeholder text | — |
| Data ▸ Data Validation ▸ Circle Invalid Data | run on a sheet with invalid values | **dead**: the command found the cells but nothing was drawn | `07a0f893`: red circles drawn, cleared when the value is corrected; Clear Validation Circles added |
| Formulas ▸ Formula Auditing ▸ Remove Arrows | menu | only "remove all"; Excel's precedent / dependent variants missing | `07a0f893`: split button with all three |
| Data ▸ Outline | buttons | Auto Outline and Clear Outline reserved but missing | `07a0f893` |
| View ▸ Show | buttons | Focus Cell missing | `07a0f893`; replaced by Highlight Row/Column (also in the status bar, Ctrl+Alt+H) |
| Command search (title bar, Automate) and Alt, Q | opened from the key tip | the Q key tip was reserved, silent | `40e3b3d9`: opens the search |
| Conditional Formatting from the command search or a key tip | run with no rule | **dead**: the engine asked for a "newFormattingRule" dialog the UI did not have | `1f780550`: opens New Formatting Rule |
| Conditional Formatting Rules Manager | dialog | could only reorder and delete; no way to add a rule from it | `1f780550`: New Rule… button (Edit Rule: see "Left") |
| Workbook Statistics, Check Accessibility, Error Checking, Evaluate Formula | dialogs | showed the command's raw JSON (`[]`, `{"errors": []…}`, `null`) | `1f780550`: readable tables; Error Checking's cells and circular references are links to the cell; a clear line when there is nothing to show |
| Formulas ▸ Watch Window, Review ▸ Show Comments from the command search or key tips | run as commands | **dead from those entry points**: the pane opens only from the ribbon button | `1f780550`: the panes open from every entry point |
| Review ▸ Show Changes | key tip R, G and the command | reserved, silent | `07a0f893`: opens Edit History |
| Other dialogs (59 in all: Format Cells, Find and Replace, Go To / Go To Special, Sort, Advanced Filter, Data Validation, Text to Columns, Remove Duplicates, Subtotal, Goal Seek, Solver, Forecast Sheet, Data Analysis, Name Manager, New Name, Paste Name, Paste Special, Insert / Delete cells, Row Height, Column Width, Standard Width, Rename / Move or Copy / Unhide sheet, Protect Sheet / Workbook, Allow Edit Ranges, Insert Hyperlink, Place Picture, Insert Chart, Sparklines, Series, Header & Footer, Page Setup, Zoom, Arrange Windows, Macros, Action Journal, Agent Control, About, Spelling, Insert Function, Calculated Field, Chart Title, Resize Table, Outline Settings) | each opened, photographed, read | real fields and buttons; disabled controls say why ("No names defined" in Paste Name) | — |
| Backstage: Home, New, Open, Shared, Info, Save As, Print, Export, Options, Account | each page opened and photographed | real; "No recent workbooks yet" is an honest empty state | — |
| Task panes: Edit History, Versions, Comments, Watch Window | opened | real; Edit History and Versions explain that they need a shared workbook | — |
| @mention suggestions (New Comment field, Comments pane replies, notes, the cell editor and formula bar) | opened by typing `@` | real: people from the office server's People list; says why nobody would be told when the workbook isn't shared; in a cell the list shows only once signed in and never in a formula | notes now mention people too |
| People, Assign To, Assigned to Me, Connect quick panel (Review tab; the Connect button at the left of the status bar) | `dex_features.rs` drives each through the window; not photographed yet | real: each says plainly when not signed in or the spreadsheet isn't shared; Assign is disabled until a person is picked, with the reason shown; Discuss in Connect is disabled outside a shared spreadsheet, with the reason shown | — |
| Server Manager: Dexterity Connect | not photographed yet (`--shot connect`) | real: tokens are made, shown once and revoked; the hub settings save, keep a saved token when left empty, and turn off; changes need administrator rights, with the reason shown | — |
| Server Manager: Server, People and devices, App updates, Backup and restore | `--shot` of each page, with and without an installed server and people (one PC waiting for approval, one revoked) | real; nothing to add or reset (people come from Windows sign-in), so the People page lists, approves, revokes and removes only; Start / Stop / Restart are disabled with the reason shown ("The server is not installed") | — |
| 2026-12-04 addition: Data › Cross-check with Report… (form, pairing grid, result window with In tracker only / In report only / Different, Export to sheet) | `dex_features.rs`-style tests of the engine commands (`keyed.rs`); window not photographed yet | real; Read headers and Compare are disabled with the reason until the range, file and key are given; refusals (blank or repeated key) show the rows | — |
| 2026-12-04 addition: Review › Changes Since Issue (form with baseline picker, key column and Δ option; result window with Added / Removed / Changed cells, Go to cell, possibly renamed hints) and Review › Versions › Mark as issued… (dialog; Versions pane shows who and when) | `dex_features.rs` drives the form and result window over a saved file; `crates/collab/src/tests.rs` two clients mark and see an issued version; windows not photographed yet | real; Compare and Mark as issued are disabled with the reason (no baseline, no key, not shared, view-only, offline); refusals (blank or repeated key, baseline without the key column) show the rows | — |
| 2026-10-29 additions: Review › Compare Files and Quality Check, Formulas › Diagnostics and Explain Error, Share…, Notifications, Quality Check results | release build driven over the control channel and photographed (Review and Formulas ribbons, Quality Check results with cell links, the Share dialog signed out) | real; Share is disabled with the reason when not signed in; the result windows say so when nothing is found | the windows drew only in a focused window, so they never showed with the app in the background: now the main window draws them then |
| 2026-11-19 office-suite links: Share › Discuss This Row in Connect…, cell menu (Copy Link to This Cell, Discuss This Row, Add Note for This Row, Find in Sleuth, Open in Project Opener, Open Link in …), status bar Notes, the notes pane | each item checked present only when its app is installed, and absent otherwise (`dex_suite.rs`); a build of this change was launched sandboxed (own APPDATA, LOCALAPPDATA, TEMP) and its status bar, cell menu (Connect detected) and notes pane photographed | real; items for apps that aren't installed are not shown; Notes is an outlined button (pressed while its pane is open), not status text, and explains on hover why a new, unsaved workbook has no notes yet; the pane's Save is disabled with "No changes to save" | — |
| 2026-11-14 addition: Share › Share to Dexterity Connect | unit test of the link it builds (`connect_share_links_carry_the_workbook`); not driven on Windows in this change | real; shown only for a shared spreadsheet; says so when the office messenger is not installed | — |
| 2026-11-20 addition: a teammate's typing, live in its cell (shared spreadsheets) | `lan_e2e.py` types in one window and checks the other sees each keystroke before Enter, and photographs it (`b-sees-a-typing.png`) | real: the text so far, a caret and the name tag in the person's colour; gone on Enter or Esc | — |
| 2026-12-04 addition: Data › Tracker Column… (dialog, also on a column's header menu), the shield and tooltip on guarded header cells, red refusal notes under cells, *Refused* lines in Edit History | not photographed yet; unit tests of the engine check, the server's refusal and the offline case (`crates/collab/src/tests/tracker.rs`) | real: every control acts; *Who may edit* is disabled with the reason shown while the workbook is not shared; the Guard button is disabled with the reason until the values or pattern are given | — |
| 2026-12-04 addition: Review › What Moved (window: period, counts per guarded Status column, rows with Go to cell, who and when, Export, the overdue rule) | not photographed yet; two-client tests of the server's counts, undo, before-guard and the export table (`crates/collab/src/tests/moved.rs`) | real: every control acts; Export is disabled while the answer is awaited; an unshared workbook gets the reason in the window | — |
| Not photographed yet: Templates, Automation rules, Recover Unsaved Work, What's New, Report a Problem, Roll Back, About's new lines | covered by their command tests and, for recovery, `recovery_e2e.py` with real app processes | — | — |
| Server Manager dashboard: Installed versions, Releases, Feedback, System health, Feature adoption | `--shot` of each page with example files and with an empty data folder | real; each page says plainly when nothing has been reported yet; Releases editing is disabled with "Needs administrator rights." when not run as administrator | — |

## Left, with the reason

| Screen | What | Why not now |
|---|---|---|
| Conditional Formatting Rules Manager | Edit Rule (change a rule in place) | the rule editor upstream is building (`cond_format_rules.rs`) would conflict; New Rule plus Delete covers it meanwhile |
| Notifications › Settings › Morning digest, and the digest in the Notifications panel (groups by person, Go to cell, Nudge) | not photographed yet; driven by `crates/ui-egui/tests/it/dex_features.rs` | real; the setting needs the office server (it says so when signed out); Nudge is greyed out with the reason when Dexterity Connect is not installed | the setting is edited in a collapsed Settings section of the panel |
| Page Setup dialog | margins only; page size, orientation, print titles and scaling are on the Page Layout tab rather than in the dialog | works through the ribbon; a full dialog is an upstream GridCraft item (`docs/ui-parity.md`) |
| Move or Copy | the position is typed as a number, not picked from a list of sheets | works; a list is an upstream item |
| Unhide (sheet) | opens even when no sheet is hidden (Excel greys it out) | harmless: OK with no sheet does nothing |
| Action Journal | lists commands as their ids and JSON | it is an automation tool for the Automate tab, meant to be copied into scripts |
| Insert ▸ Screenshot, Equation, WordArt, Object, SmartArt, Signature Line, Timeline | not offered | listed in `docs/dexterity-parity-audit.md` (low priority) |
| 2026-12-04 addition: Review › Quality Rules (rule editor: allowed combination and lookup rules against a table range, in this or another open workbook) and the table lines in the Quality Check results | not photographed yet; engine behaviour covered by the tests in `crates/engine/src/cmd/dex/quality.rs` | real; Run Quality Check is disabled with the reason shown until each rule is complete; Use selection is disabled when nothing is selected | — |
