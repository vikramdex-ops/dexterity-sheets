//! Reading Dexterity One's data for Sheets (I1): the HTTPS client, the person's token and the
//! 60-second cache. The workbook side is `gridcraft_engine::cmd::dex::dexone`; this module only
//! fetches, and never writes anything into a workbook.
//!
//! - **Requests** are GETs with `Authorization: Bearer <personal token>` against
//!   `<address>/api/sheets/v1/...`. Each person makes their own token in Dexterity One (Account);
//!   it acts with exactly that person's rights, so Dexterity One's refusals (401, 403 with its own
//!   text, 429) are reported as they come.
//! - **Trust.** Dexterity One serves HTTPS on the office LAN with the office's own certificate
//!   authority. The client verifies with the *Windows certificate store* (the same way the updater
//!   does), where the office CA is installed once per PC (`http://<server>:8000/trust`). It does not
//!   skip verification and does not follow redirects, so the token only goes where the person
//!   pointed it. Plain `http://` is accepted for this PC only (loopback, for tests).
//! - **Token store.** The token is kept per Dexterity One address in the person's own folder,
//!   sealed with Windows DPAPI for the signed-in user (the same store this app keeps its device
//!   key in: this code uses no `unsafe`, so it cannot call Credential Manager directly). It is
//!   never put in a workbook, a log or an error message.
//! - **Cache** per (person, address, dataset) for 60 seconds, so 40 people opening workbooks at
//!   09:00 do not each ask Dexterity One again for what it just said.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value as Json;
use sha2::{Digest, Sha256};

use crate::identity::Protection;

/// How long an answer is reused.
pub const CACHE_SECS: u64 = 60;
/// Biggest answer read, in bytes.
const MAX_BODY: u64 = 64 * 1024 * 1024;
/// Entries kept in the cache.
const CACHE_ENTRIES: usize = 64;

/// The datasets a person can pick, as `(id, name, needs a project)`.
pub const DATASETS: &[(&str, &str, bool)] = &[
    ("lines", "Line list", true),
    ("mdr", "MDR (master document register)", true),
    ("client_list", "Client document register", true),
    ("hold", "Hold register", true),
    ("rdb", "RDB register", true),
    ("tq", "TQ register", true),
    ("tracksheet", "Tracksheet", false),
    ("hours", "Hours", false),
];

/// What to ask Dexterity One for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Request {
    pub address: String,
    /// The job number (`P12513`); empty for datasets that are not about one project.
    pub project: String,
    pub dataset: String,
    /// For `hours`: `YYYY-MM-DD` or empty.
    pub from: String,
    pub to: String,
}

/// Why Dexterity One's data could not be read. `Display` is the text for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The address is not one that may receive a token.
    BadAddress(String),
    /// Nothing answered (down, off the network, timed out).
    Unreachable(String),
    /// Something answered, but its certificate is not one this PC trusts.
    Untrusted(String),
    /// No token is saved for this address.
    NoToken,
    /// 401: the token is wrong or was revoked.
    BadToken,
    /// 403: Dexterity One's own refusal text, as it came.
    Refused(String),
    /// 429: more than 120 requests a minute.
    RateLimited,
    /// Any other status.
    Server(u16, String),
    /// An answer that is not Dexterity One's dataset shape.
    Malformed(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::BadAddress(m) | FetchError::Malformed(m) => write!(f, "{m}"),
            FetchError::Unreachable(m) => write!(f, "Dexterity One did not answer ({m})."),
            FetchError::Untrusted(m) => write!(
                f,
                "This PC does not trust Dexterity One's certificate ({m}). Install the office certificate once: open http://<the server's address>:8000/trust in a browser and follow the steps."
            ),
            FetchError::NoToken => {
                write!(f, "No token is saved for this Dexterity One address. Make one in Dexterity One (Account) and paste it here.")
            }
            FetchError::BadToken => {
                write!(f, "Dexterity One does not accept this token: it is wrong or was revoked. Make a new one in Dexterity One (Account).")
            }
            FetchError::Refused(m) => write!(f, "{m}"),
            FetchError::RateLimited => write!(f, "Dexterity One asked to wait: too many requests this minute. Try again in a minute."),
            FetchError::Server(code, m) => write!(f, "Dexterity One answered with an error ({code}): {m}"),
        }
    }
}

