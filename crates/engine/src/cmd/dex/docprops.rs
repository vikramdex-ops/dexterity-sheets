//! Custom document properties (`docProps/custom.xml`: File > Info > Properties > Advanced
//! Properties > Custom in Excel). GridCraft keeps that part's XML as it was read
//! (`props.custom_properties`, or as kept package content when it cannot vouch for the part), so
//! this module reads and edits that XML text; saving as .xlsx then writes it back with every
//! property it did not touch unchanged.
//!
//! Dexterity Sheets keeps small facts about a workbook here (its project, the template it was
//! made from) so they travel with the file and Excel shows them.

use std::sync::Arc;

use gridcraft_model::{CustomProperties, Preserved, PreservedPart, PreservedRel, Workbook};

const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const CONTENT_TYPE: &str = "application/vnd.openxmlformats-officedocument.custom-properties+xml";
const PART: &str = "docProps/custom.xml";
const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const NS_VT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
/// The format id every custom property carries (a fixed value in the file format).
const FMTID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";
/// Longest value kept, in characters.
pub const MAX_VALUE_CHARS: usize = 255;

/// The workbook's custom property `name` (matched ignoring case), as text. `None` when absent.
pub fn get(wb: &Workbook, name: &str) -> Option<String> {
    let xml = current(wb)?;
    properties(&xml).into_iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.value)
}

/// Sets custom property `name` to `value` (text), or removes it with `None`. Other properties
/// are kept as they were. Values are cut at [`MAX_VALUE_CHARS`] characters.
pub fn set(wb: &mut Workbook, name: &str, value: Option<&str>) {
    let existing = current(wb);
    if value.is_none() && existing.is_none() {
        return;
    }
    let mut xml = existing.unwrap_or_else(|| {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"{NS}\" xmlns:vt=\"{NS_VT}\"></Properties>")
    });
    let props = properties(&xml);
    // Take out the property being set (every spelling of its name) ...
    let mut cut: Vec<(usize, usize)> = props.iter().filter(|p| p.name.eq_ignore_ascii_case(name)).map(|p| (p.start, p.end)).collect();
    cut.sort_unstable();
    for (a, b) in cut.into_iter().rev() {
        xml.replace_range(a..b, "");
    }
    // ... and put the new one last, with the next free property id (Excel numbers from 2).
    if let Some(v) = value {
        let pid = props.iter().map(|p| p.pid).max().unwrap_or(1).max(1) + 1;
        let v: String = v.chars().take(MAX_VALUE_CHARS).collect();
        let new = format!(
            "<property fmtid=\"{FMTID}\" pid=\"{pid}\" name=\"{}\"><vt:lpwstr xmlns:vt=\"{NS_VT}\">{}</vt:lpwstr></property>",
            esc(name),
            esc(&v)
        );
        xml = insert_last(&xml, &new);
    }
    store(wb, xml);
}

/// The custom-properties XML: GridCraft's own copy (`props.custom_properties`, which it reads
/// from and writes to .xlsx since the version after 0.20.0) when it holds one, otherwise the part
/// kept as package content (a workbook whose properties GridCraft keeps only as .xlsx content).
fn current(wb: &Workbook) -> Option<String> {
    if let Some(CustomProperties::Xml(data)) = &wb.props.custom_properties {
        return String::from_utf8(data.to_vec()).ok();
    }
    part_text(wb.preserved.as_deref()?)
}

fn part_text(p: &Preserved) -> Option<String> {
    let rel = p.package_rels.iter().find(|r| !r.external && r.rel_type == REL_TYPE)?;
    let target = rel.target.trim_start_matches('/');
    let part = p.parts.iter().find(|q| q.name.trim_start_matches('/').eq_ignore_ascii_case(target))?;
    String::from_utf8(part.data.to_vec()).ok()
}

fn store(wb: &mut Workbook, xml: String) {
    let data: Arc<[u8]> = Arc::from(xml.into_bytes().into_boxed_slice());
    // GridCraft owns the part unless it could only keep the original as .xlsx content: then that
    // kept part is edited in place, as before (one writer per part).
    if !matches!(wb.props.custom_properties, Some(CustomProperties::XlsxOnly)) && wb.preserved.as_deref().and_then(part_text).is_none() {
        wb.props.custom_properties = Some(CustomProperties::Xml(data));
        return;
    }
    let p = Arc::make_mut(wb.preserved.get_or_insert_with(|| Arc::new(Preserved::default())));
    let target = p.package_rels.iter().find(|r| !r.external && r.rel_type == REL_TYPE).map(|r| r.target.trim_start_matches('/').to_string());
    if let Some(t) = target
        && let Some(part) = p.parts.iter_mut().find(|q| q.name.trim_start_matches('/').eq_ignore_ascii_case(&t))
    {
        part.data = data;
        return;
    }
    p.package_rels.push(PreservedRel { id: "rIdDexCustomProps".into(), rel_type: REL_TYPE.into(), target: PART.into(), external: false });
    p.parts.push(PreservedPart { name: PART.into(), content_type: CONTENT_TYPE.into(), data, rels: Vec::new(), ..Default::default() });
}

