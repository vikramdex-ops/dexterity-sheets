//! My trackers (Dexterity Sheets): the per-person start-page summary.
//!
//! - `opens/<person>.json` on the office server: when the person last opened each shared workbook
//!   (ms since 1970). Written when they open one; read here for "N changes since you last opened".
//! - The summary has four cards, each built from data the server already keeps: (a) the person's
//!   open assignments due within a week or overdue (`tasks.rs`), (b) watched items changed by
//!   others since the person last opened the workbook (`watch.rs` keeps no history of its
//!   notices, so this is read from the edit history, `audit.jsonl`), (c) the last Quality Check
//!   result of workbooks the person created (`qc-last.json`), (d) workbooks the person has opened
//!   with the number of edits by others since. Edits by the person and edits a guarded column
//!   refused are never counted: the number equals what Edit History shows for those people.
//! - The server computes it on request and caches it per person for [`CACHE_MS`]; opening a
//!   workbook clears that person's cache. Each card holds at most [`CARD_MAX`] lines and says how
//!   many more there are.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::proto::Change;
use crate::{Result, server};

/// Lines one card shows; the rest are counted ("+N more").
pub const CARD_MAX: usize = 50;
/// How long a person's summary is reused.
pub const CACHE_MS: i64 = 60_000;
/// Days ahead an assignment's due date still counts as due soon.
pub const DUE_DAYS: i64 = 7;

/// When each person last opened each shared workbook.
#[derive(Default)]
pub struct Opens {
    dir: PathBuf,
    by_user: HashMap<String, HashMap<String, i64>>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct OpensFile {
    user: String,
    books: HashMap<String, i64>,
}

impl Opens {
    /// Reads every person's file in `<server dir>/opens` (none when the folder is missing).
    pub fn load(server_dir: &Path) -> Opens {
        let dir = server_dir.join("opens");
        let mut by_user = HashMap::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                if let Some(f) = fs::read(e.path()).ok().and_then(|b| serde_json::from_slice::<OpensFile>(&b).ok()) {
                    by_user.insert(f.user, f.books);
                }
            }
        }
        Opens { dir, by_user }
    }

    /// When `user` last opened `book`; `None` if they never have.
    pub fn last(&self, user: &str, book: &str) -> Option<i64> {
        self.by_user.get(user)?.get(book).copied()
    }

    /// Every workbook `user` has opened, with the time.
    pub fn books_of(&self, user: &str) -> Vec<(String, i64)> {
        let mut v: Vec<(String, i64)> = self.by_user.get(user).map(|m| m.iter().map(|(k, t)| (k.clone(), *t)).collect()).unwrap_or_default();
        v.sort();
        v
    }

    /// Records that `user` opened `book` at `at`.
    pub fn record(&mut self, user: &str, book: &str, at: i64) -> Result<()> {
        let books = self.by_user.entry(user.to_string()).or_default();
        books.insert(book.to_string(), at);
        fs::create_dir_all(&self.dir)?;
        let file = OpensFile { user: user.to_string(), books: books.clone() };
        server::write_atomic(&self.dir.join(format!("{}.json", server::user_file(user))), &serde_json::to_vec_pretty(&file)?)
    }
}

/// The edits in a workbook's history made by someone other than `me` after `since` (ms), oldest
/// first, without the ones a guarded column refused: what Edit History lists for those people.
pub fn changes_by_others(book_dir: &Path, me: &str, since: i64) -> Vec<Change> {
    let Ok(f) = File::open(book_dir.join("audit.jsonl")) else { return Vec::new() };
    BufReader::new(f)
        .lines()
        .map_while(std::result::Result::ok)
        .filter_map(|l| serde_json::from_str::<Change>(&l).ok())
        .filter(|c| c.time > since && c.user != me && c.refused.is_none())
        .collect()
}

/// The last Quality Check of a workbook: `(at, profile, findings)`, as `run_rule` wrote it.
pub fn last_qc(book_dir: &Path) -> Option<(i64, String, u64)> {
    let v: serde_json::Value = serde_json::from_slice(&fs::read(book_dir.join("qc-last.json")).ok()?).ok()?;
    Some((v.get("at")?.as_i64()?, v.get("profile").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(), v.get("findings")?.as_u64()?))
}

/// `YYYY-MM-DD` of the last day that counts as due soon, from today's date.
pub fn due_limit(today: &str) -> String {
    chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.checked_add_signed(chrono::Duration::days(DUE_DAYS)))
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Keeps the first [`CARD_MAX`] lines; returns how many were left out.
pub fn cap<T>(v: &mut Vec<T>) -> u32 {
    let more = v.len().saturating_sub(CARD_MAX) as u32;
    v.truncate(CARD_MAX);
    more
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_soon_is_a_week_ahead_and_a_bad_date_gives_nothing() {
        assert!(due_limit("2026-12-01").as_str() > "2026-12-05" && due_limit("2026-12-01").as_str() < "2026-12-12");
        assert_eq!(due_limit("2026-12-28"), "2027-01-04");
        assert!(due_limit("soon").is_empty());
    }

    #[test]
    fn a_card_is_capped_and_says_how_many_are_left() {
        let mut v: Vec<u32> = (0..CARD_MAX as u32 + 7).collect();
        assert_eq!(cap(&mut v), 7);
        assert_eq!(v.len(), CARD_MAX);
        let mut few = vec![1];
        assert_eq!(cap(&mut few), 0);
    }
}
