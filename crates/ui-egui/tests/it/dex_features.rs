//! Every Dexterity Sheets feature must still be reachable after an upstream GridCraft sync.
//!
//! `check_overlay.py` proves each hook's text is in the source; it cannot prove the code still
//! runs (a hook can sit in a branch upstream stopped calling). This test drives each Dexterity
//! command through the real window, the same path the ribbon, menus and keys use, so a sync that
//! leaves a feature compiled but unreachable fails CI before it reaches a release.
//!
//! Add every new Dexterity command here in the same change that adds it.

use egui_kittest::kittest::Queryable;
use gridcraft_engine::Session;
use serde_json::json;

/// Dexterity commands that are safe to run with no parameters and no server: they open a page,
/// a pane or a dialog, or toggle a view. (feature, command id)
const REACHABLE: &[(&str, &str)] = &[
    ("File › Shared page", "collab.shared"),
    ("Edit history pane", "collab.history"),
    ("Review › Show Changes", "review.showChanges"),
    ("Versions pane", "collab.versions"),
    ("Notification settings", "collab.notifications"),
    ("Focus Cell", "view.focusCell"),
    ("Data › Cross-check with Report", "data.keyedCompare"),
    ("Review › Changes Since Issue", "review.changesSinceIssue"),
    ("Review › Versions › Mark as issued", "versions.markIssued"),
    ("Issued versions", "versions.issued"),
    ("What's New", "help.whatsNew"),
    ("Remove precedent arrows", "formulas.removePrecedentArrows"),
    ("Remove dependent arrows", "formulas.removeDependentArrows"),
    ("Clear validation circles", "data.clearValidationCircles"),
    ("People panel", "collab.people"),
    ("Assigned to Me panel", "collab.assigned"),
    ("Assign To dialog", "collab.assign"),
    ("Mark an assignment done", "collab.setAssignment"),
    ("Connect quick panel", "collab.connectPanel"),
    ("Discuss in Connect", "collab.discussInConnect"),
    ("Morning digest setting", "collab.digest"),
    ("Nudge in the digest", "collab.nudge"),
    ("Tracker Column dialog", "tracker.setColumn"),
    ("Watched items window", "watch.list"),
    ("My trackers (File › Home)", "home.myTrackers"),
];

fn person(user: &str, display: &str, online: bool, books: &[(&str, &str)]) -> gridcraft_collab::proto::PersonInfo {
    gridcraft_collab::proto::PersonInfo {
        user: user.into(),
        account: user.to_uppercase(),
        display: display.into(),
        color: [0x1f, 0x77, 0xb4],
        role: "editor".into(),
        online,
        books: books.iter().map(|(a, b)| ((*a).to_string(), (*b).to_string())).collect(),
    }
}

/// The People panel shows the server's list; that list is also who can be @mentioned or picked.
#[test]
fn dex_people_panel_shows_the_server_list() {
    let mut h = app();
    let people = vec![person(r"dds\anita", "Anita Rao", true, &[("line-1", "Line list 100")]), person(r"dds\rahul", "Rahul", false, &[])];
    gridcraft_ui_egui::dex_ui::people::on_people(h.state_mut(), people);
    assert_eq!(h.state().collab.users.iter().map(|u| u.display.as_str()).collect::<Vec<_>>(), vec!["Anita Rao", "Rahul"]);
    let listed = h.state_mut().run("collab.people", json!({})).expect("people");
    assert_eq!(listed[0]["books"], json!(["Line list 100"]));
    assert_eq!(listed[1]["online"], json!(false));
    assert!(h.state().collab.people.panel);
    h.run_steps(3);
    // Not signed in here: the window says so instead of listing anyone.
    assert!(h.query_by_label_contains("Connect to the office server (File › Shared) to see your colleagues.").is_some());
    h.state_mut().run("collab.people", json!({"show": false})).expect("close");
    assert!(!h.state().collab.people.panel);
}

