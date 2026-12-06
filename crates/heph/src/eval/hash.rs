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

    #[test]
    fn the_same_object_in_another_key_order_is_the_same_text() {
        let a: Value = serde_json::from_str(r#"{"b":1,"a":[2,{"d":1,"c":2}]}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":[2,{"c":2,"d":1}],"b":1}"#).unwrap();
        assert_eq!(canonical(&a), canonical(&b));
    }
}
