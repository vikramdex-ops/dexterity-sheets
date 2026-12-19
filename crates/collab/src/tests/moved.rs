// What Moved (Review > What Moved): status changes of guarded columns, counted by the server from
// its audit file, through a real server and two clients.

use chrono::{Duration, Local, NaiveDate, TimeZone};

use super::*;
use crate::moved::Moved;

fn midnight(d: NaiveDate) -> i64 {
    Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).expect("midnight")).earliest().expect("local time").timestamp_millis()
}

fn day(offset: i64) -> NaiveDate {
    Local::now().date_naive() + Duration::days(offset)
}

/// A tracker: Doc No (Key), Status (Open, In progress, IFC), Due (Date). Four rows:
/// D-1 due 5 days ago and open, D-2 due 5 days ago and IFC (done), D-3 due tomorrow, D-4 due 20 days ago.
fn guarded() -> Arc<Workbook> {
    let mut s = Session::new();
    s.new_workbook();
    let due = |n: i64| day(n).format("%Y-%m-%d").to_string();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [
            ["Doc No", "Status", "Due"],
            ["D-1", "Open", due(-5)], ["D-2", "IFC", due(-5)], ["D-3", "Open", due(1)], ["D-4", "Open", due(-20)],
        ]}),
    )
    .expect("data");
    s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Open", "In progress", "IFC"]})).expect("status");
    s.execute("tracker.setColumn", json!({"column": "C", "type": "date"})).expect("date");
    s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).expect("key");
    wb(&s)
}

/// The same data with no guard at all.
fn unguarded() -> Arc<Workbook> {
    let mut w = guarded();
    Arc::make_mut(&mut w).names_mut().retain(|n| !n.name.starts_with("_gc_dex_tracker"));
    w
}

/// Sends an edit and waits for the server's answer to it (a connection is also told of what the
/// other person's edits ordered, which are not its answer).
fn set(c: &Client, r: &Replica, cseq: u64, cells: &[(&str, &str)]) -> ServerMsg {
    c.send(ClientMsg::Patch { book: r.sd.book.id.clone(), cseq, patch: super::tracker::raw_patch("Sheet1", cells), base: None });
    loop {
        match super::tracker::answer(c) {
            ServerMsg::Patched { origin, .. } if crate::proto::own_cseq(origin.as_deref(), &r.instance) != Some(cseq) => {}
            m => return m,
        }
    }
}

/// The week round the book: ten days ago to tomorrow.
fn period() -> (i64, i64) {
    (midnight(day(-10)), midnight(day(1)))
}

fn ask(c: &Client, book: &str, from: i64, to: i64) -> Moved {
    c.send(ClientMsg::WhatMoved { book: book.to_string(), from, to });
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::WhatMoved { .. }))) {
        crate::client::Event::Message(ServerMsg::WhatMoved { moved, .. }) => moved,
        _ => unreachable!(),
    }
}

#[test]
fn status_changes_are_counted_with_from_to_who_and_when_and_an_undone_one_counts_twice() {
    let lab = Lab::new("moved");
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    share(&a, "Tracker", &guarded());
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let rb = Replica::opened(&b);

    // Three changes by two people, one of them put back: IFC -> Open is a reopening.
    let before = crate::now_ms();
    assert!(matches!(set(&a, &ra, 1, &[("B2", "In progress")]), ServerMsg::Patched { .. }));
    assert!(matches!(set(&b, &rb, 1, &[("B4", "IFC")]), ServerMsg::Patched { .. }));
    assert!(matches!(set(&a, &ra, 2, &[("B5", "IFC")]), ServerMsg::Patched { .. }));
    assert!(matches!(set(&b, &rb, 2, &[("B5", "Open")]), ServerMsg::Patched { .. }));
    let after = crate::now_ms();

    let (from, to) = period();
    let m = ask(&a, &id, from, to);
    assert_eq!(m.columns.len(), 1);
    let col = &m.columns[0];
    assert_eq!((col.sheet.as_str(), col.column.as_str(), col.header.as_str()), ("Sheet1", "B", "Status"));
    let find = |f: &str, t: &str| col.groups.iter().find(|g| g.from == f && g.to == t);
    let g = find("Open", "In progress").expect("Open -> In progress");
    assert_eq!((g.rows.len(), g.reopened), (1, false));
    let r = &g.rows[0];
    assert_eq!((r.cell.as_str(), r.key.as_str(), r.user.as_str()), ("B2", "D-1", "usera"));
    assert!(r.time >= before && r.time <= after, "the time is when it happened");
    assert!(!r.before_guard);
    assert_eq!(find("Open", "IFC").expect("Open -> IFC").rows.len(), 2, "B4 by userb and B5 by usera");
    let back = find("IFC", "Open").expect("the change that put it back is a transition too");
    assert_eq!((back.rows.len(), back.reopened, back.rows[0].user.as_str()), (1, true, "userb"));
    let total: usize = col.groups.iter().map(|g| g.rows.len()).sum();
    assert_eq!(total, 4, "an undone change shows as two transitions, not zero");

    // Newly overdue: D-1 (five days ago, still Open, now In progress, so not done). D-2 is done, D-3 is
    // not due yet, D-4 passed before the period.
    let o = col.overdue.as_ref().expect("the sheet has a guarded Date column");
    assert_eq!(o.done, "IFC");
    let keys: Vec<&str> = o.rows.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["D-1"], "{o:?}");

    // The same answer is kept for ten minutes: the same object comes back for the same period.
    let first = lab._server.status_transitions(&id, from, to).expect("book");
    assert!(matches!(set(&a, &ra, 3, &[("B2", "Open")]), ServerMsg::Patched { .. }));
    let again = lab._server.status_transitions(&id, from, to).expect("book");
    assert!(Arc::ptr_eq(&again, &first), "kept for ten minutes per (book, period), so the new change is not in it yet");
    let other = lab._server.status_transitions(&id, from, to + 1).expect("book");
    let total = |m: &Moved| m.columns[0].groups.iter().map(|g| g.rows.len()).sum::<usize>();
    assert_eq!(total(&other), total(&first) + 1, "another period is worked out afresh");

    // A period before any of it has nothing; the period ends before `to`.
    let early = lab._server.status_transitions(&id, midnight(day(-30)), midnight(day(-20))).expect("book");
    assert!(early.columns[0].groups.is_empty());
}

