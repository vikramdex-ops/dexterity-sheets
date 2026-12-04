// Watch a row (Review > Watched items, cell menu > Watch this item), through a real server and
// two clients: the watch follows the item's Key value, tells the watcher about other people's
// edits only, and ends with the item.

use std::time::Duration;

use crate::proto::WatchInfo;

use super::tracker::{answer, take};
use super::*;

/// A tracker with a Key column (Line, rows L-1 to L-4), a Status list and free Remarks.
pub(super) fn watch_book() -> Arc<Workbook> {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["Line", "Status", "Remarks"], ["L-1", "Open", ""], ["L-2", "Open", ""], ["L-3", "Open", ""], ["L-4", "Open", ""]]}),
    )
    .expect("data");
    s.execute("tracker.setColumn", json!({"column": "B", "type": "status", "values": ["Open", "In progress", "IFC"]})).expect("status");
    s.execute("tracker.setColumn", json!({"column": "A", "type": "free", "key": true})).expect("key");
    wb(&s)
}

/// Two people with the tracker open: (lab, A's client, A's copy, B's client, B's copy, book id).
pub(super) fn two_people(tag: &str) -> (Lab, Client, Replica, Client, Replica, String) {
    let lab = Lab::new(tag);
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    share(&a, "Line tracker", &watch_book());
    let ra = Replica::opened(&a);
    let id = ra.sd.book.id.clone();
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let rb = Replica::opened(&b);
    (lab, a, ra, b, rb, id)
}

/// Watches `key` on Sheet1; the list the server answers with, or why it refused.
pub(super) fn watch(c: &Client, book: &str, key: &str) -> Result<Vec<WatchInfo>, String> {
    c.send(ClientMsg::Watch { book: book.into(), sheet: "Sheet1".into(), key: key.into() });
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::Watches { .. } | ServerMsg::Error { .. }))) {
        crate::client::Event::Message(ServerMsg::Watches { items }) => Ok(items),
        crate::client::Event::Message(ServerMsg::Error { message, .. }) => Err(message),
        _ => unreachable!(),
    }
}

fn watches(c: &Client) -> Vec<WatchInfo> {
    c.send(ClientMsg::ListWatches);
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::Watches { .. }))) {
        crate::client::Event::Message(ServerMsg::Watches { items }) => items,
        _ => unreachable!(),
    }
}

/// A real edit by `who`: sent, ordered, and taken into their own copy.
fn edit(r: &mut Replica, c: &Client, id: &str, p: serde_json::Value) {
    let m = r.edit(id, p);
    c.send(m);
    let ack = answer(c);
    take(r, &ack);
}

