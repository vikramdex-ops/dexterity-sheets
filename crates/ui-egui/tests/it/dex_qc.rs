//! Quality Check profiles and the required-template check (`dex_ui::qc`): personal profiles,
//! `data.qualityCheck {profile}`, a default profile from the template, the record of the template
//! a workbook came from, and the warning (never a block) when a tagged workbook did not start from
//! the template the office requires for its kind of tracker.

use std::time::Duration;

use gridcraft_collab::proto::{QcProfile, TemplateInfo};
use gridcraft_engine::model::Workbook;
use gridcraft_engine::{DocState, Trust};
use gridcraft_ui_egui::SheetApp;
use gridcraft_ui_egui::dex_ui::qc;
use serde_json::{Value as Json, json};

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness(tag: &str) -> Harness {
    let mut h = crate::support::blank_harness(3);
    let dir = std::env::temp_dir().join(format!("dexsheets-qc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    h.state_mut().collab.qc.set_personal_dir(dir);
    h
}

fn register(h: &mut Harness) {
    h.state_mut()
        .run("range.setValues", json!({"range": "A1", "values": [["Doc No", "Status"], ["D-1", "Open"], ["D-1", "Open"], ["", "Open"]]}))
        .unwrap();
}

fn checks(r: &Json) -> Vec<String> {
    r["issues"].as_array().unwrap().iter().map(|i| i["check"].as_str().unwrap().to_string()).collect()
}

fn required_template() -> TemplateInfo {
    TemplateInfo {
        id: "line-list-v3".into(),
        name: "Line list v3".into(),
        version: 3,
        mandatory: "Line List".into(),
        default_profile: "Line list QC".into(),
        ..TemplateInfo::default()
    }
}

/// A workbook made the way File > New does it (`qc::stamp`), opened next to the blank one.
fn open_made_from(h: &mut Harness, office: Option<&TemplateInfo>, personal: &str) {
    let mut wb = Workbook::new();
    qc::stamp(&mut wb, office, personal);
    h.state_mut().session.add_document(DocState::new(wb, None, "Made1".into(), Trust::FromFile));
    h.run_steps(2);
    register(h);
}

#[test]
fn a_personal_profile_runs_like_its_rules_skips_a_missing_column_and_is_never_guessed() {
    let mut h = harness("personal");
    register(&mut h);
    let rules = json!([{"check": "duplicate", "column": "Doc No"}, {"check": "blank", "column": "Doc No"}]);
    let direct = h.state_mut().run("data.qualityCheck", json!({"rules": rules})).unwrap();
    h.state_mut().run("qc.saveProfile", json!({"name": "Register QC", "rules": rules, "description": "doc numbers"})).unwrap();
    let twice = h.state_mut().run("qc.saveProfile", json!({"name": "Register QC", "rules": rules})).unwrap_err();
    assert!(twice.contains("overwrite"), "{twice}");
    let listed = h.state_mut().run("qc.profiles", json!({})).unwrap();
    assert!(listed["personal"].as_array().unwrap().iter().any(|p| p["name"] == "Register QC" && p["rules"] == 2), "{listed}");

    let via = h.state_mut().run("data.qualityCheck", json!({"profile": "register qc"})).unwrap();
    assert_eq!(via["issues"], direct["issues"], "the profile's findings are those of the same rules given directly");
    assert_eq!((via["profile"]["name"].as_str(), via["profile"]["source"].as_str()), (Some("Register QC"), Some("personal")));

    // A rule on a column this register lacks is reported as not run; the other rule still runs.
    let wide = json!([{"check": "blank", "column": "Doc No"}, {"check": "blank", "column": "Revision"}]);
    h.state_mut().run("qc.saveProfile", json!({"name": "Wide", "rules": wide})).unwrap();
    let r = h.state_mut().run("data.qualityCheck", json!({"profile": "Wide"})).unwrap();
    assert_eq!(r["counts"]["notRun"], 1);
    assert!(checks(&r).contains(&"notRun".to_string()) && checks(&r).contains(&"blank".to_string()), "{r}");

    // Never guessed: an unknown name, or a profile together with rules, is an error.
    assert!(h.state_mut().run("data.qualityCheck", json!({"profile": "Nope"})).unwrap_err().contains("no Quality Check profile"));
    assert!(h.state_mut().run("data.qualityCheck", json!({"profile": "Wide", "rules": rules})).is_err());
    assert!(h.state_mut().run("qc.saveProfile", json!({"name": "Bad", "rules": "blank"})).is_err());
    assert!(h.state_mut().run("qc.saveProfile", json!({"name": "Bad", "rules": [{"column": "A"}]})).is_err());
    h.state_mut().run("qc.deleteProfile", json!({"name": "Wide"})).unwrap();
    assert!(h.state_mut().run("data.qualityCheck", json!({"profile": "Wide"})).is_err());
    // Publishing to the office library needs the office server.
    assert!(h.state_mut().run("qc.saveProfile", json!({"name": "Office", "rules": rules, "office": true})).is_err());
}

#[test]
fn a_workbook_made_from_a_template_runs_its_default_profile_when_it_is_available() {
    let mut h = harness("default");
    open_made_from(&mut h, Some(&required_template()), "");
    let p = h.state_mut().run("workbook.provenance", json!({})).unwrap();
    assert_eq!(
        (p["template"]["name"].as_str(), p["template"]["version"].as_u64(), p["defaultProfile"].as_str()),
        (Some("Line list v3"), Some(3), Some("Line list QC"))
    );
    assert_eq!(p["trackerType"], "Line List", "the template's first required-for kind");
    // The profile is not here yet: the standard checks run and the result says so.
    let r = h.state_mut().run("data.qualityCheck", json!({})).unwrap();
    assert!(r["profile"].is_null() && r["note"].as_str().unwrap().contains("Line list QC"), "{r}");
    // It is in the office library: the same call now runs it.
    h.state_mut().collab.qc.office = vec![QcProfile {
        id: "ll".into(),
        name: "Line list QC".into(),
        version: 2,
        rules: json!([{"check": "blank", "column": "Doc No"}]),
        ..QcProfile::default()
    }];
    let r = h.state_mut().run("data.qualityCheck", json!({})).unwrap();
    assert_eq!((r["profile"]["source"].as_str(), r["profile"]["version"].as_u64()), (Some("office"), Some(2)));
    assert_eq!(checks(&r), ["blank"]);
    // Explicit rules, or an empty profile name, still mean what they say.
    assert!(h.state_mut().run("data.qualityCheck", json!({"rules": [{"check": "duplicate", "column": "Doc No"}]})).unwrap()["profile"].is_null());
    assert!(h.state_mut().run("data.qualityCheck", json!({"profile": ""})).unwrap()["profile"].is_null());
}

#[test]
fn a_tagged_workbook_not_made_from_the_required_template_gets_a_warning_and_one_finding_never_a_block() {
    let mut h = harness("required");
    h.state_mut().collab.templates.list = vec![required_template()];
    // Made from another template, kind of tracker set, no project tag yet: nothing to say.
    open_made_from(&mut h, None, "My own list");
    h.state_mut().run("workbook.setTrackerType", json!({"kind": "line list"})).unwrap();
    let r = h.state_mut().run("data.qualityCheck", json!({})).unwrap();
    assert_eq!(r["requiredTemplate"]["status"], "notApplicable");
    assert!(!checks(&r).contains(&"requiredTemplate".to_string()));
    // Tagged: one finding, a yellow bar, and the check itself still ran (a warning, not a block).
    h.state_mut().run("workbook.setProject", json!({"job": "P12513"})).unwrap();
    let r = h.state_mut().run("data.qualityCheck", json!({})).unwrap();
    assert_eq!(r["requiredTemplate"]["status"], "notFromRequired");
    assert_eq!(checks(&r).iter().filter(|c| *c == "requiredTemplate").count(), 1);
    assert!(r["issues"].as_array().unwrap().len() > 1, "the data's own findings are still there");
    let mut shown = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(100));
        h.run_steps(2);
        if h.state().notice.is_some() {
            shown = true;
            break;
        }
    }
    assert!(shown, "the yellow bar");
    let n = h.state().notice.clone().unwrap();
    assert!(n.text.contains("Line list v3") && n.text.contains("warning only"), "{}", n.text);
}

