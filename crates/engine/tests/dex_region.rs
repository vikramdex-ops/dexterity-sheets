//! Dexterity Sheets: the computer's regional settings and GridCraft's "System or a named region"
//! setting together. A test binary of its own: it sets the process-wide locale.

use gridcraft_engine::Session;
use gridcraft_engine::core::locale::{Locale, computer_region, set_locale};
use gridcraft_engine::core::parse::canonical_typed_input;
use gridcraft_engine::core::region::Grouping;
use gridcraft_engine::core::{CellRef, Value};
use serde_json::json;

/// Types `text` into A1 as the cell editor does and gives its value.
fn typed(s: &mut Session, text: &str) -> Value {
    let wb = &s.doc().unwrap().wb;
    let input = canonical_typed_input(text, wb.date_system, wb.region).unwrap_or_else(|| text.to_string());
    s.execute("cell.set", json!({"cell": "A1", "input": input})).unwrap();
    s.doc().unwrap().wb.active().unwrap().value(CellRef::new(0, 0))
}

/// What F2 shows for A1.
fn edit_text(s: &Session) -> String {
    let wb = &s.doc().unwrap().wb;
    gridcraft_engine::display::edit_text(wb, wb.active().unwrap(), CellRef::new(0, 0))
}

#[test]
fn a_named_region_replaces_the_computers_settings_and_system_brings_them_back() {
    let mut l = Locale::en_in();
    l.decimal = ',';
    l.thousands = '.';
    l.grouping = Grouping::Thousands;
    l.date_sep = '.';
    set_locale(l);
    let mut s = Session::new();
    s.set_system_region(computer_region());
    s.new_workbook();

    let (dec_5, may_12) = (Value::Number(46361.0), Value::Number(46154.0));
    let system = |s: &mut Session| {
        // Read once, in the computer's marks; F2 then Enter keeps the value.
        assert_eq!(typed(s, "1234,5"), Value::Number(1234.5));
        let shown = edit_text(s);
        assert_eq!(typed(s, &shown), Value::Number(1234.5), "F2 showed {shown}");
        assert_eq!(typed(s, "1.234,5"), Value::Number(1234.5));
        assert_eq!(typed(s, "05.12.2026"), dec_5);
        let shown = edit_text(s);
        assert_eq!(typed(s, &shown), dec_5, "F2 showed {shown}");
    };
    system(&mut s);

    s.set_region("en-GB").unwrap();
    assert_eq!(typed(&mut s, "05/12/2026"), dec_5);
    assert_eq!(typed(&mut s, "1,234.5"), Value::Number(1234.5));
    s.set_region("de-DE").unwrap();
    assert_eq!(typed(&mut s, "05.12.2026"), dec_5);
    assert_eq!(typed(&mut s, "1234,5"), Value::Number(1234.5));
    // English (United States) is a choice like any other.
    s.set_region("en-US").unwrap();
    assert_eq!(typed(&mut s, "05/12/2026"), may_12);
    assert_eq!(typed(&mut s, "1,234.5"), Value::Number(1234.5));

    s.set_region("auto").unwrap();
    system(&mut s);
}
