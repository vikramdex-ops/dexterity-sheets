// Guarded tracker columns (Data > Tracker Column), through a real server and two clients.

use super::*;

/// An edit as the server receives it from an older app or an offline queue: written straight
/// into the patch, so the app's own local check never sees it.
pub(super) fn raw_patch(sheet: &str, cells: &[(&str, &str)]) -> WbPatch {
    use crate::patch::{CellChange, SheetPatch};
    let cells = cells
        .iter()
        .map(|(a, t)| {
            let at = gridcraft_engine::core::CellRef::parse(a).expect("a1");
            let cell = (!t.is_empty()).then(|| CellData { v: gridcraft_engine::core::Value::text(*t), f: None, s: None, py: None });
            CellChange { r: at.row, c: at.col, cell }
        })
        .collect();
    WbPatch { sheets: vec![SheetPatch { name: sheet.into(), cells, ..Default::default() }], ..Default::default() }
}

pub(super) fn send_raw(c: &Client, r: &Replica, cseq: u64, patch: WbPatch) {
    c.send(ClientMsg::Patch { book: r.sd.book.id.clone(), cseq, patch, base: None });
}

/// The next answer to an edit: ordered (`Patched`) or turned down (`Refused`).
pub(super) fn answer(c: &Client) -> ServerMsg {
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::Refused { .. } | ServerMsg::Patched { .. }))) {
        crate::client::Event::Message(m) => m,
        _ => unreachable!(),
    }
}

/// Takes an ordered edit into a replica, as the window does.
pub(super) fn take(r: &mut Replica, m: &ServerMsg) {
    if let ServerMsg::Patched { seq, time, user, origin, patch, .. } = m {
        let own = crate::proto::own_cseq(origin.as_deref(), &r.instance);
        let doc = r.s.active_mut().expect("doc");
        r.sd.ordered(doc, *seq, user, *time, own, patch).expect("ordered");
    }
}

fn tracker_book() -> Arc<Workbook> {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["Doc No", "Status"], ["D-1", "Open"], ["D-2", "Open"], ["D-3", "Open"], ["D-4", "Open"]]}),
    )
    .expect("data");
    s.execute(
        "tracker.setColumn",
        json!({"column": "B", "type": "status", "values": ["Open", "In progress", "IFC"], "editors": [{"user": "usera", "name": "User A"}]}),
    )
    .expect("guard");
    s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).expect("key");
    wb(&s)
}

#[test]
fn the_server_enforces_guarded_columns_for_everyone_and_tells_the_author() {
    let lab = Lab::new("tracker");
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    share(&a, "Tracker", &tracker_book());
    let mut ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let mut rb = Replica::opened(&b);

    // Who may edit: B's valid status is refused, and nothing is ordered, so neither PC changes.
    send_raw(&b, &rb, 900, raw_patch("Sheet1", &[("B2", "IFC")]));
    match answer(&b) {
        ServerMsg::Refused { dropped, refused, .. } => {
            assert!(dropped);
            assert_eq!(refused.len(), 1);
            assert_eq!((refused[0].cell.as_str(), refused[0].kind.as_str()), ("B2", "editors"));
            assert!(refused[0].rule.contains("Only User A may edit Status"), "{}", refused[0].rule);
        }
        m => panic!("{m:?}"),
    }
    assert_eq!((ra.text("Sheet1", "B2"), rb.text("Sheet1", "B2")), ("Open".into(), "Open".into()));

    // The one who may edit: lower case is stored in the list's spelling, on both PCs.
    send_raw(&a, &ra, 901, raw_patch("Sheet1", &[("B2", "ifc")]));
    let ordered = answer(&a);
    take(&mut ra, &ordered);
    let seq = match ordered {
        ServerMsg::Patched { seq, patch, .. } => {
            assert_eq!(patch.cell_count(), 1);
            seq
        }
        m => panic!("{m:?}"),
    };
    match answer(&a) {
        ServerMsg::Refused { adjusted, dropped, refused, .. } => assert_eq!((adjusted, dropped, refused.len()), (1, false, 0)),
        m => panic!("{m:?}"),
    }
    rb.catch_up(&b, seq);
    assert_eq!((ra.text("Sheet1", "B2"), rb.text("Sheet1", "B2")), ("IFC".into(), "IFC".into()));

    // A pasted block: the valid cells apply, the bad ones are reported once, together.
    send_raw(&a, &ra, 902, raw_patch("Sheet1", &[("B3", "In progress"), ("B4", "Done"), ("B5", "Maybe")]));
    match answer(&a) {
        ServerMsg::Patched { patch, .. } => assert_eq!(patch.cell_count(), 1, "only B3 is ordered"),
        m => panic!("{m:?}"),
    }
    match answer(&a) {
        ServerMsg::Refused { refused, dropped, .. } => {
            assert!(!dropped);
            let cells: Vec<&str> = refused.iter().map(|r| r.cell.as_str()).collect();
            assert_eq!(cells, ["B4", "B5"]);
            assert!(refused[0].rule.contains("Status must be one of Open, In progress, IFC"), "{}", refused[0].rule);
        }
        m => panic!("{m:?}"),
    }

    // The Key column: a repeated key is refused, with the row that holds it.
    send_raw(&a, &ra, 903, raw_patch("Sheet1", &[("A5", "d-1")]));
    match answer(&a) {
        ServerMsg::Refused { refused, .. } => {
            assert_eq!(refused[0].kind, "key");
            assert!(refused[0].rule.contains("already used in row 2"), "{}", refused[0].rule);
        }
        m => panic!("{m:?}"),
    }

    // The rules of a restricted column belong to the people who may edit it.
    let mut other = tracker_book();
    Arc::make_mut(&mut other).names_mut().retain(|n| !n.name.starts_with("_gc_dex_tracker"));
    let mut names = WbPatch::default();
    names.fields.insert("names".into(), serde_json::to_value(&other.names).expect("names"));
    send_raw(&b, &rb, 904, names);
    // B is also sent A's earlier orderings; those are not the answer to this patch.
    let mut reply = answer(&b);
    while matches!(reply, ServerMsg::Patched { .. }) {
        reply = answer(&b);
    }
    match reply {
        ServerMsg::Refused { refused, dropped, .. } => {
            assert!(dropped);
            assert!(refused[0].rule.contains("may change its rules"), "{}", refused[0].rule);
        }
        m => panic!("{m:?}"),
    }

    history_and_api(&lab, &a, &id);
}

