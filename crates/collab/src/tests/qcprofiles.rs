//! The office's Quality Check profile library (C8). Helpers come from the parent test module.

use super::*;
use crate::proto::QcProfile;

fn profiles(c: &Client) -> Vec<QcProfile> {
    c.send(ClientMsg::ListQcProfiles);
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::QcProfiles { .. }))) {
        crate::client::Event::Message(ServerMsg::QcProfiles { profiles }) => profiles,
        _ => unreachable!(),
    }
}

fn is_error(c: &Client) -> bool {
    matches!(recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::Error { .. }))), crate::client::Event::Message(ServerMsg::Error { .. }))
}

#[test]
fn only_administrators_publish_profiles_the_rules_are_kept_as_given_and_a_removed_one_goes_to_the_trash() {
    let lab = Lab::new("qc-profiles");
    crate::server::set_profile(&lab.dir, "boss", "Boss", crate::proto::Role::Admin).expect("admin");
    let admin = lab.connect("boss");
    let a = lab.connect("usera");
    let rules = json!([{"check": "duplicate", "column": "Doc No"}, {"check": "someFutureKind", "column": "Rev", "extra": [1, 2]}]);
    let publish = |c: &Client, id: Option<String>, name: &str, rules: serde_json::Value| {
        c.send(ClientMsg::PublishQcProfile { id, name: name.into(), description: "Doc no unique".into(), rules });
    };
    publish(&a, None, "Register QC", rules.clone());
    assert!(is_error(&a), "an editor may not publish");
    publish(&admin, None, "Register QC", json!("blank"));
    assert!(is_error(&admin), "rules are a list");
    publish(&admin, None, "Register QC", json!([{"column": "A"}]));
    assert!(is_error(&admin), "each rule needs a check");
    assert!(profiles(&a).is_empty());
    publish(&admin, None, "Register QC", rules.clone());
    let first = loop {
        let l = profiles(&a);
        if let Some(p) = l.into_iter().next() {
            break p;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!((first.name.as_str(), first.version, first.updated_by.as_str()), ("Register QC", 1, "Boss"));
    assert_eq!(first.rules, rules, "stored exactly as given, rule kinds this server does not know included");
    // The same name again is the next version, not a twin.
    publish(&admin, None, "register qc", json!([{"check": "blank", "column": "Doc No"}]));
    let second = loop {
        let l = profiles(&a);
        if l.iter().any(|p| p.version == 2) {
            break l;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, first.id);
    // It survives a restart; removing it keeps the file in the trash.
    drop((admin, a));
    let lab2 = lab.restarted();
    let admin2 = lab2.connect("boss");
    assert_eq!(profiles(&admin2).len(), 1);
    admin2.send(ClientMsg::DeleteQcProfile { id: first.id.clone() });
    match recv(&admin2, |e| matches!(e, crate::client::Event::Message(ServerMsg::QcProfiles { .. }))) {
        crate::client::Event::Message(ServerMsg::QcProfiles { profiles }) => assert!(profiles.is_empty()),
        _ => unreachable!(),
    }
    let trashed = std::fs::read_dir(lab2.dir.join("trash").join("qc-profiles")).expect("trash").count();
    assert_eq!(trashed, 1);
}

#[test]
fn a_template_keeps_its_default_profile_and_the_server_runs_it_for_a_workbook_made_from_it() {
    let lab = Lab::new("qc-default");
    crate::server::set_profile(&lab.dir, "boss", "Boss", crate::proto::Role::Admin).expect("admin");
    let admin = lab.connect("boss");
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    let bytes = gridcraft_engine::io::save_bytes(&rich_workbook(), "t.xlsx").expect("save");
    admin.send(ClientMsg::PublishTemplate {
        id: None,
        name: "Document register".into(),
        category: String::new(),
        description: String::new(),
        mandatory: "Document register".into(),
        default_profile: "Register QC".into(),
        sha256: Some(crate::proto::sha256_hex(&bytes)),
        xlsx: crate::proto::b64(&bytes),
    });
    let t = match recv(&a, |e| matches!(e, crate::client::Event::Message(ServerMsg::Templates { .. }))) {
        crate::client::Event::Message(ServerMsg::Templates { templates }) => templates,
        _ => unreachable!(),
    };
    assert_eq!(t[0].default_profile, "Register QC");

    // A register with a repeated document number, made from that template (it names the profile).
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Doc No", "Status"], ["D-1", "Open"], ["D-1", "Open"], ["D-2", "Open"]]}))
        .expect("values");
    let mut w: Workbook = (*wb(&s)).clone();
    gridcraft_engine::cmd::dex::provenance::set_template_record(
        &mut w,
        &gridcraft_engine::cmd::dex::provenance::TemplateRecord { id: t[0].id.clone(), name: t[0].name.clone(), version: Some(t[0].version) },
        None,
        Some("Register QC"),
    );
    share(&a, "Register", &w);
    let ra = Replica::opened(&a);
    let book = ra.sd.book.id.clone();
    // Not today, so the server's own half-minute round never runs it during the test.
    let not_today = {
        use chrono::Datelike;
        ((chrono::Local::now().weekday().num_days_from_monday() + 3) % 7) as u8
    };
    let rule = |name: &str| crate::proto::Rule {
        name: name.into(),
        enabled: true,
        trigger: crate::proto::Trigger::Schedule { every: "weekly".into(), day: not_today, time: "09:00".into() },
        actions: vec![crate::proto::Action::QualityCheck, crate::proto::Action::Notify { people: vec!["userb".into()] }],
        ..Default::default()
    };
    a.send(ClientMsg::SetRules { book: book.clone(), rules: vec![rule("Check")] });
    let saved = match recv(&a, |e| matches!(e, crate::client::Event::Message(ServerMsg::Rules { .. }))) {
        crate::client::Event::Message(ServerMsg::Rules { rules, .. }) => rules,
        _ => unreachable!(),
    };
    // The profile is not in the library yet: the standard check runs, and says so.
    a.send(ClientMsg::RunRule { book: book.clone(), id: saved[0].id.clone() });
    let n = notice_of(&b, "automation");
    assert!(n.text.contains("\"Register QC\" is not in the office library"), "{}", n.text);
    // Published: the same workbook now runs the office's profile, with the findings of its rules.
    admin.send(ClientMsg::PublishQcProfile {
        id: None,
        name: "Register QC".into(),
        description: String::new(),
        rules: json!([{"check": "duplicate", "column": "Doc No"}, {"check": "blank", "column": "Revision"}]),
    });
    while profiles(&a).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    a.send(ClientMsg::RunRule { book, id: saved[0].id.clone() });
    let n = notice_of(&b, "automation");
    assert!(n.text.contains("by the profile \"Register QC\""), "{}", n.text);
}
