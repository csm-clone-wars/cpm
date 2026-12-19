use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::cli::BuildArgs;
use crate::config::{Config, ProjectType};
use crate::deps::{ResolvedDep, resolve_all_deps, short_commit};
use crate::util::{collect_c_files, format_command, mtime, status, status_cyan, warning};

struct BuiltDeps {
    archives: Vec<PathBuf>,
    include_dirs: Vec<PathBuf>,
    link_flags: Vec<String>,
}

pub struct BuildResult {
    pub artifact: PathBuf,
}

#[derive(Clone)]
struct CompileUnit {
    source: PathBuf,
    rel_source: PathBuf,
    object: PathBuf,
    depfile: PathBuf,
}

pub fn cmd_build(project_root: &Path, config: &Config, opts: &BuildArgs) -> Result<BuildResult, String> {
    let start = Instant::now();
    let profile_name = if opts.release { "release" } else { "debug" };
    let profile_dir = project_root.join(&config.build.output_dir).join(profile_name);
    let obj_root = profile_dir.join("obj");

    let resolved_deps = resolve_all_deps(project_root, config)?;
    let built_deps = build_dependencies(project_root, config, &profile_dir, &resolved_deps, opts)?;

    let sources = discover_sources(project_root, config, true)?;
    if sources.is_empty() {
        return Err("no C source files (.c) found in configured source directories".to_string());
    }

    let cflags = build_compile_flags(project_root, config, opts.release, &built_deps.include_dirs);
    let mut ldflags = build_link_flags(config, opts.release);
    ldflags.extend(built_deps.link_flags.iter().cloned());
    let compile_stamp = format!(
        "compiler={}\nstd={}\nprofile={}\ncflags={}\n",
        config.build.compiler,
        config.build.std,
        profile_name,
        cflags.join("\x1f")
    );

    let units: Vec<CompileUnit> = sources
        .iter()
        .map(|src| make_compile_unit(project_root, &obj_root, src))
        .collect();

    let artifact = artifact_path(&profile_dir, config);
    let link_stamp = format!(
        "{}ldflags={}\ntype={:?}\nname={}\nsources={}\ndeps={}\n",
        compile_stamp,
        ldflags.join("\x1f"),
        config.package.project_type,
        config.package.name,
        units
            .iter()
            .map(|u| u.rel_source.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\x1f"),
        built_deps
            .archives
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("\x1f")
    );

    fs::create_dir_all(&obj_root)
        .map_err(|e| format!("failed to create '{}': {}", obj_root.display(), e))?;

    let c_stamp_path = profile_dir.join(".compile_stamp");
    let l_stamp_path = profile_dir.join(".link_stamp");
    let force_recompile = fs::read_to_string(&c_stamp_path).ok().as_deref() != Some(&compile_stamp);
    let force_relink =
        force_recompile || fs::read_to_string(&l_stamp_path).ok().as_deref() != Some(&link_stamp);

    let to_compile: Vec<&CompileUnit> = units
        .iter()
        .filter(|u| force_recompile || needs_recompile(project_root, u))
        .collect();

    let recompiled_any = !to_compile.is_empty();
    if recompiled_any {
        compile_units(
            project_root,
            &config.build.compiler,
            &cflags,
            &to_compile,
            opts,
        )?;
        fs::write(&c_stamp_path, &compile_stamp)
            .map_err(|e| format!("failed to write '{}': {}", c_stamp_path.display(), e))?;
    }

    let needs_link =
        force_relink || recompiled_any || needs_relink(&artifact, &units, &built_deps.archives);
    if needs_link {
        link_artifact(
            project_root,
            config,
            &units,
            &built_deps.archives,
            &artifact,
            &ldflags,
            opts.verbose,
        )?;
        fs::write(&l_stamp_path, &link_stamp)
            .map_err(|e| format!("failed to write '{}': {}", l_stamp_path.display(), e))?;
    }

    let elapsed = start.elapsed().as_secs_f64();
    let mode_desc = if opts.release {
        "release [optimized]"
    } else {
        "debug [unoptimized + debuginfo]"
    };
    status(
        "Finished",
        &format!("`{}` target(s) in {:.2}s", mode_desc, elapsed),
    );

    Ok(BuildResult { artifact })
}

pub fn cmd_check(project_root: &Path, config: &Config, opts: &BuildArgs) -> Result<(), String> {
    let start = Instant::now();
    let resolved_deps = resolve_all_deps(project_root, config)?;
    let dep_includes: Vec<PathBuf> = resolved_deps
        .iter()
        .flat_map(|d| d.include_dirs.iter().cloned())
        .collect();

    let sources = discover_sources(project_root, config, true)?;
    if sources.is_empty() {
        return Err("no C source files (.c) found in configured source directories".to_string());
    }

    let cflags = build_compile_flags(project_root, config, opts.release, &dep_includes);
    let jobs = resolve_jobs(opts.jobs, sources.len());
    let next_idx = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());

    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                if failed.load(Ordering::Relaxed) {
                    break;
                }
                let i = next_idx.fetch_add(1, Ordering::Relaxed);
                let Some(src) = sources.get(i) else {
                    break;
                };
                let rel = relative_display(project_root, src);
                status("Checking", &format!("{} ({})", rel, config.build.std));

                let mut args = cflags.clone();
                args.push("-fsyntax-only".to_string());
                args.push(src.to_string_lossy().into_owned());

                if opts.verbose {
                    eprintln!("  {}", format_command(&config.build.compiler, &args));
                }

                match Command::new(&config.build.compiler)
                    .current_dir(project_root)
                    .args(&args)
                    .output()
                {
                    Ok(output) => {
                        if !output.stderr.is_empty() {
                            eprint!("{}", String::from_utf8_lossy(&output.stderr));
                        }
                        if !output.stdout.is_empty() {
                            print!("{}", String::from_utf8_lossy(&output.stdout));
                        }
                        if !output.status.success() {
                            failed.store(true, Ordering::Relaxed);
                            errors
                                .lock()
                                .unwrap()
                                .push(format!("check failed for '{}'", rel));
                        }
                    }
                    Err(e) => {
                        failed.store(true, Ordering::Relaxed);
                        errors.lock().unwrap().push(format!(
                            "failed to invoke compiler '{}': {}",
                            config.build.compiler, e
                        ));
                    }
                }
            });
        }
    });

    if let Some(err) = errors.into_inner().unwrap().into_iter().next() {
        return Err(err);
    }

    let elapsed = start.elapsed().as_secs_f64();
    status("Finished", &format!("check in {:.2}s", elapsed));
    Ok(())
}