impl std::error::Error for FetchError {}

impl FetchError {
    /// Whether the data could not be reached at all (as opposed to being refused): the case for
    /// "Dexterity One not reachable, data from ...".
    pub fn is_unreachable(&self) -> bool {
        matches!(self, FetchError::Unreachable(_) | FetchError::Untrusted(_))
    }
}

/// One answer, and when it was read.
#[derive(Clone, Debug)]
pub struct Fetched {
    /// Dexterity One's JSON: `{dataset, project, columns, key, rows, at}`.
    pub reply: Json,
    /// Read from this PC's cache, not from Dexterity One.
    pub cached: bool,
}

/// A project of Dexterity One's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub id: String,
    pub job_no: String,
    pub name: String,
}

// ---------------------------------------------------------------- address

fn loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// The address as `https://host[:port]` (or `http://` for this PC), or why it cannot take a token.
/// A bare `host:8443` becomes `https://host:8443`.
pub fn normalize_address(raw: &str) -> Result<String, FetchError> {
    let bad = |m: &str| FetchError::BadAddress(m.to_string());
    let t = raw.trim().trim_end_matches('/');
    if t.is_empty() {
        return Err(bad("Type the Dexterity One address, for example https://192.168.0.12:8443"));
    }
    let full = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let (scheme, rest) = full.split_once("://").unwrap_or(("", ""));
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ', '|']) || full.chars().any(char::is_control) || full.chars().count() > 100 {
        return Err(bad("The Dexterity One address is only the server, like https://192.168.0.12:8443 (no path, no spaces)."));
    }
    let host = rest.rsplit_once(':').map_or(rest, |(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { rest });
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(format!("https://{rest}")),
        "http" if loopback(host) => Ok(format!("http://{rest}")),
        "http" => Err(bad("Dexterity One must be reached over https:// so that your token is not sent in the open.")),
        _ => Err(bad("The Dexterity One address starts with https://")),
    }
}

// ---------------------------------------------------------------- where things are kept

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Keeps the token and settings in `dir` instead of `%LOCALAPPDATA%\Dexterity Sheets` (tests, and
/// hosts that run for no particular person).
pub fn set_store_dir(dir: Option<PathBuf>) {
    if let Ok(mut d) = DIR.lock() {
        *d = dir;
    }
}

fn store_dir() -> Option<PathBuf> {
    if let Ok(d) = DIR.lock()
        && let Some(p) = d.clone()
    {
        return Some(p);
    }
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(base).join("Dexterity Sheets"))
}

fn short_hash(text: &str) -> String {
    crate::auth::hex(&Sha256::digest(text.as_bytes())).chars().take(16).collect()
}

fn token_path(address: &str) -> Option<PathBuf> {
    // The address as it is normalized, so "192.168.0.12:8443" and "https://192.168.0.12:8443/" share a token.
    let canon = normalize_address(address).unwrap_or_else(|_| address.trim().to_string());
    Some(store_dir()?.join(format!("dexone-{}.token", short_hash(&canon.to_ascii_lowercase()))))
}

