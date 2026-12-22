//! Dexterity Sheets: engine tests of Dexterity behaviour (a password on Save As is refused).
//! Kept out of official GridCraft's `tests.rs`.

use super::*;

/// P2: `file.saveAs {path, password}` used to write an unencrypted file and report success.
/// Encryption isn't written, so a password is refused and nothing is saved; an empty one is no
/// password.
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn save_with_a_password_is_refused_not_written_unencrypted() {
    let dir = std::env::temp_dir().join(format!("gridcraft-pw-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("secret.xlsx");
    let mut s = s();
    s.execute("cell.set", json!({"cell": "A1", "input": "5"})).unwrap();
    for cmd in ["file.saveAs", "file.save"] {
        let err = s.execute(cmd, json!({"path": path, "password": "pw"})).unwrap_err().to_string();
        assert!(err.contains("password") && err.contains("not supported"), "{cmd}: {err}");
        assert!(!err.contains("pw\""), "the password is never quoted: {err}");
        assert!(!path.exists(), "{cmd} wrote a file");
    }
    assert!(s.doc().unwrap().is_dirty());
    s.execute("file.saveAs", json!({"path": path, "password": ""})).unwrap();
    s.execute("file.saveAs", json!({"path": path, "password": null})).unwrap();
    assert!(path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}
