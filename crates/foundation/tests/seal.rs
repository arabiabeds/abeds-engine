//! The sealer against bytes that Go sealed.

use std::fs;
use std::path::{Path, PathBuf};

use abeds_foundation::seal::{SealError, Sealer};

/// The Go service's test key, not a secret.
const KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

fn goldens() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/sealed");
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sealed"))
        .collect();
    files.sort();
    files
}

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap()
}

#[test]
fn opens_what_go_sealed() {
    let sealer = Sealer::new(KEY).unwrap();
    let goldens = goldens();
    assert_eq!(goldens.len(), 10);
    for sealed in goldens {
        let opened = sealer.open(&fs::read(&sealed).unwrap()).unwrap();
        let expected = fs::read(sealed.with_extension("json")).unwrap();
        assert_eq!(json(&opened), json(&expected), "{}", sealed.display());
    }
}

/// With `SEAL_OUT` set, also leaves the sealed files for the Go side to open.
#[test]
fn seals_what_it_can_open() {
    let sealer = Sealer::new(KEY).unwrap();
    for golden in goldens() {
        let plain = fs::read(golden.with_extension("json")).unwrap();
        let sealed = sealer.seal(&plain);
        assert_eq!(sealed.len(), 12 + plain.len() + 16);
        assert_eq!(sealer.open(&sealed).unwrap(), plain);
        assert_ne!(sealer.seal(&plain), sealed, "a nonce must never repeat");
        if let Some(folder) = std::env::var_os("SEAL_OUT") {
            fs::write(Path::new(&folder).join(golden.file_name().unwrap()), sealed).unwrap();
        }
    }
}

#[test]
fn refuses_a_wrong_key_and_changed_bytes() {
    let sealer = Sealer::new(KEY).unwrap();
    let sealed = sealer.seal(b"state");
    let other = Sealer::new("ZmVkY2JhOTg3NjU0MzIxMGZlZGNiYTk4NzY1NDMyMTA=").unwrap();
    assert_eq!(other.open(&sealed), Err(SealError::Open));
    for at in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[at] ^= 1;
        assert_eq!(sealer.open(&changed), Err(SealError::Open), "byte {at}");
    }
    assert_eq!(sealer.open(&sealed[..11]), Err(SealError::TooShort));
    assert_eq!(sealer.open(&sealed[..20]), Err(SealError::Open));
    assert_eq!(Sealer::new("c2hvcnQ=").err(), Some(SealError::Key));
}