/// A token Dexterity One could have made: 8 to 200 characters, no spaces.
pub fn valid_token(t: &str) -> bool {
    (8..=200).contains(&t.chars().count()) && t.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// Saves the token for `address` for this Windows user. Blocking (it may start PowerShell).
pub fn save_token(address: &str, token: &str) -> crate::Result<Protection> {
    let token = token.trim();
    if !valid_token(token) {
        return Err(crate::Error::Protocol("That does not look like a Dexterity One token (8 to 200 characters, no spaces).".into()));
    }
    let path = token_path(address).ok_or_else(|| crate::Error::Protocol("There is no folder to keep the token in.".into()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (text, how) = match crate::identity::dpapi(token.as_bytes(), true) {
        Ok(sealed) => (format!("dpapi:{}", crate::proto::b64(&sealed)), Protection::Dpapi),
        Err(e) => {
            log::warn!("Windows data protection is not available ({e}); the Dexterity One token is kept as a plain file in the user's own folder");
            (format!("plain:{}", crate::proto::b64(token.as_bytes())), Protection::Plain)
        }
    };
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(how)
}

/// The token saved for `address`, if any.
pub fn load_token(address: &str) -> Option<String> {
    let text = std::fs::read_to_string(token_path(address)?).ok()?;
    let text = text.trim();
    let bytes = if let Some(b) = text.strip_prefix("dpapi:") {
        crate::identity::dpapi(&crate::proto::unb64(b).ok()?, false).ok()?
    } else {
        crate::proto::unb64(text.strip_prefix("plain:")?).ok()?
    };
    String::from_utf8(bytes).ok().filter(|t| valid_token(t))
}

/// Whether a token is saved for `address` (looks for the file; nothing is unsealed, so it is quick).
pub fn has_token(address: &str) -> bool {
    token_path(address).is_some_and(|p| p.exists())
}

/// Forgets the token saved for `address`.
pub fn forget_token(address: &str) {
    if let Some(p) = token_path(address) {
        let _ = std::fs::remove_file(p);
    }
}

/// What this person set for Dexterity One: the address (remembered per user) and whether workbooks
/// refresh their Dexterity One tables when they open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub address: String,
    pub refresh_on_open: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { address: String::new(), refresh_on_open: true }
    }
}

fn settings_path() -> Option<PathBuf> {
    Some(store_dir()?.join("dexone.json"))
}

pub fn load_settings() -> Settings {
    let read = || -> Option<Settings> {
        let j: Json = serde_json::from_str(&std::fs::read_to_string(settings_path()?).ok()?).ok()?;
        Some(Settings {
            address: j.get("address").and_then(Json::as_str).unwrap_or("").to_string(),
            refresh_on_open: j.get("refreshOnOpen").and_then(Json::as_bool).unwrap_or(true),
        })
    };
    read().unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> crate::Result<()> {
    let path = settings_path().ok_or_else(|| crate::Error::Protocol("There is no folder to keep the settings in.".into()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::json!({"address": s.address, "refreshOnOpen": s.refresh_on_open}).to_string())?;
    Ok(())
}

// ---------------------------------------------------------------- the cache

type CacheKey = (String, String, String);

struct Entry {
    at: Instant,
    reply: Json,
}

fn cache() -> &'static Mutex<HashMap<CacheKey, Entry>> {
    static C: OnceLock<Mutex<HashMap<CacheKey, Entry>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Empties the cache (tests; and when the person changes token or address).
pub fn clear_cache() {
    if let Ok(mut c) = cache().lock() {
        c.clear();
    }
}

fn cache_key(address: &str, path: &str, token: &str) -> CacheKey {
    // The person, not the token itself: a different person's rights give a different answer.
    (short_hash(token), address.to_ascii_lowercase(), path.to_string())
}

fn cached(key: &CacheKey) -> Option<Json> {
    let c = cache().lock().ok()?;
    c.get(key).filter(|e| e.at.elapsed() < Duration::from_secs(CACHE_SECS)).map(|e| e.reply.clone())
}

fn remember(key: CacheKey, reply: &Json) {
    if let Ok(mut c) = cache().lock() {
        c.retain(|_, e| e.at.elapsed() < Duration::from_secs(CACHE_SECS));
        if c.len() >= CACHE_ENTRIES
            && let Some(oldest) = c.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone())
        {
            c.remove(&oldest);
        }
        // No clock on wasm (clippy.toml): the web build simply keeps no cache.
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::disallowed_methods)]
        c.insert(key, Entry { at: Instant::now(), reply: reply.clone() });
    }
}

// ---------------------------------------------------------------- the client

#[cfg(not(target_arch = "wasm32"))]
fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .user_agent(concat!("DexteritySheets/", env!("CARGO_PKG_VERSION")))
            // The Windows certificate store, where the office CA is installed.
            .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
            // The token goes only where the person pointed it.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into()
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn transport_error(e: &ureq::Error) -> FetchError {
    let text = e.to_string();
    let low = text.to_lowercase();
    if low.contains("certificate") || low.contains("unknownissuer") || low.contains("invalid peer") || low.contains("notvalidforname") {
        FetchError::Untrusted(text)
    } else {
        FetchError::Unreachable(text)
    }
}

