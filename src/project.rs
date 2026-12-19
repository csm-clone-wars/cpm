use std::fs;
use std::path::Path;

use crate::config::{CONFIG_FILE_NAME, ProjectType, render_default_config};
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
