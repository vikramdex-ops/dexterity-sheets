//! Quality Check profiles (C8) and the required-template check (C9) in the desktop app.
//!
//! A profile is a named list of the ordinary `rules` of `data.qualityCheck`, stored as given.
//! Personal profiles are files in `%APPDATA%\Dexterity Sheets\QcProfiles`; the office's are on the
//! office server (`qc-profiles/`, published by administrators, copied from how templates work).
//! `data.qualityCheck {profile}` runs one; with no `profile` and no `rules`, a workbook whose
//! default profile is recorded (it was made from a template that names one) runs that. A rule
//! naming a column the register does not have is reported as not run; the rest still run.
//!
//! A workbook made from a template records "created from template X version N". When the project
//! tag is set and the office library marks a template "required for" the workbook's kind of
//! tracker, a workbook not made from it gets a yellow bar and one Quality Check finding. It is a
//! warning, never a block, and a workbook with no record of its origin is "template unknown".
//! The rules of that comparison are in `gridcraft_engine::cmd::dex::provenance`.
//!
//! Commands (UI-only): `qc.profiles {show?}`, `qc.saveProfile {name, rules, description?, office?,
//! overwrite?}` and `qc.deleteProfile {name, office?}`; `data.qualityCheck` takes `profile`.

use std::collections::HashSet;
use std::path::PathBuf;

use egui::{RichText, Ui, vec2};
use gridcraft_collab::proto::{ClientMsg, QcProfile, Role, TemplateInfo};
use gridcraft_engine::cmd::dex::{provenance, qcprofile};
use gridcraft_engine::model::Workbook;
use serde_json::{Value as Json, json};

use crate::SheetApp;

#[derive(Default)]
pub struct QcUi {
    /// The office's profiles as last sent by the server.
    pub office: Vec<QcProfile>,
    asked: bool,
    /// Where personal profiles are kept when not the default folder (tests).
    dir: Option<PathBuf>,
    window: bool,
    name: String,
    description: String,
    rules: String,
    as_office: bool,
    overwrite: bool,
    error: Option<String>,
    kind_edit: String,
    /// (document, required template) pairs the info bar has already been shown for.
    informed: HashSet<(u64, String)>,
    last_check_ms: f64,
}

impl QcUi {
    /// Keeps personal profiles in `dir` instead of `%APPDATA%\Dexterity Sheets\QcProfiles`.
    pub fn set_personal_dir(&mut self, dir: PathBuf) {
        self.dir = Some(dir);
    }

    fn personal_dir(&self) -> Option<PathBuf> {
        if let Some(d) = &self.dir {
            return Some(d.clone());
        }
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Dexterity Sheets").join("QcProfiles"))
    }
}

/// A personal profile as kept on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Personal {
    pub name: String,
    pub description: String,
    pub rules: Json,
}