#[test]
fn a_refused_edit_is_not_a_transition() {
    let lab = Lab::new("moved-refused");
    let a = lab.connect("usera");
    // Only User A may edit Status.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Doc", "Status"], ["D-1", "Open"], ["D-2", "Open"]]})).expect("data");
    s.execute(
        "tracker.setColumn",
        json!({"column": "B", "type": "status", "values": ["Open", "IFC"], "editors": [{"user": "usera", "name": "User A"}]}),
    )
    .expect("guard");
    share(&a, "Tracker", &wb(&s));
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();
    let b = lab.connect("userb");
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let rb = Replica::opened(&b);

    assert!(matches!(set(&b, &rb, 1, &[("B2", "IFC")]), ServerMsg::Refused { dropped: true, .. }));
    assert!(matches!(set(&a, &ra, 1, &[("B3", "IFC")]), ServerMsg::Patched { .. }));
    let m = lab._server.status_transitions(&id, midnight(day(-1)), midnight(day(1))).expect("book");
    let rows: Vec<&str> = m.columns[0].groups.iter().flat_map(|g| g.rows.iter().map(|r| r.cell.as_str())).collect();
    assert_eq!(rows, ["B3"], "the edit the server turned down never happened");
}

#[test]
fn a_change_made_before_the_column_was_guarded_still_counts_and_is_marked() {
    let lab = Lab::new("moved-before-guard");
    let a = lab.connect("usera");
    share(&a, "Tracker", &unguarded());
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();

    // Unguarded: the change is only in the history.
    assert!(matches!(set(&a, &ra, 1, &[("B2", "In progress")]), ServerMsg::Patched { .. }));
    assert!(lab._server.status_transitions(&id, midnight(day(-1)), midnight(day(1))).expect("book").columns.is_empty());

    // Then the column is guarded (Data > Tracker Column): the rules arrive as the workbook's names.
    let mut names = WbPatch::default();
    names.fields.insert("names".into(), serde_json::to_value(&guarded().names).expect("names"));
    a.send(ClientMsg::Patch { book: id.clone(), cseq: 2, patch: names, base: None });
    assert!(matches!(super::tracker::answer(&a), ServerMsg::Patched { .. }));
    assert!(matches!(set(&a, &ra, 3, &[("B4", "IFC")]), ServerMsg::Patched { .. }));

    let m = ask(&a, &id, midnight(day(-1)), midnight(day(2)));
    let all: Vec<_> = m.columns[0].groups.iter().flat_map(|g| g.rows.iter()).collect();
    assert_eq!(all.len(), 2, "{all:?}");
    let by = |cell: &str| all.iter().find(|r| r.cell == cell).copied().expect("row");
    assert!(by("B2").before_guard, "made before the column was guarded");
    assert!(!by("B4").before_guard);
}

#[test]
fn the_export_table_holds_the_same_rows_as_the_counts() {
    let lab = Lab::new("moved-table");
    let a = lab.connect("usera");
    share(&a, "Tracker", &guarded());
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();
    assert!(matches!(set(&a, &ra, 1, &[("B2", "IFC")]), ServerMsg::Patched { .. }));
    assert!(matches!(set(&a, &ra, 2, &[("B2", "Open")]), ServerMsg::Patched { .. }));
    let (from, to) = period();
    let m = ask(&a, &id, from, to);
    let table = m.table();
    let counted: usize =
        m.columns.iter().map(|c| c.groups.iter().map(|g| g.rows.len()).sum::<usize>() + c.overdue.as_ref().map_or(0, |o| o.rows.len())).sum();
    assert_eq!(table.len() - 1, counted);
    assert_eq!(table[0][0], "Sheet");
    assert!(table.iter().any(|r| r[2] == "Status change" && r[5] == "Open" && r[6] == "IFC" && r[4] == "B2"));
    assert!(table.iter().any(|r| r[2] == "Status change" && r[5] == "IFC" && r[6] == "Open" && r[9].contains("reopened")));
    assert!(table.iter().any(|r| r[2] == "Newly overdue" && r[3] == "D-1"));
}
