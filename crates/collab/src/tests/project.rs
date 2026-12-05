//! The project tag mirrored on the server (I4). Helpers come from the parent test module.

use super::*;

#[test]
fn a_project_tag_is_mirrored_by_the_server_and_lists_only_what_the_asker_may_open() {
    let lab = Lab::new("project");
    let a = lab.connect("usera");
    let b = lab.connect("userb");
    share(&a, "Tracker 1", &rich_workbook());
    share(&a, "Tracker 2", &rich_workbook());
    let bytes = gridcraft_engine::io::save_bytes(&rich_workbook(), "p.xlsx").expect("save");
    b.send(ClientMsg::CreateBook {
        name: "Private".into(),
        xlsx: Some(crate::proto::b64(&bytes)),
        source: None,
        sha256: Some(crate::proto::sha256_hex(&bytes)),
        access: Some(crate::proto::Access { mode: "people".into(), ..crate::proto::Access::default() }),
    });
    // Creating is asynchronous: ask again until the workbook is in the list.
    let id_of = |c: &Client, name: &str| {
        for _ in 0..100 {
            if let Some(b) = books(c).into_iter().find(|x| x.name == name) {
                return b.id;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{name} was never listed")
    };
    let (t1, t2) = (id_of(&a, "Tracker 1"), id_of(&a, "Tracker 2"));
    let private = id_of(&b, "Private");
    a.send(ClientMsg::SetProject { book: t1.clone(), project: "P12513".into() });
    a.send(ClientMsg::SetProject { book: t2.clone(), project: " p12513 ".into() });
    b.send(ClientMsg::SetProject { book: private, project: "P12513".into() });
    let _ = (books(&a), books(&b));
    let names = |c: &Client, project: &str| {
        c.send(ClientMsg::BooksForProject { project: project.into() });
        match recv(c, |e| matches!(e, crate::client::Event::Message(ServerMsg::ProjectBooks { .. }))) {
            crate::client::Event::Message(ServerMsg::ProjectBooks { books, .. }) => books.into_iter().map(|b| b.name).collect::<Vec<_>>(),
            _ => unreachable!(),
        }
    };
    let mut seen = names(&a, "P12513");
    seen.sort();
    assert_eq!(seen, ["Tracker 1", "Tracker 2"], "case and spaces ignored; a book the asker cannot open is not listed");
    assert_eq!(names(&b, "p12513").len(), 3, "its own people see all three");
    assert!(names(&a, "P99999").is_empty() && names(&a, "").is_empty());
    // The list every client holds carries the tag too, and the tag outlasts a server restart.
    assert!(books(&a).iter().filter(|x| x.name.starts_with("Tracker")).all(|x| x.project.eq_ignore_ascii_case("p12513")));
    drop((a, b));
    let lab2 = lab.restarted();
    let a2 = lab2.connect("usera");
    assert!(books(&a2).iter().filter(|x| x.name.starts_with("Tracker")).all(|x| x.project.eq_ignore_ascii_case("p12513")));
    // A view-only account may not change it; the last writer wins and is in the edit history.
    let v2 = lab2.connect("viewer");
    v2.send(ClientMsg::SetProject { book: t1.clone(), project: "P1".into() });
    assert!(matches!(
        recv(&v2, |e| matches!(e, crate::client::Event::Message(ServerMsg::Error { .. }))),
        crate::client::Event::Message(ServerMsg::Error { .. })
    ));
    a2.send(ClientMsg::SetProject { book: t1.clone(), project: "P20001".into() });
    // The change is answered by a fresh list, or by a refusal that says why.
    if let crate::client::Event::Message(ServerMsg::Error { message, .. }) = recv(&a2, |e| match e {
        crate::client::Event::Message(ServerMsg::Books { books }) => books.iter().any(|x| x.id == t1 && x.project == "P20001"),
        crate::client::Event::Message(ServerMsg::Error { .. }) => true,
        _ => false,
    }) {
        panic!("the owner's change was refused: {message}");
    }
    a2.send(ClientMsg::History { book: t1, sheet: None, cell: None, user: None, limit: 10 });
    match recv(&a2, |e| matches!(e, crate::client::Event::Message(ServerMsg::History { .. }))) {
        crate::client::Event::Message(ServerMsg::History { changes, .. }) => {
            assert!(changes.iter().any(|c| c.user == "usera" && c.new == "Project: P20001" && c.old == "Project: P12513"), "{changes:?}");
        }
        _ => unreachable!(),
    }
    assert!(books(&a2).iter().any(|x| x.name == "Tracker 1" && x.project == "P20001"));
}
