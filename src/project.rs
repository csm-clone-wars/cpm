use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::cli::CreateKind;
use crate::config::{CONFIG_FILE_NAME, Config, ProjectType, render_default_config};
use crate::util::{is_valid_package_name, sanitize_c_ident, status};

pub fn cmd_new(path_str: &str, name_opt: Option<&str>, lib: bool) -> Result<(), String> {
    let target = Path::new(path_str);
    if target.exists() {
        return Err(format!("destination '{}' already exists", target.display()));
    }

    let pkg_name = match name_opt {
        Some(n) => n.to_string(),
        None => target
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("cannot infer package name from '{}'", target.display()))?
            .to_string(),
    };

    if !is_valid_package_name(&pkg_name) {
        return Err(format!(
            "invalid package name '{}': use letters, digits, '-' or '_', starting with a letter or '_'",
            pkg_name
        ));
    }

    let project_type = if lib {
        ProjectType::Lib
    } else {
        ProjectType::Bin
    };

    fs::create_dir_all(target)
        .map_err(|e| format!("failed to create '{}': {}", target.display(), e))?;

    scaffold_project(target, &pkg_name, project_type, false)?;

    let label = match project_type {
        ProjectType::Bin => "binary (application)",
        ProjectType::Lib => "library",
    };
    status("Creating", &format!("{} `{}` package", label, pkg_name));
    Ok(())
}

pub fn cmd_init(cwd: &Path, name_opt: Option<&str>, lib: bool) -> Result<(), String> {
    let config_path = cwd.join(CONFIG_FILE_NAME);
    if config_path.exists() {
        return Err(format!("'{}' already exists in '{}'", CONFIG_FILE_NAME, cwd.display()));
    }

    let pkg_name = match name_opt {
        Some(n) => n.to_string(),
        None => cwd
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("cannot infer package name from '{}'", cwd.display()))?
            .to_string(),
    };

    if !is_valid_package_name(&pkg_name) {
        return Err(format!(
            "invalid package name '{}': use letters, digits, '-' or '_', starting with a letter or '_'",
            pkg_name
        ));
    }

    let project_type = if lib {
        ProjectType::Lib
    } else {
        ProjectType::Bin
    };

    scaffold_project(cwd, &pkg_name, project_type, true)?;

    let label = match project_type {
        ProjectType::Bin => "binary (application)",
        ProjectType::Lib => "library",
    };
    status("Creating", &format!("{} `{}` package", label, pkg_name));
    Ok(())
}

fn scaffold_project(
    root: &Path,
    pkg_name: &str,
    project_type: ProjectType,
    is_init: bool,
) -> Result<(), String> {
    let src_dir = root.join("src");
    let include_dir = root.join("include");

    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("failed to create '{}': {}", src_dir.display(), e))?;
    fs::create_dir_all(&include_dir)
        .map_err(|e| format!("failed to create '{}': {}", include_dir.display(), e))?;

    let config_path = root.join(CONFIG_FILE_NAME);
    write_file(&config_path, &render_default_config(pkg_name, project_type))?;

    let gitignore_path = root.join(".gitignore");
    if !is_init || !gitignore_path.exists() {
        write_file(&gitignore_path, "/build\n")?;
    }

    let ident = sanitize_c_ident(pkg_name);
    match project_type {
        ProjectType::Bin => {
            let main_c = src_dir.join("main.c");
            if !is_init || !main_c.exists() {
                write_file(
                    &main_c,
                    "#include <stdio.h>\n\nint main(void) {\n    puts(\"Hello, world!\");\n    return 0;\n}\n",
                )?;
            }
        }
        ProjectType::Lib => {
            let guard = format!("{}_H", ident.to_ascii_uppercase());
            let header = include_dir.join(format!("{}.h", ident));
            if !is_init || !header.exists() {
                write_file(
                    &header,
                    &format!(
                        "#ifndef {guard}\n#define {guard}\n\nint {ident}_add(int a, int b);\n\n#endif /* {guard} */\n"
                    ),
                )?;
            }
            let lib_c = src_dir.join(format!("{}.c", ident));
            if !is_init || !lib_c.exists() {
                write_file(
                    &lib_c,
                    &format!(
                        "#include \"{ident}.h\"\n\nint {ident}_add(int a, int b) {{\n    return a + b;\n}}\n"
                    ),
                )?;
            }
        }
    }

    Ok(())
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content)
        .map_err(|e| format!("failed to write '{}': {}", path.display(), e))
}

struct PlannedFile {
    path: PathBuf,
    display: String,
    content: String,
}

