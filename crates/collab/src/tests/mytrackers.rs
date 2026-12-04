// My trackers (File > Home), through a real server and two clients: each card matches its source
// list, the "changes since you last opened" count equals Edit History by others, and nothing from
// a workbook the person cannot open is listed.

use std::time::{Duration, Instant};

use crate::proto::MyTrackers;

use super::tracker::{answer, raw_patch};
use super::watch::{two_people, watch};
use super::*;

/// The person's My trackers page, built fresh unless `refresh` is false.
fn my(c: &Client, refresh: bool) -> MyTrackers {
    c.send(ClientMsg::MyTrackers { refresh });
    match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::MyTrackers { .. }))) {
        crate::client::Event::Message(ServerMsg::MyTrackers { summary }) => summary,
        _ => unreachable!(),
    }
}

fn day(offset: i64) -> String {
    (chrono::Local::now().date_naive() + chrono::Duration::days(offset)).format("%Y-%m-%d").to_string()
}

/// Gives `who` an assignment and waits for the server's answer.
fn assign(a: &Client, book: &str, who: &str, cell: &str, due: Option<String>) {
    a.send(ClientMsg::Assign {
        book: book.into(),
        sheet: "Sheet1".into(),
        cell: cell.into(),
        user: who.into(),
        title: format!("Check {cell}"),
        due,
        status: None,
    });
    recv(a, |e| matches!(e, crate::client::Event::Message(ServerMsg::Ok { .. })));
}

/// An edit as the server receives it (no replica involved); the server's answer.
fn raw(c: &Client, id: &str, cseq: u64, cell: &str, text: &str) -> ServerMsg {
    c.send(ClientMsg::Patch { book: id.into(), cseq, patch: raw_patch("Sheet1", &[(cell, text)]), base: None });
    answer(c)
}

fn all_empty(s: &MyTrackers) -> bool {
    s.assigned.is_empty() && s.watched.is_empty() && s.qc.is_empty() && s.changes.is_empty()
}

/// Acceptance 1 and 2: card (a) is Assigned to Me narrowed to what is due; card (b) is the watched
/// item others changed; card (d) counts the edits by others Edit History lists since the last
/// open, never the person's own and never one a guarded column turned down. Opening again
/// starts the count again.
#[test]
fn the_cards_match_their_sources_and_the_change_count_equals_edit_history_by_others() {
    let (_lab, a, ra, b, _rb, id) = two_people("my-cards");

    // (a) Four assignments to B; the card holds the open ones due within a week, overdue first.
    for (cell, due) in [("B2", Some(day(-3))), ("B3", Some(day(3))), ("B4", Some(day(30))), ("B5", None)] {
        assign(&a, &id, "userb", cell, due);
    }
    b.send(ClientMsg::ListAssigned);
    let all = super::assigned(&b);
    let want: Vec<(String, String, String)> = all
        .iter()
        .filter(|x| x.status != "done" && !x.due.is_empty() && x.due <= day(7))
        .map(|x| (x.sheet.clone(), x.cell.clone(), x.due.clone()))
        .collect();
    let card_a = my(&b, true);
    let got: Vec<(String, String, String)> = card_a.assigned.iter().map(|l| (l.sheet.clone(), l.cell.clone(), l.due.clone())).collect();
    assert_eq!(got, want, "the card is Assigned to Me item for item, narrowed to due soon");
    assert!(!got.is_empty() && got.len() < all.len(), "a due date a month away, and none, are not on it");
    assert!(card_a.assigned.iter().all(|l| l.book == id && l.overdue == (l.due.as_str() < day(0).as_str())));
    assert_eq!(card_a.assigned[0].cell, "B2", "overdue comes first");

    // B watches L-2 (row 3) and has the workbook open (the count starts at that open).
    watch(&b, &id, "L-2").expect("watch");
    std::thread::sleep(Duration::from_millis(30));
    // B's own edit is not counted. Then A edits the watched row, another row, and tries a status
    // the Status column refuses.
    assert!(matches!(raw(&b, &id, 700, "C4", "mine"), ServerMsg::Patched { .. }));
    std::thread::sleep(Duration::from_millis(150));
    while a.events.try_recv().is_ok() {}
    assert!(matches!(raw(&a, &id, 701, "B3", "IFC"), ServerMsg::Patched { .. }));
    assert!(matches!(raw(&a, &id, 702, "B2", "IFC"), ServerMsg::Patched { .. }));
    assert!(matches!(raw(&a, &id, 703, "B4", "Maybe"), ServerMsg::Refused { dropped: true, .. }));
    let _ = ra;

    let s = my(&b, true);
    // (b) Only the watched row, with the cell, who and how many.
    assert_eq!(s.watched.len(), 1, "{:?}", s.watched);
    let w = &s.watched[0];
    assert_eq!(
        (w.book.as_str(), w.sheet.as_str(), w.cell.as_str(), w.title.as_str(), w.detail.as_str(), w.count),
        (id.as_str(), "Sheet1", "B3", "L-2", "User A", 1)
    );
    // (d) Edit History's entries by others, without the refused one; B's own C4 is not there.
    b.send(ClientMsg::History { book: id.clone(), sheet: None, cell: None, user: None, limit: 100 });
    let history = match recv(&b, |e| matches!(e, crate::client::Event::Message(ServerMsg::History { .. }))) {
        crate::client::Event::Message(ServerMsg::History { changes, .. }) => changes,
        _ => unreachable!(),
    };
    let by_others = history.iter().filter(|c| c.user != "userb" && c.refused.is_none()).count();
    assert!(history.iter().any(|c| c.user != "userb" && c.refused.is_some()), "the refused edit is in the history");
    assert!(history.iter().any(|c| c.user == "userb" && c.cell == "C4"), "so is B's own");
    assert_eq!(by_others, 2);
    assert_eq!(s.changes.len(), 1);
    assert_eq!((s.changes[0].book.as_str(), s.changes[0].count as usize), (id.as_str(), by_others), "the count equals Edit History by others");
    // A's own two edits are not A's changes by others: only B's C4 is.
    let mine = my(&a, true).changes;
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0].count, mine[0].cell.as_str(), mine[0].detail.as_str()), (1, "C4", "User B"));

    // Opening the workbook again starts the count again, and clears the cached page.
    b.send(ClientMsg::OpenBook { book: id.clone() });
    let _ = Replica::opened(&b);
    let again = my(&b, false);
    assert!(again.changes.is_empty() && again.watched.is_empty(), "{again:?}");
}