/// Assign To, Assigned to Me and Discuss in Connect need a shared spreadsheet and say so.
#[test]
fn dex_assignment_commands_need_a_shared_spreadsheet() {
    let mut h = app();
    let e = h.state_mut().run("collab.assign", json!({"user": r"dds\anita"})).expect_err("not shared");
    assert!(e.contains("Share the spreadsheet first"), "{e}");
    let e = h.state_mut().run("collab.discussInConnect", json!({})).expect_err("not shared");
    assert!(e.contains("Share the spreadsheet first"), "{e}");
    assert!(h.state().collab.people.last_launch.is_none(), "nothing was handed to Windows");
    let e = h.state_mut().run("collab.setAssignment", json!({})).expect_err("needs the item");
    assert!(e.contains("book and id"), "{e}");
    h.state_mut().run("collab.assigned", json!({})).expect("assigned");
    assert!(h.state().collab.people.assigned_panel);
    h.run_steps(3);
    assert!(h.query_by_label_contains("to see what is assigned to you").is_some());
}

/// The Connect button sits at the left of the status bar and opens the quick panel; its count is
/// the open assignments.
#[test]
fn dex_connect_button_opens_the_quick_panel() {
    let mut h = app();
    h.run_steps(2);
    h.get_by_label("Connect").click();
    h.run_steps(3);
    assert!(h.state().collab.people.connect_panel, "the status-bar button opens the panel");
    assert!(h.query_by_label_contains("No mentions or assignments yet.").is_some());
    let item = gridcraft_collab::proto::Assignment { id: "a1".into(), status: "open".into(), ..Default::default() };
    gridcraft_ui_egui::dex_ui::people::on_assigned(h.state_mut(), vec![item]);
    h.run_steps(2);
    assert!(h.query_by_label("Connect · 1").is_some(), "the open assignment is counted");
    h.state_mut().run("collab.connectPanel", json!({"on": false})).expect("close");
    assert!(!h.state().collab.people.connect_panel);
}

/// A mention or an assignment notice is in the panel with Go to cell, and its Windows
/// notification goes to the cell.
#[test]
fn dex_mentions_and_assignments_reach_the_connect_panel() {
    let mut h = app();
    let n = gridcraft_collab::proto::Notice {
        kind: "assigned".into(),
        by: "Vikram".into(),
        name: "Line list 100".into(),
        book: "line-1".into(),
        sheet: "Line List".into(),
        cell: "B4".into(),
        text: "Check the rating".into(),
        ..Default::default()
    };
    gridcraft_ui_egui::dex_ui::share::notice(h.state_mut(), n);
    h.state_mut().run("collab.connectPanel", json!({"on": true})).expect("open");
    h.run_steps(3);
    assert!(h.query_by_label("Vikram assigned you").is_some());
    assert!(h.query_by_label("Go to cell").is_some());
    let kinds = gridcraft_ui_egui::dex_ui::share::kinds();
    assert!(kinds.contains_key("assigned") && kinds.contains_key("assignmentDone"), "people can turn them off");
}

/// The Tracker Column dialog opens on the selected column, and a refused edit is said on screen.
#[test]
fn dex_tracker_column_dialog_opens_and_a_refused_edit_is_said() {
    let mut h = app();
    h.state_mut().run("range.setValues", json!({"range": "A1", "values": [["Doc", "Status"], ["D-1", "Open"]]})).expect("data");
    h.state_mut().run("selection.set", json!({"range": "B1"})).expect("select");
    h.state_mut().run("tracker.setColumn", json!({"show": true})).expect("dialog");
    h.run_steps(3);
    assert!(h.query_by_label("Guard column").is_some(), "the dialog is open");
    assert!(h.state().session.doc().expect("doc").wb.names.iter().all(|n| !n.name.starts_with("_dex_trk_")), "opening the dialog guards nothing");

    h.state_mut().run("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Open", "IFC"]})).expect("guard");
    h.state_mut().run("cell.set", json!({"cell": "B2", "input": "Done"})).expect("the edit runs; the guard puts it back");
    h.run_steps(3);
    let toast = h.state().toast.clone().map(|t| t.0).unwrap_or_default();
    assert!(toast.contains("Status must be one of Open, IFC") && toast.contains("refused by Tracker Column"), "{toast}");
}