pub fn cmd_run(
    project_root: &Path,
    config: &Config,
    opts: &BuildArgs,
    run_args: &[String],
) -> Result<i32, String> {
    if config.package.project_type == ProjectType::Lib {
        return Err(format!(
            "package `{}` is a library, not a binary; cannot execute `cpm run`",
            config.package.name
        ));
    }

    let result = cmd_build(project_root, config, opts)?;
    let display_cmd = if run_args.is_empty() {
        relative_display(project_root, &result.artifact)
    } else {
        format!(
            "{} {}",
            relative_display(project_root, &result.artifact),
            run_args
                .iter()
                .map(|a| crate::util::quote_arg(a))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    status("Running", &format!("`{}`", display_cmd));

    let exit_status = Command::new(&result.artifact)
        .args(run_args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("failed to run '{}': {}", result.artifact.display(), e))?;

    Ok(exit_code_from_status(exit_status))
}

pub fn cmd_test(project_root: &Path, config: &Config, opts: &BuildArgs) -> Result<(), String> {
    let tests_dir = project_root.join("tests");
    let mut test_files = Vec::new();
    collect_c_files(&tests_dir, &mut test_files)?;
    if test_files.is_empty() {
        status("Testing", "0 tests found in `tests/`");
        return Ok(());
    }

    let profile_name = if opts.release { "release" } else { "debug" };
    let profile_dir = project_root.join(&config.build.output_dir).join(profile_name);
    let obj_root = profile_dir.join("obj");
    let tests_out_dir = profile_dir.join("tests");
    fs::create_dir_all(&obj_root)
        .map_err(|e| format!("failed to create '{}': {}", obj_root.display(), e))?;
    fs::create_dir_all(&tests_out_dir)
        .map_err(|e| format!("failed to create '{}': {}", tests_out_dir.display(), e))?;

    let resolved_deps = resolve_all_deps(project_root, config)?;
    let built_deps = build_dependencies(project_root, config, &profile_dir, &resolved_deps, opts)?;

    let cflags = build_compile_flags(project_root, config, opts.release, &built_deps.include_dirs);
    let mut ldflags = build_link_flags(config, opts.release);
    ldflags.extend(built_deps.link_flags.iter().cloned());

    // Compile project sources excluding the binary's entry file (so tests define main()).
    let entry_abs = config.entry_path().map(|e| project_root.join(e));
    let sources = discover_sources(project_root, config, true)?;
    let lib_units: Vec<CompileUnit> = sources
        .iter()
        .filter(|src| {
            let Some(ref entry) = entry_abs else {
                return true;
            };
            !paths_equal(src, entry)
        })
        .map(|src| make_compile_unit(project_root, &obj_root, src))
        .collect();

    let c_stamp_path = profile_dir.join(".compile_stamp");
    let compile_stamp = format!(
        "compiler={}\nstd={}\nprofile={}\ncflags={}\n",
        config.build.compiler,
        config.build.std,
        profile_name,
        cflags.join("\x1f")
    );
    let force_recompile = fs::read_to_string(&c_stamp_path).ok().as_deref() != Some(&compile_stamp);

    let to_compile: Vec<&CompileUnit> = lib_units
        .iter()
        .filter(|u| force_recompile || needs_recompile(project_root, u))
        .collect();
    if !to_compile.is_empty() {
        compile_units(
            project_root,
            &config.build.compiler,
            &cflags,
            &to_compile,
            opts,
        )?;
        fs::write(&c_stamp_path, &compile_stamp)
            .map_err(|e| format!("failed to write '{}': {}", c_stamp_path.display(), e))?;
    }

    let mut passed = 0usize;
    let mut failed = 0usize;

    for test_src in &test_files {
        let rel = test_src.strip_prefix(&tests_dir).unwrap_or(test_src);
        let test_bin = tests_out_dir.join(rel.with_extension(""));
        if let Some(parent) = test_bin.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {}", parent.display(), e))?;
        }

        let rel_display = relative_display(project_root, test_src);
        status_cyan("Compiling", &rel_display);

        let mut args = cflags.clone();
        args.push(test_src.to_string_lossy().into_owned());
        for u in &lib_units {
            args.push(u.object.to_string_lossy().into_owned());
        }
        for archive in &built_deps.archives {
            args.push(archive.to_string_lossy().into_owned());
        }
        args.push("-o".to_string());
        args.push(test_bin.to_string_lossy().into_owned());
        args.extend(ldflags.clone());

        if opts.verbose {
            eprintln!("  {}", format_command(&config.build.compiler, &args));
        }

        let compile_out = Command::new(&config.build.compiler)
            .current_dir(project_root)
            .args(&args)
            .output()
            .map_err(|e| {
                format!(
                    "failed to invoke compiler '{}': {}",
                    config.build.compiler, e
                )
            })?;
        if !compile_out.stderr.is_empty() {
            eprint!("{}", String::from_utf8_lossy(&compile_out.stderr));
        }
        if !compile_out.status.success() {
            return Err(format!("failed to compile test '{}'", rel_display));
        }

        status("Running", &rel_display);
        let run_out = Command::new(&test_bin)
            .current_dir(project_root)
            .output()
            .map_err(|e| format!("failed to run test '{}': {}", test_bin.display(), e))?;

        if run_out.status.success() {
            passed += 1;
            eprintln!("test {} ... ok", rel_display);
            if opts.verbose {
                if !run_out.stdout.is_empty() {
                    print!("{}", String::from_utf8_lossy(&run_out.stdout));
                }
                if !run_out.stderr.is_empty() {
                    eprint!("{}", String::from_utf8_lossy(&run_out.stderr));
                }
            }
        } else {
            failed += 1;
            eprintln!("test {} ... FAILED", rel_display);
            if !run_out.stdout.is_empty() {
                eprint!("{}", String::from_utf8_lossy(&run_out.stdout));
            }
            if !run_out.stderr.is_empty() {
                eprint!("{}", String::from_utf8_lossy(&run_out.stderr));
            }
        }
    }

    let summary = if failed == 0 { "ok" } else { "FAILED" };
    eprintln!(
        "\ntest result: {}. {} passed; {} failed",
        summary, passed, failed
    );
    if failed > 0 {
        return Err(format!("{} test(s) failed", failed));
    }
    Ok(())
}

pub fn cmd_clean(project_root: &Path, config: &Config) -> Result<(), String> {
    let out_dir = project_root.join(&config.build.output_dir);
    if out_dir.exists() {
        fs::remove_dir_all(&out_dir)
            .map_err(|e| format!("failed to remove '{}': {}", out_dir.display(), e))?;
        status("Removed", &format!("`{}`", config.build.output_dir));
    } else {
        status("Clean", "nothing to remove");
    }
    Ok(())
}

fn discover_sources(
    project_root: &Path,
    config: &Config,
    warn_missing: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for src_entry in &config.build.src {
        let path = project_root.join(src_entry);
        if !path.exists() {
            if warn_missing {
                warning(&format!("source path '{}' does not exist", src_entry));
            }
            continue;
        }
        collect_c_files(&path, &mut files)?;
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn build_dependencies(
    project_root: &Path,
    root_config: &Config,
    profile_dir: &Path,
    resolved_deps: &[ResolvedDep],
    opts: &BuildArgs,
) -> Result<BuiltDeps, String> {
    if resolved_deps.is_empty() {
        return Ok(BuiltDeps {
            archives: Vec::new(),
            include_dirs: Vec::new(),
            link_flags: Vec::new(),
        });
    }

    let profile_name = if opts.release { "release" } else { "debug" };
    let deps_dir = profile_dir.join("deps");
    let mut all_include_dirs = Vec::new();
    for dep in resolved_deps {
        for inc in &dep.include_dirs {
            if !all_include_dirs.contains(inc) {
                all_include_dirs.push(inc.clone());
            }
        }
    }

    let mut archives = Vec::new();
    let mut link_flags = Vec::new();

    for dep in resolved_deps {
        link_flags.extend(build_link_flags(&dep.config, opts.release));

        let sources = discover_sources(&dep.path, &dep.config, dep.include_dirs.is_empty())?;
        if sources.is_empty() {
            continue;
        }

        let dep_build_dir = deps_dir.join(format!(
            "{}-{}",
            dep.config.package.name,
            short_commit(&dep.commit)
        ));
        let obj_root = dep_build_dir.join("obj");
        fs::create_dir_all(&obj_root)
            .map_err(|e| format!("failed to create '{}': {}", obj_root.display(), e))?;

        let mut dep_includes = dep.include_dirs.clone();
        for inc in &all_include_dirs {
            if !dep_includes.contains(inc) {
                dep_includes.push(inc.clone());
            }
        }

        let mut cflags = Vec::new();
        cflags.push(format!("-std={}", dep.config.build.std));
        for inc in &dep_includes {
            cflags.push(format!("-I{}", inc.display()));
        }
        cflags.extend(dep.config.build.cflags.iter().cloned());
        cflags.extend(dep.config.profile(opts.release).cflags.iter().cloned());

        let compile_stamp = format!(
            "compiler={}\nstd={}\nprofile={}\ncflags={}\n",
            root_config.build.compiler,
            dep.config.build.std,
            profile_name,
            cflags.join("\x1f")
        );

        let units: Vec<CompileUnit> = sources
            .iter()
            .map(|src| make_compile_unit(&dep.path, &obj_root, src))
            .collect();

        let archive = dep_build_dir.join(format!("lib{}.a", dep.config.package.name));
        let link_stamp = format!(
            "{}name={}\nsources={}\n",
            compile_stamp,
            dep.config.package.name,
            units
                .iter()
                .map(|u| u.rel_source.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\x1f")
        );

        let c_stamp_path = dep_build_dir.join(".compile_stamp");
        let l_stamp_path = dep_build_dir.join(".link_stamp");
        let force_recompile =
            fs::read_to_string(&c_stamp_path).ok().as_deref() != Some(&compile_stamp);
        let force_relink = force_recompile
            || fs::read_to_string(&l_stamp_path).ok().as_deref() != Some(&link_stamp);

        let to_compile: Vec<&CompileUnit> = units
            .iter()
            .filter(|u| force_recompile || needs_recompile(&dep.path, u))
            .collect();

        let recompiled_any = !to_compile.is_empty();
        if recompiled_any {
            compile_units(
                &dep.path,
                &root_config.build.compiler,
                &cflags,
                &to_compile,
                opts,
            )?;
            fs::write(&c_stamp_path, &compile_stamp)
                .map_err(|e| format!("failed to write '{}': {}", c_stamp_path.display(), e))?;
        }

        if force_relink || recompiled_any || needs_relink(&archive, &units, &[]) {
            let rel_out = relative_display(project_root, &archive);
            status("Archiving", &format!("{} ({})", dep.module, rel_out));
            if archive.exists() {
                fs::remove_file(&archive)
                    .map_err(|e| format!("failed to replace '{}': {}", archive.display(), e))?;
            }
            let mut args = vec!["rcs".to_string(), archive.to_string_lossy().into_owned()];
            for u in &units {
                args.push(u.object.to_string_lossy().into_owned());
            }
            if opts.verbose {
                eprintln!("  {}", format_command("ar", &args));
            }
            let out = Command::new("ar")
                .current_dir(project_root)
                .args(&args)
                .output()
                .map_err(|e| format!("failed to invoke 'ar': {}", e))?;
            if !out.stderr.is_empty() {
                eprint!("{}", String::from_utf8_lossy(&out.stderr));
            }
            if !out.status.success() {
                return Err(format!("archiving failed for dependency '{}'", dep.module));
            }
            fs::write(&l_stamp_path, &link_stamp)
                .map_err(|e| format!("failed to write '{}': {}", l_stamp_path.display(), e))?;
        }

        archives.push(archive);
    }

    Ok(BuiltDeps {
        archives,
        include_dirs: all_include_dirs,
        link_flags,
    })
}

fn build_compile_flags(
    project_root: &Path,
    config: &Config,
    release: bool,
    extra_include_dirs: &[PathBuf],
) -> Vec<String> {
    let mut flags = Vec::new();
    flags.push(format!("-std={}", config.build.std));

    for inc in &config.build.include {
        let inc_path = project_root.join(inc);
        if inc_path.exists() {
            flags.push(format!("-I{}", inc));
        } else if config.build.include_explicit {
            warning(&format!("include directory '{}' does not exist", inc));
        }
    }

    for inc in extra_include_dirs {
        flags.push(format!("-I{}", inc.display()));
    }

    flags.extend(config.build.cflags.iter().cloned());
    flags.extend(config.profile(release).cflags.iter().cloned());
    flags
}

fn build_link_flags(config: &Config, release: bool) -> Vec<String> {
    let mut flags = Vec::new();
    flags.extend(config.build.ldflags.iter().cloned());
    flags.extend(config.profile(release).ldflags.iter().cloned());
    for lib in &config.build.libs {
        if lib.starts_with("-l") {
            flags.push(lib.clone());
        } else {
            flags.push(format!("-l{}", lib));
        }
    }
    flags
}

fn make_compile_unit(project_root: &Path, obj_root: &Path, source: &Path) -> CompileUnit {
    let rel_source = source
        .strip_prefix(project_root)
        .unwrap_or(source)
        .to_path_buf();
    let mut sanitized_rel = PathBuf::new();
    for comp in rel_source.components() {
        match comp {
            Component::ParentDir => sanitized_rel.push("_parent_"),
            Component::Normal(p) => sanitized_rel.push(p),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => {}
        }
    }
    let object = obj_root.join(sanitized_rel.with_extension("o"));
    let depfile = obj_root.join(sanitized_rel.with_extension("d"));
    CompileUnit {
        source: source.to_path_buf(),
        rel_source,
        object,
        depfile,
    }
}

fn artifact_path(profile_dir: &Path, config: &Config) -> PathBuf {
    match config.package.project_type {
        ProjectType::Bin => profile_dir.join(&config.package.name),
        ProjectType::Lib => profile_dir.join(format!("lib{}.a", config.package.name)),
    }
}

fn needs_recompile(project_root: &Path, unit: &CompileUnit) -> bool {
    let Some(obj_mtime) = mtime(&unit.object) else {
        return true;
    };
    let Some(src_mtime) = mtime(&unit.source) else {
        return true;
    };
    if src_mtime > obj_mtime {
        return true;
    }
    let Ok(dep_content) = fs::read_to_string(&unit.depfile) else {
        return true;
    };
    for dep in parse_depfile(&dep_content) {
        let dep_path = if Path::new(&dep).is_absolute() {
            PathBuf::from(&dep)
        } else {
            project_root.join(&dep)
        };
        let Some(dep_mtime) = mtime(&dep_path) else {
            return true;
        };
        if dep_mtime > obj_mtime {
            return true;
        }
    }
    false
}

fn needs_relink(artifact: &Path, units: &[CompileUnit], dep_archives: &[PathBuf]) -> bool {
    let Some(out_mtime) = mtime(artifact) else {
        return true;
    };
    for u in units {
        let Some(obj_mtime) = mtime(&u.object) else {
            return true;
        };
        if obj_mtime > out_mtime {
            return true;
        }
    }
    for archive in dep_archives {
        let Some(arch_mtime) = mtime(archive) else {
            return true;
        };
        if arch_mtime > out_mtime {
            return true;
        }
    }
    false
}

fn compile_units(
    project_root: &Path,
    compiler: &str,
    cflags: &[String],
    units: &[&CompileUnit],
    opts: &BuildArgs,
) -> Result<(), String> {
    let jobs = resolve_jobs(opts.jobs, units.len());
    let next_idx = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let out_lock = Mutex::new(());

    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                if failed.load(Ordering::Relaxed) {
                    break;
                }
                let i = next_idx.fetch_add(1, Ordering::Relaxed);
                let Some(unit) = units.get(i) else {
                    break;
                };

                if let Some(parent) = unit.object.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        failed.store(true, Ordering::Relaxed);
                        errors.lock().unwrap().push(format!(
                            "failed to create '{}': {}",
                            parent.display(),
                            e
                        ));
                        break;
                    }
                }

                let mut args = cflags.to_vec();
                args.push("-MMD".to_string());
                args.push("-MP".to_string());
                args.push("-MF".to_string());
                args.push(unit.depfile.to_string_lossy().into_owned());
                args.push("-c".to_string());
                args.push(unit.source.to_string_lossy().into_owned());
                args.push("-o".to_string());
                args.push(unit.object.to_string_lossy().into_owned());

                {
                    let _guard = out_lock.lock().unwrap();
                    status("Compiling", &unit.rel_source.to_string_lossy());
                    if opts.verbose {
                        eprintln!("  {}", format_command(compiler, &args));
                    }
                }

                match Command::new(compiler)
                    .current_dir(project_root)
                    .args(&args)
                    .output()
                {
                    Ok(output) => {
                        let _guard = out_lock.lock().unwrap();
                        if !output.stdout.is_empty() {
                            print!("{}", String::from_utf8_lossy(&output.stdout));
                        }
                        if !output.stderr.is_empty() {
                            eprint!("{}", String::from_utf8_lossy(&output.stderr));
                        }
                        if !output.status.success() {
                            failed.store(true, Ordering::Relaxed);
                            errors.lock().unwrap().push(format!(
                                "compilation failed for '{}'",
                                unit.rel_source.display()
                            ));
                        }
                    }
                    Err(e) => {
                        failed.store(true, Ordering::Relaxed);
                        errors
                            .lock()
                            .unwrap()
                            .push(format!("failed to invoke compiler '{}': {}", compiler, e));
                    }
                }
            });
        }
    });

    if let Some(err) = errors.into_inner().unwrap().into_iter().next() {
        return Err(err);
    }
    Ok(())
}

