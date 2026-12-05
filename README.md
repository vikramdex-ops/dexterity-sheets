<a href="https://github.com/vikramdex-ops/dexterity-sheets/releases/latest/download/DexteritySheets-Setup.exe">
  <img src="docs/readme/hero.svg" width="100%" alt="Dexterity Sheets: your team's spreadsheet. Live, together, on the office network. A line list floats in 3D while Vikram, Anita and Rahul edit it and Edit History records each change. Download for Windows.">
</a>

<p align="center">
  <a href="https://github.com/vikramdex-ops/dexterity-sheets/releases/latest/download/DexteritySheets-Setup.exe"><img alt="Download for Windows" src="https://img.shields.io/badge/%E2%AC%87%20Download%20for%20Windows-DexteritySheets--Setup.exe-0d3b8c?style=for-the-badge&labelColor=082866"></a>
  &nbsp;
  <a href="https://vikramdex-ops.github.io/dexterity-sheets/"><img alt="Visit the website" src="https://img.shields.io/badge/%E2%9C%A8%20Website-see%20it%20in%20action-ffffff?style=for-the-badge&labelColor=0d3b8c"></a>
</p>

<p align="center">
  <sub><!-- dex:release -->Version <b>1.8.0</b> · 5 December 2026 · based on GridCraft 0.19.1<!-- /dex:release --> · Windows 10 and 11 · no administrator rights needed · updates itself</sub>
</p>

<p align="center">
  <a href="../../releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/vikramdex-ops/dexterity-sheets?style=flat-square&label=release&color=0d3b8c"></a>
  <a href="../../actions/workflows/dexterity-ci.yml"><img alt="Tests" src="https://img.shields.io/github/actions/workflow/status/vikramdex-ops/dexterity-sheets/dexterity-ci.yml?branch=main&style=flat-square&label=tests"></a>
  <a href="../../actions/workflows/upstream-sync.yml"><img alt="GridCraft sync" src="https://img.shields.io/github/actions/workflow/status/vikramdex-ops/dexterity-sheets/upstream-sync.yml?style=flat-square&label=GridCraft%20sync"></a>
  <img alt="License MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-0d3b8c?style=flat-square">
</p>

<br>

<h2 align="center">Your team's spreadsheet. Live, together, on the office network.</h2>

<p align="center">
  Dexterity Sheets is the spreadsheet of <b>Dexterity Design Services Pvt. Ltd.</b><br>
  It opens and saves Excel files, and the whole team can work in the same workbook at the same time.<br>
  Everybody signs in, so every change shows <i>who</i> made it, <i>when</i>, and what it was before.
</p>

<p align="center">
  <img src="docs/readme/demo.webp" width="100%" alt="Recorded from the real app: Vikram, Anita and Rahul fill in a piping line list together. Each person's selection is outlined in their colour with their name, rows appear as they type, and Edit History shows who changed cell F3 and when">
  <br><sub>Recorded from the real app, not a mock-up: three engineers filling in one line list together.</sub>
</p>

<br>

## Start in three steps

<p align="center">
  <img src="docs/readme/steps.svg" width="100%" alt="1 Install, 2 Connect, 3 Edit together">
</p>

