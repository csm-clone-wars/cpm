use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn use_color_stderr() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal()
}

pub fn status(verb: &str, message: &str) {
    if use_color_stderr() {
        eprintln!("\x1b[1;32m{:>12}\x1b[0m {}", verb, message);
    } else {
        eprintln!("{:>12} {}", verb, message);
    }
}

pub fn status_cyan(verb: &str, message: &str) {
    if use_color_stderr() {
        eprintln!("\x1b[1;36m{:>12}\x1b[0m {}", verb, message);
    } else {
        eprintln!("{:>12} {}", verb, message);
    }
}

pub fn warning(message: &str) {
    if use_color_stderr() {
        eprintln!("\x1b[1;33mwarning:\x1b[0m {}", message);
    } else {
        eprintln!("warning: {}", message);
    }
}

pub fn error(message: &str) {
    if use_color_stderr() {
        eprintln!("\x1b[1;31merror:\x1b[0m {}", message);
    } else {
        eprintln!("error: {}", message);
    }
}

pub fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn collect_c_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    if dir.is_file() {
        if is_c_source(dir) {
            out.push(dir.to_path_buf());
        }
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read directory '{}': {}", dir.display(), e))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| {
            format!(
                "failed to read entry in directory '{}': {}",
                dir.display(),
                e
            )
        })?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_c_files(&path, out)?;
        } else if is_c_source(&path) {
            out.push(path);
        }
    }
    Ok(())
}

pub fn is_c_source(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("c")
}

pub fn is_valid_package_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn sanitize_c_ident(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn quote_arg(arg: &str) -> String {
    if arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\'')
    {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

pub fn format_command(program: &str, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_arg(program));
    for arg in args {
        parts.push(quote_arg(arg));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_package_names() {
        assert!(is_valid_package_name("hello"));
        assert!(is_valid_package_name("my-app"));
        assert!(is_valid_package_name("my_app_2"));
        assert!(is_valid_package_name("_internal"));
        assert!(!is_valid_package_name(""));
        assert!(!is_valid_package_name("123app"));
        assert!(!is_valid_package_name("bad/name"));
        assert!(!is_valid_package_name("bad name"));
    }

    #[test]
    fn sanitizes_identifier() {
        assert_eq!(sanitize_c_ident("my-cool-lib"), "my_cool_lib");
        assert_eq!(sanitize_c_ident("foo_bar"), "foo_bar");
    }
}