/// Watch this item needs a shared spreadsheet and says so; Watched items opens its window.
#[test]
fn dex_watch_commands_need_a_shared_spreadsheet_and_the_list_says_when_signed_out() {
    let mut h = app();
    for (id, p) in [("watch.add", json!({})), ("watch.add", json!({"key": "L-1"})), ("watch.remove", json!({}))] {
        let e = h.state_mut().run(id, p).expect_err("not shared");
        assert!(e.contains("Share the spreadsheet first"), "{id}: {e}");
    }
    h.state_mut().run("watch.list", json!({"show": true})).expect("list");
    assert!(h.state().collab.watch.panel);
    h.run_steps(3);
    assert!(h.query_by_label_contains("to see the items you watch").is_some(), "signed out: the window says so");
    h.state_mut().run("watch.list", json!({})).expect("list without opening");
}

/// My trackers: signed out, File › Home says so and how to connect, and shows no empty cards.
#[test]
fn dex_my_trackers_signed_out_shows_connection_help_and_no_empty_cards() {
    let mut h = app();
    let r = h.state_mut().run("home.myTrackers", json!({"show": true})).expect("command");
    assert_eq!(r["signedIn"], json!(false));
    assert!(r["summary"].is_null(), "no summary without a server");
    h.run_steps(3);
    assert_eq!(h.state().backstage.as_ref().map(|b| b.page.id()), Some("home"), "the command opens File › Home");
    assert!(h.query_by_label_contains("not signed in to the office server").is_some(), "the page says so");
    assert!(h.query_by_label_contains("Connect to the office server").is_some(), "and how to connect");
    for card in ["Due soon or overdue", "Watched items that changed", "Quality Check of my workbooks", "Changed since you last opened"] {
        assert!(h.query_by_label_contains(card).is_none(), "no empty card: {card}");
    }
    assert!(!h.state().collab.releases.prefs.open_my_trackers, "opening at start-up is off by default");
}

/// A watched-item notice goes through the same settings as every other: the kind can be turned
/// off, a muted spreadsheet is silent, and with an hourly summary it waits for the summary.
#[test]
fn dex_watched_item_notices_follow_the_kind_switch_mute_and_hourly_summary() {
    use gridcraft_ui_egui::dex_ui::share;
    let notice = |book: &str| gridcraft_collab::proto::Notice {
        kind: "watch".into(),
        by: "Anita".into(),
        name: "Line list".into(),
        book: book.into(),
        sheet: "Line List".into(),
        cell: "F7".into(),
        text: "Line 6\"-P-1023 \u{b7} Status Open \u{2192} IFC".into(),
        ..Default::default()
    };
    assert!(share::kinds().contains_key("watch"), "people can turn the kind off");
    let mut h = app();
    h.state_mut().collab.share.prefs.frequency = "hourly".into();
    h.state_mut().collab.share.prefs.muted.push("muted-book".into());
    share::notice(h.state_mut(), notice("muted-book"));
    assert_eq!(share::pending_summary(h.state()), 0, "a muted spreadsheet is not notified");
    share::notice(h.state_mut(), notice("line-1"));
    share::notice(h.state_mut(), notice("line-1"));
    assert_eq!(share::pending_summary(h.state()), 2, "the hourly summary groups them instead of notifying at once");
    h.state_mut().collab.share.prefs.off.push("watch".into());
    share::notice(h.state_mut(), notice("line-1"));
    assert_eq!(share::pending_summary(h.state()), 2, "the kind turned off");
    assert_eq!(h.state().collab.share.prefs.history.len(), 4, "every one is still kept in the notification history");
}

fn app() -> egui_kittest::Harness<'static, gridcraft_ui_egui::SheetApp> {
    let mut s = Session::new();
    s.new_workbook();
    crate::support::harness(s, 4)
}

#[test]
fn every_dexterity_command_is_reachable_through_the_window() {
    let mut h = app();
    // The detector below must recognise a command the window does not know.
    let bogus = h.state_mut().run("dex.noSuchFeature", json!({})).expect_err("a made-up id must fail");
    assert!(bogus.contains("unknown command"), "unexpected error text for an unknown id: {bogus}");
    let mut broken = Vec::new();
    for (feature, id) in REACHABLE {
        let r = h.state_mut().run(id, json!({}));
        h.run_steps(2);
        if let Err(e) = r
            && (e.contains("unknown command") || e.contains("not a command"))
        {
            broken.push(format!("{feature} ({id}): {e}"));
        }
    }
    assert!(broken.is_empty(), "Dexterity features no longer reachable:\n{}", broken.join("\n"));
}