/// One `<property>` element: where it is in the text, its name, id and text value.
struct Prop {
    start: usize,
    end: usize,
    name: String,
    pid: u32,
    value: String,
}

fn properties(xml: &str) -> Vec<Prop> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = xml[at..].find("<property").map(|i| i + at) {
        let after = xml[i + 9..].chars().next();
        if !after.is_some_and(|c| c.is_whitespace() || c == '>' || c == '/') {
            at = i + 9;
            continue;
        }
        let Some(open_end) = xml[i..].find('>').map(|j| i + j) else { break };
        let open = &xml[i..=open_end];
        let (end, inner) = if open.ends_with("/>") {
            (open_end + 1, "")
        } else {
            let Some(close) = xml[open_end..].find("</property>").map(|j| open_end + j) else { break };
            (close + "</property>".len(), &xml[open_end + 1..close])
        };
        out.push(Prop {
            start: i,
            end,
            name: attr(open, "name").unwrap_or_default(),
            pid: attr(open, "pid").and_then(|p| p.parse().ok()).unwrap_or(0),
            value: unesc(&strip_tags(inner)),
        });
        at = end;
    }
    out
}

/// The value of attribute `name` in an element's opening tag.
fn attr(open: &str, name: &str) -> Option<String> {
    let mut at = 0;
    while let Some(i) = open[at..].find(name).map(|i| i + at) {
        let before_ok = open[..i].chars().next_back().is_some_and(char::is_whitespace);
        let rest = open[i + name.len()..].trim_start();
        if before_ok && let Some(rest) = rest.strip_prefix('=') {
            let rest = rest.trim_start();
            let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let body = &rest[1..];
            let end = body.find(q)?;
            return Some(unesc(&body[..end]));
        }
        at = i + name.len();
    }
    None
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Puts `new` before the root's closing tag (turning a self-closing root into an open one).
fn insert_last(xml: &str, new: &str) -> String {
    if let Some(i) = xml.rfind("</Properties>") {
        return format!("{}{new}{}", &xml[..i], &xml[i..]);
    }
    if let Some(i) = xml.find("<Properties")
        && let Some(j) = xml[i..].find('>').map(|j| i + j)
        && xml[..j].ends_with('/')
    {
        return format!("{}>{new}</Properties>{}", &xml[..j - 1], &xml[j + 1..]);
    }
    format!("{xml}{new}")
}

fn esc(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn unesc(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_replace_and_remove_keep_other_properties() {
        let mut wb = Workbook::new();
        assert_eq!(get(&wb, "Project"), None);
        set(&mut wb, "Project", Some("P12513"));
        set(&mut wb, "Other", Some("a & b"));
        assert_eq!(get(&wb, "project").as_deref(), Some("P12513"), "names match ignoring case");
        assert_eq!(get(&wb, "Other").as_deref(), Some("a & b"));
        set(&mut wb, "Project", Some("P99999"));
        assert_eq!(get(&wb, "Project").as_deref(), Some("P99999"));
        assert_eq!(get(&wb, "Other").as_deref(), Some("a & b"), "setting one leaves the others");
        set(&mut wb, "Project", None);
        assert_eq!(get(&wb, "Project"), None);
        assert_eq!(get(&wb, "Other").as_deref(), Some("a & b"));
    }

    #[test]
    fn a_file_with_its_own_properties_keeps_them() {
        let mut wb = Workbook::new();
        let xml = format!(
            "<?xml version=\"1.0\"?><Properties xmlns=\"{NS}\" xmlns:vt=\"{NS_VT}\"><property fmtid=\"{FMTID}\" pid=\"2\" name=\"Client\"><vt:lpwstr>Acme</vt:lpwstr></property><property fmtid=\"{FMTID}\" pid=\"3\" name=\"Rev\"><vt:i4>7</vt:i4></property></Properties>"
        );
        store(&mut wb, xml);
        assert_eq!(get(&wb, "Client").as_deref(), Some("Acme"));
        set(&mut wb, "Project", Some("P1"));
        assert_eq!(get(&wb, "Rev").as_deref(), Some("7"));
        assert_eq!(get(&wb, "Project").as_deref(), Some("P1"));
        let xml = current(&wb).unwrap();
        assert!(xml.contains("pid=\"4\""), "the new property takes the next free id");
    }

    #[test]
    fn an_empty_self_closing_root_takes_a_property() {
        let mut wb = Workbook::new();
        store(&mut wb, format!("<Properties xmlns=\"{NS}\"/>"));
        set(&mut wb, "Project", Some("P1"));
        assert_eq!(get(&wb, "Project").as_deref(), Some("P1"));
    }
}
