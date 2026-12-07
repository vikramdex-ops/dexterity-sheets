# Dexterity Sheets — ranked features and build specs (2026-12-04)

Inputs: `ground.md`, `interview.md` (6 rounds), `pool.md` (34 candidates → 24 kept after cuts). All four
bundles were picked: 13 specs below. Nothing here needs a paid licence, a cloud service or the internet.

Binding constraints for every spec (repo rules): every behaviour is an engine command usable from the CLI,
control channel and MCP (`AGENTS.md` rule 14); a Dexterity change inside a GridCraft-owned file is a hook
registered in `reapply_overlay.py` / `check_overlay.py` (`RULES.md` §2.1); `CHANGES.md`, README and docs in the
same PR (`RULES.md` §3); perf budgets (`RULES.md` §1.4); no placeholder UI (`RULES.md` §1.3); English strings
through i18n; clean-room vs Excel. Engineering rules (spec tables, weights) live in workbook data, never in code.

Ownership line (interview round 6): Dexterity One owns registers, CRS, transmittals, rule-of-credit progress,
EV, line list and MTO. Sheets reads that data and adds analysis; it never stores a second copy as truth.

## Ranking

| Rank | ID | Feature | Tier | V | R | F | E | Rk | Score | Flags | Why |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | C1 | Guarded tracker columns | Core | 5 | 4 | 5 | 3 | 3 | 14.0 | — | Stops drift at entry; base for P3, I2 |
| 2 | P4 | Overdue digest with Nudge | Pull | 3 | 3 | 4 | 5 | 4 | 11.9 | — | Reuses automation + Nib |
| 3 | P2 | Watch a row | Pull | 3 | 3 | 4 | 5 | 4 | 11.9 | — | Small, daily |
| 4 | I4 | Project tag | Integ. | 3 | 5 | 2 | 5 | 4 | 11.4 | — | Enabler for C9, I1, I2 |
| 5 | C8 | Quality Check profile library | Core | 3 | 3 | 3 | 5 | 4 | 11.2 | — | Stated gap, roadmap #11 |
| 6 | P1 | My trackers start page | Pull | 4 | 4 | 4 | 3 | 3 | 11.1 | — | Daily habit |
| 7 | I1 | Live Dexterity One data | Integ. | 5 | 4 | 4 | 1 | 3 | 10.4 | two apps | Kills re-keying |
| 8 | P3 | What moved this week | Pull | 4 | 3 | 3 | 3 | 4 | 9.9 | — | Needs C1 |
| 9 | C3 | Rule tables as data | Core | 5 | 3 | 4 | 3 | 2 | 9.8 | — | User pick R4 (override: kept high) |
| 10 | I2 | Sheets feeds Dex One roll-up | Integ. | 4 | 3 | 4 | 3 | 3 | 9.8 | two apps, mgmt-facing | Round 6 decision |
| 11 | C2 | Issued baselines + changed since last issue | Core | 5 | 3 | 3 | 3 | 3 | 9.6 | client-facing export | User pick R4 |
| 12 | C9 | Required template check | Core | 2 | 2 | 2 | 5 | 4 | 9.6 | — | Cheap; ship with C8 |
| 14 | C4 | Cross-check vs design report | Core | 4 | 3 | 3 | 3 | 3 | 8.9 | — | User pick R4; shares C2's keyed-diff engine |