fn digest_notice() -> gridcraft_collab::proto::Notice {
    use gridcraft_collab::proto::{DigestGroup, DigestItem};
    let item = |cell: &str, due: &str| DigestItem {
        book: "line-1".into(),
        book_name: "Line list 100".into(),
        sheet: "Line List".into(),
        cell: cell.into(),
        title: "Check the rating".into(),
        due: due.into(),
    };
    gridcraft_collab::proto::Notice {
        kind: "digest".into(),
        by: "Overdue digest".into(),
        text: "3 overdue item(s) for 2 people".into(),
        groups: vec![
            DigestGroup {
                user: r"dds\anita".into(),
                display: "Anita Rao".into(),
                total: 2,
                items: vec![item("B4", "2026-11-01"), item("B9", "2026-11-05")],
            },
            DigestGroup { user: r"dds\rahul".into(), display: "Rahul".into(), total: 1, items: vec![item("C2", "2026-11-03")] },
        ],
        ..Default::default()
    }
}

/// The digest in the Notifications panel: a group per person with its count and Go to cell on each
/// item; Nudge opens Connect's share dialog with that person's list and only when Connect is
/// installed; nothing is handed to Windows until Nudge is used, and nothing is sent by Sheets.
#[test]
fn dex_digest_groups_by_person_and_nudge_opens_the_share_dialog() {
    use gridcraft_ui_egui::dex_ui::suite::{self, Installed};
    let mut h = app();
    suite::set_installed(h.state_mut(), Installed::default());
    gridcraft_ui_egui::dex_ui::share::notice(h.state_mut(), digest_notice());
    h.state_mut().run("collab.notifications", json!({})).expect("panel");
    h.run_steps(3);
    assert!(h.query_by_label("Anita Rao (2)").is_some() && h.query_by_label("Rahul (1)").is_some());
    assert_eq!(h.query_all_by_label("Go to cell").count(), 3, "one per item");
    // Connect is not installed: Nudge is there but cannot be used, and says why.
    assert_eq!(h.query_all_by_label("Nudge").count(), 2);
    let e = h.state_mut().run("collab.nudge", json!({"user": r"dds\anita"})).expect_err("no Connect");
    assert!(e.contains("not installed"), "{e}");
    assert!(h.state().collab.suite.opened.is_empty());
    // A person with nothing overdue in the digest is refused rather than guessed.
    let e = h.state_mut().run("collab.nudge", json!({"user": r"dds\nobody"})).expect_err("not in the digest");
    assert!(e.contains("nothing overdue"), "{e}");

    // Connect installed: the link carries only that person's list and opens Connect's share dialog.
    suite::set_installed(h.state_mut(), Installed { connect: true, ..Installed::default() });
    let shown = h.state_mut().run("collab.nudge", json!({"user": "DDS\\Anita", "open": false})).expect("url");
    let url = shown["url"].as_str().expect("url").to_string();
    assert!(url.starts_with("dexconnect://share?"), "{url}");
    assert!(url.contains("Anita%20Rao") && url.contains("B4") && url.contains("B9") && !url.contains("Rahul"), "{url}");
    assert!(h.state().collab.suite.opened.is_empty(), "open:false hands nothing to Windows");
    h.state_mut().run("collab.nudge", json!({"user": r"dds\rahul"})).expect("opens");
    assert_eq!(h.state().collab.suite.opened.len(), 1);
    assert!(h.state().collab.suite.opened[0].contains("C2"));
}

/// The morning digest is set on the server: not signed in, the command says so, and people can
/// turn the notice kind off.
#[test]
fn dex_digest_setting_needs_the_server_and_a_real_time() {
    let mut h = app();
    let e = h.state_mut().run("collab.digest", json!({"enabled": true})).expect_err("not signed in");
    assert!(e.contains("Connect to the office server"), "{e}");
    assert!(gridcraft_ui_egui::dex_ui::share::kinds().contains_key("digest"), "people can turn the digest notice off");
}

