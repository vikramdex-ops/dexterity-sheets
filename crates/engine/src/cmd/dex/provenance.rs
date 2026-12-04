//! Where a workbook came from, kept as custom document properties (so they travel with the file
//! and Excel shows them): the template it was created from and its version, the kind of tracker
//! it is, and the Quality Check profile it runs by default. [`check_required_template`] says
//! whether a tagged workbook started from the template the office requires for its kind of
//! tracker. It is a plain comparison of recorded facts, never a block and never a guess: a
//! workbook with no record of its origin is "template unknown" and gets no finding.

use gridcraft_model::Workbook;
use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, bad, cmd, edit, has_doc, str_param};
use super::{docprops, project};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "workbook.setTrackerType",
            "Set Tracker Type",
            ["File", "Info"],
            None,
            "{kind: \"Line List\" | \"\" (clears it)} → {kind, previous}: the kind of tracker this workbook is (a custom document property named Tracker Type); the office's \"required for\" template check compares it",
            has_doc,
            set_tracker_type_cmd
        ),
        cmd!(
            query "workbook.provenance",
            "Workbook Origin",
            ["File", "Info"],
            None,
            "{} → {template: {id, name, version} | null, trackerType, defaultProfile}: the template this workbook was created from, the kind of tracker it is, and the Quality Check profile it runs by default (document properties; empty when never recorded)",
            has_doc,
            provenance_query
        ),
    ]
}

fn set_tracker_type_cmd(s: &mut Session, p: &Json) -> Result<Json> {
    let Some(kind) = str_param(p, "kind") else { return Err(bad("workbook.setTrackerType", "give the kind of tracker as `kind` (\"\" clears it)")) };
    let kind = kind.trim().to_string();
    if kind.chars().count() > 80 || kind.chars().any(char::is_control) {
        return Err(bad("workbook.setTrackerType", "a kind of tracker is at most 80 characters with no control characters"));
    }
    let previous = tracker_type(&s.doc()?.wb);
    edit(s, |cx| {
        set_tracker_type(&mut cx.wb, &kind);
        Ok(())
    })?;
    Ok(json!({"kind": if kind.is_empty() { Json::Null } else { json!(kind) }, "previous": previous}))
}

fn provenance_query(s: &mut Session, _: &Json) -> Result<Json> {
    let wb = &s.doc()?.wb;
    let template = template_record(wb).map(|t| json!({"id": t.id, "name": t.name, "version": t.version}));
    Ok(json!({"template": template, "trackerType": tracker_type(wb), "defaultProfile": default_profile(wb)}))
}

pub const TEMPLATE_ID: &str = "Dexterity Template Id";
pub const TEMPLATE_NAME: &str = "Dexterity Template";
pub const TEMPLATE_VERSION: &str = "Dexterity Template Version";
pub const TRACKER_TYPE: &str = "Tracker Type";
pub const QC_PROFILE: &str = "Dexterity QC Profile";

/// The template a workbook was created from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateRecord {
    pub id: String,
    pub name: String,
    pub version: Option<u32>,
}

/// An office template as the check needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Required {
    pub id: String,
    pub name: String,
    pub version: u32,
    /// The template's "required for" text: kinds of tracker separated by commas, semicolons or lines.
    pub required_for: String,
}