/// Whether a watched-item notice reaches `c` within a moment.
fn hears_watch(c: &Client) -> Option<crate::proto::Notice> {
    let deadline = std::time::Instant::now() + Duration::from_millis(700);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match c.events.recv_timeout(left) {
            Ok(crate::client::Event::Message(ServerMsg::Notice { notice })) if notice.kind == "watch" => return Some(notice),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// Acceptance 1 and 3: another PC changes a cell of the watched row, once, with old and new and
/// the cell; the watcher's own edits and other rows say nothing.
#[test]
fn someone_elses_change_to_a_watched_item_is_one_notice_and_your_own_is_none() {
    let (_lab, a, mut ra, b, _rb, id) = two_people("watch-basic");
    // The key is found whatever its case, and is kept as the sheet spells it.
    let list = watch(&b, &id, " l-2 ").expect("watch");
    assert_eq!((list.len(), list[0].key.as_str(), list[0].accessible), (1, "L-2", true));
    assert_eq!(watch(&a, &id, "L-2").expect("watch").len(), 1);
    assert_eq!(watch(&b, &id, "L-2").expect("again").len(), 1, "watching twice is still one watch");

    // Another row: nobody is told.
    edit(&mut ra, &a, "cell.set", json!({"cell": "B2", "input": "IFC"}));
    // The watched row: B hears of it, once.
    edit(&mut ra, &a, "cell.set", json!({"cell": "B3", "input": "IFC"}));
    let n = hears_watch(&b).expect("B is told");
    assert_eq!((n.by.as_str(), n.sheet.as_str(), n.cell.as_str(), n.book.as_str()), ("User A", "Sheet1", "B3", id.as_str()));
    assert_eq!(n.text, "L-2 \u{b7} Status Open \u{2192} IFC", "the first notice is the watched row's, not row 2's");
    assert!(n.name == "Line tracker" && n.source.is_empty());
    assert!(hears_watch(&b).is_none(), "one notice for the one change");
    // A's own edit of her own watched item told her nothing.
    assert!(hears_watch(&a).is_none(), "own edits never notify");

    // B's own edit of the item tells B nothing, and tells A.
    // (B opens the workbook again to have A's edits: waiting for them would not tell B's edit
    // from the notices read above.)
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let mut rb = Replica::opened(&b);
    edit(&mut rb, &b, "cell.set", json!({"cell": "C3", "input": "check rating"}));
    let n = hears_watch(&a).expect("A is told of B's edit");
    assert_eq!((n.by.as_str(), n.cell.as_str(), n.text.as_str()), ("User B", "C3", "L-2 \u{b7} Remarks (blank) \u{2192} check rating"));
    assert!(hears_watch(&b).is_none(), "own edits never notify");
}

/// Acceptance 2: sorting the sheet moves the row; the watch follows the key, the sort itself says
/// nothing, and the next change to the row (now elsewhere) is notified at its new place.
#[test]
fn sorting_the_sheet_does_not_break_a_watch() {
    let (_lab, a, mut ra, b, _rb, id) = two_people("watch-sort");
    watch(&b, &id, "L-2").expect("watch");
    assert_eq!(ra.text("Sheet1", "A3"), "L-2");
    edit(&mut ra, &a, "data.sort", json!({"range": "A1:C5", "header": true, "keys": [{"column": "A", "order": "desc"}]}));
    assert_ne!(ra.text("Sheet1", "A3"), "L-2", "the sort moved the row");
    assert_eq!(ra.text("Sheet1", "A4"), "L-2");
    assert!(hears_watch(&b).is_none(), "a row that only moved is not a change");

    edit(&mut ra, &a, "cell.set", json!({"cell": "B4", "input": "In progress"}));
    let n = hears_watch(&b).expect("still watched after the sort");
    assert_eq!((n.cell.as_str(), n.text.as_str()), ("B4", "L-2 \u{b7} Status Open \u{2192} In progress"));
    assert_eq!(watches(&b)[0].key, "L-2");
}

/// A changed key is itself notified and the watch follows it; a deleted row is one "item
/// removed" notice and the watch ends.
#[test]
fn a_changed_key_is_followed_and_a_deleted_row_ends_the_watch() {
    let (_lab, a, mut ra, b, _rb, id) = two_people("watch-key");
    watch(&b, &id, "L-3").expect("watch");
    edit(&mut ra, &a, "cell.set", json!({"cell": "A4", "input": "L-3A"}));
    let n = hears_watch(&b).expect("the key edit is notified");
    assert_eq!((n.cell.as_str(), n.text.as_str()), ("A4", "L-3A \u{b7} Line L-3 \u{2192} L-3A"));
    assert_eq!(watches(&b)[0].key, "L-3A", "the watch follows the key");

    edit(&mut ra, &a, "cell.set", json!({"cell": "B4", "input": "IFC"}));
    assert_eq!(hears_watch(&b).expect("still watched under the new key").text, "L-3A \u{b7} Status Open \u{2192} IFC");

    edit(&mut ra, &a, "home.deleteRows", json!({"rows": "4"}));
    let n = hears_watch(&b).expect("item removed");
    assert_eq!((n.text.as_str(), n.source.as_str(), n.cell.as_str()), ("L-3A \u{b7} item removed", "removed", ""));
    assert!(hears_watch(&b).is_none(), "one notice only");
    assert!(watches(&b).is_empty(), "the watch ended with the item");
    edit(&mut ra, &a, "cell.set", json!({"cell": "B4", "input": "In progress"}));
    assert!(hears_watch(&b).is_none(), "nothing more after the watch ended");
}

/// Someone who loses access hears nothing more, and the list says "no longer accessible" (it
/// comes back to normal if access does).
#[test]
fn a_watcher_who_loses_access_is_told_nothing_and_the_list_says_so() {
    let (_lab, a, mut ra, b, _rb, id) = two_people("watch-access");
    watch(&b, &id, "L-2").expect("watch");
    let mut access = crate::proto::Access { mode: "people".into(), ..Default::default() };
    a.send(ClientMsg::SetAccess { book: id.clone(), access: access.clone() });
    assert_eq!(notice_of(&b, "revoked").kind, "revoked");
    let list = watches(&b);
    assert_eq!((list.len(), list[0].accessible, list[0].book_name.as_str()), (1, false, "Line tracker"));

    edit(&mut ra, &a, "cell.set", json!({"cell": "B3", "input": "IFC"}));
    assert!(hears_watch(&b).is_none(), "no notice for a workbook B can't open");

    access.people.insert("userb".into(), "editor".into());
    a.send(ClientMsg::SetAccess { book: id.clone(), access });
    let told = recv(&b, |e| matches!(e, crate::client::Event::Message(ServerMsg::Notice { notice }) if notice.permission == "editor"));
    assert!(matches!(told, crate::client::Event::Message(ServerMsg::Notice { .. })));
    assert!(watches(&b)[0].accessible);
    edit(&mut ra, &a, "cell.set", json!({"cell": "C3", "input": "back"}));
    assert!(hears_watch(&b).is_some(), "told again once B can open it");
}

/// Watching needs a Key column and a key the sheet holds; a view-only account may watch; watches
/// survive a server restart and can be removed.
#[test]
fn watching_needs_a_key_a_viewer_may_watch_and_watches_survive_a_restart() {
    let (lab, a, _ra, b, _rb, id) = two_people("watch-rules");
    let e = watch(&b, &id, "L-99").expect_err("no such row");
    assert!(e.contains("no row has the Key value"), "{e}");
    let e = watch(&b, &id, " ").expect_err("empty key");
    assert!(e.contains("Key value"), "{e}");
    let e = {
        b.send(ClientMsg::Watch { book: id.clone(), sheet: "Nope".into(), key: "L-1".into() });
        error(&b).0
    };
    assert!(e.contains("no sheet"), "{e}");

    // A workbook whose sheet has no Key column.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Line"], ["L-1"]]})).expect("data");
    share(&a, "No key", &wb(&s));
    let plain = match recv(&a, |e| matches!(e, crate::client::Event::Message(ServerMsg::Opened { .. }))) {
        crate::client::Event::Message(ServerMsg::Opened { book, .. }) => book.id,
        _ => unreachable!(),
    };
    let e = watch(&a, &plain, "L-1").expect_err("no key column");
    assert!(e.contains("Key column") && e.contains("Tracker Column"), "{e}");

    // A viewer watches (read access is enough).
    let v = lab.connect("viewer");
    assert_eq!(watch(&v, &id, "L-1").expect("viewer").len(), 1);
    watch(&b, &id, "L-2").expect("watch");

    // The files on disk are read again by a server that starts afresh.
    let lab2 = lab.restarted();
    let b2 = lab2.connect("userb");
    let list = watches(&b2);
    assert_eq!((list.len(), list[0].key.as_str(), list[0].sheet.as_str()), (1, "L-2", "Sheet1"));
    b2.send(ClientMsg::Unwatch { book: id.clone(), sheet: "sheet1".into(), key: "l-2".into() });
    assert!(match recv(&b2, |e| matches!(e, crate::client::Event::Message(ServerMsg::Watches { .. }))) {
        crate::client::Event::Message(ServerMsg::Watches { items }) => items.is_empty(),
        _ => unreachable!(),
    });
    assert!(watches(&b2).is_empty());
}
