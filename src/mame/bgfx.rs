use crate::models::AppConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

/// Metadata for a discovered MAME BGFX shader chain JSON file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BgfxChainInfo {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    pub source_path: PathBuf,
}

/// Strip `//` line comments and `/* ... */` block comments outside JSON string literals.
/// Preserves string contents such as `"http://..."` and escaped quotes `\"`.
pub fn strip_json_comments(input: &str) -> String {
    let input = input.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    enum State {
        Normal,
        InString { escaped: bool },
        InLineComment,
        InBlockComment,
    }

    let mut state = State::Normal;

    while let Some(ch) = chars.next() {
        match state {
            State::Normal => match ch {
                '"' => {
                    out.push(ch);
                    state = State::InString { escaped: false };
                }
                '/' => match chars.peek().copied() {
                    Some('/') => {
                        chars.next();
                        state = State::InLineComment;
                    }
                    Some('*') => {
                        chars.next();
                        state = State::InBlockComment;
                    }
                    _ => out.push(ch),
                },
                _ => out.push(ch),
            },
            State::InString { escaped } => {
                out.push(ch);
                if escaped {
                    state = State::InString { escaped: false };
                } else if ch == '\\' {
                    state = State::InString { escaped: true };
                } else if ch == '"' {
                    state = State::Normal;
                }
            }
            State::InLineComment => {
                if ch == '\n' {
                    out.push('\n');
                    state = State::Normal;
                }
            }
            State::InBlockComment => {
                if ch == '*' && chars.peek().copied() == Some('/') {
                    chars.next();
                    state = State::Normal;
                } else if ch == '\n' {
                    out.push('\n');
                }
            }
        }
    }

    out
}

/// Discover BGFX chains across configured and standard MAME directories.
pub fn discover_bgfx_chains(config: &AppConfig) -> Vec<BgfxChainInfo> {
    let mut roots = Vec::new();

    if let Some(bgfx_path) = &config.bgfx_path {
        let chains_sub = bgfx_path.join("chains");
        if chains_sub.is_dir() {
            roots.push(chains_sub);
        } else {
            roots.push(bgfx_path.clone());
        }
    }

    if let Some(mame) = config.mame_executables.get(config.selected_mame_index)
        && let Some(mame_dir) = Path::new(&mame.path).parent()
    {
        roots.push(mame_dir.join("bgfx").join("chains"));
    }

    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".mame").join("bgfx").join("chains"));
    }

    roots.push(PathBuf::from("/usr/share/mame/bgfx/chains"));
    roots.push(PathBuf::from("/usr/local/share/mame/bgfx/chains"));
    roots.push(PathBuf::from("./bgfx/chains"));

    discover_bgfx_chains_in_dirs(&roots)
}

/// Discover BGFX chains recursively inside an ordered list of root directories.
/// Higher-priority roots win on duplicate IDs.
pub fn discover_bgfx_chains_in_dirs(roots: &[PathBuf]) -> Vec<BgfxChainInfo> {
    let mut chains = Vec::new();
    let mut seen_ids = HashSet::new();

    for root in roots {
        if !root.is_dir() {
            continue;
        }

        for entry in WalkDir::new(root)
            .follow_links(true)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                continue;
            }

            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let id = relative_chain_id(rel);
            if id.is_empty() || !seen_ids.insert(id.clone()) {
                continue;
            }

            let Ok(raw) = fs::read_to_string(path) else {
                continue;
            };
            let stripped = strip_json_comments(&raw);
            let (name, author) = match serde_json::from_str::<serde_json::Value>(&stripped) {
                Ok(val) => {
                    let parsed_name = val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| id.clone());
                    let parsed_author = val
                        .get("author")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    (parsed_name, parsed_author)
                }
                Err(_) => (id.clone(), None),
            };

            chains.push(BgfxChainInfo {
                id,
                name,
                author,
                source_path: path.to_path_buf(),
            });
        }
    }

    chains.sort_by(|a, b| a.id.cmp(&b.id));
    chains
}

fn relative_chain_id(rel_path: &Path) -> String {
    let no_ext = rel_path.with_extension("");
    let parts: Vec<String> = no_ext
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn strip_json_comments_preserves_urls_and_escapes() {
        let jsonc = r#"{
            // line comment
            "name": "Test \"Chain\"",
            "url": "https://example.com/a//b/*not_comment*/",
            /* multi-line
               comment */
            "author": "Tester"
        }"#;

        let cleaned = strip_json_comments(jsonc);
        let parsed: serde_json::Value = serde_json::from_str(&cleaned).unwrap();
        assert_eq!(parsed["name"], "Test \"Chain\"");
        assert_eq!(parsed["url"], "https://example.com/a//b/*not_comment*/");
        assert_eq!(parsed["author"], "Tester");
    }

    #[test]
    fn discovers_top_level_and_nested_chains_ignoring_non_json() {
        let dir1 = TempDir::new().unwrap();
        let dir2 = TempDir::new().unwrap();

        fs::write(
            dir1.path().join("crt-geom.json"),
            r#"// header comment
{"name": "CRT-geom", "author": "cgwg"}"#,
        )
        .unwrap();
        fs::create_dir_all(dir1.path().join("xbr")).unwrap();
        fs::write(
            dir1.path().join("xbr").join("xbr-lv2.json"),
            r#"/* block */ {"name": "xBR-lv2", "author": "Hyllian"}"#,
        )
        .unwrap();
        fs::write(dir1.path().join("README.md"), "Ignore me").unwrap();
        fs::write(dir1.path().join("LICENSE"), "MIT").unwrap();

        // Duplicate ID in lower-priority root must not override higher-priority root
        fs::write(
            dir2.path().join("crt-geom.json"),
            r#"{"name": "Shadowed", "author": "Other"}"#,
        )
        .unwrap();
        fs::write(dir2.path().join("lut.json"), r#"{"name": "LUT"}"#).unwrap();

        let chains =
            discover_bgfx_chains_in_dirs(&[dir1.path().to_path_buf(), dir2.path().to_path_buf()]);

        let ids: Vec<&str> = chains.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["crt-geom", "lut", "xbr/xbr-lv2"]);

        assert_eq!(chains[0].name, "CRT-geom");
        assert_eq!(chains[0].author.as_deref(), Some("cgwg"));
        assert_eq!(chains[1].name, "LUT");
        assert_eq!(chains[1].author, None);
        assert_eq!(chains[2].name, "xBR-lv2");
        assert_eq!(chains[2].author.as_deref(), Some("Hyllian"));
    }

    #[test]
    fn discovers_real_system_bgfx_chains_if_installed() {
        let system_chains = PathBuf::from("/usr/share/mame/bgfx/chains");
        if !system_chains.is_dir() {
            return;
        }

        let chains = discover_bgfx_chains_in_dirs(&[system_chains]);
        assert!(
            !chains.is_empty(),
            "Expected real BGFX chains to be discovered"
        );

        let ids: HashSet<&str> = chains.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.contains("default"));
        assert!(ids.contains("crt-geom"));
        assert!(ids.contains("hlsl"));
        assert!(ids.contains("xbr/xbr-lv2"));

        let xbr = chains.iter().find(|c| c.id == "xbr/xbr-lv2").unwrap();
        assert_eq!(xbr.name, "xBR-lv2");
        assert_eq!(xbr.author.as_deref(), Some("Hyllian"));
    }
}