fn text(wb: &Workbook, name: &str) -> Option<String> {
    docprops::get(wb, name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

pub fn template_record(wb: &Workbook) -> Option<TemplateRecord> {
    let name = text(wb, TEMPLATE_NAME)?;
    Some(TemplateRecord { id: text(wb, TEMPLATE_ID).unwrap_or_default(), name, version: text(wb, TEMPLATE_VERSION).and_then(|v| v.parse().ok()) })
}

/// Writes "created from template X version N", the kind of tracker (when the template says) and
/// the default profile (when it names one).
pub fn set_template_record(wb: &mut Workbook, rec: &TemplateRecord, tracker_type: Option<&str>, profile: Option<&str>) {
    docprops::set(wb, TEMPLATE_ID, Some(&rec.id).filter(|i| !i.is_empty()).map(String::as_str));
    docprops::set(wb, TEMPLATE_NAME, Some(&rec.name));
    docprops::set(wb, TEMPLATE_VERSION, rec.version.map(|v| v.to_string()).as_deref());
    if let Some(t) = tracker_type.map(str::trim).filter(|t| !t.is_empty()) {
        docprops::set(wb, TRACKER_TYPE, Some(t));
    }
    if let Some(p) = profile.map(str::trim).filter(|p| !p.is_empty()) {
        docprops::set(wb, QC_PROFILE, Some(p));
    }
}

pub fn tracker_type(wb: &Workbook) -> Option<String> {
    text(wb, TRACKER_TYPE)
}

pub fn set_tracker_type(wb: &mut Workbook, kind: &str) {
    let k = kind.trim();
    docprops::set(wb, TRACKER_TYPE, if k.is_empty() { None } else { Some(k) });
}

/// The Quality Check profile (by name) the workbook runs when none is chosen.
pub fn default_profile(wb: &Workbook) -> Option<String> {
    text(wb, QC_PROFILE)
}

/// The kinds of tracker a template is required for.
pub fn kinds(required_for: &str) -> Vec<String> {
    required_for.split([',', ';', '\n']).map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect()
}

/// Whether a workbook started from the template the office requires for its kind of tracker.
/// `status` is `notApplicable` (no project tag, no kind of tracker, or nothing required for it),
/// `ok`, `notFromRequired` (the finding and the info bar) or `templateUnknown` (no record of
/// where the workbook came from: no finding).
pub fn check_required_template(wb: &Workbook, library: &[Required]) -> Json {
    let na = |why: &str| json!({"status": "notApplicable", "reason": why});
    if project::job_of(wb).is_none() {
        return na("the workbook has no project tag");
    }
    let Some(kind) = tracker_type(wb) else { return na("the kind of tracker is not set") };
    let want = kind.to_lowercase();
    let needed: Vec<&Required> = library.iter().filter(|t| kinds(&t.required_for).contains(&want)).collect();
    let Some(first) = needed.first() else { return na(&format!("no template is required for {kind} trackers")) };
    let req = json!({"id": first.id, "name": first.name, "version": first.version});
    match template_record(wb) {
        None => {
            json!({"status": "templateUnknown", "kind": kind, "required": req, "reason": "this workbook has no record of the template it was made from"})
        }
        Some(r) if needed.iter().any(|t| !r.id.is_empty() && t.id == r.id) => {
            json!({"status": "ok", "kind": kind, "required": req, "madeFrom": {"id": r.id, "name": r.name, "version": r.version}})
        }
        Some(r) => json!({
            "status": "notFromRequired", "kind": kind, "required": req,
            "madeFrom": {"id": r.id, "name": r.name, "version": r.version},
            "message": format!("This project's {kind} trackers should start from '{}'", first.name),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Vec<Required> {
        vec![
            Required { id: "line-list-v3".into(), name: "Line list v3".into(), version: 3, required_for: "Line List; Valve list".into() },
            Required { id: "other".into(), name: "Other".into(), version: 1, required_for: String::new() },
        ]
    }

    fn tagged(kind: &str) -> Workbook {
        let mut wb = Workbook::new();
        docprops::set(&mut wb, project::PROPERTY, Some("P12513"));
        set_tracker_type(&mut wb, kind);
        wb
    }

    fn status(wb: &Workbook) -> String {
        check_required_template(wb, &lib())["status"].as_str().unwrap().to_string()
    }

    #[test]
    fn only_a_tagged_typed_workbook_with_a_known_other_origin_is_flagged() {
        let mut wb = tagged("line list");
        assert_eq!(status(&wb), "templateUnknown", "no record: no finding");
        set_template_record(&mut wb, &TemplateRecord { id: "other".into(), name: "Other".into(), version: Some(1) }, None, None);
        assert_eq!(status(&wb), "notFromRequired");
        set_template_record(&mut wb, &TemplateRecord { id: "line-list-v3".into(), name: "Line list v3".into(), version: Some(2) }, None, None);
        assert_eq!(status(&wb), "ok", "an older version of the required template still counts");
        assert_eq!(status(&tagged("document register")), "notApplicable");
        let mut untagged = tagged("line list");
        docprops::set(&mut untagged, project::PROPERTY, None);
        assert_eq!(status(&untagged), "notApplicable");
        assert_eq!(status(&Workbook::new()), "notApplicable");
    }

    #[test]
    fn the_record_is_read_back() {
        let mut wb = Workbook::new();
        set_template_record(&mut wb, &TemplateRecord { id: "x".into(), name: "X".into(), version: Some(4) }, Some("line list"), Some("Line list QC"));
        let r = template_record(&wb).unwrap();
        assert_eq!((r.id.as_str(), r.name.as_str(), r.version), ("x", "X", Some(4)));
        assert_eq!(tracker_type(&wb).as_deref(), Some("line list"));
        assert_eq!(default_profile(&wb).as_deref(), Some("Line list QC"));
    }

    #[test]
    fn the_commands_record_and_report_and_the_record_survives_xlsx() {
        let mut s = Session::new();
        s.new_workbook();
        assert_eq!(s.execute("workbook.provenance", json!({})).unwrap()["template"], Json::Null);
        assert!(s.execute("workbook.setTrackerType", json!({})).is_err());
        s.execute("workbook.setTrackerType", json!({"kind": " Line List "})).unwrap();
        let mut wb: Workbook = (*s.doc().unwrap().wb).clone();
        set_template_record(&mut wb, &TemplateRecord { id: "t".into(), name: "T".into(), version: Some(2) }, None, Some("QC"));
        let bytes = crate::io::save_bytes(&wb, "x.xlsx").unwrap();
        let (back, _) = crate::io::open_bytes("x.xlsx", &bytes).unwrap();
        assert_eq!(tracker_type(&back).as_deref(), Some("Line List"));
        assert_eq!(template_record(&back).map(|t| (t.name, t.version)), Some(("T".to_string(), Some(2))));
        assert_eq!(default_profile(&back).as_deref(), Some("QC"));
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(s.execute("workbook.provenance", json!({})).unwrap()["trackerType"], Json::Null, "one undo step");
    }
}