pub fn cmd_create(
    project_root: &Path,
    config: &Config,
    kind: CreateKind,
    names: &[String],
) -> Result<(), String> {
    let src_dir = resolve_target_dir(project_root, &config.build.src, "src");
    let include_dir = resolve_target_dir(project_root, &config.build.include, "include");

    let mut planned: Vec<PlannedFile> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    for raw_name in names {
        let rel_stem = normalize_module_stem(raw_name, kind)?;
        let header_rel = format!("{rel_stem}.h");
        let source_rel = format!("{rel_stem}.c");

        if matches!(kind, CreateKind::Pair | CreateKind::Header) {
            let path = include_dir.join(&header_rel);
            let display = relative_path_display(project_root, &path);
            let guard = make_header_guard(&config.package.name, &rel_stem);
            if !seen_paths.insert(path.clone()) {
                return Err(format!("duplicate target file '{}'", display));
            }
            if path.exists() {
                return Err(format!("file '{}' already exists", display));
            }
            planned.push(PlannedFile {
                path,
                display,
                content: render_header(&guard),
            });
        }

        if matches!(kind, CreateKind::Pair | CreateKind::Source) {
            let path = src_dir.join(&source_rel);
            let display = relative_path_display(project_root, &path);
            if !seen_paths.insert(path.clone()) {
                return Err(format!("duplicate target file '{}'", display));
            }
            if path.exists() {
                return Err(format!("file '{}' already exists", display));
            }
            let content = match kind {
                CreateKind::Pair => format!("#include \"{header_rel}\"\n"),
                CreateKind::Source => String::new(),
                CreateKind::Header => unreachable!(),
            };
            planned.push(PlannedFile {
                path,
                display,
                content,
            });
        }
    }

    for file in &planned {
        if let Some(parent) = file.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {}", parent.display(), e))?;
        }
        write_file(&file.path, &file.content)?;
        status("Creating", &file.display);
    }

    Ok(())
}

fn resolve_target_dir(project_root: &Path, configured: &[String], default_dir: &str) -> PathBuf {
    let entry = configured
        .first()
        .map(String::as_str)
        .unwrap_or(default_dir);
    let path = project_root.join(entry);
    if path.is_file() {
        path.parent().unwrap_or(project_root).to_path_buf()
    } else {
        path
    }
}

fn normalize_module_stem(raw: &str, kind: CreateKind) -> Result<String, String> {
    if raw.is_empty() {
        return Err("file name cannot be empty".to_string());
    }
    if raw.ends_with('/') || raw.ends_with('\\') {
        return Err(format!("invalid file name '{}': missing filename after separator", raw));
    }

    let path = Path::new(raw);
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "invalid file name '{}': path must be relative to project directories",
                    raw
                ));
            }
            Component::ParentDir => {
                return Err(format!(
                    "invalid file name '{}': path cannot contain '..'",
                    raw
                ));
            }
            Component::CurDir => {}
            Component::Normal(os_str) => {
                let s = os_str
                    .to_str()
                    .ok_or_else(|| format!("invalid file name '{}': non-UTF-8 path", raw))?;
                if s.is_empty()
                    || !s
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
                {
                    return Err(format!(
                        "invalid file name '{}': use letters, digits, '-', '_' or '.'",
                        raw
                    ));
                }
                parts.push(s.to_string());
            }
        }
    }

    let Some(last) = parts.last_mut() else {
        return Err(format!("invalid file name '{}'", raw));
    };

    match kind {
        CreateKind::Source => {
            if let Some(stem) = last.strip_suffix(".c") {
                *last = stem.to_string();
            } else if last.ends_with(".h") {
                return Err(format!(
                    "invalid file name '{}' for `cpm c`: expected a .c file name, not '.h'",
                    raw
                ));
            }
        }
        CreateKind::Header => {
            if let Some(stem) = last.strip_suffix(".h") {
                *last = stem.to_string();
            } else if last.ends_with(".c") {
                return Err(format!(
                    "invalid file name '{}' for `cpm h`: expected a .h file name, not '.c'",
                    raw
                ));
            }
        }
        CreateKind::Pair => {
            if let Some(stem) = last.strip_suffix(".c").or_else(|| last.strip_suffix(".h")) {
                *last = stem.to_string();
            }
        }
    }

    if last.is_empty() || last == "." || last == ".." {
        return Err(format!("invalid file name '{}': empty file stem", raw));
    }

    Ok(parts.join("/"))
}

fn make_header_guard(project_name: &str, rel_stem: &str) -> String {
    let prefix = sanitize_c_ident(project_name).to_ascii_uppercase();
    let stem = sanitize_c_ident(rel_stem).to_ascii_uppercase();
    format!("{prefix}_{stem}_H")
}

fn render_header(guard: &str) -> String {
    format!("#ifndef {guard}\n#define {guard}\n\n#endif /* {guard} */\n")
}

