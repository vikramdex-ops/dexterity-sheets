//! The morning overdue digest (Dexterity Sheets).
//!
//! A person who turns it on in the notification settings gets one notice a day, at the time they
//! chose (the server's clock), listing what is overdue in the workbooks they created or assigned
//! from, grouped by assignee. Their choice and the date of the last digest are kept in
//! `digest.json` in the data folder, so a restart never sends a second one for the same day.
//! Nothing is ever sent to anyone else: the notice is theirs, and any message to an assignee is
//! written and sent by the person in Dexterity Connect.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::proto::{DIGEST_ITEMS, DIGEST_TIME, DigestGroup, DigestItem};

/// One person's setting and the day of their last digest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pref {
    pub enabled: bool,
    /// `HH:MM` (empty: [`DIGEST_TIME`]).
    pub time: String,
    /// `YYYY-MM-DD` of the last digest pass for this person (sent or nothing to send).
    pub last: String,
}

/// By account in lower case.
pub type Prefs = BTreeMap<String, Pref>;

pub fn path(dir: &Path) -> PathBuf {
    dir.join("digest.json")
}

pub fn load(dir: &Path) -> Prefs {
    std::fs::read(path(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(dir: &Path, prefs: &Prefs) -> Result<()> {
    crate::server::write_atomic(&path(dir), &serde_json::to_vec_pretty(prefs)?)
}

/// `HH:MM` (24 hours) as a time of day.
pub fn parse_time(s: &str) -> Option<NaiveTime> {
    let (h, m) = s.trim().split_once(':')?;
    if h.len() > 2 || m.len() != 2 {
        return None;
    }
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

/// The time as `HH:MM`, or `None` when it is not a time of day.
pub fn clean_time(s: &str) -> Option<String> {
    parse_time(s).map(|t| format!("{:02}:{:02}", t.hour(), t.minute()))
}

/// The person's digest time of day (their own, else the default).
pub fn time_of(p: &Pref) -> NaiveTime {
    parse_time(&p.time).or_else(|| parse_time(DIGEST_TIME)).unwrap_or_default()
}

/// Whether `now` is past the person's time and today's digest has not been done.
pub fn is_due(p: &Pref, now: NaiveDateTime) -> bool {
    p.enabled && now.time() >= time_of(p) && p.last != now.format("%Y-%m-%d").to_string()
}

/// Applies the person's choice. Turning it on (or moving the time) after today's time has gone
/// by starts tomorrow, so saving the setting never sends a digest on the spot.
pub fn set(prefs: &mut Prefs, user: &str, enabled: bool, time: &str, now: NaiveDateTime) {
    let p = prefs.entry(user.to_string()).or_default();
    p.enabled = enabled;
    p.time = time.to_string();
    if enabled && now.time() >= time_of(p) {
        p.last = now.format("%Y-%m-%d").to_string();
    }
}

/// Groups items by assignee (`user` empty = not assigned to anyone, listed last), each group
/// holding at most [`DIGEST_ITEMS`] items, oldest due date first. `who` gives a person's name.
pub fn group(items: Vec<(String, DigestItem)>, who: impl Fn(&str) -> String) -> Vec<DigestGroup> {
    let mut by: BTreeMap<String, Vec<DigestItem>> = BTreeMap::new();
    for (user, item) in items {
        by.entry(user).or_default().push(item);
    }
    let mut out: Vec<DigestGroup> = by
        .into_iter()
        .map(|(user, mut items)| {
            items.sort_by(|a, b| (&a.due, &a.book_name, &a.sheet, &a.cell).cmp(&(&b.due, &b.book_name, &b.sheet, &b.cell)));
            let total = items.len();
            items.truncate(DIGEST_ITEMS);
            let display = if user.is_empty() { "Not assigned to anyone (automation)".to_string() } else { who(&user) };
            DigestGroup { user, display, total, items }
        })
        .collect();
    out.sort_by(|a, b| a.user.is_empty().cmp(&b.user.is_empty()).then_with(|| a.display.to_lowercase().cmp(&b.display.to_lowercase())));
    out
}

/// The notice's one line: how many items, for how many people.
pub fn summary(groups: &[DigestGroup]) -> String {
    let total: usize = groups.iter().map(|g| g.total).sum();
    let people = groups.iter().filter(|g| !g.user.is_empty()).count();
    let mut s = format!("{total} overdue item(s)");
    if people > 0 {
        s.push_str(&format!(" for {people} {}", if people == 1 { "person" } else { "people" }));
    }
    if groups.iter().any(|g| g.user.is_empty()) {
        s.push_str(", some found by automation");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 4).and_then(|d| d.and_hms_opt(h, m, 0)).unwrap_or_default()
    }

    #[test]
    fn times_are_checked() {
        assert_eq!(clean_time(" 9:30 ").as_deref(), Some("09:30"));
        assert_eq!(clean_time("24:00"), None);
        assert_eq!(clean_time("09:5"), None);
        assert_eq!(clean_time("nine"), None);
    }

    #[test]
    fn it_is_due_once_a_day_after_its_time() {
        let mut prefs = Prefs::new();
        set(&mut prefs, "a", true, "09:30", at(8, 0));
        let p = &prefs["a"];
        assert!(!is_due(p, at(9, 29)));
        assert!(is_due(p, at(9, 30)));
        let done = Pref { last: "2026-12-04".into(), ..p.clone() };
        assert!(!is_due(&done, at(23, 0)), "not again the same day");
        assert!(!is_due(&Pref { enabled: false, ..p.clone() }, at(10, 0)), "opted out");
    }

    #[test]
    fn saving_after_the_time_has_passed_waits_for_tomorrow() {
        let mut prefs = Prefs::new();
        set(&mut prefs, "a", true, "09:30", at(11, 0));
        assert!(!is_due(&prefs["a"], at(11, 1)));
        let tomorrow = at(9, 30) + chrono::Days::new(1);
        assert!(is_due(&prefs["a"], tomorrow));
    }
}