fn link_artifact(
    project_root: &Path,
    config: &Config,
    units: &[CompileUnit],
    dep_archives: &[PathBuf],
    artifact: &Path,
    ldflags: &[String],
    verbose: bool,
) -> Result<(), String> {
    let rel_out = relative_display(project_root, artifact);
    match config.package.project_type {
        ProjectType::Bin => {
            status("Linking", &rel_out);
            let mut args: Vec<String> = units
                .iter()
                .map(|u| u.object.to_string_lossy().into_owned())
                .collect();
            for archive in dep_archives {
                args.push(archive.to_string_lossy().into_owned());
            }
            args.push("-o".to_string());
            args.push(artifact.to_string_lossy().into_owned());
            args.extend(ldflags.iter().cloned());

            if verbose {
                eprintln!("  {}", format_command(&config.build.compiler, &args));
            }

            let out = Command::new(&config.build.compiler)
                .current_dir(project_root)
                .args(&args)
                .output()
                .map_err(|e| {
                    format!(
                        "failed to invoke linker '{}': {}",
                        config.build.compiler, e
                    )
                })?;
            if !out.stderr.is_empty() {
                eprint!("{}", String::from_utf8_lossy(&out.stderr));
            }
            if !out.status.success() {
                return Err(format!("linking failed for '{}'", rel_out));
            }
        }
        ProjectType::Lib => {
            status("Archiving", &rel_out);
            if artifact.exists() {
                fs::remove_file(artifact)
                    .map_err(|e| format!("failed to replace '{}': {}", artifact.display(), e))?;
            }
            let mut args = vec!["rcs".to_string(), artifact.to_string_lossy().into_owned()];
            for u in units {
                args.push(u.object.to_string_lossy().into_owned());
            }

            if verbose {
                eprintln!("  {}", format_command("ar", &args));
            }

            let out = Command::new("ar")
                .current_dir(project_root)
                .args(&args)
                .output()
                .map_err(|e| format!("failed to invoke 'ar': {}", e))?;
            if !out.stderr.is_empty() {
                eprint!("{}", String::from_utf8_lossy(&out.stderr));
            }
            if !out.status.success() {
                return Err(format!("archiving failed for '{}'", rel_out));
            }
        }
    }
    Ok(())
}