/// A workbook the person can no longer open is on no card, whatever they once did in it.
#[test]
fn a_workbook_the_person_cannot_open_is_on_no_card() {
    let (_lab, a, _ra, b, _rb, id) = two_people("my-access");
    assign(&a, &id, "userb", "B2", Some(day(-1)));
    watch(&b, &id, "L-2").expect("watch");
    std::thread::sleep(Duration::from_millis(30));
    assert!(matches!(raw(&a, &id, 710, "B3", "IFC"), ServerMsg::Patched { .. }));
    let before = my(&b, true);
    assert!(!before.assigned.is_empty() && !before.watched.is_empty() && !before.changes.is_empty(), "{before:?}");

    // A keeps the workbook to themself.
    a.send(ClientMsg::SetAccess { book: id.clone(), access: crate::proto::Access { mode: "people".into(), ..crate::proto::Access::default() } });
    recv(&b, |e| matches!(e, crate::client::Event::Message(ServerMsg::BookGone { .. })));
    let after = my(&b, true);
    assert!(all_empty(&after), "{after:?}");
}

/// Card (c): the last Quality Check of the workbooks the person created, and only theirs.
#[test]
fn the_quality_check_card_lists_the_creators_last_run_only() {
    let (lab, a, _ra, b, _rb, id) = two_people("my-qc");
    assert!(my(&a, true).qc.is_empty(), "no check has run yet");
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
    let before = crate::now_ms();
    a.send(ClientMsg::RunRule { book: id.clone(), id: saved[0].id.clone() });
    let mut qc = Vec::new();
    for _ in 0..100 {
        qc = my(&a, true).qc;
        if !qc.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(qc.len(), 1, "the check ran");
    assert!((qc[0].book.as_str(), qc[0].time >= before) == (id.as_str(), true));
    assert!(my(&b, true).qc.is_empty(), "B did not create it");
    drop(lab);
}

/// Acceptance 4 (server side): 40 pages built one after the other, none from the cache, stay inside
/// the budget line in `perf-budget.json`, with a workbook that has a history and assignments.
#[test]
fn forty_summaries_stay_inside_the_budget() {
    let (_lab, a, _ra, b, _rb, id) = two_people("my-perf");
    // Sixty overdue items: more than a card holds.
    for i in 0..60u32 {
        assign(&a, &id, "userb", &format!("B{}", i + 2), Some(day(-i64::from(i) - 1)));
    }
    watch(&b, &id, "L-2").expect("watch");
    for i in 0..40u64 {
        assert!(matches!(raw(&a, &id, 800 + i, "C3", &format!("note {i}")), ServerMsg::Patched { .. }));
    }
    let budget: serde_json::Value = serde_json::from_str(include_str!("../../../../packaging/dexterity/perf-budget.json")).expect("budget file");
    let max_ms = budget["budgets"]["my_trackers_40_ms"]["max"].as_u64().expect("a my_trackers_40_ms budget line");
    let start = Instant::now();
    let mut last = MyTrackers::default();
    for i in 0..40 {
        last = my(if i % 2 == 0 { &a } else { &b }, true);
    }
    let took = start.elapsed().as_millis() as u64;
    eprintln!("40 summaries: {took} ms (budget {max_ms} ms)");
    assert!(took <= max_ms, "40 summaries took {took} ms, the budget is {max_ms} ms");
    assert_eq!(last.assigned.len(), crate::mytrackers::CARD_MAX, "a card holds its own size at most");
    assert_eq!(last.assigned.len() as u32 + last.assigned_more, 60, "the lines past the cap are counted, not lost");
}