fn read_personal(dir: Option<PathBuf>) -> Vec<Personal> {
    let Some(dir) = dir else { return Vec::new() };
    let mut v: Vec<Personal> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
                .filter_map(|p| {
                    let j: Json = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
                    let rules = j.get("rules")?.clone();
                    qcprofile::validate_rules(&rules).ok()?;
                    let name = j
                        .get("name")
                        .and_then(Json::as_str)
                        .map(str::to_string)
                        .or_else(|| p.file_stem().map(|s| s.to_string_lossy().into_owned()))?;
                    Some(Personal { name, description: j.get("description").and_then(Json::as_str).unwrap_or_default().to_string(), rules })
                })
                .take(500)
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

fn clean_name(n: &str) -> String {
    n.chars().filter(|c| !"\\/:*?\"<>|".contains(*c) && !c.is_control()).collect::<String>().trim().chars().take(80).collect()
}

/// The profile a name stands for: a personal one first, then the office's.
struct Found {
    source: &'static str,
    name: String,
    version: Option<u32>,
    rules: Json,
}

fn find(app: &SheetApp, name: &str) -> Option<Found> {
    let n = name.trim();
    if let Some(p) = read_personal(app.collab.qc.personal_dir()).into_iter().find(|p| p.name.eq_ignore_ascii_case(n)) {
        return Some(Found { source: "personal", name: p.name, version: None, rules: p.rules });
    }
    app.collab.qc.office.iter().find(|p| p.name.eq_ignore_ascii_case(n)).map(|p| Found {
        source: "office",
        name: p.name.clone(),
        version: Some(p.version),
        rules: p.rules.clone(),
    })
}

pub fn on_profiles(app: &mut SheetApp, list: Vec<QcProfile>) {
    app.collab.qc.office = list;
}

/// The templates of the office library as the required-template check needs them.
fn library(app: &SheetApp) -> Vec<provenance::Required> {
    app.collab
        .templates
        .list
        .iter()
        .map(|t| provenance::Required { id: t.id.clone(), name: t.name.clone(), version: t.version, required_for: t.mandatory.clone() })
        .collect()
}

/// `provenance::check_required_template` for the active workbook against the office library.
pub fn required_check(app: &SheetApp) -> Json {
    match app.session.active() {
        Some(d) => provenance::check_required_template(&d.wb, &library(app)),
        None => json!({"status": "notApplicable", "reason": "no workbook is open"}),
    }
}

/// Writes where a new workbook came from (an office template, or a personal one by its name) into
/// its document properties, before it is opened.
pub fn stamp(wb: &mut Workbook, office: Option<&TemplateInfo>, personal_name: &str) {
    match office {
        Some(t) => {
            let kind = t.mandatory.split([',', ';', '\n']).map(str::trim).find(|k| !k.is_empty()).map(str::to_string);
            let rec = provenance::TemplateRecord { id: t.id.clone(), name: t.name.clone(), version: Some(t.version) };
            provenance::set_template_record(wb, &rec, kind.as_deref(), Some(t.default_profile.as_str()));
        }
        None => {
            let rec = provenance::TemplateRecord { id: String::new(), name: personal_name.to_string(), version: None };
            provenance::set_template_record(wb, &rec, None, None);
        }
    }
}

/// `data.qualityCheck` with profiles: `profile` names one; with neither `profile` nor `rules`
/// the workbook's default profile runs when it has one and it is available here (`profile: ""`
/// asks for the standard checks). Adds `profile`, `requiredTemplate` and, when a tagged workbook
/// did not start from the template the office requires, one finding.
pub fn quality_check(app: &mut SheetApp, p: &Json) -> Result<Json, String> {
    let explicit = p.get("rules").is_some_and(|r| !r.is_null());
    let named = match p.get("profile") {
        None | Some(Json::Null) => None,
        Some(Json::String(s)) => Some(s.trim().to_string()),
        Some(_) => return Err("`profile` is the name of a Quality Check profile".into()),
    };
    if named.as_deref().is_some_and(|n| !n.is_empty()) && explicit {
        return Err("give `profile` or `rules`, not both".into());
    }
    let mut params = p.clone();
    if let Some(o) = params.as_object_mut() {
        o.remove("profile");
    }
    let wanted: Option<(String, bool)> = match &named {
        Some(n) if !n.is_empty() => Some((n.clone(), true)),
        Some(_) => None,
        None if !explicit => app.session.active().and_then(|d| provenance::default_profile(&d.wb)).map(|n| (n, false)),
        None => None,
    };
    let mut note: Option<String> = None;
    let mut used: Option<Found> = None;
    if let Some((name, asked_for)) = wanted {
        match find(app, &name) {
            Some(f) => used = Some(f),
            None if asked_for => {
                return Err(format!(
                    "no Quality Check profile \"{name}\": it is not one of yours (qc.profiles lists them){}",
                    if app.collab.signed_in() {
                        " and the office library does not have it"
                    } else {
                        ", and you are not connected to the office server (File › Shared), which keeps the office's"
                    }
                ));
            }
            None => {
                note = Some(format!(
                    "This workbook's default profile \"{name}\" is not available here, so the standard checks ran{}.",
                    if app.collab.signed_in() { "" } else { " (connect to the office server, File › Shared, to use the office's profile)" }
                ));
            }
        }
    }
    let mut r = match &used {
        Some(f) => qcprofile::run_rules(&mut app.session, &params, &f.rules).map_err(|e| e.to_string())?,
        None => app.session.run("data.qualityCheck", params)?,
    };
    if let Some(f) = &used {
        r["profile"] = json!({"name": f.name, "source": f.source, "version": f.version});
        let line = format!("Profile: {}{}", f.name, f.version.map_or(String::new(), |v| format!(" (office, version {v})")));
        r["note"] = json!(match r.get("note").and_then(Json::as_str) {
            Some(n) => format!("{line}. {n}"),
            None => line,
        });
    }
    if let Some(n) = note {
        r["note"] = json!(n);
    }
    let req = required_check(app);
    if req["status"] == "notFromRequired" {
        let made = req["madeFrom"]["name"].as_str().unwrap_or("another template");
        let message = format!("{} This workbook was made from '{made}'.", req["message"].as_str().unwrap_or(""));
        if let Some(issues) = r.get_mut("issues").and_then(Json::as_array_mut) {
            issues.insert(
                0,
                json!({"check": "requiredTemplate", "cell": null, "message": message, "suggestion": "Warning only: nothing is blocked. Create the tracker from the required template and copy the data across."}),
            );
        }
        if let Some(c) = r.get_mut("counts").and_then(Json::as_object_mut) {
            c.insert("requiredTemplate".into(), json!(1));
        }
    }
    r["requiredTemplate"] = req;
    Ok(r)
}

pub fn run_command(app: &mut SheetApp, id: &str, p: &Json) -> Option<Result<Json, String>> {
    let s = |k: &str| p.get(k).and_then(Json::as_str).map(str::to_string);
    let flag = |k: &str| p.get(k).and_then(Json::as_bool) == Some(true);
    let admin = app.collab.me.as_ref().is_some_and(|m| m.role == Role::Admin);
    Some(match id {
        "qc.profiles" => {
            if flag("show") {
                app.collab.qc.window = true;
            }
            if app.collab.signed_in() {
                app.collab.send(ClientMsg::ListQcProfiles);
            }
            let mine = read_personal(app.collab.qc.personal_dir());
            let default = app.session.active().and_then(|d| provenance::default_profile(&d.wb));
            Ok(json!({
                "personal": mine.iter().map(|m| json!({"name": m.name, "description": m.description, "rules": m.rules.as_array().map_or(0, Vec::len)})).collect::<Vec<_>>(),
                "office": app.collab.qc.office.iter().map(|o| json!({"id": o.id, "name": o.name, "description": o.description, "version": o.version, "rules": o.rules.as_array().map_or(0, Vec::len)})).collect::<Vec<_>>(),
                "default": default,
                "signedIn": app.collab.signed_in(),
            }))
        }
        "qc.saveProfile" => {
            let name = clean_name(&s("name").unwrap_or_default());
            if name.is_empty() {
                return Some(Err("give the profile a name".into()));
            }
            let Some(rules) = p.get("rules").filter(|r| !r.is_null()).cloned() else {
                return Some(Err("give the profile's `rules`: the same list data.qualityCheck takes".into()));
            };
            if let Err(e) = qcprofile::validate_rules(&rules) {
                return Some(Err(e));
            }
            let description = s("description").unwrap_or_default();
            if flag("office") {
                if !app.collab.signed_in() {
                    return Some(Err("Connect to the office server first (File › Shared).".into()));
                }
                if !admin {
                    return Some(Err("Office profiles are published by an administrator; keep this one as a personal profile.".into()));
                }
                app.collab.send(ClientMsg::PublishQcProfile { id: None, name: name.clone(), description, rules });
                return Some(Ok(json!({"published": name})));
            }
            let Some(dir) = app.collab.qc.personal_dir() else { return Some(Err("no folder for personal profiles".into())) };
            let path = dir.join(format!("{name}.json"));
            if path.exists() && !flag("overwrite") {
                return Some(Err(format!(
                    "You already have a profile named \"{name}\": give this one another name, or pass `overwrite: true` to replace it."
                )));
            }
            let body = serde_json::to_vec_pretty(&json!({"name": name, "description": description, "rules": rules})).unwrap_or_default();
            std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(&path, body))
                .map(|()| json!({"saved": path.to_string_lossy()}))
                .map_err(|e| e.to_string())
        }
        "qc.deleteProfile" => {
            let name = s("name").unwrap_or_default();
            if flag("office") {
                if !admin {
                    return Some(Err("Only an administrator removes office profiles.".into()));
                }
                let Some(o) = app.collab.qc.office.iter().find(|o| o.name.eq_ignore_ascii_case(name.trim())).map(|o| o.id.clone()) else {
                    return Some(Err(format!("no office profile \"{name}\"")));
                };
                app.collab.send(ClientMsg::DeleteQcProfile { id: o });
                return Some(Ok(json!({"removed": name})));
            }
            let Some(dir) = app.collab.qc.personal_dir() else { return Some(Err("no folder for personal profiles".into())) };
            let file = std::fs::read_dir(&dir).ok().and_then(|rd| {
                rd.flatten().map(|e| e.path()).find(|p| {
                    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"))
                        && std::fs::read(p)
                            .ok()
                            .and_then(|b| serde_json::from_slice::<Json>(&b).ok())
                            .is_some_and(|j| j.get("name").and_then(Json::as_str).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
                })
            });
            match file {
                Some(f) => std::fs::remove_file(&f).map(|()| json!({"removed": name})).map_err(|e| e.to_string()),
                None => Err(format!("no personal profile \"{name}\"")),
            }
        }
        _ => return None,
    })
}

/// The profile row of the Quality Check results window: which profile ran, and a list to run
/// another one. Returns the name to run (`""`: the standard checks).
pub fn picker(app: &mut SheetApp, ui: &mut Ui, shown: &Json) -> Option<String> {
    let current = shown["profile"]["name"].as_str().map(str::to_string);
    let mut pick: Option<String> = None;
    ui.horizontal(|ui| {
        ui.label("Profile");
        craft_ui::ComboBox::from_id_salt("dex_qc_profile").selected_text(current.clone().unwrap_or_else(|| "Standard checks".into())).show_ui(
            ui,
            |ui| {
                if ui.selectable_label(current.is_none(), "Standard checks").clicked() {
                    pick = Some(String::new());
                }
                for m in read_personal(app.collab.qc.personal_dir()) {
                    if ui.selectable_label(current.as_deref() == Some(m.name.as_str()), format!("{} (mine)", m.name)).clicked() {
                        pick = Some(m.name);
                    }
                }
                for o in &app.collab.qc.office {
                    if ui.selectable_label(current.as_deref() == Some(o.name.as_str()), format!("{} (office)", o.name)).clicked() {
                        pick = Some(o.name.clone());
                    }
                }
            },
        );
        if ui.button("Manage profiles…").clicked() {
            app.collab.qc.window = true;
        }
    });
    pick
}

/// The Quality Check profiles window (list, load, delete, save) and the per-frame upkeep: the
/// office's profiles asked for once signed in, and the required-template bar.
pub fn windows(app: &mut SheetApp, ctx: &egui::Context) {
    tick(app);
    if !app.collab.qc.window {
        return;
    }
    let mut open = true;
    let mut act: Option<(&'static str, Json)> = None;
    let admin = app.collab.me.as_ref().is_some_and(|m| m.role == Role::Admin);
    let mine = read_personal(app.collab.qc.personal_dir());
    egui::Window::new("Quality Check profiles").collapsible(false).open(&mut open).default_width(560.0).show(ctx, |ui| {
        ui.label(RichText::new("A profile is a named list of checks. A check naming a column this register does not have is reported as not run; the others still run.").weak());
        ui.strong("My profiles");
        if mine.is_empty() {
            ui.label(RichText::new("None yet.").weak());
        }
        for m in &mine {
            ui.horizontal(|ui| {
                ui.label(format!("{} ({} checks)", m.name, m.rules.as_array().map_or(0, Vec::len)));
                if ui.small_button("Load").clicked() {
                    act = Some(("load", json!({"name": m.name, "description": m.description, "rules": m.rules})));
                }
                if ui.small_button("Delete").clicked() {
                    act = Some(("delete", json!({"name": m.name})));
                }
            });
        }
        ui.add_space(4.0);
        ui.strong("Office profiles");
        if app.collab.qc.office.is_empty() {
            ui.label(RichText::new(if app.collab.signed_in() { "None published yet." } else { "Connect to the office server (File › Shared) to see them." }).weak());
        }
        for o in &app.collab.qc.office {
            ui.horizontal(|ui| {
                ui.label(format!("{} · version {} · {} checks", o.name, o.version, o.rules.as_array().map_or(0, Vec::len)));
                if ui.small_button("Load").clicked() {
                    act = Some(("load", json!({"name": o.name, "description": o.description, "rules": o.rules})));
                }
                if admin && ui.small_button("Remove").clicked() {
                    act = Some(("deleteOffice", json!({"name": o.name})));
                }
            });
        }
        ui.separator();
        ui.strong("Save a profile");
        let q = &mut app.collab.qc;
        egui::Grid::new("dex_qc_save").num_columns(2).spacing(vec2(10.0, 4.0)).show(ui, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut q.name);
            ui.end_row();
            ui.label("Description");
            ui.text_edit_singleline(&mut q.description);
            ui.end_row();
            ui.label("Checks");
            ui.add(egui::TextEdit::multiline(&mut q.rules).desired_rows(5).desired_width(380.0).hint_text("[{\"check\": \"duplicate\", \"column\": \"Doc No\"}]"));
            ui.end_row();
            if admin {
                ui.label("Where");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut q.as_office, false, "My profiles");
                    ui.radio_value(&mut q.as_office, true, "Office library");
                });
                ui.end_row();
            }
            if !q.as_office {
                ui.label("");
                ui.checkbox(&mut q.overwrite, "Replace my profile of this name if there is one");
                ui.end_row();
            }
        });
        if ui.add_enabled(!q.name.trim().is_empty(), egui::Button::new("Save profile")).clicked() {
            act = Some(("save", Json::Null));
        }
        if let Some(e) = &q.error {
            ui.colored_label(egui::Color32::from_rgb(0xd0, 0x30, 0x30), e);
        }
    });
    match act {
        Some(("load", v)) => {
            let q = &mut app.collab.qc;
            q.name = v["name"].as_str().unwrap_or_default().to_string();
            q.description = v["description"].as_str().unwrap_or_default().to_string();
            q.rules = serde_json::to_string_pretty(&v["rules"]).unwrap_or_default();
            q.overwrite = true;
            q.error = None;
        }
        Some(("delete", v)) => {
            if let Some(Err(e)) = run_command(app, "qc.deleteProfile", &v) {
                app.collab.qc.error = Some(e);
            }
        }
        Some(("deleteOffice", v)) => {
            let p = json!({"name": v["name"], "office": true});
            if let Some(Err(e)) = run_command(app, "qc.deleteProfile", &p) {
                app.collab.qc.error = Some(e);
            }
        }
        Some(("save", _)) => {
            let q = &app.collab.qc;
            let (name, description, text, office, overwrite) =
                (q.name.clone(), q.description.clone(), q.rules.clone(), q.as_office && admin, q.overwrite);
            let rules: Result<Json, String> = serde_json::from_str(&text).map_err(|e| format!("The checks are not valid JSON: {e}"));
            let r = rules.and_then(|rules| {
                let p = json!({"name": name, "description": description, "rules": rules, "office": office, "overwrite": overwrite});
                run_command(app, "qc.saveProfile", &p).unwrap_or(Ok(Json::Null))
            });
            match r {
                Ok(_) => {
                    app.collab.qc.error = None;
                    app.toast = Some(("Profile saved.".into(), crate::now_ms()));
                }
                Err(e) => app.collab.qc.error = Some(e),
            }
        }
        _ => {}
    }
    if !open {
        app.collab.qc.window = false;
    }
}