pub fn parse_depfile(content: &str) -> Vec<String> {
    let joined = content.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut deps = Vec::new();
    for line in joined.lines() {
        let Some(colon) = find_dep_colon(line) else {
            continue;
        };
        let rhs = line[colon + 1..].trim();
        if rhs.is_empty() {
            continue;
        }
        let mut current = String::new();
        let mut chars = rhs.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if ch.is_whitespace() {
                if !current.is_empty() {
                    deps.push(std::mem::take(&mut current));
                }
            } else {
                current.push(ch);
            }
        }
        if !current.is_empty() {
            deps.push(current);
        }
    }
    deps
}

fn find_dep_colon(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b':' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn resolve_jobs(requested: Option<usize>, task_count: usize) -> usize {
    let n = requested
        .unwrap_or_else(|| std::thread::available_parallelism().map(|p| p.get()).unwrap_or(1));
    n.max(1).min(task_count.max(1))
}

fn relative_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

#[cfg(unix)]
fn exit_code_from_status(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .unwrap_or_else(|| status.signal().map(|s| 128 + s).unwrap_or(1))
}

#[cfg(not(unix))]
fn exit_code_from_status(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gcc_depfile_with_continuations_and_escaped_spaces() {
        let dep = "\
build/debug/obj/src/main.o: src/main.c \\\n\
 include/foo.h include/my\\ header.h\n\
include/foo.h:\n\
include/my\\ header.h:\n";
        let deps = parse_depfile(dep);
        assert_eq!(
            deps,
            vec!["src/main.c", "include/foo.h", "include/my header.h"]
        );
    }
}
