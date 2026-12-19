use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::util::is_valid_package_name;

pub const CONFIG_FILE_NAME: &str = "cpm.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectType {
    Bin,
    Lib,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageConfig {
    pub name: String,
    pub version: String,
    pub project_type: ProjectType,
    pub entry: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildConfig {
    pub compiler: String,
    pub std: String,
    pub src: Vec<String>,
    pub include: Vec<String>,
    pub include_explicit: bool,
    pub cflags: Vec<String>,
    pub ldflags: Vec<String>,
    pub libs: Vec<String>,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileConfig {
    pub cflags: Vec<String>,
    pub ldflags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub package: PackageConfig,
    pub build: BuildConfig,
    pub debug: ProfileConfig,
    pub release: ProfileConfig,
    pub dependencies: BTreeMap<String, String>,
}

impl Config {
    pub fn default_with_name(name: String, project_type: ProjectType) -> Self {
        Self {
            package: PackageConfig {
                name,
                version: "0.1.0".to_string(),
                project_type,
                entry: None,
            },
            build: BuildConfig {
                compiler: "gcc".to_string(),
                std: "c11".to_string(),
                src: vec!["src".to_string()],
                include: vec!["include".to_string()],
                include_explicit: false,
                cflags: vec!["-Wall".to_string(), "-Wextra".to_string()],
                ldflags: Vec::new(),
                libs: Vec::new(),
                output_dir: "build".to_string(),
            },
            debug: ProfileConfig {
                cflags: vec!["-g".to_string(), "-O0".to_string()],
                ldflags: Vec::new(),
            },
            release: ProfileConfig {
                cflags: vec!["-O2".to_string(), "-DNDEBUG".to_string()],
                ldflags: Vec::new(),
            },
            dependencies: BTreeMap::new(),
        }
    }

    pub fn profile(&self, release: bool) -> &ProfileConfig {
        if release { &self.release } else { &self.debug }
    }

    pub fn entry_path(&self) -> Option<&str> {
        match self.package.project_type {
            ProjectType::Bin => Some(self.package.entry.as_deref().unwrap_or("src/main.c")),
            ProjectType::Lib => self.package.entry.as_deref(),
        }
    }
}

pub fn find_project_root(start: &Path) -> Result<PathBuf, String> {
    let mut current = start.to_path_buf();
    loop {
        if current.join(CONFIG_FILE_NAME).is_file() {
            return Ok(current);
        }
        if !current.pop() {
            return Err(format!(
                "could not find '{}' in '{}' or any parent directory",
                CONFIG_FILE_NAME,
                start.display()
            ));
        }
    }
}

pub fn load_config(project_root: &Path) -> Result<Config, String> {
    let path = project_root.join(CONFIG_FILE_NAME);
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read '{}': {}", path.display(), e))?;
    parse_config(&content).map_err(|e| format!("{}: {}", path.display(), e))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Str(String),
    Array(Vec<String>),
}

pub fn parse_config(input: &str) -> Result<Config, String> {
    let mut config = Config::default_with_name(String::new(), ProjectType::Bin);
    let mut section = String::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    let lines: Vec<&str> = input.lines().collect();
    let mut idx = 0;

    while idx < lines.len() {
        let line_no = idx + 1;
        let trimmed = strip_comment(lines[idx]).trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        if trimmed.starts_with('[') {
            if !trimmed.ends_with(']') {
                return Err(format!("line {}: unclosed section header", line_no));
            }
            let name = trimmed[1..trimmed.len() - 1].trim();
            if !matches!(
                name,
                "package" | "build" | "profile.debug" | "profile.release" | "dependencies"
            ) {
                return Err(format!("line {}: unknown section '[{}]'", line_no, name));
            }
            section = name.to_string();
            idx += 1;
            continue;
        }

        if section.is_empty() {
            return Err(format!(
                "line {}: key-value pair must appear inside a [section]",
                line_no
            ));
        }

        let (key, rhs_start) = if section == "dependencies" && trimmed.starts_with('"') {
            let (k, rest) = parse_quoted_string(trimmed, line_no)?;
            if k.is_empty() {
                return Err(format!("line {}: dependency key cannot be empty", line_no));
            }
            let rest = rest.trim_start();
            let Some(after_eq) = rest.strip_prefix('=') else {
                return Err(format!("line {}: expected 'key = value'", line_no));
            };
            (k, after_eq.trim())
        } else {
            let Some(eq_pos) = find_unquoted_char(trimmed, '=') else {
                return Err(format!("line {}: expected 'key = value'", line_no));
            };
            let k = trimmed[..eq_pos].trim();
            if k.is_empty()
                || !k
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(format!("line {}: invalid key '{}'", line_no, k));
            }
            (k.to_string(), trimmed[eq_pos + 1..].trim())
        };

        let full_key = format!("{}\x1f{}", section, key);
        if !seen_keys.insert(full_key) {
            return Err(format!(
                "line {}: duplicate key '{}' in [{}]",
                line_no, key, section
            ));
        }

        let mut rhs = rhs_start.to_string();
        if rhs.starts_with('[') && !is_array_closed(&rhs) {
            loop {
                idx += 1;
                if idx >= lines.len() {
                    return Err(format!(
                        "line {}: unclosed array for key '{}'",
                        line_no, key
                    ));
                }
                let next_part = strip_comment(lines[idx]).trim();
                if !next_part.is_empty() {
                    rhs.push(' ');
                    rhs.push_str(next_part);
                    if is_array_closed(&rhs) {
                        break;
                    }
                }
            }
        }

        let value = parse_value(&rhs, line_no)?;
        apply_key(&mut config, &section, &key, value, line_no)?;
        idx += 1;
    }

    validate_config(&config)?;
    Ok(config)
}

fn apply_key(
    config: &mut Config,
    section: &str,
    key: &str,
    value: Value,
    line_no: usize,
) -> Result<(), String> {
    match (section, key) {
        ("package", "name") => config.package.name = expect_string(value, key, line_no)?,
        ("package", "version") => config.package.version = expect_string(value, key, line_no)?,
        ("package", "type") => {
            let s = expect_string(value, key, line_no)?;
            config.package.project_type = match s.as_str() {
                "bin" => ProjectType::Bin,
                "lib" => ProjectType::Lib,
                other => {
                    return Err(format!(
                        "line {}: invalid package.type '{}' (expected \"bin\" or \"lib\")",
                        line_no, other
                    ));
                }
            };
        }
        ("package", "entry") => config.package.entry = Some(expect_string(value, key, line_no)?),
        ("build", "compiler") => config.build.compiler = expect_string(value, key, line_no)?,
        ("build", "std") => config.build.std = expect_string(value, key, line_no)?,
        ("build", "src") => config.build.src = expect_array(value, key, line_no)?,
        ("build", "include") => {
            config.build.include = expect_array(value, key, line_no)?;
            config.build.include_explicit = true;
        }
        ("build", "cflags") => config.build.cflags = expect_array(value, key, line_no)?,
        ("build", "ldflags") => config.build.ldflags = expect_array(value, key, line_no)?,
        ("build", "libs") => config.build.libs = expect_array(value, key, line_no)?,
        ("build", "output_dir") => config.build.output_dir = expect_string(value, key, line_no)?,
        ("profile.debug", "cflags") => config.debug.cflags = expect_array(value, key, line_no)?,
        ("profile.debug", "ldflags") => config.debug.ldflags = expect_array(value, key, line_no)?,
        ("profile.release", "cflags") => config.release.cflags = expect_array(value, key, line_no)?,
        ("profile.release", "ldflags") => config.release.ldflags = expect_array(value, key, line_no)?,
        ("dependencies", dep_key) => {
            let version = expect_string(value, dep_key, line_no)?;
            config.dependencies.insert(dep_key.to_string(), version);
        }
        _ => {
            return Err(format!(
                "line {}: unknown key '{}' in section '[{}]'",
                line_no, key, section
            ));
        }
    }
    Ok(())
}

fn validate_config(config: &Config) -> Result<(), String> {
    if config.package.name.is_empty() {
        return Err("missing required key 'name' in [package]".to_string());
    }
    if !is_valid_package_name(&config.package.name) {
        return Err(format!(
            "invalid package name '{}': use letters, digits, '-' or '_', starting with a letter or '_'",
            config.package.name
        ));
    }
    if config.build.compiler.trim().is_empty() {
        return Err("build.compiler cannot be empty".to_string());
    }
    if config.build.std.trim().is_empty() {
        return Err("build.std cannot be empty".to_string());
    }
    if config.build.src.is_empty() {
        return Err("build.src cannot be empty".to_string());
    }
    if config.build.output_dir.trim().is_empty() {
        return Err("build.output_dir cannot be empty".to_string());
    }
    Ok(())
}

fn expect_string(value: Value, key: &str, line_no: usize) -> Result<String, String> {
    match value {
        Value::Str(s) => Ok(s),
        Value::Array(_) => Err(format!("line {}: expected string for '{}'", line_no, key)),
    }
}

fn expect_array(value: Value, key: &str, line_no: usize) -> Result<Vec<String>, String> {
    match value {
        Value::Array(items) => Ok(items),
        Value::Str(_) => Err(format!(
            "line {}: expected array of strings for '{}'",
            line_no, key
        )),
    }
}

fn parse_value(raw: &str, line_no: usize) -> Result<Value, String> {
    if raw.starts_with('"') {
        let (s, rest) = parse_quoted_string(raw, line_no)?;
        if !rest.trim().is_empty() {
            return Err(format!(
                "line {}: unexpected trailing characters '{}'",
                line_no,
                rest.trim()
            ));
        }
        return Ok(Value::Str(s));
    }
    if raw.starts_with('[') {
        return Ok(Value::Array(parse_string_array(raw, line_no)?));
    }
    Err(format!(
        "line {}: invalid value '{}' (expected quoted string or array of strings)",
        line_no, raw
    ))
}

pub fn parse_quoted_string(input: &str, line_no: usize) -> Result<(String, &str), String> {
    let mut chars = input.char_indices();
    let Some((_, '"')) = chars.next() else {
        return Err(format!("line {}: expected '\"'", line_no));
    };
    let mut out = String::new();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => return Ok((out, &input[i + 1..])),
            '\\' => {
                let Some((_, esc)) = chars.next() else {
                    return Err(format!("line {}: incomplete escape sequence", line_no));
                };
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => {
                        return Err(format!(
                            "line {}: unsupported escape sequence '\\{}'",
                            line_no, other
                        ));
                    }
                }
            }
            c => out.push(c),
        }
    }
    Err(format!("line {}: unclosed string literal", line_no))
}