fn relative_path_display(project_root: &Path, path: &Path) -> String {
    path.strip_prefix(project_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_project(name: &str) -> (PathBuf, Config) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "cpm_test_{}_{}_{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        let cfg = Config::default_with_name(name.to_string(), ProjectType::Bin);
        (dir, cfg)
    }

    #[test]
    fn creates_pair_with_include_and_project_guard() {
        let (root, cfg) = make_temp_project("my-app");
        cmd_create(&root, &cfg, CreateKind::Pair, &["utils".to_string()]).unwrap();

        let h = fs::read_to_string(root.join("include/utils.h")).unwrap();
        let c = fs::read_to_string(root.join("src/utils.c")).unwrap();
        assert_eq!(
            h,
            "#ifndef MY_APP_UTILS_H\n#define MY_APP_UTILS_H\n\n#endif /* MY_APP_UTILS_H */\n"
        );
        assert_eq!(c, "#include \"utils.h\"\n");

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn creates_nested_pair_and_strips_extension() {
        let (root, cfg) = make_temp_project("demo");
        cmd_create(&root, &cfg, CreateKind::Pair, &["net/http.c".to_string()]).unwrap();

        let h = fs::read_to_string(root.join("include/net/http.h")).unwrap();
        let c = fs::read_to_string(root.join("src/net/http.c")).unwrap();
        assert_eq!(
            h,
            "#ifndef DEMO_NET_HTTP_H\n#define DEMO_NET_HTTP_H\n\n#endif /* DEMO_NET_HTTP_H */\n"
        );
        assert_eq!(c, "#include \"net/http.h\"\n");

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn creates_source_only_and_header_only() {
        let (root, cfg) = make_temp_project("demo");
        cmd_create(&root, &cfg, CreateKind::Source, &["scratch.c".to_string()]).unwrap();
        cmd_create(&root, &cfg, CreateKind::Header, &["types.h".to_string()]).unwrap();

        assert!(root.join("src/scratch.c").exists());
        assert!(!root.join("include/scratch.h").exists());
        assert_eq!(fs::read_to_string(root.join("src/scratch.c")).unwrap(), "");

        assert!(root.join("include/types.h").exists());
        assert!(!root.join("src/types.c").exists());
        assert_eq!(
            fs::read_to_string(root.join("include/types.h")).unwrap(),
            "#ifndef DEMO_TYPES_H\n#define DEMO_TYPES_H\n\n#endif /* DEMO_TYPES_H */\n"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuses_overwrite_and_leaves_pair_untouched() {
        let (root, cfg) = make_temp_project("demo");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/foo.c"), "// existing\n").unwrap();

        let err = cmd_create(&root, &cfg, CreateKind::Pair, &["foo".to_string()]).unwrap_err();
        assert!(err.contains("already exists"));
        assert!(!root.join("include/foo.h").exists());
        assert_eq!(
            fs::read_to_string(root.join("src/foo.c")).unwrap(),
            "// existing\n"
        );

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn respects_custom_src_and_include_dirs() {
        let (root, mut cfg) = make_temp_project("custom");
        cfg.build.src = vec!["sources".to_string()];
        cfg.build.include = vec!["headers".to_string()];

        cmd_create(&root, &cfg, CreateKind::Pair, &["lexer".to_string()]).unwrap();
        assert!(root.join("headers/lexer.h").exists());
        assert!(root.join("sources/lexer.c").exists());

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn rejects_invalid_names_and_wrong_extensions() {
        assert!(normalize_module_stem("", CreateKind::Pair).is_err());
        assert!(normalize_module_stem("/abs/foo", CreateKind::Pair).is_err());
        assert!(normalize_module_stem("../escape", CreateKind::Pair).is_err());
        assert!(normalize_module_stem("dir/", CreateKind::Pair).is_err());
        assert!(normalize_module_stem("foo.h", CreateKind::Source).is_err());
        assert!(normalize_module_stem("foo.c", CreateKind::Header).is_err());
        assert!(normalize_module_stem(".c", CreateKind::Source).is_err());
        assert!(normalize_module_stem("a b", CreateKind::Pair).is_err());
    }

    #[test]
    fn rejects_duplicate_targets_in_same_command() {
        let (root, cfg) = make_temp_project("demo");
        let err = cmd_create(
            &root,
            &cfg,
            CreateKind::Pair,
            &["foo".to_string(), "foo.c".to_string()],
        )
        .unwrap_err();
        assert!(err.contains("duplicate"));
        assert!(!root.join("include/foo.h").exists());
        assert!(!root.join("src/foo.c").exists());

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn header_guard_format() {
        assert_eq!(make_header_guard("my-app", "utils"), "MY_APP_UTILS_H");
        assert_eq!(make_header_guard("my_app", "net/http"), "MY_APP_NET_HTTP_H");
        assert_eq!(make_header_guard("demo", "foo.v2"), "DEMO_FOO_V2_H");
    }
}