Scores are judgement (rubric in the skill's `templates.md`); override any. Suggested build order by dependency:
**C1 → I4 → C8 + C9 → C3 → keyed-diff engine (C2, C4) → P2 → P4 → P3 → P1 → I2 → I1.** I1 last: it needs work in
Dexterity One first.

---

## Bundle 1 — Tracker foundation

### C1 Guarded tracker columns
**Problem / who / how often** — Free-form trackers drift (misspelt statuses, text in date columns, anyone
overwrites a status). Leads and doc control set it up; every editor of a shared tracker meets it, several times a day.

**Behaviour**
1. Select a header cell › Data › **Tracker Column…** (also on the column header menu). Pick a type: *Status list*
   (values typed or taken from a range), *Date*, *Revision* (pattern, e.g. `0, A–Z, 1–99`), *Person* (from People),
   *Pattern* (e.g. doc no `P12513-\w+-\d{4}`), *Number with unit*, or *Free*.
2. Optional **Who may edit**: everyone (default), roles (admin/editor), or named people from People.
3. Optional **Key column** flag (one per sheet; must be unique and non-blank). Used by C2, C4, P2, P3, I2.
4. Guarded header shows a small shield icon + tooltip listing type and editors. Column type also writes standard
   Data Validation so the in-cell drop-down and Circle Invalid Data work (existing).
5. Editing a guarded cell with a wrong value or without the right: the cell reverts, a red note under the cell says
   *"Status must be one of Open, In progress, IFC — refused by Tracker Column"* or *"Only Doc control may edit
   Status"*; nothing is silently dropped.
6. Commands: `tracker.setColumn {sheet, column, type, values?, pattern?, editors?, key?}`, `tracker.clearColumn`,
   `tracker.columns` (list).

**Data** — Definitions stored in the workbook as a Dexterity part (`customXml` style part kept on save; unmodelled
parts already survive, `crates/xlsx/src/passthrough.rs`) plus ordinary Data Validation. Excel opening the file
sees the drop-downs; it ignores editors. In a shared workbook the server holds a copy (`books/<id>/tracker.json`)
and enforces it. Existing trackers: nothing migrates; columns are guarded only when someone sets them.

**Edge cases** — Pasting a block over guarded cells: each refused cell reported once in one summary note, the rest
applied. Fill-down, sort, Remove Duplicates, Text to Columns, Find/Replace go through the same check. Inserting a
column left of a guarded one moves the guard with it. Key column with duplicates or blanks: key flag refused with
the offending rows listed. Unshared workbook: types checked locally; editors list not enforced (no identity) and
the dialog says so. Formulas in a guarded column: the computed value is checked; the formula itself is allowed only
for people who may edit.

**Multi-user LAN impact** — Enforcement is on the server, in the same step that orders edits, so two people cannot
both pass. Offline queued edits ("Offline · N edits waiting") are checked when they arrive; refused ones come back
as notes to their author with old/new values, never lost silently (kept in Edit History as *refused*). Older apps
during roll-out: the server still enforces; an old app sees its edit undone through the existing "out of step,
reloading" path — release note must say update all PCs. Server cost: one rule lookup per edited cell, negligible
at 40 users. Server down: unshared behaviour (local type checks only).

**Visibility** — Staff and leads.

**Acceptance checks**
1. Status column set to Open/In progress/IFC: typing `ifc` is accepted as `IFC` (case-insensitive match), typing `Done` is refused with the message naming allowed values.
2. Editors = Doc control: a different editor's edit to that column is refused on both PCs; Doc control's edit lands.
3. Paste of 100 rows with 3 bad statuses: 97 cells applied, one summary note lists the 3.
4. Offline edit to a guarded column made by a non-editor is refused on reconnect and reported to its author.
5. Save as .xlsx, open in Excel: drop-downs present, file opens without repair prompt; reopen in Sheets: guards intact.
6. Key flag on a column with a duplicate is refused and the duplicate rows are listed.
7. `tracker.setColumn` via `gridcraft-cli` produces the same guard as the dialog.

**Out of scope** — Status workflows (allowed transitions), approvals, per-row permissions, hiding columns from people.

**Money / external** — None.

### I4 Project tag
**Problem / who / how often** — Nothing rolls up per project without a project key. Set once per workbook,
automatically suggested.

**Behaviour** — File › Info shows **Project**: a suggestion from the folder path (job number pattern in the path) or
from Project Opener's `workspace.json` (already read, `docs/dexterity-suite.md`), with *Confirm* / *Change*.
Status bar shows the job number when set. Command `workbook.setProject {job}`; `workbook.project`.

**Data** — Stored in workbook properties (custom document property, visible in Excel). Server mirrors it in the
shared book's metadata.

**Edge cases** — No Project Opener and no number in the path: empty, no guess. Two candidate projects: list both,
none chosen. Workbook moved to another project folder: suggestion changes, stored tag does not until confirmed.

**Multi-user LAN impact** — Last writer wins, recorded in Edit History as a workbook-level edit. Old apps ignore the property.

**Visibility** — Staff; feeds management roll-up (I2).

**Acceptance checks**
1. Workbook under `…\P12513 As-built isometrics\…` suggests P12513; nothing is set until Confirm.
2. Path with two job numbers offers both and selects neither.
3. Tag survives save as .xlsx and reopening in Excel and Sheets.
4. Without Project Opener installed, suggestion still comes from the path.

**Out of scope** — Creating projects; validating the job number against Dex One (I1 may add this later).

**Money / external** — None.

### C8 Quality Check profile library (+ C9 Required template check)
**Problem / who / how often** — "Saved rule profiles are passed as `rules` (no profile library yet)" (roadmap #11);
"required template shown, not enforced" (roadmap #9). Leads weekly; doc control per project.

**Behaviour (C8)** — Review › Quality Check › **Profiles**: save current rules as a profile (name, description,
tracker type), personal or (admin) **Office library** on the server, versioned like templates. Run a profile on any
range. A template can name a default profile; trackers made from it run that profile from the Quality Check button
and from automation rules. Command `data.qualityCheck {profile}`; `qc.profiles`, `qc.saveProfile`.

**Behaviour (C9)** — When a workbook has a project tag (I4) and the office library marks a template *required for*
that tracker type, a workbook not created from it shows a yellow info bar *"This project's line-list trackers
should start from 'Line list v3' — Compare with template"*; Quality Check adds one finding. Never blocks editing.
Requires a stored *created from template X v N* property (written at File › New from template).

**Data** — Server `qc-profiles/` beside `templates/`, same versioning and trash; personal profiles in
`%APPDATA%\Dexterity Sheets\QcProfiles`. Template metadata gains `defaultProfile`.

**Edge cases** — Profile names a column the range lacks: that rule reported as *not run — column "Status" not
found*, others run. Library offline: personal profiles still work; office ones show *server not reachable*.
Old workbooks with no template record: C9 says *template unknown*, no finding.

**Multi-user LAN impact** — Profiles read-only for non-admins; publishing a new version never changes a running
check mid-way. 40 clients fetching the list: cached, refreshed on change notice.

**Visibility** — Staff and leads.

**Acceptance checks**
1. Save a profile, restart, run it on another workbook: same findings as the original explicit rules.
2. Admin publishes to Office library; another PC sees it within one refresh; a non-admin cannot publish (reason shown).
3. Profile with a missing column runs the other rules and reports the skipped one.
4. Template with default profile → new workbook → Quality Check runs that profile without choosing it.
5. C9: tagged workbook not from the required template shows the info bar and one finding; one created from it shows neither.

**Out of scope** — Enforcing templates; editing profiles by others in place.

**Money / external** — None.

### C3 Rule tables as data
**Problem / who / how often** — Spec and data rules (e.g. allowed Spec × Size × Rating; Service → insulation)
are checked from memory. Leads write the tables; checkers run them daily during checks.

**Behaviour** — A new Quality Check rule kind **Allowed combinations**: pick the tracker columns (Spec, Size,
Rating) and a rules table (any range or table, in this workbook, another open one, or an office-library workbook)
with matching headers. Each tracker row whose combination is absent from the table is a finding showing the row's
values and *"no row in Rules!A2:C400 with Spec=A1A, Size=6", Rating=600"*. Second kind **Lookup must equal**: column
X must equal the table's value for the row's key (Service → Insulation code). Blank tracker cells: reported as
*not checked — blank*, never as pass. Rules saved in profiles (C8).

**Data** — Reads only. Rule tables are ordinary sheets; the engine holds no engineering values.

**Edge cases** — Size written as `6"`, `6`, `150`: compared as text exactly unless the table declares a
normalisation column; mismatches are reported, not resolved. Duplicate table rows: fine. Table over 100k rows:
indexed once per run. Table in a workbook the person cannot open: rule not run, reason shown.

**Multi-user LAN impact** — Read-only; a table edited during a run is read once at start (stated in the result).

**Visibility** — Staff; findings may feed I2 counts.

**Acceptance checks**
1. Table with 3 allowed combinations; tracker with 5 rows, 2 not allowed: exactly 2 findings, each naming the table range.
2. Blank Rating cell: reported *not checked*, not as a pass or a failure.
3. Lookup rule flags a row whose insulation code differs from the table's, showing both values.
4. Result report shows the table range and the time it was read.
5. No engineering value appears in source code (review check).

**Out of scope** — Shipping office rule tables (they are written by leads); unit conversion; spec-break logic.

**Money / external** — None.

---

## Bundle 2 — Daily pull

### P2 Watch a row
**Problem / who / how often** — Leads follow a few critical items in big trackers. Daily.

**Behaviour** — Cell menu › **Watch this item** (needs a key column, C1). Any later change to that row by someone
else sends a notice: *"Line 6"-P-1023 · Status Open → IFC by Anita"* with **Go to cell**. Review › **Watched items**
lists them with Unwatch. Uses existing notification kinds settings, hourly summary and mute.

**Data** — Server `watches/<user>.json` (book id, sheet, key value). Watches follow the key, not the row number.

**Edge cases** — Row deleted: one notice *"item removed"*, watch ends. Key value changed: watch follows (key edit is
itself notified). Person loses access: watch dropped silently on the server, listed as *no longer accessible*.

**Multi-user LAN impact** — Server matches edits to watches at the same point mentions are detected; bounded by an
index per book. Offline watcher: notices wait (existing `notices/<user>.jsonl`).

**Visibility** — Staff.

**Acceptance checks**
1. Watch a row; another PC changes a cell in it: one notice with old → new and Go to cell.
2. Sort the sheet, then change the row: notice still arrives (key-based).
3. Own edits do not notify.
4. Muting the workbook stops the notices; hourly summary groups them.

**Out of scope** — Watching a whole column or a filter condition.

**Money / external** — None.

### P4 Overdue digest with Nudge
**Problem / who / how often** — Chasing overdue items is manual. Leads, daily.

**Behaviour** — Opt-in per person (Notifications settings › *Morning digest*, time default 09:30 server clock).
One notice per morning: overdue assigned cells (Assign To) and automation *overdue items* in workbooks the person
created or leads, grouped by assignee, each with Go to cell. Each group has **Nudge**: opens Dexterity Connect's
share dialog (existing `dexconnect://share`) with the list for that person; nothing sends until they press Share.

**Data** — Reads `books/<id>/assignments.json` and automation results; writes nothing but the notice.

**Edge cases** — Nothing overdue: no notice (not an empty one). Connect not installed: Nudge hidden, reason in tooltip.
Server clock vs PC clock: digest time is server time, said in the setting.

**Multi-user LAN impact** — One scheduled pass per morning across books; bounded work. No new port.

**Visibility** — Leads.

**Acceptance checks**
1. Two overdue items for two people → one digest, two groups, correct counts.
2. Nothing overdue → no digest.
3. Nudge opens Connect's share dialog prefilled; nothing is sent automatically.
4. Opt-out stops it next morning.

**Out of scope** — E-mail; automatic messages without a click.

**Money / external** — None.

### P3 What moved this week
**Problem / who / how often** — Weekly meeting prep is done by hand-filtering. Leads and doc control; weekly, glanced daily.

**Behaviour** — Review › **What Moved**: for each guarded *Status list* column (C1) in the open shared workbook,
counts of transitions in a chosen period (default: since Monday): *14 → IFC, 3 IFC → Open (reopened), 5 newly
overdue*, each expandable to rows with Go to cell, who and when. Export as a sheet.

**Data** — Reads Edit History for guarded columns only. No new store.

**Edge cases** — Column guarded mid-week: transitions before guarding still counted from history, marked *before
guard*. Very large history: bounded query by date; progress shown.

**Multi-user LAN impact** — Query on the server, per request; cached per period for 10 minutes.

**Visibility** — Leads; counts also feed I2.

**Acceptance checks**
1. Three status changes in a period appear with correct from → to, person, time.
2. A change undone within the period shows as two transitions (it happened), not zero.
3. Export writes the same rows into a new sheet.

**Out of scope** — Charts and forecasts (B5 not picked).

**Money / external** — None.

### P1 My trackers start page
**Problem / who / how often** — Status chasing means opening each tracker. Leads and doc control first, then all; daily.

**Behaviour** — File › Home gains **My trackers** (above Recent): cards for (a) my assigned items due ≤ 7 days and
overdue, (b) watched items that changed (P2), (c) Quality Check findings in workbooks I created (last run),
(d) shared workbooks I use with *N changes since you last opened*. Every line opens at the cell. Optional: open at
start-up (setting).

**Data** — Server endpoint returns the per-person summary; built from existing assignments, watches, last-open
times (new: `opens/<user>.json`), QC results stored by automation.

**Edge cases** — Not signed in: page says so with how to connect; no empty cards. New person: short explanation instead of empty cards.

**Multi-user LAN impact** — Computed on request and cached per person; 40 sign-ins at 09:00 must stay inside perf
budget (`perf-budget.json`) — add a budget line.

**Visibility** — Staff.

**Acceptance checks**
1. Each card matches the source list (Assigned to Me, Watched items) item for item.
2. "Changes since you last opened" count equals Edit History entries by others since last open.
3. Signed-out state shows connection help, not empty cards.
4. 40 simulated sign-ins in `lan_e2e.py` stay inside the start-up budget.

**Out of scope** — Management view (Dex One owns it).

**Money / external** — None.

---

## Bundle 3 — Dexterity One link

> Both items need changes in Dexterity One (`Q:\Dexterity Connect - Combined Workspace\dexterity-one`), whose
> endpoints today use the signed-in session and team scope; Grep found no token API. Build Dex One's side first.

### I2 Sheets feeds Dex One's roll-up
**Problem / who / how often** — Management sees one portal (interview round 6); Sheets-only tracker data must reach
it. Management and leads, daily.

**Behaviour** — Extend Sheets' read API (TCP 47812, token-gated, `CHANGES.md` 1.7.0) with
`GET /trackers?project=P12513`: for each shared workbook tagged with that project (I4) — name, link, guarded status
columns with counts per value, overdue count, last Quality Check run (time, profile, finding count), last change.
No cell values beyond the status counts. Dex One shows them on its project page beside its own progress.

**Data** — Read-only from server state; new response shape documented in `docs/collaboration.md`.

**Edge cases** — Workbook restricted to named people: included only as *1 restricted workbook* (no name) unless the
token's Dex One user is allowed — decide with the Dex One owner (below). No tagged workbooks: empty list.

**Multi-user LAN impact** — Polled by one Dex One server; rate-limit per token; existing hard request limits apply.

**Visibility** — **Management-facing.** Counts must match what the workbook shows at that time; stamp the time.

**Acceptance checks**
1. Counts equal a manual COUNTIF on the workbook at the stamped time.
2. Revoked token → 401; no data.
3. Restricted workbook is not named to a token without access.

**Out of scope** — Dashboards in Sheets; cell-level data export.

**Money / external** — None. **Ask Dex One's owner:** which Dex One users may see which restricted workbooks.

### I1 Live Dexterity One data
**Problem / who / how often** — Dex One data (line list, MDR, client document register, hold/RDB/TQ registers,
tracksheet, hours) is re-keyed or exported by hand for analysis. Leads, doc control, management; daily.

**Behaviour** — Data › Get Data › **From Dexterity One**: pick project (Dex One's list; preselect from I4 tag) and
dataset → a read-only table with a header note *"From Dexterity One · P12513 line list · 4 Dec 2026 10:42 ·
Refresh"*. Refresh on open (setting) and on demand. Cells are locked; local columns added to the right stay aligned
by the dataset's key (line no / doc no) across refreshes. Each user's own Dex One rights apply.

**Data** — Dex One side: a personal read token per Sheets user (issued in Dex One, stored in Windows Credential
Manager, never in the workbook) and JSON versions of the existing CSV exports (`server.py:14089-14165`). Sheets
side: connection stored in the workbook (`Queries & Connections`, existing) without the token.

**Edge cases** — Dex One down: last copy kept, banner *"Dexterity One not reachable — data from 3 Dec 17:10"*.
Dataset columns changed: added columns appended, removed ones reported, local columns kept. Person lacks rights:
Dex One's 403 shown as *"you can only see your own team"*. Workbook shared: each viewer refreshes with their own
token; a viewer without rights sees the last refreshed copy? — **decide**: recommended *no*, show the shared copy
as-is with who refreshed it and when, since the sharer already chose to share.

**Multi-user LAN impact** — Refresh is per user; 40 users refreshing on open hit Dex One at 09:00 — cache per
(project, dataset) on the Sheets server for 60 s. Dex One is HTTPS on the LAN; Sheets must trust its certificate.

**Visibility** — Staff, leads, management (in Sheets workbooks).

**Acceptance checks**
1. Line list for P12513 in Sheets equals Dex One's CSV export of the same moment, row for row.
2. Local column note stays on the right row after a refresh where Dex One added and removed lines.
3. Dex One stopped: last copy stays with the not-reachable banner; no error dialog loop.
4. User from another team gets Dex One's refusal text, no data.
5. Token never appears in the saved .xlsx (grep the package).

**Out of scope** — Writing back (I3 not picked); MTO detail beyond what Dex One exports.

**Money / external** — None (LAN only).

---

## Bundle 4 — Issue checks

### Keyed-diff engine (shared by C2 and C4)
New engine command `data.keyedCompare {left, right, key, columns?, map?}` → rows only-in-left, only-in-right,
changed (column, left value, right value). Refuses when either side has duplicate or blank keys and lists them.
Compares text exactly after trimming; no unit conversion. Reuses Compare Files' report writer (`compare.rs`).

### C2 Issued baselines + changed since last issue
**Problem / who / how often** — Revision diff vs last issue is done by eye. Leads, doc control; per issue.

**Behaviour** — Review › Versions › **Mark as issued…** (label, e.g. *Rev B · IFC · 4 Dec*; who and when stored).
Review › **Changes Since Issue** picks a baseline (default: newest issued) and the key column (C1), and lists
added / removed / changed rows with Go to cell. Options: add a **Δ column** (*New / Changed: Size, Spec / Deleted*)
to a copy; mark changed cells with a revision triangle in the client export (C7 not picked — use existing PDF export
with the Δ column).

**Data** — Version labels on the server (existing versions store). Unshared workbook: baseline = a saved file the
user picks.

**Edge cases** — Key changed on a row: shown as one removed + one added, with a hint *"possibly renamed"* only if all
other columns match — never merged automatically. Baseline missing the key column: refused with reason.

**Multi-user LAN impact** — Comparison runs on the PC against a fetched version; nothing locks.

**Visibility** — **Client-facing via export.** The Δ column must state baseline label and time.

**Acceptance checks**
1. Baseline 100 rows; current adds 2, deletes 1, changes 3 cells in 2 rows → 2 added, 1 removed, 2 changed listing 3 cells.
2. Duplicate key refuses the comparison and lists the duplicates.
3. Renamed key shows removed + added + "possibly renamed", not a change.
4. Δ column header names the baseline label and time.

**Out of scope** — Clouding drawings; transmittals (Dex One).

**Money / external** — None.

### C4 Cross-check vs design-tool report
**Problem / who / how often** — Tracker vs model drift found late. Leads, designers; weekly.

**Behaviour** — Data › **Cross-check with Report…**: pick a tracker range and a report file (CSV/xlsx from PDS,
E3D, SP3D), key column and column map (auto-paired by header name; saved per report type for next time). Result:
*in tracker only*, *in report only*, *different* (both raw values side by side), each with Go to cell. Export to sheet.

**Data** — Reads both; writes a result window or sheet; saved maps in the workbook.

**Edge cases** — Units/format differ (`6"` vs `150`): shown as different, never normalised. Report with header on row
3: header row choosable. 200k-row report: progress and cancel.

**Multi-user LAN impact** — Local only.

**Visibility** — Staff, leads.

**Acceptance checks**
1. Known report with 2 missing, 1 extra, 4 differing fields → exactly those.
2. Saved map reused on next week's report without re-pairing.
3. Raw values shown unchanged on both sides.

**Out of scope** — Reading native design databases; deciding which side is right.

**Money / external** — None.

---

## Not checked
- Every "exists?" claim rests on docs plus targeted Grep, not on running the app.
- Whether filtering a shared workbook changes other people's view (affects P5, not picked) — not found in docs.
- Dex One: only Grep and short reads of `server.py`; its auth model, HTTPS certificate set-up and team scoping
  were not read in full. No token/Bearer API found by Grep — I1 and I2 depend on adding one.
- Upstream GridCraft open PRs were not searched for overlapping work (AGENTS.md rule 5 asks for that before building).
- Performance budgets (`perf-budget.json`) not read; P1 and I1 need budget lines.
