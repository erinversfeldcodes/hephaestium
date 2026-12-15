//! What `heph` reads of the manifest's `[worker]` table: the image a repository's runs happen in.

use heph::manifest::parse;

const BASE: &str = "schema_version = 0\n\n[components.app]\nroot = \".\"\npaths = [\"**\"]\n";

#[test]
fn a_manifest_that_names_a_worker_image_is_accepted_and_the_image_is_read() {
    let manifest = parse(&format!(
        "{BASE}\n[worker]\nimage = \"ghcr.io/erinversfeldcodes/heph-worker-gazebolang:0.138.0\"\n"
    ))
    .expect("a valid manifest");
    assert_eq!(
        manifest.worker.map(|worker| worker.image).as_deref(),
        Some("ghcr.io/erinversfeldcodes/heph-worker-gazebolang:0.138.0")
    );
}

#[test]
fn a_manifest_with_no_worker_table_names_no_image() {
    assert_eq!(parse(BASE).expect("a valid manifest").worker, None);
}

#[test]
fn a_bare_name_an_untagged_reference_and_an_empty_image_are_refused() {
    for image in ["heph-worker-gazebolang:0.138.0", "ghcr.io/org/image", ""] {
        let text = format!("{BASE}\n[worker]\nimage = \"{image}\"\n");
        assert!(parse(&text).is_err(), "{image:?} was accepted");
    }
}

#[test]
fn a_digest_reference_is_accepted() {
    let digest = "a".repeat(64);
    let text = format!("{BASE}\n[worker]\nimage = \"ghcr.io/org/image@sha256:{digest}\"\n");
    assert!(parse(&text).is_ok());
}

#[test]
fn a_worker_table_with_another_key_is_refused() {
    let text = format!("{BASE}\n[worker]\nimage = \"ghcr.io/org/image:1\"\nunlimited = true\n");
    assert!(parse(&text).is_err());
}
