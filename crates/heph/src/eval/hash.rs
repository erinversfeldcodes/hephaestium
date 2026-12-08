//! SHA-256 of bytes, of a canonical form of JSON, and of a directory's contents.

use std::path::Path;

use ring::digest;
use serde_json::Value;

use crate::random::hex;

/// The SHA-256 of bytes, in lower-case hex.
#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

/// The SHA-256 of a file's bytes.
///
/// # Errors
///
/// Returns why the file could not be read.
pub fn file(path: &Path) -> Result<String, String> {
    std::fs::read(path)
        .map(|bytes| sha256(&bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// JSON with every object's keys in order and no spaces, so that the same value is always the
/// same text.
#[must_use]
pub fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{}:{}", Value::String(key.clone()), canonical(&map[key])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// The SHA-256 of every file under a directory: each path, relative and in order, with the
/// length and bytes of the file. A link is refused, because what it points at is not in the
/// directory.
///
/// # Errors
///
/// Returns why the directory could not be read, or the link it holds.
pub fn directory(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect(root, root, &mut files)?;
    files.sort();
    let mut all = Vec::new();
    for relative in files {
        let bytes = std::fs::read(root.join(&relative))
            .map_err(|e| format!("{}: {e}", root.join(&relative).display()))?;
        all.extend_from_slice(relative.as_bytes());
        all.push(0);
        all.extend_from_slice(bytes.len().to_string().as_bytes());
        all.push(0);
        all.extend_from_slice(&bytes);
    }
    Ok(sha256(&all))
}

fn collect(root: &Path, at: &Path, files: &mut Vec<String>) -> Result<(), String> {
    let read = std::fs::read_dir(at).map_err(|e| format!("{}: {e}", at.display()))?;
    for entry in read {
        // An entry that could not be read is not skipped: a hash that left a file out would be
        // the hash of a directory that is not the one frozen.
        let entry = entry.map_err(|e| format!("{}: {e}", at.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_symlink() {
            return Err(format!(
                "{} is a link, which a corpus may not hold",
                path.display()
            ));
        }
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if let Ok(relative) = path.strip_prefix(root) {
            files.push(relative.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_input_has_the_known_hash() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    fn tree(name: &str) -> std::path::PathBuf {
        let at = std::env::temp_dir().join(format!("heph-hash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a directory");
        at
    }

    #[test]
    fn a_link_in_a_hashed_directory_is_refused_whether_it_points_at_a_file_or_a_directory() {
        let outside = tree("outside");
        std::fs::write(outside.join("file"), "x").expect("a file");
        for (name, target) in [
            ("file", outside.join("file")),
            ("directory", outside.clone()),
        ] {
            let root = tree(&format!("link-{name}"));
            std::fs::write(root.join("a.txt"), "a").expect("a file");
            std::os::unix::fs::symlink(&target, root.join("link")).expect("a link");

            let refused = directory(&root).expect_err(name);

            assert!(refused.contains("is a link"), "{name}: {refused}");
        }
    }

    #[test]
    fn a_directory_is_hashed_by_the_names_and_bytes_of_its_files_and_by_nothing_else() {
        let first = tree("same-a");
        let second = tree("same-b");
        for root in [&first, &second] {
            std::fs::create_dir_all(root.join("d")).expect("a directory");
            std::fs::write(root.join("a.txt"), "a").expect("a file");
            std::fs::write(root.join("d/b.txt"), "b").expect("a file");
        }
        assert_eq!(directory(&first), directory(&second));

        std::fs::write(second.join("d/b.txt"), "c").expect("a changed file");
        assert_ne!(directory(&first), directory(&second));

        std::fs::write(second.join("d/b.txt"), "b").expect("the file put back");
        std::fs::rename(second.join("a.txt"), second.join("z.txt")).expect("a renamed file");
        assert_ne!(directory(&first), directory(&second));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_not_left_out_of_the_hash() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tree("unreadable");
        std::fs::write(root.join("a.txt"), "a").expect("a file");
        std::fs::write(root.join("b.txt"), "b").expect("a file");
        std::fs::set_permissions(root.join("b.txt"), std::fs::Permissions::from_mode(0o000))
            .expect("a file nobody can read");
        // A superuser reads it all the same, and then there is nothing to refuse.
        if std::fs::read(root.join("b.txt")).is_ok() {
            return;
        }

        let refused = directory(&root).expect_err("an unreadable file");

        assert!(refused.contains("b.txt"), "{refused}");
    }

    #[test]
    fn the_same_object_in_another_key_order_is_the_same_text() {
        let a: Value = serde_json::from_str(r#"{"b":1,"a":[2,{"d":1,"c":2}]}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":[2,{"c":2,"d":1}],"b":1}"#).unwrap();
        assert_eq!(canonical(&a), canonical(&b));
    }
}
