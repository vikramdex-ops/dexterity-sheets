//! The project tag (`dex_ui::project`): suggestions from the folder path and Project Opener's
//! workspace, nothing set until a person confirms, the tag in the saved file.

use gridcraft_ui_egui::SheetApp;
use gridcraft_ui_egui::dex_ui::suite::{self, Installed};
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness(apps: Installed) -> Harness {
    let mut h = crate::support::harness(crate::support::blank_session(), 4);
    suite::set_installed(h.state_mut(), apps);
    h.run_steps(2);
    h
}

fn saved_at(h: &mut Harness, path: &str) {
    h.state_mut().session.active_mut().unwrap().path = Some(path.to_string());
}

fn jobs(r: &serde_json::Value) -> Vec<String> {
    r["suggestions"].as_array().unwrap().iter().map(|s| s["job"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_path_suggests_a_job_number_and_nothing_is_set_until_confirmed() {
    // No Project Opener on this PC: the suggestion still comes from the path.
    let mut h = harness(Installed::default());
    saved_at(&mut h, r"Q:\Jobs\P12513 As-built isometrics\Trackers\Line list.xlsx");
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert_eq!(jobs(&r), ["P12513"]);
    assert_eq!((r["job"].is_null(), r["confirmed"].as_bool()), (true, Some(false)), "a suggestion is not a tag");
    // Looking again, or saving, still sets nothing.
    h.run_steps(3);
    assert!(h.state_mut().run("workbook.project", json!({})).unwrap()["job"].is_null());
    h.state_mut().run("workbook.setProject", json!({"job": "P12513"})).unwrap();
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert_eq!((r["job"].as_str(), r["confirmed"].as_bool()), (Some("P12513"), Some(true)));
    // The workbook moves to another project's folder: the suggestion changes, the tag does not.
    saved_at(&mut h, r"Q:\Jobs\P20001 Piping\Line list.xlsx");
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert_eq!((r["job"].as_str(), jobs(&r)), (Some("P12513"), vec!["P20001".to_string()]));
}

#[test]
fn two_job_numbers_are_both_offered_and_neither_is_chosen() {
    let mut h = harness(Installed::default());
    saved_at(&mut h, r"Q:\Jobs\P12513 As-built\P20001 Transfer\Lines.xlsx");
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert_eq!(jobs(&r), ["P12513", "P20001"]);
    assert!(r["job"].is_null());
    // No number in the path and no Project Opener: empty, no guess.
    saved_at(&mut h, r"C:\Users\someone\Documents\Book1.xlsx");
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert!(jobs(&r).is_empty() && r["job"].is_null());
}

#[test]
fn project_opener_adds_the_project_whose_folder_holds_the_workbook() {
    let dir = std::env::temp_dir().join(format!("dexsheets-project-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws = json!({"projects": [
        {"id": "a1b2c3d4e5f6", "name": "Anteo", "job_number": "J77", "items": [{"path": "Q:/Work/Anteo", "kind": "folder"}]},
        {"id": "b2", "name": "Other", "job_number": "J88", "items": [{"path": "Q:/Work/Other", "kind": "folder"}]}
    ]});
    std::fs::write(dir.join("workspace.json"), ws.to_string()).unwrap();
    let apps = Installed { project_opener: true, workspace: Some(dir.join("workspace.json")), ..Installed::default() };
    let mut h = harness(apps);
    saved_at(&mut h, r"Q:\Work\Anteo\Trackers\Lines.xlsx");
    let r = h.state_mut().run("workbook.project", json!({})).unwrap();
    assert_eq!(jobs(&r), ["J77"], "only the project that holds the file");
    assert_eq!(r["suggestions"][0]["source"], "projectOpener");
    assert!(r["job"].is_null());
}
