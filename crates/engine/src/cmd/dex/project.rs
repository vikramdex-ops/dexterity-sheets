//! The project tag: the job number a workbook belongs to ("P12513"), stored as the custom
//! document property `Project` so it survives saving as .xlsx and Excel shows it. A job number
//! found in the file's folder path is only ever a *suggestion*: the tag is set when a person
//! confirms it (`workbook.setProject`), never by looking at the path.
//!
//! The desktop app adds the candidates from Project Opener's workspace to `workbook.project`
//! (`dex_ui/project.rs`) and tells the office server, which mirrors the tag in the shared
//! workbook's metadata.

use serde_json::{Value as Json, json};

use super::docprops;
use super::{CommandSpec, Result, Session, bad, cmd, edit, has_doc, str_param};

const SET: &str = "workbook.setProject";
/// The custom document property that holds the tag (Excel's own list of names has `Project`).
pub const PROPERTY: &str = "Project";
/// Longest job text kept.
pub const MAX_JOB_CHARS: usize = 40;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "workbook.setProject",
            "Set Project",
            ["File", "Info"],
            None,
            "{job: \"P12513\" | \"\" (clears the tag)} → {job, previous}: sets the workbook's project (a custom document property named Project)",
            has_doc,
            set_project
        ),
        cmd!(
            query "workbook.project",
            "Project",
            ["File", "Info"],
            None,
            "{} → {job (null when not set), confirmed, suggestions: [{job, source}]}: the project tag, and job numbers found in the file's folder path (suggestions only: nothing is set until workbook.setProject)",
            has_doc,
            project
        ),
    ]
}

/// The project tag stored in a workbook, if any.
pub fn job_of(wb: &gridcraft_model::Workbook) -> Option<String> {
    docprops::get(wb, PROPERTY).map(|j| j.trim().to_string()).filter(|j| !j.is_empty())
}

/// Job numbers in a path: a `P` and four to six digits as a word of their own (`P12513 As-built
/// isometrics`, `P12513_Tracker.xlsx`), upper-cased, in the order they appear, each once.
pub fn suggest_from_path(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in path.split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut chars = word.chars();
        let looks = chars.next().is_some_and(|c| c.eq_ignore_ascii_case(&'p'))
            && (4..=6).contains(&chars.as_str().len())
            && chars.all(|c| c.is_ascii_digit());
        let job = word.to_ascii_uppercase();
        if looks && !out.contains(&job) {
            out.push(job);
        }
    }
    out
}

/// Whether two job texts are the same project (case and surrounding space ignored).
pub fn same_job(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn set_project(s: &mut Session, p: &Json) -> Result<Json> {
    let Some(job) = str_param(p, "job") else { return Err(bad(SET, "give the job number as `job` (\"\" clears the tag)")) };
    let job = job.trim().to_string();
    if job.chars().count() > MAX_JOB_CHARS || job.chars().any(char::is_control) {
        return Err(bad(SET, format!("a job number is at most {MAX_JOB_CHARS} characters with no control characters")));
    }
    let previous = job_of(&s.doc()?.wb);
    edit(s, |cx| {
        docprops::set(&mut cx.wb, PROPERTY, if job.is_empty() { None } else { Some(&job) });
        Ok(())
    })?;
    Ok(json!({"job": if job.is_empty() { Json::Null } else { json!(job) }, "previous": previous}))
}

fn project(s: &mut Session, _: &Json) -> Result<Json> {
    let d = s.doc()?;
    let job = job_of(&d.wb);
    let suggestions: Vec<Json> =
        d.path.as_deref().map(suggest_from_path).unwrap_or_default().into_iter().map(|j| json!({"job": j, "source": "path"})).collect();
    Ok(json!({"job": job, "confirmed": job.is_some(), "suggestions": suggestions}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_number_in_the_path_is_found_and_two_are_both_listed() {
        assert_eq!(suggest_from_path(r"Q:\Projects\P12513 As-built isometrics\Trackers\Line list.xlsx"), ["P12513"]);
        assert_eq!(suggest_from_path(r"Q:\Jobs\P12513 A\p20001_Tracker.xlsx"), ["P12513", "P20001"]);
        assert_eq!(suggest_from_path(r"Q:\Jobs\P12513\P12513_Tracker.xlsx"), ["P12513"], "the same number twice is one candidate");
        assert!(suggest_from_path(r"Q:\Jobs\Plant 2026\Staff\book.xlsx").is_empty());
        assert!(suggest_from_path(r"Q:\Jobs\P123\XP12513\P1234567.xlsx").is_empty(), "too short, glued to letters, too long");
    }

    fn session() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s
    }

    #[test]
    fn the_tag_is_set_only_by_the_command_and_survives_xlsx() {
        let mut s = session();
        let r = s.execute("workbook.project", json!({})).unwrap();
        assert_eq!(r["job"], Json::Null);
        assert_eq!(r["confirmed"], false);
        assert!(s.execute("workbook.setProject", json!({})).is_err(), "no job given");
        assert!(s.execute("workbook.setProject", json!({"job": "P1\n2"})).is_err(), "control characters");
        s.execute("workbook.setProject", json!({"job": " P12513 "})).unwrap();
        let r = s.execute("workbook.project", json!({})).unwrap();
        assert_eq!((r["job"].as_str(), r["confirmed"].as_bool()), (Some("P12513"), Some(true)));
        let wb = s.doc().unwrap().wb.clone();
        let bytes = crate::io::save_bytes(&wb, "tracker.xlsx").unwrap();
        let (back, _) = crate::io::open_bytes("tracker.xlsx", &bytes).unwrap();
        assert_eq!(job_of(&back).as_deref(), Some("P12513"), "the tag is in the saved file and read back");
        // Saved again after a reopen it is still there.
        let again = crate::io::save_bytes(&back, "tracker.xlsx").unwrap();
        let (back2, _) = crate::io::open_bytes("tracker.xlsx", &again).unwrap();
        assert_eq!(job_of(&back2).as_deref(), Some("P12513"));
    }

    #[test]
    fn setting_is_one_undo_step_and_clearing_removes_the_tag() {
        let mut s = session();
        s.execute("workbook.setProject", json!({"job": "P1"})).unwrap();
        s.execute("workbook.setProject", json!({"job": "P2"})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(job_of(&s.doc().unwrap().wb).as_deref(), Some("P1"));
        let r = s.execute("workbook.setProject", json!({"job": ""})).unwrap();
        assert_eq!(r["previous"], "P1");
        assert_eq!(job_of(&s.doc().unwrap().wb), None);
    }
}