/// Dexterity One's own text of a refusal: `{"error": "..."}`, else the body.
fn refusal_text(body: &str, fallback: &str) -> String {
    serde_json::from_str::<Json>(body)
        .ok()
        .and_then(|j| j.get("error").and_then(Json::as_str).map(str::to_string))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn classify(status: u16, body: &str) -> Result<Json, FetchError> {
    match status {
        200 => {
            let j: Json =
                serde_json::from_str(body).map_err(|_| FetchError::Malformed("Dexterity One answered with something that is not data.".into()))?;
            if j.get("columns").and_then(Json::as_array).is_none() || j.get("rows").and_then(Json::as_array).is_none() {
                return Err(FetchError::Malformed("That address answered, but not like Dexterity One's data service. Check the address.".into()));
            }
            Ok(j)
        }
        401 => Err(FetchError::BadToken),
        403 => Err(FetchError::Refused(refusal_text(body, "Dexterity One refused: you may not see this."))),
        429 => Err(FetchError::RateLimited),
        code => Err(FetchError::Server(code, refusal_text(body, "no details").chars().take(200).collect())),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn get_json(address: &str, path: &str, token: &str) -> Result<Json, FetchError> {
    let url = format!("{address}/api/sheets/v1/{path}");
    let mut resp = agent()
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/json")
        .call()
        .map_err(|e| transport_error(&e))?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(MAX_BODY).read_to_string().map_err(|e| FetchError::Unreachable(e.to_string()))?;
    classify(status, &body)
}

#[cfg(target_arch = "wasm32")]
fn get_json(_: &str, _: &str, _: &str) -> Result<Json, FetchError> {
    Err(FetchError::Unreachable("the web version cannot reach Dexterity One on the office network".into()))
}

fn get_cached(address: &str, path: &str, token: &str, force: bool) -> Result<Fetched, FetchError> {
    let key = cache_key(address, path, token);
    if !force && let Some(reply) = cached(&key) {
        return Ok(Fetched { reply, cached: true });
    }
    let reply = get_json(address, path, token)?;
    remember(key, &reply);
    Ok(Fetched { reply, cached: false })
}

fn iso_date(d: &str) -> Result<(), FetchError> {
    let ok = d.is_empty() || (d.len() == 10 && d.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() }));
    if ok { Ok(()) } else { Err(FetchError::BadAddress(format!("`{d}` is not a date (YYYY-MM-DD)."))) }
}

/// Dexterity One's projects, as it lists them for this person.
pub fn list_projects(address: &str, token: &str, force: bool) -> Result<Vec<ProjectInfo>, FetchError> {
    let address = normalize_address(address)?;
    let reply = get_cached(&address, "projects", token, force)?.reply;
    let cols: Vec<&str> = reply.get("columns").and_then(Json::as_array).map(|c| c.iter().filter_map(Json::as_str).collect()).unwrap_or_default();
    let at = |name: &str| cols.iter().position(|c| *c == name);
    let (Some(i), Some(j), Some(n)) = (at("id"), at("job_no"), at("name")) else {
        return Err(FetchError::Malformed("Dexterity One's project list has no id, job_no and name columns.".into()));
    };
    let text = |r: &Json, k: usize| match r.get(k) {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Number(x)) => x.to_string(),
        _ => String::new(),
    };
    let rows = reply.get("rows").and_then(Json::as_array).cloned().unwrap_or_default();
    Ok(rows.iter().map(|r| ProjectInfo { id: text(r, i), job_no: text(r, j), name: text(r, n) }).filter(|p| !p.id.is_empty()).collect())
}

/// The path (after `/api/sheets/v1/`) of a request, given Dexterity One's id of its project.
fn path_for(req: &Request, project_id: Option<&str>) -> Result<String, FetchError> {
    let need = |id: Option<&str>| id.map(str::to_string).ok_or_else(|| FetchError::BadAddress("Pick a project for this dataset.".into()));
    Ok(match req.dataset.as_str() {
        "projects" => "projects".into(),
        "tracksheet" if project_id.is_none() => "tracksheet".into(),
        "tracksheet" => format!("projects/{}/tracksheet", need(project_id)?),
        "hours" => {
            iso_date(&req.from)?;
            iso_date(&req.to)?;
            let mut q = Vec::new();
            if !req.from.is_empty() {
                q.push(format!("from={}", req.from));
            }
            if !req.to.is_empty() {
                q.push(format!("to={}", req.to));
            }
            if q.is_empty() { "hours".into() } else { format!("hours?{}", q.join("&")) }
        }
        "lines" | "mdr" | "client_list" => format!("projects/{}/{}", need(project_id)?, req.dataset),
        "hold" | "rdb" | "tq" => format!("projects/{}/register?kind={}", need(project_id)?, req.dataset),
        other => return Err(FetchError::BadAddress(format!("`{other}` is not a Dexterity One dataset Sheets can read."))),
    })
}

