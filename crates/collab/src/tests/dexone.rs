//! Live Dexterity One data (I1): the client against a small local HTTP stub that answers like
//! Dexterity One's `/api/sheets/v1/` (never the real one), and the workbook it fills.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value as Json, json};

use crate::dexone::{self, FetchError, Request};
use gridcraft_engine::Session;

const ALICE: &str = "tok-alice-0123456789";
const OTHER_TEAM: &str = "tok-other-team-9876";

/// A stand-in for Dexterity One: GET only, bearer tokens, 401 / 403 / 429 as the real one answers.
struct Stub {
    base: String,
    hits: Arc<Mutex<Vec<String>>>,
    data: Arc<Mutex<HashMap<String, Json>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    rate_limited: Arc<std::sync::atomic::AtomicBool>,
}

impl Stub {
    fn start() -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let hits = Arc::new(Mutex::new(Vec::new()));
        let data: Arc<Mutex<HashMap<String, Json>>> = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let limited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (h, d, s, l) = (hits.clone(), data.clone(), stop.clone(), limited.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                if let Ok(c) = conn {
                    serve(c, &h, &d, &l);
                }
            }
        });
        Stub { base, hits, data, stop, rate_limited: limited }
    }

    fn set(&self, path: &str, reply: Json) {
        self.data.lock().expect("lock").insert(path.to_string(), reply);
    }

    fn hits_on(&self, path: &str) -> usize {
        self.hits.lock().expect("lock").iter().filter(|p| p.as_str() == path).count()
    }

    /// Stops answering: the listener is closed, so the next connection is refused.
    fn down(self) -> String {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        // Wake the accept loop so it exits and drops the listener.
        let _ = TcpStream::connect(self.base.trim_start_matches("http://"));
        std::thread::sleep(std::time::Duration::from_millis(200));
        self.base
    }
}