/// Once a second: asks for the office's profiles and templates when signed in, and shows the
/// yellow bar when the active workbook is tagged, has a recorded origin and that origin is not
/// the template the office requires for its kind of tracker (once per workbook and template).
fn tick(app: &mut SheetApp) {
    if !app.collab.signed_in() {
        app.collab.qc.asked = false;
    } else if !app.collab.qc.asked {
        app.collab.qc.asked = true;
        app.collab.send(ClientMsg::ListQcProfiles);
    }
    let now = crate::clock::monotonic_ms();
    if now - app.collab.qc.last_check_ms < 1000.0 {
        return;
    }
    app.collab.qc.last_check_ms = now;
    crate::dex_ui::templates::ask_list(app);
    let Some(uid) = app.session.active().map(|d| d.uid) else { return };
    if app.collab.templates.list.is_empty() || app.notice.is_some() {
        return;
    }
    let r = required_check(app);
    if r["status"] != "notFromRequired" {
        return;
    }
    let key = (uid, r["required"]["id"].as_str().unwrap_or_default().to_string());
    if app.collab.qc.informed.contains(&key) {
        return;
    }
    app.collab.qc.informed.insert(key);
    let made = r["madeFrom"]["name"].as_str().unwrap_or("another template");
    app.notice = Some(crate::Notice {
        text: format!("{} This workbook was made from '{made}'. This is a warning only: nothing is blocked.", r["message"].as_str().unwrap_or("")),
        kind: crate::NoticeKind::Warning,
        action: None,
    });
}