fn parse_string_array(raw: &str, line_no: usize) -> Result<Vec<String>, String> {
    if !raw.starts_with('[') {
        return Err(format!("line {}: expected '['", line_no));
    }
    let mut rest = raw[1..].trim_start();
    let mut items = Vec::new();
    loop {
        if rest.starts_with(']') {
            let after = rest[1..].trim();
            if !after.is_empty() {
                return Err(format!(
                    "line {}: unexpected trailing characters '{}' after ']'",
                    line_no, after
                ));
            }
            return Ok(items);
        }
        if !rest.starts_with('"') {
            return Err(format!(
                "line {}: expected string element or ']' in array",
                line_no
            ));
        }
        let (s, after_str) = parse_quoted_string(rest, line_no)?;
        items.push(s);
        rest = after_str.trim_start();
        if rest.starts_with(',') {
            rest = rest[1..].trim_start();
        } else if !rest.starts_with(']') {
            return Err(format!("line {}: expected ',' or ']' in array", line_no));
        }
    }
}

pub fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '#' {
            return &line[..i];
        }
    }
    line
}

fn find_unquoted_char(s: &str, target: char) -> Option<usize> {
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in s.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == target {
            return Some(i);
        }
    }
    None
}

fn is_array_closed(s: &str) -> bool {
    let mut in_string = false;
    let mut escaped = false;
    let mut depth = 0usize;
    for ch in s.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else {
            match ch {
                '"' => in_string = true,
                '[' => depth += 1,
                ']' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

pub fn escape_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

pub fn render_default_config(name: &str, project_type: ProjectType) -> String {
    let type_str = match project_type {
        ProjectType::Bin => "bin",
        ProjectType::Lib => "lib",
    };
    format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
type = "{type_str}"

[build]
compiler = "gcc"
std = "c11"
src = ["src"]
include = ["include"]
cflags = ["-Wall", "-Wextra"]
ldflags = []
libs = []
output_dir = "build"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_minimal_config_uses_c11_and_gcc() {
        let cfg = parse_config("[package]\nname = \"demo\"\n").unwrap();
        assert_eq!(cfg.package.name, "demo");
        assert_eq!(cfg.package.version, "0.1.0");
        assert_eq!(cfg.package.project_type, ProjectType::Bin);
        assert_eq!(cfg.build.compiler, "gcc");
        assert_eq!(cfg.build.std, "c11");
        assert_eq!(cfg.build.src, vec!["src"]);
        assert!(!cfg.build.include_explicit);
    }

    #[test]
    fn parse_full_config_with_multiline_arrays_and_comments() {
        let input = r#"
# Project config
[package]
name = "my_app" # inline comment
version = "1.2.3"
type = "bin"
entry = "src/app.c"

[build]
compiler = "gcc"
std = "c11"
src = ["src", "vendor"]
include = [
    "include", # headers
    "vendor/inc",
]
cflags = ["-Wall", "-Wextra", "-DMSG=\"hi#there\""]
libs = ["m"]

[profile.release]
cflags = ["-O3", "-DNDEBUG"]
"#;
        let cfg = parse_config(input).unwrap();
        assert_eq!(cfg.package.name, "my_app");
        assert_eq!(cfg.package.entry.as_deref(), Some("src/app.c"));
        assert_eq!(cfg.build.include, vec!["include", "vendor/inc"]);
        assert!(cfg.build.include_explicit);
        assert_eq!(
            cfg.build.cflags,
            vec!["-Wall", "-Wextra", "-DMSG=\"hi#there\""]
        );
        assert_eq!(cfg.build.libs, vec!["m"]);
        assert_eq!(cfg.release.cflags, vec!["-O3", "-DNDEBUG"]);
    }

    #[test]
    fn rejects_unknown_key_and_duplicate_key() {
        let err = parse_config("[package]\nname = \"a\"\nfoo = \"bar\"\n").unwrap_err();
        assert!(err.contains("unknown key 'foo'"));

        let err2 = parse_config("[package]\nname = \"a\"\nname = \"b\"\n").unwrap_err();
        assert!(err2.contains("duplicate key 'name'"));
    }

    #[test]
    fn rejects_invalid_type() {
        let err = parse_config("[package]\nname = \"a\"\ntype = \"exe\"\n").unwrap_err();
        assert!(err.contains("invalid package.type"));
    }

    #[test]
    fn parse_dependencies_section() {
        let input = r#"
[package]
name = "demo"

[dependencies]
"github.com/user/mymath" = "v1.0.0"
"https://example.com/org/utils.git" = "main"
local_lib = "HEAD"
"#;
        let cfg = parse_config(input).unwrap();
        assert_eq!(
            cfg.dependencies.get("github.com/user/mymath").map(String::as_str),
            Some("v1.0.0")
        );
        assert_eq!(
            cfg.dependencies
                .get("https://example.com/org/utils.git")
                .map(String::as_str),
            Some("main")
        );
        assert_eq!(cfg.dependencies.get("local_lib").map(String::as_str), Some("HEAD"));
    }

    #[test]
    fn rejects_duplicate_and_non_string_dependencies() {
        let err = parse_config(
            "[package]\nname = \"a\"\n[dependencies]\n\"github.com/u/r\" = \"v1\"\n\"github.com/u/r\" = \"v2\"\n",
        )
        .unwrap_err();
        assert!(err.contains("duplicate key"));

        let err2 = parse_config(
            "[package]\nname = \"a\"\n[dependencies]\n\"github.com/u/r\" = [\"v1\"]\n",
        )
        .unwrap_err();
        assert!(err2.contains("expected string"));
    }
}