/// Edit History keeps the refusals, and the server exposes the key and the Status lists.
fn history_and_api(lab: &Lab, a: &Client, id: &str) {
    // Edit History keeps the refusals, marked as refused.
    a.send(ClientMsg::History { book: id.to_string(), sheet: Some("Sheet1".into()), cell: Some("B2".into()), user: None, limit: 50 });
    match recv(a, |e| matches!(e, crate::client::Event::Message(ServerMsg::History { .. }))) {
        crate::client::Event::Message(ServerMsg::History { changes, .. }) => {
            let r: Vec<_> = changes.iter().filter(|c| c.refused.is_some()).collect();
            assert_eq!(r.len(), 1, "{changes:?}");
            assert_eq!((r[0].user.as_str(), r[0].new.as_str()), ("userb", "IFC"));
        }
        _ => unreachable!(),
    }

    // The public API for later features: the Key column and the Status lists with their values.
    let key = lab._server.tracker_key_column(id, "Sheet1").expect("book").expect("a key column");
    assert_eq!((key.column, key.header.as_str()), (0, "Doc No"));
    let st = lab._server.tracker_status_columns(id, None).expect("book");
    assert_eq!((st.len(), st[0].column, st[0].values.len()), (1, 1, 3));
}

#[test]
fn an_edit_queued_offline_by_someone_who_may_not_edit_is_refused_when_it_arrives_and_taken_back() {
    let lab = Lab::new("tracker-offline");
    let a = lab.connect("usera");
    share(&a, "Tracker", &tracker_book());
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();

    // B edits while away: the edit waits in the queue (the app's own check cannot know who may edit).
    let b = lab.connect("userb");
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let mut rb = Replica::opened(&b);
    let ClientMsg::Patch { cseq, patch, .. } = rb.edit("cell.set", json!({"cell": "B3", "input": "IFC"})) else { unreachable!() };
    assert_eq!(rb.text("Sheet1", "B3"), "IFC", "B sees their own edit while it waits");
    assert!(rb.sd.has_pending());

    // It arrives: refused, reported to B, and B's view goes back.
    b.send(ClientMsg::Patch { book: id, cseq, patch, base: None });
    match answer(&b) {
        ServerMsg::Refused { cseq: c, dropped, refused, .. } => {
            assert_eq!((c, dropped, refused.len()), (cseq, true, 1));
            assert_eq!((refused[0].old.as_str(), refused[0].new.as_str()), ("Open", "IFC"));
            rb.sd.refused(rb.s.active_mut().expect("doc"), c, dropped).expect("view put back");
        }
        m => panic!("{m:?}"),
    }
    assert_eq!(rb.text("Sheet1", "B3"), "Open");
    assert!(!rb.sd.has_pending());
}