/// File › Info: the kind of tracker, the template the workbook came from and its default profile.
pub fn info_rows(app: &mut SheetApp, ui: &mut Ui) {
    let Some(d) = app.session.active() else { return };
    let kind = provenance::tracker_type(&d.wb);
    let origin = provenance::template_record(&d.wb);
    let profile = provenance::default_profile(&d.wb);
    let req = required_check(app);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Kind of tracker").strong());
        match &kind {
            Some(k) => ui.label(RichText::new(k).strong()),
            None => ui.label(RichText::new("not set").weak()),
        };
    });
    let mut set: Option<String> = None;
    ui.horizontal(|ui| {
        let edit = &mut app.collab.qc.kind_edit;
        let r = ui.add(egui::TextEdit::singleline(edit).hint_text("e.g. Line List").desired_width(180.0));
        let typed = edit.trim().to_string();
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.add_enabled(!typed.is_empty(), egui::Button::new("Set kind")).on_disabled_hover_text("Type the kind of tracker first").clicked()
            || enter)
            && !typed.is_empty()
        {
            set = Some(typed);
        }
        if kind.is_some() && ui.button("Clear kind").clicked() {
            set = Some(String::new());
        }
    });
    if let Some(k) = set {
        app.collab.qc.kind_edit.clear();
        app.run_or_alert("workbook.setTrackerType", json!({"kind": k}));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("Made from template").strong());
        match &origin {
            Some(o) => ui.label(match o.version {
                Some(v) => format!("{} version {v}", o.name),
                None => o.name.clone(),
            }),
            None => ui.label(RichText::new("not recorded (template unknown)").weak()),
        };
    });
    if let Some(p) = profile {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Quality Check profile").strong());
            ui.label(p);
        });
    }
    if req["status"] == "notFromRequired" {
        ui.label(RichText::new(req["message"].as_str().unwrap_or("")).color(egui::Color32::from_rgb(0xb0, 0x60, 0x00)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_path_characters_and_stay_short() {
        assert_eq!(clean_name(" a/b:c*? "), "abc");
        assert_eq!(clean_name(&"x".repeat(200)).len(), 80);
    }

    #[test]
    fn the_tracker_type_comes_from_the_first_required_for_kind() {
        let mut wb = Workbook::new();
        let t = TemplateInfo {
            id: "t".into(),
            name: "Line list".into(),
            mandatory: " Line List ; Valve list".into(),
            version: 3,
            ..TemplateInfo::default()
        };
        stamp(&mut wb, Some(&t), "");
        assert_eq!(provenance::tracker_type(&wb).as_deref(), Some("Line List"));
        assert_eq!(provenance::template_record(&wb).map(|r| (r.id, r.version)), Some(("t".to_string(), Some(3))));
        let mut other = Workbook::new();
        stamp(&mut other, None, "My own");
        assert_eq!(provenance::template_record(&other).map(|r| (r.name, r.version)), Some(("My own".to_string(), None)));
        assert_eq!(provenance::tracker_type(&other), None);
    }
}