#[test]
fn cross_check_opens_its_form_and_a_comparison_opens_the_result_window() {
    let mut h = app();
    for (cell, input) in [("A1", "Tag"), ("B1", "Size"), ("A2", "P-1"), ("B2", "6\""), ("A3", "P-2"), ("B3", "4\"")] {
        h.state_mut().run("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    let e = h.state_mut().run("data.keyedCompare", json!({})).unwrap_err();
    assert!(e.contains("show: true"), "{e}");
    assert!(!h.state().collab.tools.crosscheck.form, "a programmatic call opens no window");
    h.state_mut().run("data.keyedCompare", json!({"show": true})).unwrap();
    h.run_steps(2);
    assert!(h.state().collab.tools.crosscheck.form);
    assert!(h.query_by_label("Read headers").is_some(), "the form offers Read headers");
    let dir = std::env::temp_dir().join(format!("dexsheets-xc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("report.csv");
    std::fs::write(
        &csv,
        "Tag,Size
P-1,150
P-3,2\"
",
    )
    .unwrap();
    assert!(gridcraft_engine::cmd::find_command("data.keyedCompare").is_some(), "the engine registers the command");
    let r = h.state_mut().run("data.keyedCompare", json!({"left": "Sheet1!A1:B3", "right": csv.to_str().unwrap(), "key": "Tag"})).unwrap();
    h.run_steps(2);
    assert_eq!(
        (r["counts"]["onlyLeft"].as_u64(), r["counts"]["onlyRight"].as_u64(), r["counts"]["changedCells"].as_u64()),
        (Some(1), Some(1), Some(1))
    );
    assert!(h.state().collab.tools.crosscheck.result().is_some(), "the result window has the comparison");
    assert!(h.query_by_label_contains("In report only").is_some(), "the result window names its lists");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changes_since_issue_compares_an_unshared_workbook_with_a_saved_file() {
    let mut h = app();
    for (cell, input) in [("A1", "Tag"), ("B1", "Size"), ("A2", "P-1"), ("B2", "6\""), ("A3", "P-2"), ("B3", "4\"")] {
        h.state_mut().run("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    // Not shared: nothing on a server to mark or fetch, and the commands say so.
    let issued = h.state_mut().run("versions.issued", json!({})).unwrap();
    assert_eq!(issued["shared"], json!(false));
    let e = h.state_mut().run("versions.markIssued", json!({"label": "Rev B"})).unwrap_err();
    assert!(e.contains("shared"), "{e}");
    let e = h.state_mut().run("review.changesSinceIssue", json!({"baseline": "issued", "key": "Tag"})).unwrap_err();
    assert!(e.contains("saved file"), "{e}");
    // The form opens for a menu-style call.
    h.state_mut().run("review.changesSinceIssue", json!({"show": true})).unwrap();
    h.run_steps(2);
    assert!(h.state().collab.tools.issued.form);
    assert!(h.query_by_label("Compare").is_some(), "the form offers Compare");
    let dir = std::env::temp_dir().join(format!("dexsheets-issued-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("Rev B.csv");
    std::fs::write(&csv, "Tag,Size\nP-1,150\nP-9,2\"\n").unwrap();
    let r = h
        .state_mut()
        .run(
            "review.changesSinceIssue",
            json!({"baseline": csv.to_str().unwrap(), "key": "Tag", "baselineLabel": "Rev B", "baselineTime": "4 Dec 2026 14:30", "delta": true}),
        )
        .unwrap();
    h.run_steps(2);
    assert_eq!((r["counts"]["added"].as_u64(), r["counts"]["removed"].as_u64(), r["counts"]["changedCells"].as_u64()), (Some(1), Some(1), Some(1)));
    assert!(r["delta"]["header"].as_str().is_some_and(|t| t.contains("Rev B") && t.contains("4 Dec 2026 14:30")), "{r}");
    assert!(h.state().collab.tools.issued.result().is_some(), "the result window has the comparison");
    assert!(h.query_by_label_contains("Added").is_some(), "the result window names its lists");
    let _ = std::fs::remove_dir_all(&dir);
}