/// Reads one dataset with `token`. A project is given by its job number (`P12513`) or Dexterity
/// One's own id; the job number is looked up in the project list (itself cached).
pub fn fetch(req: &Request, token: &str, force: bool) -> Result<Fetched, FetchError> {
    let address = normalize_address(&req.address)?;
    let wants_project = !req.project.trim().is_empty() && !matches!(req.dataset.as_str(), "projects" | "hours");
    let id = if wants_project {
        let p = req.project.trim();
        let found = list_projects(&address, token, force)?.into_iter().find(|x| x.job_no.eq_ignore_ascii_case(p) || x.id == p);
        Some(found.ok_or_else(|| FetchError::Refused(format!("Dexterity One has no project {p} for you.")))?.id)
    } else {
        None
    };
    get_cached(&address, &path_for(req, id.as_deref())?, token, force)
}

// ---------------------------------------------------------------- times for people

/// "4 Dec 2026 10:42" in this PC's time zone.
pub fn local_time_text(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(String::new, |t| t.format("%-d %b %Y %H:%M").to_string())
}

/// "3 Dec 17:10" (the year only when it is not this one).
pub fn short_time_text(ms: i64) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(t) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    if t.year() == chrono::Local::now().year() { t.format("%-d %b %H:%M").to_string() } else { t.format("%-d %b %Y %H:%M").to_string() }
}

#[cfg(test)]
mod unit {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn only_https_or_this_pc_may_receive_a_token() {
        assert_eq!(normalize_address(" 192.168.0.12:8443/ ").unwrap(), "https://192.168.0.12:8443");
        assert_eq!(normalize_address("https://dexone.local").unwrap(), "https://dexone.local");
        assert_eq!(normalize_address("http://127.0.0.1:8123").unwrap(), "http://127.0.0.1:8123");
        for bad in ["http://192.168.0.12:8000", "ftp://x", "https://x/api", "https://u@x", "", "https://x y"] {
            assert!(normalize_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn dataset_paths_follow_dexterity_ones_service() {
        let r = |d: &str| Request { dataset: d.into(), from: "2026-12-01".into(), to: "2026-12-04".into(), ..Request::default() };
        assert_eq!(path_for(&r("lines"), Some("7")).unwrap(), "projects/7/lines");
        assert_eq!(path_for(&r("hold"), Some("7")).unwrap(), "projects/7/register?kind=hold");
        assert_eq!(path_for(&r("tracksheet"), None).unwrap(), "tracksheet");
        assert_eq!(path_for(&r("tracksheet"), Some("7")).unwrap(), "projects/7/tracksheet");
        assert_eq!(path_for(&r("hours"), None).unwrap(), "hours?from=2026-12-01&to=2026-12-04");
        assert!(path_for(&r("lines"), None).is_err(), "a project is needed");
        assert!(path_for(&Request { dataset: "hours".into(), from: "1 Dec".into(), ..Request::default() }, None).is_err());
        assert!(path_for(&r("secrets"), Some("7")).is_err());
    }

    #[test]
    fn refusals_keep_dexterity_ones_own_words() {
        assert_eq!(
            classify(403, r#"{"error": "you can only see your own team"}"#).unwrap_err(),
            FetchError::Refused("you can only see your own team".into())
        );
        assert_eq!(classify(401, "").unwrap_err(), FetchError::BadToken);
        assert_eq!(classify(429, "").unwrap_err(), FetchError::RateLimited);
        assert!(matches!(classify(200, "<html>").unwrap_err(), FetchError::Malformed(_)));
        assert!(classify(200, r#"{"columns": [], "rows": []}"#).is_ok());
    }
}
