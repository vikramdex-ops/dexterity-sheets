//! `GET /api/v1/trackers?project=` (Dexterity One's roll-up), through a real server and its read
//! API. Helpers come from the parent test module.

use super::*;

/// A tracker with a guarded status column B: a mix of values, a blank and one value in another
/// spelling of case. Returns the workbook.
fn status_book() -> Arc<Workbook> {
    let mut s = Session::new();
    s.new_workbook();
    let rows = [
        ["Doc No", "Status"],
        ["D-1", "Open"],
        ["D-2", "IFC"],
        ["D-3", "Open"],
        ["D-4", "In progress"],
        ["D-5", "IFC"],
        ["D-6", "Open"],
        ["D-7", ""],
        ["D-8", "IFC"],
    ];
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).expect("data");
    s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Open", "In progress", "IFC"]})).expect("guard");
    wb(&s)
}

/// What a person counting the status column by hand gets: `COUNTIF(B2:B100, value)`.
fn manual_count(w: &Workbook, value: &str) -> u64 {
    let sh = w.sheets.first().expect("sheet");
    sh.cells.iter().filter(|(at, c)| at.col == 1 && at.row >= 1 && patch::value_text(&c.value) == value).count() as u64
}

fn id_of(c: &Client, name: &str) -> String {
    for _ in 0..100 {
        if let Some(b) = books(c).into_iter().find(|x| x.name == name) {
            return b.id;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} was never listed")
}

fn entry<'a>(v: &'a serde_json::Value, name: &str) -> Option<&'a serde_json::Value> {
    v["books"].as_array()?.iter().find(|b| b["name"] == json!(name))
}

#[test]
fn the_trackers_answer_counts_the_status_columns_and_names_only_what_may_be_named() {
    let lab = Lab::new("trackers-api");
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    let source = status_book();
    share(&a, "Tracker 1", &source);
    share(&a, "Untagged", &status_book());
    share(&a, "Other job", &status_book());
    let bytes = gridcraft_engine::io::save_bytes(&source, "p.xlsx").expect("save");
    b.send(ClientMsg::CreateBook {
        name: "Private".into(),
        xlsx: Some(crate::proto::b64(&bytes)),
        source: None,
        sha256: Some(crate::proto::sha256_hex(&bytes)),
        access: Some(crate::proto::Access { mode: "people".into(), ..crate::proto::Access::default() }),
    });
    let (t1, other) = (id_of(&a, "Tracker 1"), id_of(&a, "Other job"));
    let private = id_of(&b, "Private");
    a.send(ClientMsg::SetProject { book: t1.clone(), project: "P12513".into() });
    a.send(ClientMsg::SetProject { book: other, project: "P99999".into() });
    b.send(ClientMsg::SetProject { book: private, project: " p12513 ".into() });
    let _ = (books(&a), books(&b));
    // One assignment past its date and open, one in the future, one past but done.
    for (cell, title, due) in [("B2", "late", "2020-01-01"), ("B3", "later", "2099-01-01"), ("B4", "finished", "2020-01-01")] {
        a.send(ClientMsg::Assign {
            book: t1.clone(),
            sheet: "Sheet1".into(),
            cell: cell.into(),
            user: "userb".into(),
            title: title.into(),
            due: Some(due.into()),
            status: (title == "finished").then(|| "done".into()),
        });
    }
    let _ = books(&a);

    let port = crate::api::start(lab._server.clone(), 0).expect("api");
    let (token, token_id) = crate::api::create_token(&lab.dir, "Dexterity One").expect("token");
    let before = crate::now_ms();
    let (s, r) = get(port, "/api/v1/trackers?project=P12513", Some(&token));
    assert_eq!(s, 200, "{r}");
    assert!(r["at"].as_i64().is_some_and(|t| t >= before), "stamped: {r}");
    assert_eq!(r["project"], json!("P12513"));
    // Only the tagged, shared book is named; the private one is counted, not named; the untagged
    // and the other job's books are absent.
    let names: Vec<&str> = r["books"].as_array().expect("books").iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(names, ["Tracker 1"], "{r}");
    assert_eq!(r["restricted"], json!(1));
    assert!(!r.to_string().contains("Private"), "a restricted book is never named: {r}");
    // The same project in another case and with space round the value.
    assert_eq!(get(port, "/api/v1/trackers?project=%20p12513", Some(&token)).1["books"], r["books"]);

    let t = entry(&r, "Tracker 1").expect("entry");
    assert_eq!(t["id"], json!(t1));
    assert!(t["link"].as_str().is_some_and(|l| l.starts_with("dexterity://open/") && l.ends_with(&format!("/{t1}"))), "{t}");
    assert_eq!(t["sharer"], json!("usera"));
    assert!(t["lastChange"].is_null() || t["lastChange"].as_i64().is_some());
    assert!(t["qc"].is_null(), "no server Quality Check has run: {t}");
    assert_eq!(t["overdue"], json!(1), "open and past its date only: {t}");
    // Counts equal a manual COUNTIF over the workbook.
    let cols = t["statusColumns"].as_array().expect("columns");
    assert_eq!(cols.len(), 1, "{t}");
    assert_eq!((cols[0]["sheet"].as_str(), cols[0]["column"].as_str()), (Some("Sheet1"), Some("Status")));
    let counts = cols[0]["counts"].as_object().expect("counts");
    for v in ["Open", "In progress", "IFC"] {
        assert_eq!(counts.get(v).and_then(serde_json::Value::as_u64), Some(manual_count(&source, v)), "{v}: {t}");
    }
    assert!(manual_count(&source, "Open") > 0 && manual_count(&source, "IFC") > manual_count(&source, "In progress"));
    // Nothing of the cells leaves except those counts.
    let text = r.to_string();
    assert!(!text.contains("D-1") && !text.contains("Doc No"), "no cell value: {text}");

    // Missing or empty project: 400. A project nobody tagged: an empty list.
    assert_eq!(get(port, "/api/v1/trackers", Some(&token)).0, 400);
    assert_eq!(get(port, "/api/v1/trackers?project=", Some(&token)).0, 400);
    let (s, none) = get(port, "/api/v1/trackers?project=P00000", Some(&token));
    assert_eq!(s, 200);
    assert_eq!((none["books"].clone(), none["restricted"].clone()), (json!([]), json!(0)));
    // No token and a wrong token get nothing; a revoked token is refused at once.
    assert_eq!(get(port, "/api/v1/trackers?project=P12513", None).0, 401);
    assert_eq!(get(port, "/api/v1/trackers?project=P12513", Some("dsk_wrong")).0, 401);
    crate::api::revoke_token(&lab.dir, &token_id).expect("revoke");
    let (s, body) = get(port, "/api/v1/trackers?project=P12513", Some(&token));
    assert_eq!(s, 401);
    assert!(body.get("books").is_none(), "no data: {body}");
}

