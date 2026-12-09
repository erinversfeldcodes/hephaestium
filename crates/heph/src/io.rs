//! Reading and writing the files `heph` keeps as TOML or JSON, with one way of saying which file
//! could not be read, written or understood: the path, then why.

use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// A file's text.
///
/// # Errors
///
/// Returns the path and why the file could not be read.
pub fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A TOML file as a value.
///
/// # Errors
///
/// Returns the path and why the file could not be read or is not what was asked for.
pub fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    toml::from_str(&read_text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// A JSON file as a value.
///
/// # Errors
///
/// Returns the path and why the file could not be read or is not what was asked for.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    serde_json::from_str(&read_text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// A value as a TOML file.
///
/// # Errors
///
/// Returns why the value could not be written as TOML, or the path and why it could not be saved.
pub fn write_toml(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = toml::to_string_pretty(value).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A value as a JSON file, indented and ending in a newline.
///
/// # Errors
///
/// Returns why the value could not be written as JSON, or the path and why it could not be saved.
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(value).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Thing {
        name: String,
        count: u32,
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let at = std::env::temp_dir().join(format!("heph-io-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a directory");
        at
    }

    #[test]
    fn a_value_written_as_toml_or_json_is_read_back_and_a_bad_file_names_its_path() {
        let at = scratch("round");
        let thing = Thing {
            name: "a".to_owned(),
            count: 3,
        };

        write_toml(&at.join("t.toml"), &thing).expect("written");
        write_json(&at.join("t.json"), &thing).expect("written");

        assert_eq!(read_toml::<Thing>(&at.join("t.toml")), Ok(thing));
        assert_eq!(
            read_json::<Thing>(&at.join("t.json")).map(|t| t.count),
            Ok(3)
        );
        assert!(
            std::fs::read_to_string(at.join("t.json"))
                .unwrap()
                .ends_with('\n')
        );
        std::fs::write(at.join("bad.json"), "{").expect("a file");
        let bad = read_json::<Thing>(&at.join("bad.json")).expect_err("not JSON");
        assert!(
            bad.starts_with(&at.join("bad.json").display().to_string()),
            "{bad}"
        );
        let missing = read_toml::<Thing>(&at.join("nothing.toml")).expect_err("no file");
        assert!(missing.contains("nothing.toml"), "{missing}");
    }
}
