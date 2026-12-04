//! Running a Quality Check profile: the profile's rules are the ordinary `rules` of
//! `data.qualityCheck`, stored as given. What a profile adds is tolerance: a rule that names a
//! column the checked range does not have is reported as *not run* and the other rules still run
//! (an explicit `rules` list with a missing column stays an error, as before).
//!
//! The desktop app and the office server both run profiles through [`run_rules`]; where the
//! profile comes from (a personal file, the office library) is theirs.

use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, always, bad, cmd};

const ID: &str = "data.qualityCheck";

/// The profile commands are the desktop app's (personal files, the office server); these entries
/// put them in the command list, and in the app they are answered by `dex_ui/qc.rs`.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "qc.profiles",
            "Quality Check Profiles",
            ["Data", "Data Tools"],
            None,
            "{show?: bool} → {personal: [{name, description, rules}], office: [{id, name, description, version, rules}], default, signedIn}: the Quality Check profiles (personal ones and the office's); data.qualityCheck {profile: name} runs one, and with no profile and no rules a workbook made from a template that names a default profile runs that (the desktop app)",
            always,
            |_, _| Err(bad("qc.profiles", "Quality Check profiles are kept by the desktop app and the office server"))
        ),
        cmd!(
            query "qc.saveProfile",
            "Save Quality Check Profile",
            ["Data", "Data Tools"],
            None,
            "{name, rules: [the rules data.qualityCheck takes, stored as given], description?, office?: bool (administrators: the office library), overwrite?: bool} — saves a Quality Check profile (the desktop app)",
            always,
            |_, _| Err(bad("qc.saveProfile", "Quality Check profiles are kept by the desktop app and the office server"))
        ),
        cmd!(
            query "qc.deleteProfile",
            "Delete Quality Check Profile",
            ["Data", "Data Tools"],
            None,
            "{name, office?: bool (administrators: the office library; the server keeps it in its trash)} — removes a Quality Check profile (the desktop app)",
            always,
            |_, _| Err(bad("qc.deleteProfile", "Quality Check profiles are kept by the desktop app and the office server"))
        ),
    ]
}
/// Most rules in a profile.
pub const MAX_RULES: usize = 1_000;

/// Checks that `rules` is a list of rule objects, each with a `check` (what each check means is
/// `data.qualityCheck`'s to say, when it runs).
pub fn validate_rules(rules: &Json) -> std::result::Result<(), String> {
    let Some(list) = rules.as_array() else { return Err("the rules of a profile are a list".into()) };
    if list.len() > MAX_RULES {
        return Err(format!("a profile has at most {MAX_RULES} rules"));
    }
    for r in list {
        if r.get("check").and_then(Json::as_str).is_none_or(|c| c.trim().is_empty()) {
            return Err("each rule needs a `check`".into());
        }
    }
    Ok(())
}

/// The column name inside "no column `X` in the checked range ...".
fn missing_column(message: &str) -> Option<String> {
    let rest = message.split("no column `").nth(1)?;
    rest.split_once('`').map(|(name, _)| name.to_string())
}

/// Runs `data.qualityCheck` with `params` and the profile's `rules`. A rule whose column is not
/// in the checked range is left out and listed: in `skipped`, and as a `notRun` row in `issues`
/// (counted under `counts.notRun`; `total` stays the number of findings in the data).
pub fn run_rules(s: &mut Session, params: &Json, rules: &Json) -> Result<Json> {
    validate_rules(rules).map_err(|e| bad(ID, e))?;
    let mut left: Vec<Json> = rules.as_array().cloned().unwrap_or_default();
    let mut skipped: Vec<Json> = Vec::new();
    let result = loop {
        let mut p = params.clone();
        if !p.is_object() {
            p = json!({});
        }
        p["rules"] = Json::Array(left.clone());
        match s.execute(ID, p) {
            Ok(r) => break r,
            Err(e) => {
                let Some(name) = missing_column(&e.to_string()) else { return Err(e) };
                let same = |r: &Json| r.get("column").and_then(Json::as_str).is_some_and(|c| c.trim().eq_ignore_ascii_case(name.trim()));
                let before = left.len();
                for r in left.iter().filter(|r| same(r)) {
                    skipped.push(json!({"check": r.get("check"), "column": name, "reason": format!("not run \u{2014} column \"{name}\" not found")}));
                }
                left.retain(|r| !same(r));
                if left.len() == before {
                    return Err(e);
                }
            }
        }
    };
    let mut result = result;
    if !skipped.is_empty() {
        if let Some(issues) = result.get_mut("issues").and_then(Json::as_array_mut) {
            for k in &skipped {
                issues.insert(
                    0,
                    json!({"check": "notRun", "cell": null, "message": k["reason"], "suggestion": "Check the column's header in this register, or change the profile"}),
                );
            }
        }
        if let Some(counts) = result.get_mut("counts").and_then(Json::as_object_mut) {
            counts.insert("notRun".into(), json!(skipped.len()));
        }
    }
    result["skipped"] = Json::Array(skipped);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s.execute(
            "range.setValues",
            json!({"range": "A1", "values": [["Doc No", "Status"], ["D-1", "Open"], ["D-1", "Open"], ["", "Open"]]}),
        )
        .unwrap();
        s
    }

    #[test]
    fn a_profile_gives_the_same_findings_as_the_explicit_rules() {
        let mut s = session();
        let rules = json!([{"check": "duplicate", "column": "Doc No"}, {"check": "blank", "column": "Doc No"}]);
        let direct = s.execute(ID, json!({"rules": rules})).unwrap();
        let via = run_rules(&mut s, &json!({}), &rules).unwrap();
        assert_eq!(direct["issues"], via["issues"]);
        assert_eq!(via["skipped"], json!([]));
        assert!(direct["total"].as_u64().unwrap() >= 2);
    }

    #[test]
    fn a_missing_column_is_reported_and_the_other_rules_run() {
        let mut s = session();
        let rules = json!([{"check": "blank", "column": "Doc No"}, {"check": "blank", "column": "Revision"}]);
        assert!(s.execute(ID, json!({"rules": rules})).is_err(), "explicit rules still refuse a missing column");
        let r = run_rules(&mut s, &json!({}), &rules).unwrap();
        assert_eq!(r["skipped"][0]["column"], "Revision");
        assert!(r["skipped"][0]["reason"].as_str().unwrap().contains("not found"));
        assert_eq!(r["counts"]["notRun"], 1);
        assert!(r["issues"].as_array().unwrap().iter().any(|i| i["check"] == "blank"), "the other rule ran");
        assert_eq!(r["issues"][0]["check"], "notRun");
    }

    #[test]
    fn bad_rules_are_refused() {
        assert!(validate_rules(&json!("blank")).is_err());
        assert!(validate_rules(&json!([{"column": "A"}])).is_err());
        assert!(validate_rules(&json!([])).is_ok());
    }
}
