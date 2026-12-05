//! Live Dexterity One data through the real window (`dex_ui::dexone`): the picker opens, a dataset
//! becomes a read-only table, a refresh keeps the person's own columns, and a Dexterity One that
//! stopped answering leaves the last copy with the status-bar banner. Dexterity One is a small
//! local HTTP stub here, never the real one.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use egui_kittest::kittest::Queryable;
use gridcraft_ui_egui::SheetApp;
use serde_json::{Value as Json, json};

type Harness = egui_kittest::Harness<'static, SheetApp>;

const TOKEN: &str = "tok-test-0123456789";

fn serve(mut c: TcpStream, lines: &Mutex<Json>) {
    let mut r = BufReader::new(c.try_clone().expect("clone"));
    let mut first = String::new();
    let _ = r.read_line(&mut first);
    let path = first.split_whitespace().nth(1).unwrap_or("").trim_start_matches("/api/sheets/v1/").to_string();
    let mut auth = String::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("authorization:") {
            auth = v.trim().to_string();
        }
    }
    let (code, body) = match (auth.as_str() == format!("bearer {TOKEN}"), path.as_str()) {
        (false, _) => (401, json!({"error": "invalid or revoked Dexterity Sheets token"})),
        (true, "projects") => (
            200,
            json!({"dataset": "projects", "project": null, "columns": ["id", "job_no", "name"], "key": "job_no", "rows": [[1, "P12513", "Isometrics"]], "at": 1}),
        ),
        (true, "projects/1/lines") => (200, lines.lock().expect("lock").clone()),
        _ => (404, json!({"error": "not found"})),
    };
    let text = body.to_string();
    let _ = write!(c, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
}

fn lines(rows: &[(&str, &str)]) -> Json {
    json!({"dataset": "lines", "project": "P12513", "columns": ["Line No", "Service"], "key": "Line No",
           "rows": rows.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(), "at": 1_796_380_100_000_i64})
}

fn text_at(h: &mut Harness, sheet: &str, a1: &str) -> String {
    let d = h.state_mut().session.active().expect("doc");
    d.wb.sheet(d.wb.sheet_index(sheet).expect("sheet")).expect("sheet").value(gridcraft_engine::core::CellRef::parse(a1).expect("a1")).display()
}

#[test]
fn from_dexterity_one_picker_table_refresh_and_banner() {
    let dir = std::env::temp_dir().join(format!("dexsheets-dexone-ui-{}", std::process::id()));
    gridcraft_collab::dexone::set_store_dir(Some(dir));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    let data = Arc::new(Mutex::new(lines(&[("L-1", "Steam"), ("L-2", "Air")])));
    let stop = Arc::new(AtomicBool::new(false));
    let (d2, s2) = (data.clone(), stop.clone());
    std::thread::spawn(move || {
        for c in listener.incoming().flatten() {
            if s2.load(Ordering::SeqCst) {
                return;
            }
            serve(c, &d2);
        }
    });
    gridcraft_collab::dexone::save_token(&base, TOKEN).expect("token");
    gridcraft_collab::dexone::clear_cache();

    let mut h: Harness = crate::support::harness(crate::support::blank_session(), 4);
    h.run_steps(2);
    // The menu-style call opens the picker; a bare call is an error (it must not open a dialog by itself).
    assert!(h.state_mut().run("data.fromDexterityOne", json!({})).is_err());
    h.state_mut().run("data.fromDexterityOne", json!({"show": true})).expect("picker");
    h.run_steps(3);
    assert!(h.query_by_label_contains("Dexterity One address").is_some(), "the picker is on screen");

    // The command reads Dexterity One with this person's saved token and writes a locked table.
    let made = h.state_mut().run("data.fromDexterityOne", json!({"address": base, "project": "P12513", "dataset": "lines"})).expect("from");
    let sheet = made["sheet"].as_str().expect("sheet").to_string();
    h.run_steps(3);
    assert_eq!((text_at(&mut h, &sheet, "A3").as_str(), text_at(&mut h, &sheet, "B4").as_str()), ("L-1", "Air"));
    assert!(h.state_mut().run("cell.set", json!({"cell": "A3", "value": "x"})).is_err(), "the table is read-only");
    h.state_mut().run("cell.set", json!({"cell": "C3", "value": "my note"})).expect("a column to the right is open");
    assert!(h.query_by_label_contains("Dexterity One data from").is_some(), "the status bar says where the data is from");

    // Dexterity One adds a line at the top: the person's note stays beside L-1.
    *data.lock().expect("lock") = lines(&[("L-0", "Gas"), ("L-1", "Steam"), ("L-2", "Air")]);
    let out = h.state_mut().run("data.refreshDexterityOne", json!({})).expect("refresh");
    assert_eq!(out["failed"], json!([]), "{out}");
    let row = (3..=6).find(|r| text_at(&mut h, &sheet, &format!("A{r}")) == "L-1").expect("L-1 listed");
    assert_eq!(text_at(&mut h, &sheet, &format!("C{row}")), "my note");

    // Dexterity One stops: the last copy stays, the banner says so, and no dialog is raised.
    stop.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(base.trim_start_matches("http://"));
    std::thread::sleep(std::time::Duration::from_millis(300));
    gridcraft_collab::dexone::clear_cache();
    let out = h.state_mut().run("data.refreshDexterityOne", json!({})).expect("a refresh that cannot reach is reported, not raised");
    assert_eq!(out["failed"][0]["unreachable"], true, "{out}");
    h.run_steps(3);
    assert!(h.query_by_label_contains("Dexterity One not reachable, data from").is_some(), "the banner");
    assert_eq!(text_at(&mut h, &sheet, &format!("A{row}")), "L-1", "the last copy is still there");
    assert!(h.state().message.is_none(), "no error dialog");
    gridcraft_collab::dexone::set_store_dir(None);
}