fn serve(mut c: TcpStream, hits: &Mutex<Vec<String>>, data: &Mutex<HashMap<String, Json>>, limited: &std::sync::atomic::AtomicBool) {
    let mut r = BufReader::new(c.try_clone().expect("clone"));
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("").trim_start_matches("/api/sheets/v1/").to_string();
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
    let token = auth.trim_start_matches("bearer ").to_string();
    hits.lock().expect("lock").push(path.clone());
    let (code, body) = if limited.load(std::sync::atomic::Ordering::SeqCst) {
        (429, json!({"error": "too many requests: wait a minute"}))
    } else if token != ALICE && token != OTHER_TEAM {
        (401, json!({"error": "invalid or revoked Dexterity Sheets token"}))
    } else if token == OTHER_TEAM && path.ends_with("/lines") {
        (403, json!({"error": "you can only see your own team"}))
    } else if path == "redirect" {
        (302, json!({}))
    } else {
        match data.lock().expect("lock").get(&path) {
            Some(j) => (200, j.clone()),
            None => (404, json!({"error": "not found"})),
        }
    };
    let text = body.to_string();
    let _ = write!(c, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    let _ = c.flush();
    let mut sink = Vec::new();
    let _ = r.read_to_end(&mut sink);
}

fn projects() -> Json {
    json!({"dataset": "projects", "project": null, "columns": ["id", "job_no", "name"], "key": "job_no",
           "rows": [[1, "P12513", "Isometrics"], [2, "P20001", "Piping"]], "at": 1_796_380_000_000_i64})
}

fn lines(rows: &[(&str, &str)]) -> Json {
    json!({"dataset": "lines", "project": "P12513", "columns": ["Line No", "Service"], "key": "Line No",
           "rows": rows.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(), "at": 1_796_380_100_000_i64})
}

fn req(base: &str) -> Request {
    Request { address: base.into(), project: "P12513".into(), dataset: "lines".into(), ..Request::default() }
}

fn stub_with_lines(rows: &[(&str, &str)]) -> Stub {
    let s = Stub::start();
    s.set("projects", projects());
    s.set("projects/1/lines", lines(rows));
    dexone::clear_cache();
    s
}

fn put_in_workbook(s: &mut Session, base: &str, reply: Json) -> Json {
    s.execute("data.fromDexterityOne", json!({"reply": reply, "address": base, "project": "P12513", "dataset": "lines"})).expect("from")
}

fn cell(s: &Session, sheet: &str, a1: &str) -> String {
    let d = s.doc().expect("doc");
    d.wb.sheet(d.wb.sheet_index(sheet).expect("sheet")).expect("sheet").value(gridcraft_engine::core::CellRef::parse(a1).expect("a1")).display()
}

#[test]
fn the_line_list_in_sheets_equals_what_dexterity_one_sent_row_for_row() {
    let rows = [("00123", "Steam"), ("L-2", "Air"), ("L-3", "")];
    let stub = stub_with_lines(&rows);
    let got = dexone::fetch(&req(&stub.base), ALICE, false).expect("fetch");
    assert!(!got.cached);
    let mut s = Session::new();
    s.new_workbook();
    let made = put_in_workbook(&mut s, &stub.base, got.reply.clone());
    let sheet = made["sheet"].as_str().expect("sheet").to_string();
    for (i, (a, b)) in rows.iter().enumerate() {
        assert_eq!((cell(&s, &sheet, &format!("A{}", i + 3)).as_str(), cell(&s, &sheet, &format!("B{}", i + 3)).as_str()), (*a, *b), "row {i}");
    }
    assert_eq!(made["rows"], 3);
}

#[test]
fn a_dexterity_one_that_changed_keeps_the_local_column_on_the_right_row() {
    let stub = stub_with_lines(&[("L-1", "a"), ("L-2", "b"), ("L-3", "c")]);
    let mut s = Session::new();
    s.new_workbook();
    let made = put_in_workbook(&mut s, &stub.base, dexone::fetch(&req(&stub.base), ALICE, false).expect("fetch").reply);
    let sheet = made["sheet"].as_str().expect("sheet").to_string();
    s.execute("cell.set", json!({"cell": "C5", "value": "check with client"})).expect("note");
    // Dexterity One adds a line at the top and removes L-2.
    stub.set("projects/1/lines", lines(&[("L-0", "z"), ("L-1", "a"), ("L-3", "c")]));
    let fresh = dexone::fetch(&req(&stub.base), ALICE, true).expect("fetch again");
    let out = s.execute("data.refreshDexterityOne", json!({"reply": fresh.reply})).expect("refresh");
    assert_eq!(out["droppedLocalRows"], 0, "{out}");
    let row = (3..=6).find(|r| cell(&s, &sheet, &format!("A{r}")) == "L-3").expect("L-3 is still listed");
    assert_eq!(cell(&s, &sheet, &format!("C{row}")), "check with client", "the note followed L-3");
}

#[test]
fn a_stopped_dexterity_one_is_reported_as_unreachable_and_the_last_copy_stays() {
    let stub = stub_with_lines(&[("L-1", "a")]);
    let mut s = Session::new();
    s.new_workbook();
    let made = put_in_workbook(&mut s, &stub.base, dexone::fetch(&req(&stub.base), ALICE, false).expect("fetch").reply);
    let sheet = made["sheet"].as_str().expect("sheet").to_string();
    let base = stub.down();
    dexone::clear_cache();
    let err = dexone::fetch(&req(&base), ALICE, true).expect_err("down");
    assert!(err.is_unreachable(), "{err}");
    // Nothing was handed to the workbook, so the last copy is what it was.
    assert_eq!(cell(&s, &sheet, "A3"), "L-1");
}

#[test]
fn a_person_without_rights_gets_dexterity_ones_own_words_and_no_data() {
    let stub = stub_with_lines(&[("L-1", "a")]);
    let err = dexone::fetch(&req(&stub.base), OTHER_TEAM, false).expect_err("refused");
    assert_eq!(err, FetchError::Refused("you can only see your own team".into()));
    assert_eq!(err.to_string(), "you can only see your own team");
    assert_eq!(dexone::fetch(&req(&stub.base), "tok-revoked-000000", false).expect_err("401"), FetchError::BadToken);
    stub.rate_limited.store(true, std::sync::atomic::Ordering::SeqCst);
    dexone::clear_cache();
    assert_eq!(dexone::fetch(&req(&stub.base), ALICE, true).expect_err("429"), FetchError::RateLimited);
}

#[test]
fn the_token_is_never_in_the_saved_workbook() {
    let stub = stub_with_lines(&[("L-1", "a")]);
    let mut s = Session::new();
    s.new_workbook();
    put_in_workbook(&mut s, &stub.base, dexone::fetch(&req(&stub.base), ALICE, false).expect("fetch").reply);
    s.execute("workbook.setProject", json!({"job": "P12513"})).expect("tag");
    let wb = s.doc().expect("doc").wb.clone();
    let bytes = gridcraft_engine::io::save_bytes(&wb, "t.xlsx").expect("save");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut parts = 0;
    let mut saw_connection = false;
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).expect("part");
        let mut data = Vec::new();
        part.read_to_end(&mut data).expect("read");
        let text = String::from_utf8_lossy(&data);
        assert!(!text.contains(ALICE) && !text.to_ascii_lowercase().contains("bearer"), "the token is in {:?}", part.name());
        saw_connection |= text.contains("DexterityOne.");
        parts += 1;
    }
    assert!(parts > 3 && saw_connection, "the package was read, and it carries the connection (address, project, dataset)");
}

