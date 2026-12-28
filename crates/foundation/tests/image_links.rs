//! Our addresses for images against the ones the Go service signs: see `parity/goldens/content`.

use std::path::Path;

use abeds_foundation::image_links::ImageLinks;
use serde::Deserialize;

#[derive(Deserialize)]
struct Recorded {
    base: String,
    key: String,
    /// 32 bytes in base64, and what the key derived from it signs.
    shared_key: String,
    shared_link: String,
    /// Addresses with our link to each.
    links: Vec<(String, String)>,
}

/// The two parts of a link that say which image it is.
fn parts(link: &str) -> (&str, &str) {
    let mut parts = link.rsplitn(3, '/');
    let name = parts.next().unwrap();
    (parts.next().unwrap(), name)
}

#[test]
fn an_image_gets_the_link_of_the_go_service() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/content/links.json");
    let recorded: Recorded = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let images = ImageLinks::new(recorded.key.as_bytes(), &recorded.base);
    for (source, link) in &recorded.links {
        assert_eq!(images.link(source), *link, "{source:?}");
        assert_eq!(images.link(link), *link, "a link of ours stays as it is");
        if link != source && link.starts_with(&recorded.base) {
            let (signature, name) = parts(link);
            assert_eq!(images.open(signature, name).as_deref(), Some(source.trim()));
        }
    }

    let shared = ImageLinks::with_shared_key(&recorded.shared_key, &recorded.base).unwrap();
    assert_eq!(shared.link(&recorded.links[0].0), recorded.shared_link);
    let (signature, name) = parts(&recorded.shared_link);
    assert_eq!(shared.open(signature, name).as_ref(), Some(&recorded.links[0].0));
    assert_eq!(images.open(signature, name), None, "another key signed it");
    assert!(ImageLinks::with_shared_key("not base64", &recorded.base).is_err());
}
