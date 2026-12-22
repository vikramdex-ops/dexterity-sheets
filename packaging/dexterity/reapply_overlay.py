"""Re-applies Dexterity Sheets' hooks and branding to upstream GridCraft files.

Used when an upstream merge had to take upstream's version of a file (typically after an upstream
refactor moved code around). Every step is idempotent: running it twice changes nothing more.
Anchors that are not found are reported, and the script exits 1, so a person can place that hook
by hand. Then run check_overlay.py and the tests.

    python packaging/dexterity/reapply_overlay.py
"""
import glob
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
problems = []
# Files the Dexterity release build runs that name the app's executable: gridcraft.exe in them
# becomes DexteritySheets.exe (end of this file); check_overlay.py refuses it in the same files.
EXE_NAMED = ("packaging/windows/package.ps1", "packaging/windows/gridcraft.wxs", "packaging/windows/test-desktop-shortcut.ps1")


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def write(path, text):
    with open(os.path.join(ROOT, path), "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def insert(path, marker, anchor, text, after=True):
    """Puts `text` after (or before) `anchor` unless `marker` is already there."""
    s = read(path)
    if marker in s:
        return
    if anchor not in s:
        problems.append(f"{path}: anchor not found for [{marker}]: {anchor[:70]!r}")
        return
    s = s.replace(anchor, anchor + text if after else text + anchor, 1)
    write(path, s)


def replace(path, old, new, required=True):
    s = read(path)
    if new in s and old not in s:
        return
    if old not in s:
        if required:
            problems.append(f"{path}: text not found: {old[:70]!r}")
        return
    write(path, s.replace(old, new))


# ---- Workspace: our crates and where they sit in the layering ----------------------------------
insert("Cargo.toml", 'gridcraft-collab = { path = "crates/collab" }', 'gridcraft-pdf = { path = "crates/pdf" }\n', 'gridcraft-collab = { path = "crates/collab" }\n')

# craft-pdf's `content` feature (on through craft-print on Windows) needs craft-libs' own vendored
# hayro-syntax (`TypedIter::committed`); craft-libs patches it only in its own workspace. Since
# GridCraft moved to craft-libs d525cf04 (after 0.20.0) the Windows build fails without this
# patch. It follows craft-pdf's craft-libs revision; skipped once upstream patches it itself.
s = read("Cargo.toml")
rev = re.search(r'^craft-pdf = \{ git = "https://github.com/storytold/craft-libs", rev = "([0-9a-f]{40})"', s, re.M)
HAYRO_PATCH = 'hayro-syntax = { git = "https://github.com/storytold/craft-libs", rev = "%s" }\n'
if not rev:
    problems.append("Cargo.toml: craft-pdf's craft-libs rev not found (hayro-syntax patch)")
elif re.search(r"^hayro-syntax = ", s.split("[patch.crates-io]", 1)[-1], re.M) is None and "[patch.crates-io]" in s:
    head, tail = s.split("[patch.crates-io]\n", 1)
    tail = re.sub(r"\A((?:[^\n\[][^\n]*\n)*)", lambda m: m.group(1)
        + "# Dexterity Sheets: craft-pdf's `content` feature (on through craft-print on Windows) calls\n"
        + "# `TypedIter::committed`, which only craft-libs' own vendored hayro-syntax has; craft-libs patches\n"
        + "# it in its workspace, which a dependent does not inherit. Same storytold revision as craft-libs.\n"
        + HAYRO_PATCH % rev.group(1), tail, count=1)
    write("Cargo.toml", head + "[patch.crates-io]\n" + tail)
else:
    write("Cargo.toml", re.sub(r'^(hayro-syntax = \{ git = "https://github.com/storytold/craft-libs", rev = ")[0-9a-f]{40}(" \})', lambda m: m.group(1) + rev.group(1) + m.group(2), s, flags=re.M))
LAYERS = "xtask/src/layers.rs"
insert(
    LAYERS,
    '("collab", Class::Layer(6))',
    '    ("mcp", Class::Layer(6)),\n',
    "    // LAN co-authoring (no UI toolkit); the UI builds on it.\n"
    '    ("collab", Class::Layer(6)),\n'
    '    ("server", Class::Layer(7)),\n'
    '    ("server-manager", Class::Layer(7)),\n',
)
insert(LAYERS, '&["collab", "ui-egui"]', '&["model", "xlsx"]', ', &["collab", "ui-egui"]')

# ---- UI hooks --------------------------------------------------------------------------------
UI = "crates/ui-egui/src"
insert(f"{UI}/lib.rs", "pub mod collab_ui;", "pub mod code_editor;\n", "pub mod collab_ui;\n")
insert(
    f"{UI}/lib.rs",
    "pub collab: collab_ui::Collab,",
    "pub struct SheetApp {\n    pub session: Session,\n",
    "    /// LAN co-authoring: the server connection and the shared workbooks open here.\n"
    "    pub collab: collab_ui::Collab,\n"
    "    /// The egui context, kept so commands can start network work that wakes the window.\n"
    "    pub collab_ctx: Option<egui::Context>,\n",
)
app_new = [p for p in [f"{UI}/app.rs", f"{UI}/lib.rs"] if "SheetApp {\n            session,\n" in read(p)]
if app_new:
    insert(app_new[0], "collab: Default::default(),", "SheetApp {\n            session,\n", "            collab: Default::default(),\n            collab_ctx: None,\n")
else:
    problems.append("SheetApp constructor (`SheetApp {\\n            session,`) not found")
tick_file = next((p for p in [f"{UI}/app.rs", f"{UI}/lib.rs"] if "control::poll(self, ctx);\n" in read(p)), None)
if tick_file:
    insert(
        tick_file,
        "collab_ui::tick(self, ctx);",
        "control::poll(self, ctx);\n",
        "        if self.collab_ctx.is_none() {\n            self.collab_ctx = Some(ctx.clone());\n        }\n        crate::collab_ui::tick(self, ctx);\n",
    )
else:
    problems.append("frame loop (`control::poll(self, ctx);`) not found")
cmd_file = next((p for p in [f"{UI}/app/commands.rs", f"{UI}/lib.rs"] if os.path.exists(os.path.join(ROOT, p)) and "fn run_ui_command(&mut self, id: &str, p: &Json) -> Option<Result<Json, String>> {\n" in read(p)), None)
if cmd_file:
    insert(
        cmd_file,
        "collab_ui::run_command(self, id, p)",
        "fn run_ui_command(&mut self, id: &str, p: &Json) -> Option<Result<Json, String>> {\n",
        "        if let Some(r) = crate::collab_ui::run_command(self, id, p) {\n            return Some(r);\n        }\n",
    )
else:
    problems.append("run_ui_command not found")
# The per-pane selection painting call: positional arguments before upstream #2711, a
# `SelectionPaintInput` struct since.
SELECTION_CALLS = (
    "        paint_selection(SelectionPaintInput { painter: &p, geo, sheet: sh, selection: sel, outline, tokens: t, app, rows: *rows, cols: *cols });\n",
    "        paint_selection(&p, geo, sh, sel, outline, t, app, *rows, *cols);\n",
)


def selection_call(text):
    return next((c for c in SELECTION_CALLS if c in text), None)


grid_file = next((p for p in sorted(glob.glob(os.path.join(ROOT, UI, "grid*", "*.rs"))) + [os.path.join(ROOT, UI, "grid.rs")] if os.path.exists(p) and selection_call(open(p, encoding="utf-8").read())), None)
if grid_file:
    rel = os.path.relpath(grid_file, ROOT).replace("\\", "/")
    insert(rel, "collab_ui::paint_peers(", selection_call(read(rel)), "        crate::collab_ui::paint_peers(&p, geo, sh, app, *rows, *cols);\n")
else:
    problems.append("grid selection painting not found")

review = f"{UI}/ribbon/review.rs" if os.path.exists(os.path.join(ROOT, UI, "ribbon", "review.rs")) else f"{UI}/ribbon.rs"
insert(
    review,
    '"collab.history"',
    "fn review(app: &mut SheetApp, ui: &mut Ui) {\n",
    '    // Shared workbooks (Dexterity Sheets LAN co-authoring).\n'
    '    if big_button(ui, Icon::Share, "Shared\\nWorkbooks", "Connect and open shared workbooks (File > Shared)", false).clicked() {\n'
    '        act(app, "collab.shared", json!({}));\n'
    "    }\n"
    '    if big_button(ui, Icon::Clock, "Edit\\nHistory", "Who changed what, and when", false).clicked() {\n'
    '        act(app, "collab.history", json!({}));\n'
    "    }\n"
    '    if big_button(ui, Icon::Book, "Versions", "Versions kept on the server", false).clicked() {\n'
    '        act(app, "collab.versions", json!({}));\n'
    "    }\n"
    "    sep(ui);\n",
)
title = f"{UI}/ribbon/title_bar.rs" if os.path.exists(os.path.join(ROOT, UI, "ribbon", "title_bar.rs")) else f"{UI}/ribbon.rs"
insert(
    title,
    "collab_ui::share_menu(app, ui)",
    "egui::Popup::menu(&share).show(|ui| {\n",
    "                    crate::collab_ui::share_menu(app, ui);\n"
    "                    ui.separator();\n",
)

# ---- Desktop app manifest: our executable name, no internet update checker --------------------
APP = "apps/gridcraft/Cargo.toml"
replace(APP, 'default-run = "gridcraft"\ndescription = "GridCraft desktop app"',
        'default-run = "DexteritySheets"\ndescription = "Dexterity Sheets desktop app (based on GridCraft)"', required=False)
replace(APP, "VERSIONINFO for gridcraft.exe", "VERSIONINFO for DexteritySheets.exe", required=False)
insert(
    APP,
    'name = "DexteritySheets"',
    "[lints]\nworkspace = true\n",
    "\n# The shipped desktop executable is `DexteritySheets` (`DexteritySheets.exe` on Windows); the\n"
    "# package keeps its name `gridcraft` (`cargo run -p gridcraft`).\n"
    '[[bin]]\nname = "DexteritySheets"\npath = "src/main.rs"\n',
)
# Earlier Dexterity Sheets builds removed upstream's craft-update; it is back (the GitHub update
# check in dex_ui/releases.rs uses its client), so a tree from those builds gets the lines again.
replace(APP, "# Dexterity Sheets: no craft-update (no update checker; the app never contacts the internet).\n", "craft-update = { workspace = true }\n", required=False)
replace("crates/ui-egui/Cargo.toml", "# Dexterity Sheets: no craft-update (no update checker; the app never contacts the internet).\n", "craft-update = { workspace = true }\n", required=False)
insert(
    APP,
    "windows-registry",
    'pollster = "1"\n',
    '# Regional settings (`regional.rs`): HKCU\\Control Panel\\International. Already in the tree.\nwindows-registry = "0.6"\n',
)

# ---- Excel parity additions: cmd/dex.rs and dex_ui.rs (docs/dexterity-parity-audit.md) ---------
insert("crates/engine/src/cmd.rs", "pub mod dex;", "pub mod data;\n", "pub mod dex;\n")
insert(
    "crates/engine/src/cmd.rs",
    "dex::specs().into_iter().filter(",
    "        v.extend(print::specs());\n",
    "        // Dexterity Sheets additions; an id upstream GridCraft registers itself is left to upstream's.\n"
    "        let dex: Vec<CommandSpec> = dex::specs().into_iter().filter(|d| !v.iter().any(|c| c.id == d.id)).collect();\n"
    "        v.extend(dex);\n",
)
insert(
    "crates/engine/src/lib.rs",
    "pub dex: cmd::dex::DexState,",
    "    pub comments_pane: bool,\n",
    "    /// Dexterity Sheets command state (Repeat, Focus Cell, validation circles).\n    pub dex: cmd::dex::DexState,\n",
)
insert(
    "crates/engine/src/lib.rs",
    "pub fn document_mut(&mut self, uid: u64)",
    "    pub fn active_mut(&mut self) -> Option<&mut DocState> {\n",
    "    /// The open workbook with this [`DocState::uid`], for changes that don't go through a command\n"
    "    /// (LAN co-authoring applies other people's edits this way).\n"
    "    pub fn document_mut(&mut self, uid: u64) -> Option<&mut DocState> {\n"
    "        self.docs.iter_mut().find(|d| d.uid == uid)\n"
    "    }\n",
    after=False,
)
insert(
    "crates/engine/src/lib.rs",
    "let dex_before =",
    "        let before = self.active().map(|d| (d.uid, d.wb.clone(), d.selection.clone()));\n",
    "        let dex_before = self.active().map(|d| (d.uid, d.revision));\n",
)
insert(
    "crates/engine/src/lib.rs",
    "cmd::dex::after_command(",
    "            self.bound_tail(uid);\n        }\n",
    "        if self.depth == 0 {\n            cmd::dex::after_command(self, id, &params, &result, dex_before);\n        }\n",
)
FUZZ = "crates/engine/tests/it/command_sequence_fuzz.rs"
s = read(FUZZ)
if '("edit.repeat", DEX)' not in s:
    dex_src = read("crates/engine/src/cmd/dex.rs") + "".join(
        read(os.path.relpath(p, ROOT)) for p in sorted(glob.glob(os.path.join(ROOT, "crates", "engine", "src", "cmd", "dex", "*.rs")))
    )
    dex_ids = re.findall(r'cmd!\(\s*(?:noundo |query )?"([A-Za-z.]+)"', dex_src)
    s2 = s.replace(
        "const EXCLUDED: &[(&str, &str)] = &[\n",
        "/// Dexterity Sheets keeps its own commands out of the random pool so the sequences stay the same\n"
        "/// as upstream GridCraft's, whose CI vets them.\n"
        'const DEX: &str = "Dexterity Sheets command, tested in cmd/dex.rs; kept out so sequences match upstream";\n'
        "const EXCLUDED: &[(&str, &str)] = &[\n"
        "    // Dexterity Sheets commands (crates/engine/src/cmd/dex.rs, tested there).\n"
        + "".join(f'    ("{i}", DEX),\n' for i in dex_ids),
        1,
    )
    if s2 == s:
        problems.append(f"{FUZZ}: EXCLUDED list not found")
    else:
        write(FUZZ, s2)
insert(f"{UI}/lib.rs", "pub mod dex_ui;", "pub mod collab_ui;\n", "pub mod dex_ui;\n")
insert("crates/ui-egui/tests/it/main.rs", "mod dex_parity;", "mod control_timeout;\n", "mod dex_parity;\n")
insert("crates/ui-egui/tests/it/main.rs", "mod dex_suite;", "mod dex_parity;\n", "mod dex_suite;\n")
insert("crates/ui-egui/tests/it/main.rs", "mod dex_project;", "mod dex_parity;\n", "mod dex_project;\n")
insert("crates/ui-egui/tests/it/main.rs", "mod dex_qc;", "mod dex_project;\n", "mod dex_qc;\n")
insert("crates/ui-egui/tests/it/main.rs", "mod dex_dexone;", "mod control_timeout;\n", "mod dex_dexone;\n")
# @mentions in comments: suggestions in the New Comment field and in replies.
replace(
    f"{UI}/dialogs/show.rs",
    '                            ui.add(egui::TextEdit::multiline(&mut s).desired_rows(4).desired_width(320.0)).labelled_by(label.id)\n',
    '                            crate::dex_ui::mention::field(ui, &mut s, d.name == "comment", |ui, s| {\n                                ui.add(egui::TextEdit::multiline(s).desired_rows(4).desired_width(320.0))\n                            })\n                            .labelled_by(label.id)\n',
    required=False,
)
replace(
    f"{UI}/panes.rs",
    '                        let r = ui.add(egui::TextEdit::singleline(&mut draft).hint_text("Reply…").desired_width(ui.available_width()));\n',
    '                        let r = crate::dex_ui::mention::field(ui, &mut draft, c.threaded, |ui, s| {\n                            ui.add(egui::TextEdit::singleline(s).hint_text("Reply…").desired_width(ui.available_width()))\n                        });\n',
    required=False,
)
insert(
    f"{UI}/dialogs/cond_format_rules.rs",
    "crate::dex_ui::new_rule_button(app, ui);",
    "pub(super) fn manage_rules(app: &mut SheetApp, ui: &mut egui::Ui) {\n",
    "    crate::dex_ui::new_rule_button(app, ui);\n",
)
replace(
    f"{UI}/dialogs/show.rs",
    "                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {\n"
    "                        ui.monospace(serde_json::to_string_pretty(&r.unwrap_or(Json::Null)).unwrap_or_default());\n"
    "                    });\n",
    "                    // Dexterity Sheets: readable tables and cell links instead of the raw result.\n"
    "                    crate::dex_ui::result_view(app, ui, &d.name, &r.unwrap_or(Json::Null));\n",
    required=False,
)
insert(
    f"{UI}/app/commands.rs",
    "crate::dex_ui::dialog_alias(name)",
    "    pub fn open_dialog(&mut self, name: &str, params: Json) {\n",
    "        if let Some((alias, p)) = crate::dex_ui::dialog_alias(name) {\n            return self.open_dialog(alias, p);\n        }\n",
)
insert(
    f"{UI}/app/commands.rs",
    "crate::dex_ui::run_command(self, id, p)",
    "        if let Some(r) = crate::collab_ui::run_command(self, id, p) {\n            return Some(r);\n        }\n",
    "        if let Some(r) = crate::dex_ui::run_command(self, id, p) {\n            return Some(r);\n        }\n",
)
insert(
    f"{UI}/backstage.rs",
    "dex_ui::project::info_row(",
    '    ui.add_space(22.0);\n    section(ui, lang, "Properties");\n',
    "    crate::dex_ui::project::info_row(app, ui);\n",
    after=False,
)
insert(
    f"{UI}/backstage.rs",
    "dex_ui::mytrackers::home_section(",
    '    section(ui, lang, "Recent");\n    recent_list(app, ui, bs, out, 8);\n',
    "    crate::dex_ui::mytrackers::home_section(app, ui, &mut out.page, &mut out.close);\n",
    after=False,
)
insert(
    f"{UI}/backstage.rs",
    "dex_ui::templates::new_page(",
    "    new_tiles(app, ui, out);\n",
    "    crate::dex_ui::templates::new_page(app, ui, &mut out.close);\n",
)
insert(
    f"{UI}/ribbon/formulas.rs",
    "dex_ui::tools::auditing_buttons(",
    "        crate::dex_ui::remove_arrows_button(app, ui);\n    });\n",
    "    ui.vertical(|ui| crate::dex_ui::tools::auditing_buttons(app, ui));\n",
)
insert(
    f"{UI}/ribbon/review.rs",
    "dex_ui::tools::review_buttons(",
    '        app.open_dialog("accessibility", json!({}));\n    }\n',
    "    crate::dex_ui::tools::review_buttons(app, ui);\n",
)
# The Connect quick panel: its button at the far left of the status bar (dex_ui/people.rs).
insert(
    f"{UI}/tabs.rs",
    "dex_ui::people::status_button(",
    "                let mode = match app.session.mode {\n",
    "                crate::dex_ui::people::status_button(app, ui);\n",
    after=False,
)
# @mentions typed in a cell's text: the cell editor's keys first, then the list under it.
insert(
    f"{UI}/formula_bar.rs",
    "dex_ui::mention::editor_keys(",
    "    let EditorKeyOutcome { action, arrow, cancel, to_python } = editor_shortcuts(",
    "    if !ed.is_formula()\n        && let Some(c) = crate::dex_ui::mention::editor_keys(ui, id, &mut ed.text, ed.caret)\n    {\n        (ed.caret, ed.anchor, ed.sync_caret, ed.completion) = (c, c, true, None);\n    }\n",
    after=False,
)
insert(
    f"{UI}/formula_bar.rs",
    "dex_ui::mention::editor_list(",
    "    show_editor_suggestions(ui, EditorSuggestion { app, id, resp: &resp, ed: &mut ed, galley: &output.galley, tokens: &t, mine });\n",
    "    if !ed.is_formula()\n        && let Some(c) = crate::dex_ui::mention::editor_list(ui, id, resp.rect, &mut ed.text, ed.caret)\n    {\n        (ed.caret, ed.anchor, ed.sync_caret, ed.request_focus, ed.completion) = (c, c, true, true, None);\n    }\n",
)
insert(
    f"{UI}/app/files.rs",
    "dex_ui::share::open_link(",
    "    pub fn open_path(&mut self, path: &str) {\n",
    "        // Dexterity Sheets: a dexterity:// link to a shared spreadsheet, not a file.\n        if crate::dex_ui::share::open_link(self, path) {\n            return;\n        }\n",
)
# Office suite (dex_ui::suite): Notes at the bottom right, the cell menu's office items, links in
# cells to the office apps.
insert(
    f"{UI}/tabs.rs",
    "dex_ui::suite::notes_button(",
    "                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {\n",
    "                    crate::dex_ui::suite::notes_button(app, ui, &t);\n",
)
insert(
    f"{UI}/grid/menus.rs",
    "dex_ui::suite::cell_menu(",
    # The first such block in the file is the cell menu's (the header menu's comes later).
    '                        "edit.paste" => app.paste_from_clipboard(),\n                        other => app.run_or_alert(other, json!({})),\n                    }\n                }\n            }\n',
    "            close |= crate::dex_ui::suite::cell_menu(app, ui);\n",
)
insert(
    f"{UI}/grid/interact.rs",
    "dex_ui::suite::follow_link(",
    "pub fn follow_link(app: &mut SheetApp, target: &str) {\n",
    "    if crate::dex_ui::suite::follow_link(app, target) {\n        return;\n    }\n",
)
# Help › About names Dexterity Sheets' own version (packaging/dexterity/VERSION). Upstream's line
# reads the build channel's version since GridCraft 0.19 (`crate::channel::version()`).
replace(f"{UI}/dialogs/about.rs", 'ui.label(format!("Version {}", crate::channel::version()));', 'ui.label(format!("Version {}", gridcraft_collab::APP_VERSION.trim()));', required=False)
insert(
    f"{UI}/dialogs/about.rs",
    "dex_ui::releases::about_details(",
    '            ui.label(format!("Version {}", gridcraft_collab::APP_VERSION.trim()));\n',
    "            crate::dex_ui::releases::about_details(ui);\n",
)
MAIN = "apps/gridcraft/src/main.rs"
insert(MAIN, "mod regional;", "mod print;\n", "mod regional;\n")
insert(
    MAIN,
    "regional::apply();",
    "    let mut session = Session::new();\n",
    "    // Regional settings (date order and separator, digit grouping) before any workbook is read.\n    regional::apply();\n",
    after=False,
)
replace(MAIN, '"../../../assets/app-icon/gridcraft-macos-512.png"', '"../../../assets/app-icon/dexterity-sheets-macos-512.png"', required=False)
replace(MAIN, '.map(|c| c.join("gridcraft"))', '.map(|c| c.join("dexterity-sheets"))', required=False)
# Since GridCraft 0.19 the settings folder is resolved in app_dirs.rs (code and its tests).
if os.path.exists(os.path.join(ROOT, "apps/gridcraft/src/app_dirs.rs")):
    replace("apps/gridcraft/src/app_dirs.rs", '.join("gridcraft")', '.join("dexterity-sheets")', required=False)
# Since GridCraft 0.21 app_dirs.rs asks gridcraft_mcp for that folder (`gridcraft-cli mcp` finds the
# open window there), so the window and the CLI both use Dexterity Sheets' own folder.
AGENTS = "crates/mcp/src/agents.rs"
if os.path.exists(os.path.join(ROOT, AGENTS)):
    replace(AGENTS, 'join("Library/Application Support/GridCraft")', 'join("Library/Application Support/Dexterity Sheets")', required=False)
    replace(AGENTS, 'PathBuf::from(a).join("GridCraft")', 'PathBuf::from(a).join("Dexterity Sheets")', required=False)
    replace(AGENTS, '.map(|c| c.join("gridcraft")),', '.map(|c| c.join("dexterity-sheets")),', required=False)
replace(MAIN, "//! GridCraft desktop app.\n", "//! Dexterity Sheets desktop app (GridCraft-based; the binary is `DexteritySheets`).\n", required=False)
replace(MAIN, "//! Usage: `gridcraft [", "//! Usage: `DexteritySheets [", required=False)
for p in glob.glob(os.path.join(ROOT, UI, "ribbon", "*.rs")):
    rel = os.path.relpath(p, ROOT).replace("\\", "/")
    if '"app.checkForUpdates"' in read(rel):
        insert(
            rel,
            "crate::dex_ui::releases::help_buttons(app, ui);",
            '        app.run_or_alert("app.checkForUpdates", json!({}));\n    }\n',
            "    crate::dex_ui::releases::help_buttons(app, ui);\n",
        )
insert(
    MAIN,
    "dex_ui::enable_desktop(",
    "    let mut app = SheetApp::new(session, services());\n",
    "    // Dexterity Sheets: crash recovery, links and notifications belong to the desktop app only.\n    gridcraft_ui_egui::dex_ui::enable_desktop();\n",
)
# The desktop's eframe::App wrapper held the SheetApp as `self.0` up to GridCraft 0.19 and as
# `self.app` since its multi-window shell.
APP_FIELD = "app" if "self.app.logic(ctx)" in read(MAIN) else "0"
insert(
    "apps/gridcraft/src/main.rs",
    "dex_ui::recovery::clean_exit(",
    "    fn on_exit(&mut self) {\n        print::finish_pending_jobs();\n",
    "        // Dexterity Sheets: a normal exit leaves no crash-recovery copies behind.\n        gridcraft_ui_egui::dex_ui::recovery::clean_exit(&mut self." + APP_FIELD + ");\n",
)
insert(
    f"{UI}/grid/show.rs",
    "crate::dex_ui::paint(",
    selection_call(read(f"{UI}/grid/show.rs")) or SELECTION_CALLS[0],
    "        crate::dex_ui::paint(&p, geo, sh, app, *rows, *cols);\n",
    after=False,
)
replace(
    f"{UI}/grid/keyboard.rs",
    "                    Key::F4 if !cmd => {}\n",
    "                    // Repeat the last action (Dexterity Sheets); nothing happens when there is none.\n"
    "                    Key::F4 if !cmd => {\n                        let _ = app.run(\"edit.repeat\", json!({}));\n                    }\n",
    required=False,
)
insert(
    f"{UI}/ribbon/shortcuts.rs",
    '("edit.repeat", json!({}))',
    '        Key::Y => Some(("edit.redo", json!({}))),\n',
    "        // Ctrl+Y redoes, or repeats the last action when there is nothing to redo (Dexterity Sheets).\n"
    '        Key::Y if app.session.active().is_some_and(|d| d.redo.is_empty()) => Some(("edit.repeat", json!({}))),\n',
    after=False,
)
replace(
    f"{UI}/ribbon/formulas.rs",
    '        if small_button(ui, Icon::Close, "Remove Arrows", "Remove Arrows", false).clicked() {\n            app.grid.trace = None;\n        }\n',
    "        crate::dex_ui::remove_arrows_button(app, ui);\n",
    required=False,
)
insert(
    f"{UI}/ribbon/data.rs",
    '"data.clearValidationCircles"',
    '                ("Circle Invalid Data", "data.circleInvalid", json!({})),\n',
    '                ("Clear Validation Circles", "data.clearValidationCircles", json!({})),\n',
)
insert(
    f"{UI}/ribbon/data.rs",
    "crate::dex_ui::dexone::get_data_buttons(app, ui);",
    '    sep(ui);\n    ui.vertical(|ui| {\n        let __k = small_button(ui, Icon::SortAsc, "", "Sort A to Z", false);',
    "    crate::dex_ui::dexone::get_data_buttons(app, ui);\n",
    after=False,
)
insert(
    f"{UI}/ribbon/data.rs",
    "crate::dex_ui::outline_buttons(app, ui);",
    '            app.open_dialog("outlineSettings", json!({}));\n        }\n    });\n',
    "    crate::dex_ui::outline_buttons(app, ui);\n",
)
insert(
    f"{UI}/ribbon/view.rs",
    "crate::dex_ui::focus_cell_button(app, ui);",
    '            act(app, "view.headings", json!({"on": h}));\n        }\n    });\n',
    "    ui.add_space(6.0);\n    crate::dex_ui::focus_cell_button(app, ui);\n",
)

# ---- Guarded tracker columns (cmd/dex/tracker.rs, dex_ui/tracker.rs) -----------------------------
insert("crates/engine/Cargo.toml", "regex = { workspace = true }", "gridcraft-math = { workspace = true }\n", "regex = { workspace = true }\n")
insert(
    f"{UI}/grid/menus.rs",
    '("Tracker Column…", "tracker.setColumn")',
    '                    ("Sort A to Z", "data.sortAscending"),\n',
    '                    ("Tracker Column…", "tracker.setColumn"),\n',
)

# ---- Highlight Row/Column (dex_ui/highlight.rs) ------------------------------------------------
replace(
    f"{UI}/grid/show.rs",
    "        let active_row = app.ui.highlight_active_row.then_some(sel.active.row);\n        paint_quadrant(QuadrantPaint {\n",
    "        let active_row = crate::dex_ui::highlight::upstream_row(app, sel.active.row);\n        paint_quadrant(QuadrantPaint {\n",
)
insert(
    f"{UI}/grid/show.rs",
    "crate::dex_ui::highlight::paint_headers(",
    "        paint_headers(&painter, &geo, sh, &sel, &t, &quads, &headings);\n",
    "        crate::dex_ui::highlight::paint_headers(&painter, &geo, sh, app, &quads);\n",
)
insert(
    f"{UI}/tabs.rs",
    "crate::dex_ui::highlight::status_button(",
    "                    for (icon, tip, mode, cmd) in [\n",
    "                    crate::dex_ui::highlight::status_button(app, ui, &t);\n",
    after=False,
)

# ---- UI test: File › Account shows Dexterity Sheets' own version -------------------------------
replace(
    "crates/ui-egui/tests/it/file_menu.rs",
    '    h.get_by_label(env!("CARGO_PKG_VERSION"));\n    h.get_by_label(env!("CARGO_PKG_LICENSE"));',
    "    // Dexterity Sheets shows its own version (packaging/dexterity/VERSION), not GridCraft's.\n"
    '    h.get_by_label(gridcraft_collab::APP_VERSION.trim());\n    h.get_by_label(env!("CARGO_PKG_LICENSE"));',
    required=False,
)

# ---- XLSX formulas: the fast path must still spell bare table names `Table[]` ------------------
# The code is in fmla/dex.rs (`TableNames`, set by the workbook writer); fmla.rs asks it by name.
insert(
    "crates/xlsx/src/fmla.rs",
    "pub(crate) mod dex;",
    "use gridcraft_model::{Formula, Sheet};\n",
    "\n// Dexterity Sheets: fmla/dex.rs (a bare table name is written `Table[]`).\npub(crate) mod dex;\n",
)
insert(
    "crates/xlsx/src/fmla.rs",
    "Expr::Name(n) => dex::is_table(n)",
    "            Expr::Struct(_) => true,\n",
    "            // Dexterity Sheets: a bare table name is written `Table[]` (fmla/dex.rs).\n"
    "            Expr::Name(n) => dex::is_table(n),\n",
)
insert(
    "crates/xlsx/src/fmla.rs",
    "Expr::Name(n) if dex::is_table(&n)",
    "        Expr::Struct(st) => Expr::Name(gridcraft_formula::printer::struct_ref_file(&st)),\n",
    "        // Dexterity Sheets: nor a bare table name: `=VLOOKUP(x,MTO,4,FALSE)` is `MTO[]` in a file\n"
    "        // (else `#NAME?`).\n"
    '        Expr::Name(n) if dex::is_table(&n) => Expr::Name(format!("{n}[]")),\n',
)
# The arm sits wherever upstream strips the `_xlpm.` prefixes of a formula read from a file: in
# `from_file` itself at first, in `strip_param_prefixes` since upstream split that out.
FMLA = "crates/xlsx/src/fmla.rs"
for indent in ("        ", "            "):
    if f"{indent}Expr::Call(n, args) => Expr::Call(strip_param_prefix(n), args),\n" in read(FMLA) or "Expr::Name(s.table)" in read(FMLA):
        insert(
            FMLA,
            "Expr::Name(s.table)",
            f"{indent}Expr::Call(n, args) => Expr::Call(strip_param_prefix(n), args),\n",
            f"{indent}// Dexterity Sheets: `Table[]` is how a bare table name is spelled in a file\n"
            f"{indent}// (fmla/dex.rs); it reads back as the bare name, the same range, so a formula keeps\n"
            f"{indent}// the text it was typed with. Tables and defined names share one namespace.\n"
            f"{indent}Expr::Struct(s) if !s.table.is_empty() && s.specifiers.is_empty() && s.col_start.is_none() && s.col_end.is_none() => {{\n"
            f"{indent}    Expr::Name(s.table)\n"
            f"{indent}}}\n",
        )
        break
else:
    problems.append(f"{FMLA}: where `_xlpm.` prefixes are stripped (`Expr::Call(n, args) => Expr::Call(strip_param_prefix(n), args),`) not found for [Expr::Name(s.table)]")
# Since GridCraft 0.19 the checks live in `validate_xlsx_workbook`, called first by the writer.
WRITE_ANCHOR = "    validate_xlsx_workbook(wb)?;\n" if "    validate_xlsx_workbook(wb)?;\n" in read("crates/xlsx/src/write.rs") else "    check_sheet_names(wb)?;\n"
insert(
    "crates/xlsx/src/write.rs",
    "crate::fmla::dex::TableNames::of(wb)",
    WRITE_ANCHOR,
    "    // Formulas written from here on spell this workbook's bare table names `Table[]`.\n    let _tables = crate::fmla::dex::TableNames::of(wb);\n",
)

# ---- Text files: the regional settings decide a date that reads both ways (crates/xlsx/src/csv/dex.rs)
CSV = "crates/xlsx/src/csv.rs"
insert(
    CSV,
    "mod dex;",
    "/// How many rows and bytes of a text file are read to decide each column's date order.\n",
    "// Dexterity Sheets: csv/dex.rs (the regional settings decide what the file leaves open).\nmod dex;\n\n",
    after=False,
)
replace(
    CSV,
    "            DateRule::MonthFirst | DateRule::Ambiguous => self.month_first,\n",
    "            DateRule::MonthFirst => self.month_first,\n"
    "            // Dexterity Sheets: the regional settings decide a date that reads both ways.\n"
    "            DateRule::Ambiguous => dex::ambiguous_serial(self.day_first, self.month_first),\n",
    required=False,
)
replace(
    CSV,
    '                format: Some(if self.time.is_some() { "m/d/yyyy h:mm" } else { "m/d/yyyy" }),\n',
    "                format: Some(dex::date_format(self.time.is_some())),\n",
    required=False,
)
replace(
    CSV,
    '                "column {}: every date is ambiguous, so it was read month first ({})",\n                col_to_letters(col as u32),\n',
    '                "column {}: every date is ambiguous, so it was read {} ({})",\n                col_to_letters(col as u32),\n                dex::ambiguous_order(),\n',
    required=False,
)


# Saved text files (CSV, tab-separated) carry a UTF-8 byte order mark, as Excel's "CSV UTF-8"
# (crates/xlsx/src/csv/dex.rs `with_bom`). `write_csv_limited` stays without it (upstream's tests
# and callers measure exact sizes with it). Since GridCraft 0.20 (`sep=` lines) the mark is added
# around upstream's writer instead of inside it.
replace(
    CSV,
    "    write_csv_limited(sheet, delimiter, MAX_CSV_BYTES, cell_text)\n",
    "    write_csv_limited(sheet, delimiter, MAX_CSV_BYTES, cell_text).map(dex::with_bom)\n",
)
replace(
    CSV,
    "    write_delimited(sheet, b'\\t', MAX_CSV_BYTES, false, cell_text)\n",
    "    write_delimited(sheet, b'\\t', MAX_CSV_BYTES, false, cell_text).map(dex::with_bom)\n",
    required=False,
)
# GridCraft 0.21 gave `write_delimited` a minimum column count, and Save As CSV now goes through
# `write_csv_with_min_columns` (empty trailing fields of an opened CSV are kept): both get the mark.
replace(
    CSV,
    "    write_delimited(sheet, b'\\t', MAX_CSV_BYTES, false, 0, cell_text)\n",
    "    write_delimited(sheet, b'\\t', MAX_CSV_BYTES, false, 0, cell_text).map(dex::with_bom)\n",
    required=False,
)
replace(
    CSV,
    "    write_delimited(sheet, delimiter, MAX_CSV_BYTES, true, min_columns.min(MAX_COLS), cell_text)\n",
    "    write_delimited(sheet, delimiter, MAX_CSV_BYTES, true, min_columns.min(MAX_COLS), cell_text).map(dex::with_bom)\n",
    required=False,
)
if "dex::with_bom" not in read(CSV).split("pub fn write_tsv", 1)[-1].split("\n}\n", 1)[0]:
    problems.append(f"{CSV}: write_tsv no longer adds the byte order mark (rule text not found)")
replace(
    CSV,
    "(CRLF line ends, UTF-8 without BOM). `cell_text` gives\n",
    "(CRLF line ends, UTF-8 with a byte order\n"
    "/// mark, as Excel's \"CSV UTF-8\": without it Excel reads the file in the system code page and `₹`,\n"
    "/// `°`, `±`, `Ø` come out garbled; an empty sheet is an empty file). `cell_text` gives\n",
    required=False,
)
replace(CSV, "/// [`write_csv`] with the output cap `limit` (bytes) given.\n", "/// [`write_csv`] with the output cap `limit` (bytes) given, and no byte order mark.\n", required=False)
# Upstream's tests of the `sep=` line, with the byte order mark Dexterity's saved text starts with.
csv_tests = "crates/xlsx/src/tests/csv_tests.rs"
s = read(csv_tests)
for old, new in [
    ('assert_eq!(saved, b"sep=,\\r\\nsep=;\\r\\nvalue\\r\\n");', 'assert_eq!(saved, b"\\xEF\\xBB\\xBFsep=,\\r\\nsep=;\\r\\nvalue\\r\\n");'),
    ('.unwrap(), b"separator\\r\\n");', '.unwrap(), b"\\xEF\\xBB\\xBFseparator\\r\\n");'),
    ('    assert_eq!(out, ",,,\\r\\n,', '    // UTF-8 with a byte order mark, as Excel\'s CSV UTF-8.\n    assert_eq!(out, "\\u{FEFF},,,\\r\\n,'),
    ('semi.starts_with(";;;\\r\\n;a,b;")', 'semi.starts_with("\\u{FEFF};;;\\r\\n;a,b;")'),
    ('assert_eq!(saved, b"a,\\"b,c\\"\\r\\n1,\\"2,3\\"\\r\\n");', 'assert_eq!(saved, b"\\xEF\\xBB\\xBFa,\\"b,c\\"\\r\\n1,\\"2,3\\"\\r\\n");'),
]:
    if new not in s and old in s:
        s = s.replace(old, new, 1)
write(csv_tests, s)

# ---- Built-in number format ids: upstream's test of its table follows Dexterity's rule ---------
# (only locale-independent ids are written as ids; tables.rs itself is listed in UPSTREAM.md).
TABLES = "crates/xlsx/src/tables.rs"
replace(
    TABLES,
    '        assert_eq!(builtin_id("[h]:mm:ss"), Some(46));\n',
    "        // Dexterity Sheets: 46 is one of the ids Excel shows by the reader's regional settings, so\n"
    "        // its code is written as a custom format.\n"
    '        assert_eq!(builtin_id("[h]:mm:ss"), None);\n',
    required=False,
)
replace(
    TABLES,
    "            let expected = if matches!(id, 5..=8 | 42 | 44) { None } else { Some(id) };\n",
    "            // Dexterity Sheets: every locale-dependent id (5-8, 14-22, 27-47), not only 5-8, 42 and 44.\n"
    "            let expected = if gridcraft_core::locale::is_locale_dependent_builtin(id) { None } else { Some(id) };\n",
    required=False,
)

# ---- Number-format golden test: Dexterity's rows (crates/numfmt/tests/dexterity) ----------------
GOLDEN = "crates/numfmt/tests/render_equality.rs"
insert(
    GOLDEN,
    "mod dexterity;",
    "fn fnv1a(s: &str) -> u64 {\n",
    "// Dexterity Sheets: the rows that differ here on purpose (tests/dexterity/mod.rs).\nmod dexterity;\n\n",
    after=False,
)
insert(
    GOLDEN,
    "dexterity::golden(name, golden)",
    "fn check(name: &str, rows: &[(String, String)], golden: &str, path: &str) {\n",
    "    // Dexterity Sheets: upstream's golden with our conditional-format rows in place of its own.\n"
    "    let golden = &dexterity::golden(name, golden);\n",
)

# ---- Number formats: regional settings (crates/numfmt/src/dex.rs) ---------------------------------
# Upstream's renderer stays as upstream writes it; these calls are the only Dexterity lines in it.
NUMFMT = "crates/numfmt/src"
insert(f"{NUMFMT}/lib.rs", "mod dex;", "mod decimal;\n", "mod dex;\n")
replace(
    f"{NUMFMT}/lib.rs",
    "            text: format_general_fit(n, GENERAL_WIDTH).unwrap_or_else(|| OVERFLOW.into()),\n",
    "            text: format_general_fit(n, GENERAL_WIDTH).map_or_else(|| OVERFLOW.into(), dex::general),\n",
    required=False,
)
# Since GridCraft 00e8f4fae0 General text is built once in `format_number` (`general_text`, `full`
# for Save As CSV/Text) and handed to `render_general`: the locale's decimal point goes on there.
replace(
    f"{NUMFMT}/lib.rs",
    "            |n: f64| Formatted { text: general_text(n, GENERAL_WIDTH).unwrap_or_else(|| OVERFLOW.into()), color: None, fill: None, numeric: true };\n",
    "            |n: f64| Formatted { text: general_text(n, GENERAL_WIDTH).map_or_else(|| OVERFLOW.into(), dex::general), color: None, fill: None, numeric: true };\n",
    required=False,
)
replace(
    f"{NUMFMT}/lib.rs",
    "            text: general_text(n, GENERAL_WIDTH).unwrap_or_else(|| OVERFLOW.into()),\n",
    "            text: general_text(n, GENERAL_WIDTH).map_or_else(|| OVERFLOW.into(), dex::general),\n",
    required=False,
)
replace(
    f"{NUMFMT}/lib.rs",
    '                let text = general_text(n.abs(), width).unwrap_or_else(|| "#".repeat(width.clamp(1, 11)));\n',
    '                let text = dex::general(general_text(n.abs(), width).unwrap_or_else(|| "#".repeat(width.clamp(1, 11))));\n',
    required=False,
)
replace(
    f"{NUMFMT}/lib.rs",
    "    let (f, overflow) = fmt.format_number(n, sys);\n",
    "    let (f, overflow) = dex::as_typed(|| fmt.format_number(n, sys));\n",
    required=False,
)
replace(
    f"{NUMFMT}/lib.rs",
    "    let (f, overflow) = fmt.format_number(n, sys, false);\n",
    "    let (f, overflow) = dex::as_typed(|| fmt.format_number(n, sys, false));\n",
    required=False,
)
# Which section a conditional format picks, and when it shows the minus sign, as Excel does
# (dex.rs `select`): upstream's `select` asks first, and a value no section takes can't be shown.
insert(
    f"{NUMFMT}/lib.rs",
    "dex::select(self.num_sections(), v)",
    "    fn select(&self, v: f64) -> Option<(&Section, bool)> {\n",
    "        // Dexterity Sheets: sections with conditions are picked as Excel does (dex.rs).\n"
    "        if let Some(picked) = dex::select(self.num_sections(), v) {\n            return picked.section();\n        }\n",
)
insert(
    f"{NUMFMT}/lib.rs",
    "dex::no_section(self.num_sections(), n)",
    "        let Some((sec, drop_sign)) = self.select(n) else { return (general(n), false) };\n",
    "        // Dexterity Sheets: a value no conditional section takes can't be shown (dex.rs).\n"
    "        if dex::no_section(self.num_sections(), n) {\n            return (dex::unshowable(), true);\n        }\n",
    after=False,
)
# Upstream's own test of the minus sign in conditional formats, with what Excel shows (the rest of
# Dexterity's tests are in dex/display_tests.rs).
replace(
    f"{NUMFMT}/tests.rs",
    '    assert_eq!(f("[<1]0.00;0", -5.0), "5.00");\n    assert_eq!(f("[>=1000]0,\\"K\\";0", -5.0), "5");\n',
    "    // Dexterity Sheets: a condition that admits more than negative numbers keeps the minus sign,\n"
    "    // and the second section of `[>=1000]…;…` takes everything else, signed (observed in Excel).\n"
    '    assert_eq!(f("[<1]0.00;0", -5.0), "-5.00");\n    assert_eq!(f("[>=1000]0,\\"K\\";0", -5.0), "-5");\n',
)
replace(
    f"{NUMFMT}/tests.rs",
    "    let (f, overflow) = fmt.format_number(n, sys, false);\n",
    "    let (f, overflow) = crate::dex::as_typed(|| fmt.format_number(n, sys, false));\n",
    required=False,
)
replace(
    f"{NUMFMT}/parse.rs",
    "            Tok::Date(_) | Tok::Fill(_) => out.push(t.clone()),\n",
    "            // `/` is the date separator: shown as the locale's (an escaped `\\/` is a literal).\n"
    "            Tok::Date(_) | Tok::Fill(_) | Tok::Slash => out.push(t.clone()),\n",
    required=False,
)
RENDER = f"{NUMFMT}/render.rs"
replace(
    RENDER,
    '            Tok::General => out.push(&format_general_fit(v, width).unwrap_or_else(|| "#".repeat(width.clamp(1, 11)))),\n',
    '            Tok::General => out.push(&crate::dex::general(format_general_fit(v, width).unwrap_or_else(|| "#".repeat(width.clamp(1, 11))))),\n',
    required=False,
)
replace(RENDER, "                        text.push('.');\n", "                        text.push(crate::dex::ctx().decimal);\n", required=False)
insert(
    RENDER,
    "Tok::Slash => out.text.push(crate::dex::ctx().date_sep)",
    "                    DatePart::AP(a, p) => text.push(if hour >= 12 { p } else { a }),\n                }\n            }\n",
    "            // Dexterity Sheets: the date separator (`\\/` and `\"/\"` are literal and stay `/`).\n"
    "            Tok::Slash => out.text.push(crate::dex::ctx().date_sep),\n",
)
replace(
    RENDER,
    "    let sep = |p: usize| thousands && p > 0 && p.is_multiple_of(3);\n",
    "    let dex = crate::dex::ctx();\n    let sep = |p: usize| thousands && dex.grouping.separator_at(p);\n",
    required=False,
)
replace(RENDER, "parts.buf.push(',');", "parts.buf.push(dex.thousands);", required=False)
replace(
    RENDER,
    "        if i > 0 && (n - i).is_multiple_of(3) {\n            s.push(',');\n",
    "        if i > 0 && crate::dex::ctx().grouping.separator_at(n - i) {\n            s.push(crate::dex::ctx().thousands);\n",
    required=False,
)
replace(RENDER, '            parts.set_piece(p, ".");\n', "            parts.set_piece(p, crate::dex::ctx().decimal.encode_utf8(&mut [0; 4]));\n", required=False)

# ---- Dexterity's tests live in `dex.rs` child modules of upstream's test files -------------------
# One `mod dex;` line each; the child module sees the parent's helpers through `use super::*`.
for path, after, what in [
    ("crates/engine/src/tests.rs", "use crate::Session;\n", "tests/dex.rs (tests of Dexterity behaviour in the engine)"),
    ("crates/xlsx/src/tests/csv_tests.rs", "use craft_csv::{decode_text, parse_records, sniff_delimiter};\n", "tests/csv_tests/dex.rs (byte order mark)"),
]:
    insert(path, "mod dex;", after, f"\n// Dexterity Sheets: {what}.\nmod dex;\n")

# ---- Windows packaging: upstream's install-policy check is for GridCraft's identity -----------
s = read("packaging/windows/package.ps1")
s2 = re.sub(r"# Check the compiled scope, path and registration contract before signing\.\r?\n& \(Join-Path \$PSScriptRoot 'check-install-policy\.ps1'\) -MsiPath \$Msi\r?\n",
            "# Dexterity Sheets: no check-install-policy.ps1 (it checks GridCraft's install identity, not ours).\n", s)
if s2 != s:
    write("packaging/windows/package.ps1", s2)

# ---- XLSX formulas: IFS, SWITCH, INDIRECT and CELL used as values keep array evaluation ---------
ARRAY = "crates/xlsx/src/array_formula.rs"
insert(ARRAY, "mod dex;", "use crate::FunctionInfo;\n", "\n// Dexterity Sheets: array_formula/dex.rs (formulas Excel would show with a spurious `@`).\nmod dex;\n")
insert(
    ARRAY,
    "dex::reference_function_used_as_value(",
    "    expr.walk(&mut |e| explicit |= matches!(e, Expr::Unary(UnOp::At, _)));\n",
    "    // Dexterity Sheets: IFS, SWITCH, INDIRECT or CELL used as a value is saved with array\n"
    "    // evaluation, as Excel saves its own, so Excel does not show it as `=@IFS(…)`.\n"
    "    if !explicit && dex::reference_function_used_as_value(&expr) {\n"
    "        return Export::Dynamic;\n"
    "    }\n",
)
replace(
    "crates/xlsx/src/tests/array_export.rs",
    '            ("SQRT(INDIRECT(\\"A1\\"))", false),\n',
    "            // Dexterity Sheets: saved with array evaluation, or Excel shows `SQRT(@INDIRECT(\"A1\"))`\n"
    "            // (array_formula/dex.rs).\n"
    '            ("SQRT(INDIRECT(\\"A1\\"))", true),\n',
    required=False,
)

# ---- Key tips: Alt, Q opens the command search --------------------------------------------------
replace(
    f"{UI}/keytips/keytips.json",
    '   "seq": "Q",\n   "kind": "command",\n   "target": "ui.search",\n   "pending": true,\n   "excel": "Search / Tell Me",\n   "note": "Alt+Q search box does not exist yet (issue #49)"\n',
    '   "seq": "Q",\n   "kind": "dialog",\n   "target": "commandSearch",\n   "excel": "Search / Tell Me",\n   "note": "Dexterity Sheets: Alt, Q opens the command search (the title bar\'s search icon)"\n',
    required=False,
)

# ---- Agents read RULES.md first ---------------------------------------------------------------
# Upstream keeps its agent instructions in AGENTS.md (CLAUDE.md points at it); both get the line.
POINTER = (
    "> **Dexterity Sheets:** read [`RULES.md`](RULES.md) first. Its rules (share from anywhere, no placeholders, performance budgets, docs and `CHANGES.md` in the same change, Excel and GridCraft kept current) bind every change here.\n"
    "> Where the rules below (written for official GridCraft's own repositories) and `RULES.md` differ, for example on how `main` changes, on CI and on releases, `RULES.md` wins in this repository.\n\n"
)
for doc in ("CLAUDE.md", "AGENTS.md"):
    if os.path.exists(os.path.join(ROOT, doc)) and "RULES.md" not in read(doc):
        write(doc, POINTER + read(doc))

# ---- File > Shared page ----------------------------------------------------------------------
B = f"{UI}/backstage.rs"
replace(B, "    Open,\n    Info,", "    Open,\n    Shared,\n    Info,")
s = read(B)
s2 = re.sub(r"pub const ALL: \[Page; 9\] =\s*\[Page::Home, Page::New, Page::Open, Page::Info,", "pub const ALL: [Page; 10] = [Page::Home, Page::New, Page::Open, Page::Shared, Page::Info,", s)
if s2 == s and "Page::Shared, Page::Info" not in s:
    problems.append("backstage Page::ALL not found")
write(B, s2)
insert(B, 'Page::Shared => "shared",', '            Page::Open => "open",\n', '            Page::Shared => "shared",\n')
insert(B, 'Page::Shared => "Shared",', '            Page::Open => "Open",\n', '            Page::Shared => "Shared",\n')
insert(B, "Page::Shared => Icon::Share,", "            Page::Open => Icon::OpenFolder,\n", "            Page::Shared => Icon::Share,\n")
replace(B, "for page in [Page::Home, Page::New, Page::Open] {", "for page in [Page::Home, Page::New, Page::Open, Page::Shared] {")
# Anchored on the `Page::Open => open_page(...)` arm whatever its arguments (GridCraft after 0.20.0 passes
# `&mut clear_recent` too), so a change to open_page's signature does not stop the sync.
s = read(B)
if "crate::collab_ui::shared_page" not in s:
    m = re.search(r"^ *Page::Open => open_page\([^\n]*\),\n", s, re.M)
    if m:
        write(B, s[: m.end()] + "                    Page::Shared => crate::collab_ui::shared_page(app, ui, &mut out.close),\n" + s[m.end():])
    else:
        problems.append(f"{B}: anchor not found for [crate::collab_ui::shared_page]: 'Page::Open => open_page(...)'")
replace(
    B,
    """        for (label, value) in
            [("Version", env!("CARGO_PKG_VERSION").to_string()), ("Platform", platform()), ("Licence", env!("CARGO_PKG_LICENSE").to_string())]
        {""",
    """        for (label, value) in [
            ("Version", gridcraft_collab::APP_VERSION.trim().to_string()),
            ("Publisher", "Dexterity Design Services Pvt. Ltd.".to_string()),
            ("Platform", platform()),
            ("Licence", env!("CARGO_PKG_LICENSE").to_string()),
            ("Based on", format!("GridCraft {} by the ArtCraft team (MIT/Apache-2.0)", gridcraft_collab::GRIDCRAFT_RELEASE.trim())),
        ] {""",
    required=False,
)
replace(
    B,
    """        for (label, value) in
            [("Version", crate::channel::version().to_string()), ("Platform", platform()), ("Licence", env!("CARGO_PKG_LICENSE").to_string())]
        {""",
    """        for (label, value) in [
            ("Version", gridcraft_collab::APP_VERSION.trim().to_string()),
            ("Publisher", "Dexterity Design Services Pvt. Ltd.".to_string()),
            ("Platform", platform()),
            ("Licence", env!("CARGO_PKG_LICENSE").to_string()),
            ("Based on", format!("GridCraft {} by the ArtCraft team (MIT/Apache-2.0)", gridcraft_collab::GRIDCRAFT_RELEASE.trim())),
        ] {""",
    required=False,
)
# Builds up to 1.4.1 named the workspace version here, which lags behind the release on main.
replace(
    B,
    'format!("GridCraft {} by the ArtCraft team (MIT/Apache-2.0)", env!("CARGO_PKG_VERSION"))',
    'format!("GridCraft {} by the ArtCraft team (MIT/Apache-2.0)", gridcraft_collab::GRIDCRAFT_RELEASE.trim())',
    required=False,
)

# ---- About dialog: no ArtCraft links, keep the attribution -----------------------------------
about = f"{UI}/dialogs/about.rs" if os.path.exists(os.path.join(ROOT, UI, "dialogs", "about.rs")) else f"{UI}/dialogs.rs"
replace(
    about,
    """            ui.label("A clean-room, open-source, Rust-native spreadsheet. Part of ArtCraft.");
            ui.hyperlink_to("getartcraft.com/apps/gridcraft", "https://getartcraft.com/apps/gridcraft");
            ui.hyperlink_to("Join the ArtCraft Discord", "https://discord.gg/artcraft");""",
    """            ui.label("Internal spreadsheet of Dexterity Design Services Pvt. Ltd.");
            ui.add_space(4.0);
            // Attribution required by the upstream licence (MIT OR Apache-2.0): keep it.
            ui.label("Based on GridCraft by the ArtCraft team (MIT/Apache-2.0).");""",
    required=False,
)
replace(about, 'ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));', 'ui.label(format!("Version {}", gridcraft_collab::APP_VERSION.trim()));', required=False)

# ---- Contributors: names as plain text (an internal LAN tool opens no websites) ---------------
replace(f"{UI}/credits.rs", 'ui.hyperlink_to(c.name(v.names), format!("https://github.com/{}", c.login))', "ui.label(c.name(v.names))", required=False)

# ---- Check for Updates goes to the office server ----------------------------------------------
for p in glob.glob(os.path.join(ROOT, UI, "ribbon", "*.rs")) + [os.path.join(ROOT, UI, "ribbon.rs")]:
    if os.path.exists(p):
        rel = os.path.relpath(p, ROOT).replace("\\", "/")
        replace(rel, '"Look for a newer GridCraft release"', '"Look for a newer Dexterity Sheets on the office server"', required=False)

# ---- Branding text: "GridCraft" in user-visible string literals -------------------------------
KEEP = re.compile(r"Based on GridCraft|GridCraft by the ArtCraft|GridCraft \{\} by|gridcraft-cli|GRIDCRAFT_|storytold/gridcraft|craft-fonts|ai\.storyteller")


def rebrand_text(text):
    out = []
    for line in text.splitlines(keepends=True):
        stripped = line.lstrip()
        if "GridCraft" in line and '"' in line and not KEEP.search(line) and not stripped.startswith("//"):
            line = re.sub(r'"([^"\n]*)"', lambda m: '"' + m.group(1).replace("GridCraft", "Dexterity Sheets") + '"', line)
        out.append(line)
    return "".join(out)


for pattern in [f"{UI}/**/*.rs", "apps/gridcraft/src/**/*.rs"]:
    for p in glob.glob(os.path.join(ROOT, pattern), recursive=True):
        if os.sep + "tests" + os.sep in p or p.endswith("tests.rs") or os.sep + "i18n" + os.sep in p:
            continue
        with open(p, encoding="utf-8") as f:
            t = f.read()
        n = rebrand_text(t)
        if n != t:
            with open(p, "w", encoding="utf-8", newline="\n") as f:
                f.write(n)

# ---- Engine tests the Excel-parity fixes changed ---------------------------------------------
E = "crates/engine/src"
edit_tests = f"{E}/cmd/edit/tests.rs" if os.path.exists(os.path.join(ROOT, E, "cmd", "edit", "tests.rs")) else f"{E}/cmd/edit.rs"
replace(edit_tests, "    // The default is unchanged: the dates swap, the thousands separator is a decimal point.\n",
        "    // The default is unchanged: the thousands separator is a decimal point. A dotted date is\n    // text where `.` isn't the date separator, as in Excel (en-US).\n", required=False)
replace(edit_tests, 'assert_eq!(get(&mut s, "A1")["text"], "5/4/2026", "dd.mm.yyyy read as mm.dd.yyyy");',
        'assert_eq!(get(&mut s, "A1")["value"], json!("05.04.2026"), "dotted dates stay text");', required=False)
# Upstream's range.setValues tests (GridCraft 0.15, #2255) take `05.04.2026` for a date. Here it
# is text, as above, so it is not among the conversions reported, and the date that survives the
# round trip is one typed with the separator.
replace(
    edit_tests,
    '    assert_eq!(r["convertedCount"], 4, "{r}");\n'
    '    assert_eq!(r["converted"][0], json!({"cell": "A1", "input": "05.04.2026", "stored": "5/4/2026"}), "{r}");\n'
    '    assert_eq!(r["converted"][1], json!({"cell": "B1", "input": "02/11/2026", "stored": "2/11/2026"}), "{r}");\n'
    '    assert_eq!(r["converted"][2], json!({"cell": "C1", "input": "2.500", "stored": "2.5"}), "{r}");\n'
    '    assert_eq!(r["converted"][3], json!({"cell": "D1", "input": "4.25 %", "stored": "4.25%"}), "{r}");\n',
    "    // Dexterity Sheets: a dotted date is text where `.` isn't the date separator (en-US), as in\n"
    "    // Excel, so A1 is stored as typed and is not a conversion.\n"
    '    assert_eq!(r["convertedCount"], 3, "{r}");\n'
    '    assert_eq!(r["converted"][0], json!({"cell": "B1", "input": "02/11/2026", "stored": "2/11/2026"}), "{r}");\n'
    '    assert_eq!(r["converted"][1], json!({"cell": "C1", "input": "2.500", "stored": "2.5"}), "{r}");\n'
    '    assert_eq!(r["converted"][2], json!({"cell": "D1", "input": "4.25 %", "stored": "4.25%"}), "{r}");\n',
    required=False,
)
replace(
    edit_tests,
    '    s.execute("range.setValues", json!({"range": "A3", "values": [["05.04.2026"]]})).unwrap();\n',
    "    // Dexterity Sheets: typed with the date separator (a dotted date stays text under en-US).\n"
    '    s.execute("range.setValues", json!({"range": "A3", "values": [["5/4/2026"]]})).unwrap();\n',
    required=False,
)
# File › Save As says that a password is refused (the refusal itself is in `save`, cmd/file.rs).
insert(
    f"{E}/cmd/file.rs",
    "a non-empty `password` is refused (saving encrypted files is not supported)",
    "or .pdf: a PDF of the active sheet)",
    "; a non-empty `password` is refused (saving encrypted files is not supported)",
)
io_tests = f"{E}/io/tests.rs" if os.path.exists(os.path.join(ROOT, E, "io", "tests.rs")) else f"{E}/io.rs"
s = read(io_tests)
s = re.sub(r'#\[cfg\(not\(target_arch = "wasm32"\)\)\]\n(#\[test\]\n[^\n]*\n(?:[^\n]*\n){0,12}?[^\n]*std::os::unix::fs::symlink)', r"// Unix symlinks; the test doesn't compile on Windows.\n#[cfg(unix)]\n\1", s, count=1)
pairs = [
    ('save_bytes(&wb, "cut list.csv").unwrap()).unwrap(), CUT_LIST);', 'save_bytes(&wb, "cut list.csv").unwrap()).unwrap(), bom(CUT_LIST));'),
    ('save_bytes(&wb, "copy.CSV").unwrap()).unwrap(), CUT_LIST);', 'save_bytes(&wb, "copy.CSV").unwrap()).unwrap(), bom(CUT_LIST));'),
    ('save_bytes(&wb, "plain.csv").unwrap()).unwrap(), commas);', 'save_bytes(&wb, "plain.csv").unwrap()).unwrap(), bom(commas));'),
    ('save_bytes(&wb, "tabs.csv").unwrap()).unwrap(), tabs);\n}', 'save_bytes(&wb, "tabs.csv").unwrap()).unwrap(), bom(tabs));\n    // Reopening a saved file reads the same cells (the mark is not part of A1).\n    let (again, _) = open_bytes("cut list.csv", &save_bytes(&wb, "tabs.csv").unwrap()).unwrap();\n    assert_eq!(String::from_utf8(save_bytes(&again, "tabs.csv").unwrap()).unwrap(), bom(tabs));\n}'),
    ('assert_eq!(save_bytes(&wb, "new.csv").unwrap(), b"a,1\\r\\n");', 'assert_eq!(save_bytes(&wb, "new.csv").unwrap(), b"\\xEF\\xBB\\xBFa,1\\r\\n");'),
    ('.starts_with("1,511,184,"));', '.starts_with("\\u{FEFF}1,511,184,"));'),
    ('assert_eq!(save_bytes(&tsv, "list.csv").unwrap(), b"a,b\\r\\n");', 'assert_eq!(save_bytes(&tsv, "list.csv").unwrap(), b"\\xEF\\xBB\\xBFa,b\\r\\n");'),
    ('assert_eq!(save_bytes(&tsv, "list.tsv").unwrap(), b"a\\tb\\r\\n");', 'assert_eq!(save_bytes(&tsv, "list.tsv").unwrap(), b"\\xEF\\xBB\\xBFa\\tb\\r\\n");'),
    ('assert_eq!(csv, "2026-01-01,', 'assert_eq!(csv, "\\u{FEFF}2026-01-01,'),
    ('assert!(tsv.starts_with("2026-01-01\\t', 'assert!(tsv.starts_with("\\u{FEFF}2026-01-01\\t'),
    ('format!("124412140710{separator}', 'format!("\\u{FEFF}124412140710{separator}'),
    ('format!("124412140710{s}', 'format!("\\u{FEFF}124412140710{s}'),
    ('assert_eq!(output, format!("{}\\r\\n", expected.join(sep)));', 'assert_eq!(output, format!("\\u{FEFF}{}\\r\\n", expected.join(sep)));'),
    # GridCraft 0.20's `sep=` line tests (the mark goes before the line; reading drops both).
    ('assert_eq!(String::from_utf8(saved.clone()).unwrap(), "Part,Note\\r\\n', 'assert_eq!(String::from_utf8(saved.clone()).unwrap(), "\\u{FEFF}Part,Note\\r\\n'),
    ('assert_eq!(save_bytes(&semi, "semi.csv").unwrap(), b"a;b\\r\\n");', 'assert_eq!(save_bytes(&semi, "semi.csv").unwrap(), b"\\xEF\\xBB\\xBFa;b\\r\\n");'),
    ('assert_eq!(saved, b"sep=;\\r\\na,b;x\\r\\n");', 'assert_eq!(saved, b"\\xEF\\xBB\\xBFsep=;\\r\\na,b;x\\r\\n");'),
    ('assert_eq!(saved, b"sep=,\\r\\na;b;c,d;e;f\\r\\n");', 'assert_eq!(saved, b"\\xEF\\xBB\\xBFsep=,\\r\\na;b;c,d;e;f\\r\\n");'),
    ('assert_eq!(saved, b"sep=;\\r\\nx\\r\\n");', 'assert_eq!(saved, b"\\xEF\\xBB\\xBFsep=;\\r\\nx\\r\\n");'),
    ('assert_eq!(csv, b"sep=,\\r\\nsep=;\\r\\nx\\r\\n");', 'assert_eq!(csv, b"\\xEF\\xBB\\xBFsep=,\\r\\nsep=;\\r\\nx\\r\\n");'),
    # GridCraft 0.21's test of a saved CSV's used bounds (opened files and fresh exports).
    ('assert_eq!(save_bytes(&wb, "source.csv").unwrap(), source.as_bytes());', 'assert_eq!(save_bytes(&wb, "source.csv").unwrap(), format!("\\u{FEFF}{source}").as_bytes());'),
    ('assert_eq!(save_bytes(&fresh, "fresh.csv").unwrap(), b"a,,c\\r\\n");', 'assert_eq!(save_bytes(&fresh, "fresh.csv").unwrap(), b"\\xEF\\xBB\\xBFa,,c\\r\\n");'),
    ('assert_eq!(save_bytes(&fresh, "fresh.tsv").unwrap(), b"a\\t\\tc\\r\\n");', 'assert_eq!(save_bytes(&fresh, "fresh.tsv").unwrap(), b"\\xEF\\xBB\\xBFa\\t\\tc\\r\\n");'),
]
for old, new in pairs:
    if new not in s and old in s:
        s = s.replace(old, new, 1)
if "let bom = |s: &str|" not in s and "bom(CUT_LIST)" in s:
    s = s.replace(
        "fn csv_save_keeps_the_separator_it_was_opened_with() {\n",
        "fn csv_save_keeps_the_separator_it_was_opened_with() {\n    // Saved text is UTF-8 with a byte order mark (Excel's CSV UTF-8); the separator is kept.\n    let bom = |s: &str| format!(\"\\u{FEFF}{s}\");\n",
        1,
    )
write(io_tests, s)
# GridCraft's test that imported locale built-in number-format ids are kept (after 0.20.0): E1's
# id 14 (m/d/yyyy) is written here as a custom format, Dexterity's rule (tables.rs), so the test
# matches custom ids by the code they hold. Every other expectation is upstream's.
replace(io_tests, '            assert!(xf.starts_with(&format!(r#"numFmtId="{id}" "#)), "{address}: {xf}");\n        }\n        assert_eq!(style_xml.matches("<numFmt ").count(), 1, "{style_xml}");\n        assert!(style_xml.contains(r#"<numFmt numFmtId="164" formatCode="0.000&quot; kg&quot;"/>"#), "{style_xml}");\n', '            // Dexterity Sheets: a locale-dependent built-in (14, m/d/yyyy) is written as a custom\n            // format with its own text (tables.rs), so custom ids are matched by the code they hold.\n            let written = xf.strip_prefix(r#"numFmtId=""#).and_then(|r| r.split_once(\'"\')).map(|(n, _)| n).unwrap();\n            let code_of = |n: &str| {\n                style_xml\n                    .split_once(&format!(r#"<numFmt numFmtId="{n}" formatCode=""#))\n                    .and_then(|(_, r)| r.split_once(\'"\'))\n                    .map(|(c, _)| c.to_string())\n            };\n            match id {\n                14 => assert_eq!(code_of(written).as_deref(), Some("m/d/yyyy"), "{address}: {xf}"),\n                164 => assert_eq!(code_of(written).as_deref(), Some("0.000&quot; kg&quot;"), "{address}: {xf}"),\n                _ => assert!(xf.starts_with(&format!(r#"numFmtId="{id}" "#)), "{address}: {xf}"),\n            }\n        }\n        assert_eq!(style_xml.matches("<numFmt ").count(), 2, "{style_xml}");\n', required=False)
# GridCraft 0.21's tests of empty trailing fields in a saved CSV (crates/engine/src/tests.rs): the
# saved text starts with Dexterity's byte order mark, then upstream's expected text.
engine_tests = f"{E}/tests.rs"
s = read(engine_tests)
for old, new in [
    (
        '        String::from_utf8(crate::io::base64_decode(reply["base64"].as_str().unwrap()).unwrap()).unwrap()\n    };\n    s.execute("cell.set", json!({"cell": "A2", "input": "EDITADO"})).unwrap();\n',
        '        let text = String::from_utf8(crate::io::base64_decode(reply["base64"].as_str().unwrap()).unwrap()).unwrap();\n'
        '        // Dexterity Sheets: saved text starts with a byte order mark (Excel\'s CSV UTF-8).\n'
        '        text.strip_prefix(\'\\u{FEFF}\').expect("byte order mark").to_string()\n    };\n    s.execute("cell.set", json!({"cell": "A2", "input": "EDITADO"})).unwrap();\n',
    ),
    (
        '[(";;\\r\\n", 3, "x;;\\r\\n"), ("\\r\\n", 0, "x\\r\\n"), ("", 0, "x\\r\\n")]',
        '[(";;\\r\\n", 3, "\\u{FEFF}x;;\\r\\n"), ("\\r\\n", 0, "\\u{FEFF}x\\r\\n"), ("", 0, "\\u{FEFF}x\\r\\n")]',
    ),
    # GridCraft's test of serial 60 in a values-only CSV export (1900 and 1904 date systems).
    ('"1900-02-28,1900-02-28T12:00:00,60,60.5,', '"\\u{FEFF}1900-02-28,1900-02-28T12:00:00,60,60.5,'),
    ('"1904-02-29,1904-02-29T12:00:00,1904-03-01,', '"\\u{FEFF}1904-02-29,1904-02-29T12:00:00,1904-03-01,'),
    # GridCraft's tests of a semicolon CSV saved, exported and saved as bytes.
    (
        '    assert_eq!(\n        std::fs::read_to_string(&path).unwrap(),\n        "1;511;184;P3_L1_led;2162PE;16;;1244121406FB',
        '    // CSV is written as UTF-8 with a byte order mark (Excel\'s CSV UTF-8).\n'
        '    assert_eq!(\n        std::fs::read_to_string(&path).unwrap(),\n        "\\u{FEFF}1;511;184;P3_L1_led;2162PE;16;;1244121406FB',
    ),
    ('.starts_with("1;511;184;"));', '.starts_with("\\u{FEFF}1;511;184;"));'),
    ('bytes.starts_with(b"1;511;184;")', 'bytes.starts_with(b"\\xEF\\xBB\\xBF1;511;184;")'),
    (
        "    let default = String::from_utf8(default).unwrap();\n    assert!(default.starts_with(",
        "    // Dexterity Sheets writes Excel's \"CSV UTF-8\" (a byte order mark first).\n"
        "    let default = String::from_utf8(default).unwrap();\n    let default = default.trim_start_matches('\\u{feff}');\n    assert!(default.starts_with(",
    ),
    (
        '        std::fs::read_to_string(&raw).unwrap(),\n        "1234.5,0.123456789,',
        '        std::fs::read_to_string(&raw).unwrap().trim_start_matches(\'\\u{feff}\'),\n        "1234.5,0.123456789,',
    ),
    ('.unwrap(), csv.replace(\'\\n\', "\\r\\n").as_bytes());', '.unwrap(), format!("\\u{FEFF}{}", csv.replace(\'\\n\', "\\r\\n")).as_bytes());'),
    ('.unwrap(), ",x,\\r\\n,,\\r\\n,,y\\r\\n");', '.unwrap(), "\\u{FEFF},x,\\r\\n,,\\r\\n,,y\\r\\n");'),
]:
    if new not in s and old in s:
        s = s.replace(old, new, 1)
write(engine_tests, s)

# ---- gridcraft-cli: DEXSHEETS_LOCALE ------------------------------------------------------------
# GridCraft main after 0.20.0 (ecf2ba8094) moved the CLI from main.rs into lib.rs (`run`) and args.rs (clap). Dexterity's
# regional-settings switch lives in apps/gridcraft-cli/src/dex_locale.rs; lib.rs gets the module
# and one call right after the sandbox's own arguments, and the top-level --help names the variable.
CLI_LIB = "apps/gridcraft-cli/src/lib.rs"
CLI_ARGS = "apps/gridcraft-cli/src/args.rs"
if os.path.exists(os.path.join(ROOT, CLI_LIB)):
    insert(CLI_LIB, "mod dex_locale;", "mod commands;\n", "mod dex_locale;\n")
    insert(
        CLI_LIB,
        "dex_locale::apply_locale()",
        "    if let Some(code) = gridcraft_sandbox::handle_args(&args) {\n        return code;\n    }\n",
        "    // Dexterity Sheets: DEXSHEETS_LOCALE (dex_locale.rs).\n"
        "    if let Err(e) = dex_locale::apply_locale() {\n"
        "        let _ = writeln!(err, \"error: {e}\");\n"
        "        return 1;\n"
        "    }\n",
    )
if os.path.exists(os.path.join(ROOT, CLI_ARGS)):
    replace(
        CLI_ARGS,
        "Environment:\\n  none: the CLI reads no environment variables of its own",
        "Environment:\\n  DEXSHEETS_LOCALE=en-IN|en-US   regional settings for typed dates/numbers and display (default en-US)",
    )

# ---- macOS packaging: the bundle holds DexteritySheets and Dexterity's icon ---------------------
MAC = "packaging/macos/package.sh"
if os.path.exists(os.path.join(ROOT, MAC)):
    replace(
        MAC,
        'cp "$WORK/bin/gridcraft" "$APP/Contents/MacOS/GridCraft"\n',
        '# Dexterity Sheets: cargo builds DexteritySheets; the bundle\'s executable name is unchanged.\n'
        'cp "$WORK/bin/DexteritySheets" "$APP/Contents/MacOS/GridCraft"\n',
        required=False,
    )
    replace(MAC, '"$ROOT/assets/app-icon/gridcraft.icns"', '"$ROOT/assets/app-icon/dexterity-sheets.icns"', required=False)
    # The binaries the bundle is assembled from: cargo builds DexteritySheets, not gridcraft.
    replace(MAC, "for bin in gridcraft gridcraft-cli; do\n", "for bin in DexteritySheets gridcraft-cli; do\n", required=False)

# ---- Windows packaging: the app's executable is DexteritySheets.exe ----------------------------
# A new upstream line naming gridcraft.exe (the nightly-identity check in package.ps1) failed the
# 1.7.8 installer build after its 30-minute compile. The CLI keeps its name, gridcraft-cli.exe,
# which this pattern does not match.
for path in EXE_NAMED:
    if os.path.exists(os.path.join(ROOT, path)):
        s = read(path)
        n = re.sub(r"(?<![\w-])gridcraft\.exe", "DexteritySheets.exe", s)
        if n != s:
            write(path, n)

for p in problems:
    print("REAPPLY:", p)
print("overlay re-applied" if not problems else f"{len(problems)} problem(s)")
sys.exit(1 if problems else 0)