#[test]
fn no_record_of_the_template_is_unknown_and_the_required_template_or_an_untagged_book_is_fine() {
    let mut h = harness("unknown");
    h.state_mut().collab.templates.list = vec![required_template()];
    // The blank workbook has no record of where it came from.
    h.state_mut().run("workbook.setTrackerType", json!({"kind": "Line List"})).unwrap();
    h.state_mut().run("workbook.setProject", json!({"job": "P12513"})).unwrap();
    let r = h.state_mut().run("data.qualityCheck", json!({})).unwrap();
    assert_eq!(r["requiredTemplate"]["status"], "templateUnknown");
    assert!(!checks(&r).contains(&"requiredTemplate".to_string()), "template unknown gives no finding");
    for _ in 0..15 {
        std::thread::sleep(Duration::from_millis(100));
        h.run_steps(2);
    }
    assert!(h.state().notice.is_none(), "no bar either");
    // Made from the required template (an older version still counts): fine.
    open_made_from(&mut h, Some(&required_template()), "");
    h.state_mut().run("workbook.setProject", json!({"job": "P12513"})).unwrap();
    let r = h.state_mut().run("data.qualityCheck", json!({"profile": ""})).unwrap();
    assert_eq!(r["requiredTemplate"]["status"], "ok");
    assert!(!checks(&r).contains(&"requiredTemplate".to_string()));
}