#[test]
fn answers_are_reused_for_a_minute_per_person_and_a_manual_refresh_asks_again() {
    let stub = stub_with_lines(&[("L-1", "a")]);
    let ask = |token: &str, force: bool| dexone::fetch(&req(&stub.base), token, force).expect("fetch");
    assert!(!ask(ALICE, false).cached);
    assert!(ask(ALICE, false).cached, "the second open does not ask Dexterity One again");
    assert_eq!(stub.hits_on("projects/1/lines"), 1);
    assert!(!ask(ALICE, true).cached, "Refresh on demand asks again");
    assert_eq!(stub.hits_on("projects/1/lines"), 2);
    // Alice's cached answer is not given to another person: theirs is asked for, and refused.
    assert!(matches!(dexone::fetch(&req(&stub.base), OTHER_TEAM, false), Err(FetchError::Refused(_))));
}

#[test]
fn http_is_refused_except_on_this_pc() {
    assert!(matches!(dexone::normalize_address("http://192.168.0.12:8000"), Err(FetchError::BadAddress(_))));
    let stub = stub_with_lines(&[]);
    let r = Request { address: stub.base.clone(), dataset: "projects".into(), ..Request::default() };
    assert!(dexone::fetch(&r, ALICE, true).is_ok(), "this PC may be reached over http (the stub)");
}

#[test]
fn the_token_is_kept_sealed_per_address_and_forgotten_on_request() {
    let dir = std::env::temp_dir().join(format!("dexsheets-dexone-{}", std::process::id()));
    dexone::set_store_dir(Some(dir.clone()));
    let address = "https://dexone.example:8443";
    assert_eq!(dexone::load_token(address), None);
    let how = dexone::save_token(address, ALICE).expect("save");
    assert_eq!(dexone::load_token(address).as_deref(), Some(ALICE));
    assert_eq!(dexone::load_token("https://other.example"), None, "a token belongs to one address");
    let on_disk: String =
        std::fs::read_dir(&dir).expect("dir").filter_map(Result::ok).filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
    if how == crate::identity::Protection::Dpapi {
        assert!(!on_disk.contains(ALICE), "sealed with Windows data protection, not readable as text");
    }
    assert!(dexone::save_token(address, "short").is_err());
    dexone::forget_token(address);
    assert_eq!(dexone::load_token(address), None);
    let s = dexone::Settings { address: address.into(), refresh_on_open: false };
    dexone::save_settings(&s).expect("settings");
    assert_eq!(dexone::load_settings(), s);
    assert!(!std::fs::read_to_string(dir.join("dexone.json")).expect("file").contains(ALICE));
    dexone::set_store_dir(None);
}
