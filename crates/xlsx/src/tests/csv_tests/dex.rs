//! Dexterity Sheets: saved text files carry a byte order mark (csv/dex.rs). Kept out of official
//! GridCraft's `csv_tests.rs`.

use super::*;

/// P2: `₹`, `°`, `±`, `Ø` survive Excel because the file starts with the UTF-8 byte order mark;
/// reading tolerates the mark (it is not part of A1).
#[test]
fn csv_export_has_a_bom_and_import_ignores_it() {
    let mut s = Sheet::new("S");
    s.set_value(CellRef::new(0, 0), Value::text("₹ 1,200"));
    s.set_value(CellRef::new(0, 1), Value::text("90° ±0.5 Ø114.3"));
    let bytes = write_csv(&s, b',', text_of(&s)).unwrap();
    assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    assert_eq!(&bytes[3..], "\"₹ 1,200\",90° ±0.5 Ø114.3\r\n".as_bytes());
    let back = read_csv(&bytes, &CsvOptions::default()).unwrap();
    assert_eq!(v(&back, 0, 0), Value::text("₹ 1,200"));
    assert_eq!(v(&back, 0, 1), Value::text("90° ±0.5 Ø114.3"));
    // A BOM in front of a number still reads a number.
    let back = read_csv("\u{FEFF}42,x\r\n".as_bytes(), &CsvOptions::default()).unwrap();
    assert_eq!(v(&back, 0, 0), Value::Number(42.0));
}