#[test]
fn the_last_server_quality_check_is_reported() {
    let lab = Lab::new("trackers-qc");
    let a = lab.connect("usera");
    share(&a, "Tracker 1", &status_book());
    let id = id_of(&a, "Tracker 1");
    a.send(ClientMsg::SetProject { book: id.clone(), project: "P12513".into() });
    let rule = crate::proto::Rule {
        name: "Quality".into(),
        enabled: true,
        // Not today, so the server's own half-minute round never runs it during the test.
        trigger: crate::proto::Trigger::Schedule {
            every: "weekly".into(),
            day: ((chrono::Datelike::weekday(&chrono::Local::now()).num_days_from_monday() + 3) % 7) as u8,
            time: "09:00".into(),
        },
        actions: vec![crate::proto::Action::QualityCheck],
        ..Default::default()
    };
    a.send(ClientMsg::SetRules { book: id.clone(), rules: vec![rule] });
    let saved = match recv(&a, |e| matches!(e, crate::client::Event::Message(ServerMsg::Rules { .. }))) {
        crate::client::Event::Message(ServerMsg::Rules { rules, .. }) => rules,
        _ => unreachable!(),
    };
    let port = crate::api::start(lab._server.clone(), 0).expect("api");
    let (token, _) = crate::api::create_token(&lab.dir, "Dexterity One").expect("token");
    let before = crate::now_ms();
    a.send(ClientMsg::RunRule { book: id, id: saved[0].id.clone() });
    let mut qc = serde_json::Value::Null;
    for _ in 0..100 {
        let (_, r) = get(port, "/api/v1/trackers?project=P12513", Some(&token));
        qc = r["books"][0]["qc"].clone();
        if !qc.is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(qc["at"].as_i64().is_some_and(|t| t >= before), "{qc}");
    assert!(qc["findings"].is_u64() && qc["profile"].is_null(), "{qc}");
}