1. **Install.** [Download `DexteritySheets-Setup.exe`](https://github.com/vikramdex-ops/dexterity-sheets/releases/latest/download/DexteritySheets-Setup.exe) and double-click it. No
   administrator rights, nothing else to install. If Windows says *"Windows protected your PC"*,
   click **More info → Run anyway** (the installer isn't code-signed yet).
2. **Connect.** Open Dexterity Sheets. It finds the office server on its own and connects as your
   Windows account: no user name or password to type. (If there are several servers, pick yours
   once in **File › Shared**.)
3. **Share and edit together.** Open any workbook from wherever you keep it (your `D:` drive, a
   project folder, the network drive) and click **Share › Share…**. The file stays
   where it is and keeps everyone's edits; your team sees each other's changes almost instantly.

## What it does for you

<table>
<tr>
<td width="33%" valign="top"><img src="docs/readme/feature-live.svg" width="100%" alt="Several coloured cursors with names editing one grid"><p><b>Share any file, from where it is.</b> Open it, click Share, and the team edits it with you live. Your file keeps everyone's edits. No emailed copies, no <code>_final_v3_RK.xlsx</code>.</p></td>
<td width="33%" valign="top"><img src="docs/readme/feature-who.svg" width="100%" alt="A cell with a name tag showing who changed it"><p><b>Every change has a name on it.</b> No guests and no anonymous edits: the status bar tells you who last changed the cell you're on.</p></td>
<td width="33%" valign="top"><img src="docs/readme/feature-history.svg" width="100%" alt="Edit History: old value, new value, who and when"><p><b>See every change.</b> Edit History lists each change, old → new, with the person and the time. Filter by cell or by person.</p></td>
</tr>
<tr>
<td width="33%" valign="top"><img src="docs/readme/feature-versions.svg" width="100%" alt="Versions kept every hour and on Save, each one restorable"><p><b>Nothing gets lost.</b> Versions are kept every hour and on every save. Open any of them as a copy, or bring one back for everyone.</p></td>
<td width="33%" valign="top"><img src="docs/readme/feature-excel.svg" width="100%" alt="An .xlsx file going in and coming out intact"><p><b>Excel in, Excel out.</b> Clients send <code>.xlsx</code>, you send <code>.xlsx</code> back. Formulas, formats, charts and tables survive the trip.</p></td>
<td width="33%" valign="top"><img src="docs/readme/feature-updates.svg" width="100%" alt="An update arriving and installing itself"><p><b>Always up to date.</b> When there's a new version, the status bar says so. One click and it installs itself and reopens (unsaved workbooks are asked about first). Trouble with a new version? <b>Automate › Roll Back Version</b>, and tell IT which feature broke.</p></td>
</tr>
<tr>
<td width="33%" valign="top"><p><b>Share with the right people.</b> The whole office or named colleagues, as editors or viewers, until a date you pick. Copy a link into a chat; a Windows notification tells them it was shared.</p></td>
<td width="33%" valign="top"><p><b>Check and compare.</b> <b>Compare Files</b> lists what changed between Rev A and Rev B. <b>Quality Check</b> and <b>Formula Diagnostics</b> find duplicates, blanks, bad dates and broken formulas, each with its cell; <b>Quality Rules</b> check rows against a table of allowed values that you keep in a sheet. <b>Data › Cross-check with Report</b> matches a tracker with a CSV or XLSX report from the design tool on a key column and lists what is only in one of them and what differs, values shown as written.</p></td>
<td width="33%" valign="top"><p><b>Never lose unsaved work.</b> If the app or Windows stops unexpectedly, the next start offers to recover each workbook, open its saved version, or compare the two.</p></td>
</tr>
<tr>
<td width="33%" valign="top"><p><b>Start from the office's templates.</b> <b>File › New</b> lists the approved project trackers, registers and minutes, with a preview. A new spreadsheet is your own copy: a later version of the template never changes it.</p></td>
<td width="33%" valign="top"><p><b>Let the server do the routine checks.</b> <b>Automation rules</b> on a shared spreadsheet: every Monday find overdue items and run the Quality Check, or stamp the date when a status becomes Completed. Fixed steps only, no macros.</p></td>
<td width="33%" valign="top"><p><b>Told when it matters.</b> Type <b>@</b> in a comment, a note or a cell to mention a colleague, or assign them cells with a due date: they get a Windows notification with <b>Go to cell</b>. You also hear when something is shared with you, your access changes, others edited while you were away (one summary), or a new version is ready.</p></td>
</tr>
<tr>
<td width="33%" valign="top"><p><b>Works with the office's other apps.</b> Right-click a row to discuss it in <b>Dexterity Connect</b> with a link that opens at the cell, or to add it to the workbook's notes in <b>Slate</b> (the <b>Notes</b> button, bottom right). <b>Find in Sleuth</b> and <b>Open in Project Opener</b> are a right-click away too. Each item shows only when its app is installed (<a href="docs/dexterity-suite.md">how it works</a>).</p></td>
</tr>
</table>

## A look around

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/shared-workbooks.png" alt="File › Shared: signed in as Vikram (administrator) on the office server, a list of shared workbooks with the last change and who has each open"><p align="center"><sub><b>File › Shared.</b> Every workbook your team is sharing, whose file it is, who changed it last, and who has it open right now.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/versions.png" alt="The Versions pane listing versions kept by the server with labels, authors and edit numbers, each with Open a copy and Restore"><p align="center"><sub><b>Versions.</b> Kept hourly, on Save, on request and before any restore. Open any of them as a copy, or restore it for everyone.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/update.png" alt="The Dexterity Sheets updates dialog: a newer version is available with its release notes and an Update now button; the status bar shows Update to 9.9.9"><p align="center"><sub><b>Updates itself.</b> A new release shows up in every running copy; one click downloads it from the office server (or, without one, from this repository's releases), checks it and installs it. No admin rights.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/sign-in.png" alt="File › Shared: connected to the office server found on the network as the Windows account, with this PC's device code and the name others see"><p align="center"><sub><b>Your Windows account, no password.</b> The office server is found and joined automatically. A new PC waits for an administrator's approval. No guests, no anonymous edits.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/hero-sales.png" alt="A quarterly sales dashboard: a styled table with banded rows, filter buttons, data bars, icon sets and sparklines, a clustered column chart and a pie chart"><p align="center"><sub><b>A real spreadsheet.</b> Tables, conditional formatting, sparklines and live charts, saved as .xlsx that Excel opens without complaint.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/grades-formulas.png" alt="A gradebook with averages and letter grades computed with IFS, with the Formulas ribbon tab and its function library"><p align="center"><sub><b>Formulas.</b> 500+ functions, dynamic arrays, LET and LAMBDA, structured table references.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/dark-insert.png" alt="The sales dashboard in dark mode with the Insert ribbon tab open"><p align="center"><sub><b>Dark mode</b> and the Insert tab: tables, charts, sparklines, pictures, shapes, links and comments.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/budget.png" alt="A household budget with accounting formats, highlights, a colour scale and a bar chart"><p align="center"><sub><b>Formatting.</b> Number formats (with Indian 12,34,567 grouping and dd-mm dates, like Excel on your PC), cell styles, colour scales.</sub></p></td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/server-people.png" alt="Dexterity Sheets Server Manager, People and devices page: everyone who has connected with their PCs and device codes, a PC waiting for approval, role drop-downs, Approve, Revoke and Remove"><p align="center"><sub><b>Server Manager for IT.</b> See who connects from which PC, approve or revoke a PC, change roles: no accounts or commands.</sub></p></td>
<td width="50%" valign="top"><img src="docs/images/server-updates.png" alt="Server Manager, App updates page: fetch new versions from GitHub automatically, or add an installer by hand"><p align="center"><sub><b>Updates for every PC.</b> The server fetches each new version and offers it to every Dexterity Sheets on the network.</sub></p></td>
</tr>
</table>

## What's new

<!-- dex:whatsnew -->
- Quality Check can now read your own rules tables: Review > Quality Rules checks that a row's Spec, Size and Rating (or any columns you pick) exist together in a table of allowed rows, or that a column equals the table's value for the row's key. A blank cell is reported as not checked, texts are compared exactly, the result shows the table range and when it was read, and a table that cannot be read says why the rule did not run.
- **Morning digest of overdue items, with Nudge:** in Notifications › Settings › Morning digest you can ask for one notice each morning (default 09:30 on the office server's clock, which is not necessarily this PC's) listing what is overdue: assigned cells in spreadsheets you created or assigned from, and overdue items found by the automation rules of spreadsheets you created, grouped by person with Go to cell on each. Nothing overdue means no notice. **Nudge** next to a person opens Dexterity Connect's share dialog with their list; nothing is sent until you press Share there, and Nudge is greyed out, with the reason, when Dexterity Connect is not installed.
- Review › Versions › Mark as issued…: keep a shared workbook as it is now as an issued version, with a label such as "Rev B · IFC · 4 Dec". The server records who marked it and when, and everyone who opens the Versions pane sees it. View-only people cannot mark one. Older apps keep working: they simply do not show the mark.
- Review › Changes Since Issue: compare the sheet with an issued version (the newest by default) or, for a workbook that is not shared, with a saved file. Pick the key column and it lists the rows added, removed and changed, each with Go to cell. A changed key shows as one removed and one added row, with "possibly renamed" when every other column matches; the two rows are never merged for you. A blank or repeated key stops the comparison and lists the rows. Tick "Also write a copy of the sheet with a Δ column" for a copy marked New, Changed: <columns> or Deleted, whose header names the baseline and its time, ready for the client export.
- Data › Cross-check with Report…: compare a tracker range with a CSV or XLSX report from PDS, E3D or SP3D on a key column. It lists the rows only in the tracker, only in the report, and the cells that differ with both values as written (nothing is converted, so 6" and 150 show as different), each with Go to cell. Columns are paired by header name and can be changed; the pairing is saved in the spreadsheet per report type, so next week's report needs no re-pairing. A blank or repeated key stops the comparison and lists the rows. Export to sheet writes the result to a new sheet.
- Review › What Moved: for the open shared workbook, how many rows changed status in a period (since Monday, last 7 or 30 days), for each guarded Status column: for example "14 → IFC, 3 IFC → Open (reopened), 5 newly overdue". Every count opens to its rows with a link to the cell, who changed it and when; Export writes the same rows into a new sheet. A row is newly overdue when its date fell in the period and its status is not the last value of the list; the window says so. A change made before the column was guarded still counts and is marked "before guard". A change that was undone shows as two changes. The office server counts it and keeps an answer for ten minutes. Needs a shared workbook and a guarded Status column.

[Everything in 1.8.0](https://github.com/vikramdex-ops/dexterity-sheets/releases/tag/v1.8.0) and 8 more.
<!-- /dex:whatsnew -->

Dexterity Sheets is built on the open-source [GridCraft](https://github.com/storytold/gridcraft)
spreadsheet. Every improvement made there is merged in automatically, tested, and delivered to
every desk by the built-in updater, usually within hours.

## Questions

<details>
<summary><b>Is it like Excel?</b></summary>

It looks and works the way you expect: the same ribbon tabs, the same shortcuts, 500+ functions
(`VLOOKUP`, `XLOOKUP`, `SUMIFS`, `IFS`, dynamic arrays…), tables, conditional formatting, charts,
filters and printing. It reads and writes real `.xlsx` files that Excel opens without complaint.
Dates and numbers follow your Windows settings (dd-mm-yyyy, 12,34,567) like Excel does.
</details>

<details>
<summary><b>Do I need the internet?</b></summary>

No. Everything runs on the office network: your files stay in your folders, and the office
server passes edits between PCs and keeps the history. Nothing goes to anyone's cloud. The office
server goes online to fetch new versions; a PC that has no office server reads this repository's
releases page itself (only that, checksummed; switch it off in the updates dialog if you prefer).
</details>

<details>
<summary><b>What if two people change the same cell?</b></summary>

Both changes are kept in Edit History. The one the server received last is the value everyone
sees, and everyone ends up with exactly the same workbook. People editing different cells never
get in each other's way, and Undo only takes back <i>your</i> changes.
</details>

<details>
<summary><b>What if the network drops while I'm typing?</b></summary>

Keep working. Your edits are kept on your PC and go through as soon as the office server can be
reached again; the status bar shows how many are waiting. Nothing the server has confirmed can be
lost: it writes every change to disk before anyone else sees it.
</details>

<details>
<summary><b>Can I share a file that's on my own PC or in a project folder?</b></summary>

Yes, and that's the normal way to work. Open the file from wherever it is saved (`D:\Projects\…`,
your Desktop, the network drive), then click **Share › Share…**. Nothing is moved or
copied anywhere for you to look after:

- Your teammates find it in **File › Shared**, listed as your file, and edit it with you live.
- Your file is saved with everyone's edits as they happen, so it is always the team's latest.
  **Ctrl+S** saves it at once and also keeps a version.
- When the work is done, **Share › Stop sharing** hands the file back to you with every edit
  in it. Everyone else is told, and keeps a copy in their window.

A file that isn't shared is just a file: open and save `.xlsx` and `.csv` anywhere, like any
spreadsheet.
</details>

<details>
<summary><b>Someone opens a file that's already being shared. What happens?</b></summary>

They join the live workbook instead of editing a copy of their own, so a file on the network
drive never splits into two versions. If you close a shared file and open it again later, it
rejoins and catches up with what the team did meanwhile.
</details>

<details>
<summary><b>What if the file is changed outside Dexterity Sheets while it's shared?</b></summary>

It is never overwritten. If another program (Excel, a copy from email) saves over a shared file,
Dexterity Sheets stops writing to it and says so. Everyone's edits are still in the shared
workbook: use **Save As** to keep them as a file.
</details>

<details>
<summary><b>Who can see or change a shared workbook?</b></summary>

Only people on the office network, as their Windows account, from a PC the server trusts: each
person's first PC is trusted when it first connects, any other PC waits for an administrator to
approve it. Each person has a role: <b>viewer</b> (read only), <b>editor</b> (edit, create, share;
everyone starts as one) or <b>admin</b> (the first person on a new server). Every change is
recorded with the name of the person who made it.
</details>

<details>
<summary><b>How do I update?</b></summary>

You don't have to do anything. When a new version is out, the status bar shows
<b>Update to X.Y.Z</b>: click it and Dexterity Sheets installs the update and reopens (unsaved
workbooks are asked about first). You can also use <b>Automate › Check for Updates…</b>, which asks
the office server and this repository's releases page and tells you what each answered. A PC
with no office server still gets updates this way, a few seconds after it starts and once a day.
</details>

<details>
<summary><b>Windows says "Windows protected your PC". Is it safe?</b></summary>

That message appears for any program that isn't code-signed yet. Click <b>More info → Run
anyway</b>. Every release lists SHA-256 checksums and is built and tested automatically from the
code in this repository.
</details>

## For IT

<details>
<summary><b>Files in every release</b></summary>

From the [latest release](../../releases/latest):

| File | What it is |
|---|---|
| `DexteritySheets-Setup.exe` | The installer for everyone: double-click. Per-user, no administrator rights, no extra runtimes. `/quiet` or `/passive` for silent installs, `/log <file>` for a log. |
| `dexterity-sheets-<version>-windows-x64.msi` | The same installer as an MSI, for deployment tools: `msiexec /i … /qn` |
| `dexterity-sheets-<version>-windows-x64-portable.zip` | Runs without installing |
| `DexSheetsServer-Setup.exe` | The office server, for the one always-on PC: double-click. Installs the server as a Windows service and the **Server Manager**. `/quiet` for silent installs. |
| `DexSheetsServer-<version>-x64.msi` | The same server installer as an MSI, for deployment tools |
| `SHA256SUMS` | Checksums of all of the above |

Before any release is published it has passed the full test suite, a live three-window
co-editing test, and installer tests: the app's two installers are installed, started, asked to
calculate and uninstalled; the server's two are installed, checked for a running service, the
firewall rules and a locked data folder, opened in the Server Manager, and uninstalled.
</details>

<details open>
<summary><b>Setting up the office server (once, no commands)</b></summary>

1. On the office PC that stays on, run **`DexSheetsServer-Setup.exe`** from the
   [latest release](../../releases/latest) and click **Install** (Windows asks for administrator
   rights once). It installs the server as a Windows service that starts with Windows and
   restarts itself if it ever stops, and opens the firewall for the office network only.
2. There are no accounts to create. Open Dexterity Sheets on your own PC first: the first person
   to connect becomes the administrator; everyone else is added as an editor the first time they
   open the app.
3. When someone uses another PC, it waits on the Server Manager's **People and devices** page.
   Approve it when they read you the same device code (Dexterity Sheets shows it in
   **File › Shared**); revoke a PC that is lost or no longer theirs.

Everything else is in the Server Manager too, so the job can be handed to anyone:

| Page | What it does |
|---|---|
| **Server** | Running or stopped, with Start / Stop / Restart; the name, computer name and addresses teammates use; whether the firewall is open (and a button to open it); the data folder and its size; the server log |
| **People and devices** | Everyone who has connected, with their PCs (device code, PC name, last seen): approve or revoke a PC, change a role, remove a person. PCs waiting for approval are at the top. The last administrator can't be locked out. |
| **Dexterity Connect** | Tokens for the read-only API Dexterity Connect asks on TCP 47812 (assignments, mentions, shared spreadsheets), shown once and revocable; optionally the Connect hub and integration token, so mentions and assignments also arrive in Connect, through Nib, with a Sheets pulse card |
| **App updates** | Fetch new versions of Dexterity Sheets from this GitHub repository automatically, or add an `.msi` by hand; every PC on the network is offered it |
| **Backup and restore** | One `.zip` with everyone's profile and PCs, every shared workbook, edit history and version; restoring keeps the data it replaces |
| **Installed versions** | Which Dexterity Sheets version each PC runs, its channel and when it was last seen, with a count per version |
| **Releases** | Each installer's channel (stable or testing), status (OK, known issue, deprecated, blocked) and the note people running it see; which version stable and testing PCs are offered and where a blocked version rolls back to; whether updates are offered, installed on their own or never offered |
| **Feedback** | Problem reports sent with Help › Report a Problem, grouped by version and feature, each readable in full (with its logs when included); **Open GitHub issue** fills in a new issue without names of people or PCs |
| **System health** | Failed updates, starts after a crash or forced shutdown, and errors, per version over 7 and 30 days, and the latest 50 |
| **Feature adoption** | The 30 most used commands and the rarely used ones over 7, 30 or 90 days, for all versions or one (command names only) |

<p align="center"><img src="docs/images/server-manager.png" width="100%" alt="Server Manager, Server page: the service running with Start / Stop / Restart, how teammates reach it (name, computer name, addresses, port, firewall), what the server holds, and its log"></p>

Roles: **Editor** (edit, create and share), **Viewer** (read only), **Administrator** (also
manages shared workbooks). The data lives in `C:\ProgramData\Dexterity Sheets\Server`, readable
only by administrators; uninstalling never deletes it. Full guide:
[docs/collaboration.md](docs/collaboration.md).
</details>

<details>
<summary><b>Using shared workbooks: the details</b></summary>

| | |
|---|---|
| **Share** | Open the file from wherever it is saved and click **Share › Share…** (or *File › Shared › Share the current workbook*). The file stays where it is: the app of the person who shared it saves everyone's edits into it a second after each change, and on Ctrl+S. *File › Shared › New shared workbook* starts an empty one. |
| **Who can open it** | Everyone at the office, or named people, each as an **Editor** or a **Viewer**, optionally until an end date; choose whether viewers may save a copy. **Copy link** gives a link for a chat or e-mail that opens the spreadsheet in the app after checking the reader's access; **Share to Dexterity Connect** puts that link in the office messenger, ready to send. |
| **Where your edits are** | The status bar says **saved on the server**, **saving N edit(s)**, **offline** or **out of step, reloading**; a workbook being shared shows **Sharing · uploading** until the server has it. |
| **Opening a shared file** | Opening a file that is being shared joins the live workbook, so a file on the network drive never splits into two versions. Reopening your own shared file rejoins it and brings the file up to date. |
| **Stop sharing** | *Share › Stop sharing (keep my file)*: the file gets every edit and is just a file again; everyone else is told and keeps a copy in their window. If another program changed the file while it was shared, it is never overwritten: the app says so and the edits stay in the shared workbook (Save As keeps them). |
| **See each other** | Other people's selections are outlined in their colour with their name; while they type in a cell you see the text appear in that cell, letter by letter, with a caret in their colour, before they press Enter. Click a name in the status bar to jump to them. |
| **Who changed it** | The status bar shows who last changed the active cell. Click it, or *Review › Edit History* (Excel's *Show Changes*), for that cell's history or the whole workbook's, filterable by person. |
| **Versions** | *Review › Versions*: keep a labelled version ("Issued for review Rev B"), open any version as a separate copy, or restore one for everyone (the current state is kept first). Ctrl+S keeps a version too. |
| **Offline** | Edits made while the server can't be reached are kept and sent on reconnect; the status bar shows how many are waiting. |
| **Conflicts** | Two people changing the same cell at the same moment: the later edit wins, both are told who changed it and which value was kept, and the replaced value stays in Edit History. Different cells never conflict. |
| **People** | *Review › People*: everyone on the office server, online or offline, and which shared spreadsheet they are in (only spreadsheets you may open). |
| **Tracker Column** | *Data › Tracker Column…* (or a column's header menu) makes a column take only a status from a list, a date, a revision, a person, a document-number pattern or a number with its unit, and optionally only from named people. The office server checks every edit; a refused edit goes back on every PC with a red note that says why, and Edit History lists it as *Refused*. One column per sheet can be the **Key column** (unique, never blank). Excel opens the file with the drop-downs. |
| **Watch a row** | Right-click a row of a shared tracker › *Watch this item* (the sheet needs a Key column). When someone else changes it you get a notice like `Line 6"-P-1023 · Status Open → IFC by Anita` with Go to cell, even after sorting; *Review › Watched items* lists them with Unwatch. Your own edits never notify. |
| **My trackers** | *File › Home › My trackers*, above Recent: your assigned items due within a week or overdue, watched items others changed since you last opened the workbook, the last Quality Check of workbooks you created, and shared workbooks you use with how many changes others made since you last opened them. Each line opens at the cell. Signed out, it says how to connect. *Open My trackers at start-up* is off until you tick it. |
| **Assign To** | *Review › Assign To* gives the selected cells to a colleague with an optional due date; they are notified with Go to cell, see it under *Review › Assigned to Me* and mark it done. The **Connect** button at the left of the status bar shows your recent mentions and assignments and has *Discuss in Connect*. |
| **@mentions** | Type **@** in a comment, reply, note or a cell's text and pick a colleague: they get a Windows notification with the spreadsheet, cell and text, and **Go to cell** opens that cell. Someone signed out is told at sign-in; if a person you mention can't open the spreadsheet, you are told so you can share it. |
| **Automation rules** | *Share › Automation rules…*: on a schedule or when a value changes, the office server finds overdue items, runs the Quality Check, writes a report, stamps a completion time or notifies people. Fixed steps only: no macros or scripts. |

What the server keeps on disk, and why nothing acknowledged can be lost, is in
[docs/collaboration.md](docs/collaboration.md#how-it-works-for-maintainers).
</details>

## For developers

<details>
<summary><b>Excel compatibility, measured against Excel itself</b></summary>

A test harness drives **Microsoft Excel itself** (through COM, as a black box) and compares:
formula results, number-format display, typed entry, CSV import/export, and files written by
each application opened in the other.

| Check | Result |
|---|---|
| Files written by Dexterity Sheets opened in Excel | 15/15 open, **0 repair prompts** |
| Excel recalculating our files | 0 differences |
| Function results vs Excel (295 formulas + dynamic arrays) | 343/344 |
| Number-format display text | 409/422 |
| Typed entry vs Excel with Indian regional settings | 42/42 |

Dates (dd-mm), digit grouping (12,34,567) and currency follow the Windows regional settings, as
Excel does on the same PC; files stay locale-independent.

What Dexterity Sheets does and does not do yet, feature by feature against official GridCraft and
the latest Excel, is in [docs/dexterity-parity-audit.md](docs/dexterity-parity-audit.md); the
screen-by-screen check that nothing is a placeholder is
[docs/dexterity-ui-audit.md](docs/dexterity-ui-audit.md).
How shared workbooks are kept intact (the blank-shared-workbook investigation, the sync
states and the regression tests) is in
[docs/dexterity-p0-persistence.md](docs/dexterity-p0-persistence.md); what is planned next, in
[docs/dexterity-roadmap.md](docs/dexterity-roadmap.md).
</details>

<details>
<summary><b>Architecture</b></summary>

An engine-first Rust workspace (from GridCraft) with Dexterity's layer on top:

| Crate | Job |
|---|---|
| `core`, `numfmt`, `formula`, `functions`, `model`, `calc`, `xlsx`, `chart`, `engine` | the spreadsheet: values, number formats (now with regional settings), parser, 500+ functions, copy-on-write workbook model, dependency-graph recalculation, XLSX/CSV, charts, the command registry |
| `ui-egui`, `apps/gridcraft` | the Windows desktop app (`DexteritySheets.exe`) |
| **`collab`** | LAN co-authoring: workbook diff/patch, the wire protocol, client, server, discovery, Windows sign-in with device keys, audit trail, versions, update distribution |
| **`apps/gridcraft-server`** | `DexSheetsServer.exe`: the server (as a Windows service), `profile` commands (people and their PCs), GitHub release fetcher |
| **`apps/gridcraft-server-manager`** | `DexSheetsServerManager.exe`: the server's control panel (people and their PCs, service, firewall, updates, backups) |
| **`ui-egui/src/collab_ui.rs`** | everything sharing looks like in the window |

**How live editing works.** Each window compares its workbook with the last state it
synchronised and sends the difference as a *patch* of absolute assignments (cells with their
style, sheet settings key by key, the sheet list). Because patches come from comparing
workbooks, every way of changing one (commands, paste, fill, sort, undo, scripts) is shared
without per-feature code. The server numbers each patch, writes it to an append-only log
(fsync), records the audit lines, and broadcasts it. Every window shows *server state + its own
not-yet-acknowledged patches*, so all copies converge on the server's order. Remote patches are
also applied to each window's undo history, which is why Undo only takes back your own edits.
</details>

<details>
<summary><b>Staying in step with GridCraft (fully automatic)</b></summary>

Every 6 hours the **Upstream sync** workflow checks
[storytold/gridcraft](https://github.com/storytold/gridcraft) and, when there is something new:

1. **Checks it's safe:** it refuses if upstream rewrote its history or `main` is broken.
2. **Merges** into a candidate, never straight into `main`. Dexterity's files stay ours, branding
   is re-applied, and our small hooks into GridCraft's code are put back even when upstream moves
   code around (`reapply_overlay.py`, verified by `check_overlay.py`). A file both sides changed
   is merged hunk by hunk, generated files are regenerated, and the sync then proves that no
   Dexterity line was dropped. No AI service, API key or secret is involved.
3. **Tests** that exact candidate: format, lint, every engine test, the collaboration tests, and
   three app windows editing one workbook live.
4. **Builds and tries the installers:** `DexteritySheets-Setup.exe` and the `.msi` are each
   installed, started, asked to calculate, and uninstalled; the server's `DexSheetsServer-Setup.exe`
   and `.msi` are installed as a running service, checked, and uninstalled.
5. **Releases** it (draft → upload → verify → publish), then refreshes this README, the
   screenshots, the demo animation and the [website](https://vikramdex-ops.github.io/dexterity-sheets/). Every PC is offered the update.
   What came from GridCraft is written into `CHANGES.md` by the sync, so What's New in the app,
   this README and the website say it, and the version's minor number goes up with each new
   GridCraft minor release.
6. What no rule can merge is parked on the branch `sync/pending`, markers in the files to settle,
   with a pull request and an issue naming them. A fix pushed to that branch (in the browser is
   enough) is finished, tested and released by the same workflow. Nothing untested is ever
   released.

Details: [packaging/dexterity/UPSTREAM.md](packaging/dexterity/UPSTREAM.md).
Versions: `packaging/dexterity/VERSION` is Dexterity Sheets'; `packaging/dexterity/GRIDCRAFT_RELEASE`
is the official GridCraft release it contains (the sync writes it; `Cargo.toml` keeps upstream's
own number, which lags behind on `main`).
</details>

<details>
<summary><b>The rules, and the guards that enforce them</b></summary>

[`RULES.md`](RULES.md) is binding for every change, by people, workflows or AI agents. What
enforces it:

| Guard | When | What it stops |
|---|---|---|
| **Upstream sync** ([workflow](.github/workflows/upstream-sync.yml), [how it works](packaging/dexterity/UPSTREAM.md)) | every 6 hours | GridCraft changes reaching users untested, or not at all: each is merged on a candidate with a proof that no Dexterity line was dropped, fully tested, built and installer-tested before release. No AI service or secret is needed; what no rule can merge waits on the branch `sync/pending` with a pull request |
| **Excel watch** ([workflow](.github/workflows/dexterity-excel-watch.yml)) | daily | a new Microsoft Excel release going unnoticed: each one becomes an `excel-release` issue listing its Excel items (with the optional `CLAUDE_CODE_OAUTH_TOKEN` secret an agent proposes the implementation as a pull request) |
| **Docs check** ([`docs_check.py`](packaging/dexterity/docs_check.py)) | every push and PR | a user-visible change without a [`CHANGES.md`](packaging/dexterity/CHANGES.md) line; the README or landing page naming a file a release doesn't ship; broken images and links; "coming soon" or placeholder text in the app |
| **Performance gate** ([`perf_gate.py`](packaging/dexterity/tests/perf_gate.py), [budgets](packaging/dexterity/perf-budget.json)) | every push and release | start-up, memory, idle CPU, typing, opening and scrolling a 2-million-cell file, memory given back after closing |
| **Installer tests** | every release | an installer that doesn't install, start, work and uninstall cleanly (app and server) |

`CHANGES.md` is written once per change; the release notes, this README's "What's new" and the
landing page are generated from it.
</details>

<details>
<summary><b>Building and testing</b></summary>

Rust 1.95+ with the MSVC toolchain; WiX 5 for the installer.

```powershell
cargo build --release -p gridcraft -p gridcraft-server -p gridcraft-server-manager -p gridcraft-cli
#   target\release\DexteritySheets.exe         the app
#   target\release\DexSheetsServer.exe         the office server
#   target\release\DexSheetsServerManager.exe  its control panel
#   target\release\gridcraft-cli.exe     headless CLI (eval, convert, run commands)
pwsh packaging/windows/package.ps1 -Arch x64     # app and server Setup.exe + MSI, portable zip
```

Tests:

```powershell
cargo test --release -p gridcraft-collab                         # patches, convergence, real TCP server
py -3 packaging/dexterity/tests/lan_e2e.py target/release        # 3 windows + server, 19 checks
py -3 packaging/dexterity/tests/update_e2e.py old.msi new.msi target/release/DexSheetsServer.exe work
py -3 packaging/dexterity/tests/installer_smoke.py dist 1.2.3   # both installers: install, start, uninstall
py -3 packaging/dexterity/tests/server_installer_smoke.py dist 1.2.3   # server installers (as administrator)
py -3 packaging/dexterity/tests/server_manager_shots.py target/release media   # Server Manager screenshots
py -3 packaging/dexterity/tests/screenshots.py target/release    # regenerates docs/images + demo frames
py -3 packaging/dexterity/make_demo.py                           # docs/readme/demo.webp from the frames
```
</details>

## License and credits

Dexterity Sheets is built from [GridCraft](https://github.com/storytold/gridcraft) by the
ArtCraft team and contributors, dual-licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE); notices in [NOTICE](NOTICE), assets in
[ATTRIBUTION.md](ATTRIBUTION.md). Thank you to everyone who built GridCraft.

Dexterity Sheets is not affiliated with or endorsed by the ArtCraft team and ships none of its
trademarks. Microsoft Excel is a trademark of Microsoft Corporation; Excel was used only as a
black-box reference, and no Microsoft code, artwork or files are included.
