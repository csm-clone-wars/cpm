use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::config::{
    CONFIG_FILE_NAME, Config, ProjectType, escape_toml_string, load_config, parse_quoted_string,
    strip_comment,
};
use crate::util::{status, warning};

pub const LOCK_FILE_NAME: &str = "cpm.lock";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSpec {
    pub module: String,
    pub git_url: String,
    pub git_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockEntry {
    pub url: String,
    pub git_ref: String,
    pub commit: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedDep {
    pub module: String,
    pub commit: String,
    pub path: PathBuf,
    pub config: Config,
    pub include_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct FetchedDep {
    module: String,
    git_url: String,
    git_ref: String,
    commit: String,
    path: PathBuf,
    config: Config,
}

pub fn cmd_get(
    project_root: &Path,
    config: &Config,
    spec_opt: Option<&str>,
) -> Result<(), String> {
    if let Some(raw_spec) = spec_opt {
        let spec = parse_repo_spec(raw_spec)?;
        let cache_dir = resolve_cache_dir()?;
        let force_update = !matches!(spec.git_ref.as_deref(), Some(r) if is_full_commit_sha(r));

        let fetched = ensure_fetched(&cache_dir, &spec, None, force_update)?;
        let toml_version = fetched.git_ref.clone();

        let manifest_path = project_root.join(CONFIG_FILE_NAME);
        let original = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read '{}': {}", manifest_path.display(), e))?;
        let updated = upsert_dependency_in_toml(&original, &fetched.module, &toml_version);
        fs::write(&manifest_path, &updated)
            .map_err(|e| format!("failed to write '{}': {}", manifest_path.display(), e))?;

        let new_config = load_config(project_root)?;
        let mut overrides = HashMap::new();
        overrides.insert(fetched.module.clone(), fetched.clone());
        resolve_all_deps_with_overrides(project_root, &new_config, &overrides)?;

        status(
            "Added",
            &format!(
                "{}@{} ({})",
                fetched.module,
                fetched.git_ref,
                short_commit(&fetched.commit)
            ),
        );
        Ok(())
    } else {
        if config.dependencies.is_empty() {
            status("Dependencies", "none declared in `cpm.toml`");
            return Ok(());
        }
        let resolved = resolve_all_deps(project_root, config)?;
        status(
            "Downloaded",
            &format!("{} dependency package(s)", resolved.len()),
        );
        Ok(())
    }
}

pub fn cmd_remove(project_root: &Path, config: &Config, raw_spec: &str) -> Result<(), String> {
    let trimmed = raw_spec.trim();
    if trimmed.is_empty() {
        return Err("repository specification cannot be empty".to_string());
    }

    let target_key = find_dependency_key(config, trimmed)?;

    let manifest_path = project_root.join(CONFIG_FILE_NAME);
    let original = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read '{}': {}", manifest_path.display(), e))?;
    let updated = remove_dependency_from_toml(&original, &target_key);
    fs::write(&manifest_path, &updated)
        .map_err(|e| format!("failed to write '{}': {}", manifest_path.display(), e))?;

    let new_config = load_config(project_root)?;
    if new_config.dependencies.is_empty() {
        let lock_path = project_root.join(LOCK_FILE_NAME);
        if lock_path.exists() {
            fs::remove_file(&lock_path)
                .map_err(|e| format!("failed to remove '{}': {}", lock_path.display(), e))?;
        }
    } else {
        resolve_all_deps(project_root, &new_config)?;
    }

    status("Removed", &target_key);
    Ok(())
}

fn find_dependency_key(config: &Config, raw_spec: &str) -> Result<String, String> {
    if config.dependencies.contains_key(raw_spec) {
        return Ok(raw_spec.to_string());
    }

    if let Ok((repo_part, _)) = split_repo_and_ref(raw_spec) {
        if config.dependencies.contains_key(repo_part) {
            return Ok(repo_part.to_string());
        }
        if let Ok((canon_mod, _)) = normalize_repo_url(repo_part) {
            if config.dependencies.contains_key(&canon_mod) {
                return Ok(canon_mod);
            }
            for existing_key in config.dependencies.keys() {
                if let Ok((existing_canon, _)) = normalize_repo_url(existing_key) {
                    if existing_canon == canon_mod {
                        return Ok(existing_key.clone());
                    }
                }
            }
        }
    }

    Err(format!(
        "dependency '{}' is not listed in [dependencies] in '{}'",
        raw_spec, CONFIG_FILE_NAME
    ))
}

pub fn resolve_all_deps(
    project_root: &Path,
    root_config: &Config,
) -> Result<Vec<ResolvedDep>, String> {
    resolve_all_deps_with_overrides(project_root, root_config, &HashMap::new())
}

fn resolve_all_deps_with_overrides(
    project_root: &Path,
    root_config: &Config,
    overrides: &HashMap<String, FetchedDep>,
) -> Result<Vec<ResolvedDep>, String> {
    if root_config.dependencies.is_empty() {
        return Ok(Vec::new());
    }

    let cache_dir = resolve_cache_dir()?;
    let old_lock = load_lockfile(project_root)?;
    let mut new_lock: BTreeMap<String, LockEntry> = BTreeMap::new();

    let mut visited: HashSet<String> = HashSet::new();
    let mut visiting: Vec<String> = Vec::new();
    let mut resolved_refs: HashMap<String, String> = HashMap::new();
    let mut post_order: Vec<ResolvedDep> = Vec::new();

    for (module, version) in &root_config.dependencies {
        resolve_recursive(
            &cache_dir,
            root_config,
            &old_lock,
            &mut new_lock,
            overrides,
            module,
            version,
            &mut visited,
            &mut visiting,
            &mut resolved_refs,
            &mut post_order,
        )?;
    }

    let lock_path = project_root.join(LOCK_FILE_NAME);
    if old_lock != new_lock || !lock_path.exists() {
        save_lockfile(project_root, &new_lock)?;
    }

    post_order.reverse();
    Ok(post_order)
}

#[allow(clippy::too_many_arguments)]
fn resolve_recursive(
    cache_dir: &Path,
    root_config: &Config,
    old_lock: &BTreeMap<String, LockEntry>,
    new_lock: &mut BTreeMap<String, LockEntry>,
    overrides: &HashMap<String, FetchedDep>,
    module: &str,
    version: &str,
    visited: &mut HashSet<String>,
    visiting: &mut Vec<String>,
    resolved_refs: &mut HashMap<String, String>,
    post_order: &mut Vec<ResolvedDep>,
) -> Result<(), String> {
    let spec = repo_spec_from_config(module, version)?;
    let effective_version = root_config
        .dependencies
        .get(&spec.module)
        .map(String::as_str)
        .unwrap_or(version);
    let effective_spec = repo_spec_from_config(&spec.module, effective_version)?;

    if visiting.iter().any(|m| m == &effective_spec.module) {
        let mut chain = visiting.clone();
        chain.push(effective_spec.module);
        return Err(format!("circular dependency detected: {}", chain.join(" -> ")));
    }

    if visited.contains(&effective_spec.module) {
        if let Some(prev_ref) = resolved_refs.get(&effective_spec.module) {
            if prev_ref != effective_version {
                warning(&format!(
                    "dependency '{}' requested at '{}' and '{}'; using '{}'",
                    effective_spec.module, prev_ref, effective_version, prev_ref
                ));
            }
        }
        return Ok(());
    }

    let locked_commit = old_lock.get(&effective_spec.module).and_then(|entry| {
        let wanted_ref = effective_spec.git_ref.as_deref().unwrap_or("HEAD");
        if entry.git_ref == wanted_ref && entry.url == effective_spec.git_url {
            Some(entry.commit.as_str())
        } else {
            None
        }
    });

    let fetched = if let Some(ov) = overrides.get(&effective_spec.module) {
        ov.clone()
    } else {
        ensure_fetched(cache_dir, &effective_spec, locked_commit, false)?
    };

    new_lock.insert(
        fetched.module.clone(),
        LockEntry {
            url: fetched.git_url.clone(),
            git_ref: fetched.git_ref.clone(),
            commit: fetched.commit.clone(),
        },
    );
    resolved_refs.insert(fetched.module.clone(), fetched.git_ref.clone());

    visiting.push(fetched.module.clone());
    for (sub_module, sub_version) in &fetched.config.dependencies {
        resolve_recursive(
            cache_dir,
            root_config,
            old_lock,
            new_lock,
            overrides,
            sub_module,
            sub_version,
            visited,
            visiting,
            resolved_refs,
            post_order,
        )?;
    }
    visiting.pop();

    let include_dirs = collect_include_dirs(&fetched.path, &fetched.config);
    visited.insert(fetched.module.clone());
    post_order.push(ResolvedDep {
        module: fetched.module,
        commit: fetched.commit,
        path: fetched.path,
        config: fetched.config,
        include_dirs,
    });
    Ok(())
}

fn collect_include_dirs(dep_root: &Path, dep_config: &Config) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for inc in &dep_config.build.include {
        let p = dep_root.join(inc);
        if p.exists() {
            dirs.push(p);
        } else if dep_config.build.include_explicit {
            warning(&format!(
                "include directory '{}' in dependency '{}' does not exist",
                inc, dep_config.package.name
            ));
        }
    }
    dirs
}

pub fn parse_repo_spec(input: &str) -> Result<RepoSpec, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("repository specification cannot be empty".to_string());
    }

    let (raw_repo, git_ref) = split_repo_and_ref(trimmed)?;
    let (module, git_url) = normalize_repo_url(raw_repo)?;
    Ok(RepoSpec {
        module,
        git_url,
        git_ref,
    })
}

fn repo_spec_from_config(module: &str, version: &str) -> Result<RepoSpec, String> {
    let (canon_module, git_url) = normalize_repo_url(module.trim())?;
    let trimmed_ver = version.trim();
    let git_ref = if trimmed_ver.is_empty() || trimmed_ver == "HEAD" {
        None
    } else {
        Some(trimmed_ver.to_string())
    };
    Ok(RepoSpec {
        module: canon_module,
        git_url,
        git_ref,
    })
}

fn split_repo_and_ref(input: &str) -> Result<(&str, Option<String>), String> {
    let Some(at_pos) = input.rfind('@') else {
        return Ok((input, None));
    };

    let last_slash = input.rfind('/');
    let has_scheme = input.contains("://");
    let last_colon = if has_scheme { None } else { input.rfind(':') };

    let after_slash = match last_slash {
        Some(pos) => at_pos > pos,
        None => true,
    };
    let after_colon = match last_colon {
        Some(pos) => at_pos > pos,
        None => true,
    };

    if after_slash && after_colon {
        let repo = &input[..at_pos];
        let ref_str = &input[at_pos + 1..];
        if repo.is_empty() {
            return Err(format!("missing repository path in '{}'", input));
        }
        if ref_str.is_empty() {
            return Err(format!("empty version/ref after '@' in '{}'", input));
        }
        Ok((repo, Some(ref_str.to_string())))
    } else {
        Ok((input, None))
    }
}

fn normalize_repo_url(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("repository path cannot be empty".to_string());
    }

    if trimmed.starts_with('/') || trimmed.starts_with("./") || trimmed.starts_with("../") {
        return Ok((trimmed.to_string(), trimmed.to_string()));
    }

    if let Some(rest) = trimmed.strip_prefix("https://") {
        if rest.is_empty() {
            return Err(format!("invalid repository URL '{}'", raw));
        }
        if !rest.contains('@') && !rest.contains('?') && !rest.contains('#') {
            let without_git = rest.strip_suffix(".git").unwrap_or(rest).trim_end_matches('/');
            if without_git.contains('/') {
                return Ok((
                    without_git.to_string(),
                    format!("https://{}.git", without_git),
                ));
            }
        }
        return Ok((trimmed.to_string(), trimmed.to_string()));
    }

    if trimmed.starts_with("http://")
        || trimmed.starts_with("ssh://")
        || trimmed.starts_with("git://")
        || trimmed.starts_with("file://")
    {
        return Ok((trimmed.to_string(), trimmed.to_string()));
    }

    // SCP-style SSH URL: git@github.com:user/repo.git
    if let Some(colon_pos) = trimmed.find(':') {
        let before = &trimmed[..colon_pos];
        let after = &trimmed[colon_pos + 1..];
        if before.contains('@') && !before.contains('/') && !after.is_empty() {
            return Ok((trimmed.to_string(), trimmed.to_string()));
        }
    }

    // Go-style shorthand: github.com/user/repo
    let without_git = trimmed
        .strip_suffix(".git")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if let Some(slash_pos) = without_git.find('/') {
        let host = &without_git[..slash_pos];
        let path = &without_git[slash_pos + 1..];
        if !path.is_empty() && (host.contains('.') || host == "localhost" || host.contains(':')) {
            return Ok((
                without_git.to_string(),
                format!("https://{}.git", without_git),
            ));
        }
    }

    Err(format!(
        "invalid repository '{}': expected e.g. 'github.com/user/repo[@ref]', 'https://...', 'git@...', 'file://...', or a local path",
        raw
    ))
}

pub fn resolve_cache_dir() -> Result<PathBuf, String> {
    if let Some(cpm_home) = std::env::var_os("CPM_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(cpm_home).join("pkg"));
    }
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(xdg).join("cpm").join("pkg"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(home).join(".cpm").join("pkg"));
    }
    Err("cannot determine cpm cache directory: set CPM_HOME, XDG_CACHE_HOME, or HOME".to_string())
}

fn cache_checkout_path(cache_dir: &Path, module: &str, commit: &str) -> PathBuf {
    let safe_mod = sanitize_module_for_path(module);
    cache_dir
        .join("src")
        .join(format!("{}@{}", safe_mod, commit))
}

fn sanitize_module_for_path(module: &str) -> String {
    let mut needs_hash = false;
    let mut parts = Vec::new();
    for seg in module.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            needs_hash = true;
            if !seg.is_empty() {
                parts.push("_".to_string());
            }
            continue;
        }
        let mut clean = String::with_capacity(seg.len());
        for ch in seg.chars() {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                clean.push(ch);
            } else {
                clean.push('_');
                needs_hash = true;
            }
        }
        parts.push(clean);
    }
    let joined = parts.join("/");
    if needs_hash {
        let hash = fnv1a_64(module.as_bytes());
        format!("{}-{:016x}", joined, hash)
    } else {
        joined
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn ensure_fetched(
    cache_dir: &Path,
    spec: &RepoSpec,
    locked_commit: Option<&str>,
    force_update: bool,
) -> Result<FetchedDep, String> {
    let display_ref = spec.git_ref.as_deref().unwrap_or("HEAD");

    if !force_update {
        if let Some(commit) = locked_commit {
            let cached = cache_checkout_path(cache_dir, &spec.module, commit);
            if cached.join(CONFIG_FILE_NAME).is_file() {
                let cfg = validate_lib_dep(&cached, &spec.module)?;
                return Ok(FetchedDep {
                    module: spec.module.clone(),
                    git_url: spec.git_url.clone(),
                    git_ref: display_ref.to_string(),
                    commit: commit.to_string(),
                    path: cached,
                    config: cfg,
                });
            }
        }
    }

    if let Some(r) = spec.git_ref.as_deref() {
        if is_full_commit_sha(r) {
            let cached = cache_checkout_path(cache_dir, &spec.module, r);
            if cached.join(CONFIG_FILE_NAME).is_file() {
                let cfg = validate_lib_dep(&cached, &spec.module)?;
                return Ok(FetchedDep {
                    module: spec.module.clone(),
                    git_url: spec.git_url.clone(),
                    git_ref: r.to_string(),
                    commit: r.to_string(),
                    path: cached,
                    config: cfg,
                });
            }
        }
    }

    status(
        "Fetching",
        &format!("{} ({})", spec.module, display_ref),
    );

    let tmp_root = cache_dir.join("tmp");
    fs::create_dir_all(&tmp_root)
        .map_err(|e| format!("failed to create '{}': {}", tmp_root.display(), e))?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = tmp_root.join(format!("{}-{}", std::process::id(), seq));
    if tmp_dir.exists() {
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    let clone_res = clone_into_tmp(&spec.git_url, spec.git_ref.as_deref(), &tmp_dir);
    if let Err(e) = clone_res {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(format!("failed to fetch '{}': {}", spec.module, e));
    }

    let commit = match git_rev_parse_head(&tmp_dir) {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(format!(
                "failed to determine commit for '{}': {}",
                spec.module, e
            ));
        }
    };

    let cfg = match validate_lib_dep(&tmp_dir, &spec.module) {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(e);
        }
    };

    let dest = cache_checkout_path(cache_dir, &spec.module, &commit);
    if dest.exists() {
        let _ = fs::remove_dir_all(&tmp_dir);
    } else {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {}", parent.display(), e))?;
        }
        fs::rename(&tmp_dir, &dest).map_err(|e| {
            let _ = fs::remove_dir_all(&tmp_dir);
            format!(
                "failed to move fetched repository into cache '{}': {}",
                dest.display(),
                e
            )
        })?;
    }

    Ok(FetchedDep {
        module: spec.module.clone(),
        git_url: spec.git_url.clone(),
        git_ref: display_ref.to_string(),
        commit,
        path: dest,
        config: cfg,
    })
}

fn validate_lib_dep(dep_dir: &Path, module: &str) -> Result<Config, String> {
    let manifest = dep_dir.join(CONFIG_FILE_NAME);
    if !manifest.is_file() {
        return Err(format!(
            "repository '{}' is not a cpm project (missing '{}')",
            module, CONFIG_FILE_NAME
        ));
    }
    let cfg = load_config(dep_dir)?;
    if cfg.package.project_type != ProjectType::Lib {
        return Err(format!(
            "dependency '{}' (package '{}') is a binary project, not a library (expected type = \"lib\")",
            module, cfg.package.name
        ));
    }
    Ok(cfg)
}

fn clone_into_tmp(git_url: &str, git_ref: Option<&str>, tmp_dir: &Path) -> Result<(), String> {
    let tmp_str = tmp_dir.to_string_lossy().into_owned();

    match git_ref {
        None => {
            if run_git(&["clone", "--depth", "1", git_url, &tmp_str]).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_dir_all(tmp_dir);
            run_git(&["clone", git_url, &tmp_str])?;
            Ok(())
        }
        Some(r) if is_commit_sha(r) => {
            run_git(&["clone", git_url, &tmp_str])?;
            run_git(&["-C", &tmp_str, "checkout", "--detach", r])?;
            Ok(())
        }
        Some(r) => {
            if run_git(&["clone", "--depth", "1", "--branch", r, git_url, &tmp_str]).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_dir_all(tmp_dir);
            run_git(&["clone", git_url, &tmp_str])?;
            run_git(&["-C", &tmp_str, "checkout", "--detach", r])?;
            Ok(())
        }
    }
}

fn git_rev_parse_head(repo_dir: &Path) -> Result<String, String> {
    let dir_str = repo_dir.to_string_lossy().into_owned();
    let out = run_git(&["-C", &dir_str, "rev-parse", "HEAD"])?;
    let sha = out.trim().to_string();
    if sha.is_empty() {
        return Err("git rev-parse HEAD returned empty output".to_string());
    }
    Ok(sha)
}

fn run_git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("failed to invoke 'git': {} (is git installed and on PATH?)", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(if detail.is_empty() {
            format!("git {} failed", args.first().copied().unwrap_or(""))
        } else {
            detail
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn is_commit_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_full_commit_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn short_commit(commit: &str) -> &str {
    if commit.len() > 12 {
        &commit[..12]
    } else {
        commit
    }
}

pub fn upsert_dependency_in_toml(content: &str, module: &str, version: &str) -> String {
    let new_line = format!(
        "\"{}\" = \"{}\"",
        escape_toml_string(module),
        escape_toml_string(version)
    );

    let has_trailing_newline = content.ends_with('\n');
    let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();

    let mut dep_start: Option<usize> = None;
    let mut dep_end: usize = lines.len();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = strip_comment(line).trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = trimmed[1..trimmed.len() - 1].trim();
            if dep_start.is_some() {
                dep_end = i;
                break;
            }
            if section == "dependencies" {
                dep_start = Some(i);
            }
        }
    }

    if let Some(start) = dep_start {
        for i in (start + 1)..dep_end {
            let trimmed = strip_comment(&lines[i]).trim();
            if let Some(existing_key) = parse_dep_line_key(trimmed) {
                if existing_key == module {
                    lines[i] = new_line;
                    let mut out = lines.join("\n");
                    if has_trailing_newline || !out.is_empty() {
                        out.push('\n');
                    }
                    return out;
                }
            }
        }

        // Insert after the last non-empty line in [dependencies].
        let mut insert_at = dep_end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, new_line);
        let mut out = lines.join("\n");
        if has_trailing_newline || !out.is_empty() {
            out.push('\n');
        }
        out
    } else {
        let mut out = content.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str("[dependencies]\n");
        out.push_str(&new_line);
        out.push('\n');
        out
    }
}

fn parse_dep_line_key(trimmed: &str) -> Option<String> {
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('"') {
        let (k, rest) = parse_quoted_string(trimmed, 0).ok()?;
        if rest.trim_start().starts_with('=') {
            return Some(k);
        }
        return None;
    }
    let eq_pos = trimmed.find('=')?;
    Some(trimmed[..eq_pos].trim().to_string())
}

pub fn remove_dependency_from_toml(content: &str, module: &str) -> String {
    let has_trailing_newline = content.ends_with('\n');
    let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();

    let mut dep_start: Option<usize> = None;
    let mut dep_end: usize = lines.len();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = strip_comment(line).trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = trimmed[1..trimmed.len() - 1].trim();
            if dep_start.is_some() {
                dep_end = i;
                break;
            }
            if section == "dependencies" {
                dep_start = Some(i);
            }
        }
    }

    let Some(start) = dep_start else {
        return content.to_string();
    };

    let mut remove_idx: Option<usize> = None;
    for (i, line) in lines.iter().enumerate().take(dep_end).skip(start + 1) {
        let trimmed = strip_comment(line).trim();
        if parse_dep_line_key(trimmed).as_deref() == Some(module) {
            remove_idx = Some(i);
            break;
        }
    }

    let Some(idx) = remove_idx else {
        return content.to_string();
    };

    lines.remove(idx);
    dep_end -= 1;

    // If [dependencies] now has no keys or comments, remove the empty section header too.
    let section_empty = lines[(start + 1)..dep_end]
        .iter()
        .all(|l| l.trim().is_empty());
    if section_empty {
        let mut drop_start = start;
        if dep_end == lines.len() && drop_start > 0 && lines[drop_start - 1].trim().is_empty() {
            drop_start -= 1;
        }
        lines.drain(drop_start..dep_end);
    }

    let mut out = lines.join("\n");
    if (has_trailing_newline || !out.is_empty()) && !out.is_empty() {
        out.push('\n');
    }
    out
}

pub fn load_lockfile(project_root: &Path) -> Result<BTreeMap<String, LockEntry>, String> {
    let path = project_root.join(LOCK_FILE_NAME);
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read '{}': {}", path.display(), e))?;
    parse_lockfile(&content).map_err(|e| format!("{}: {}", path.display(), e))
}

fn parse_lockfile(content: &str) -> Result<BTreeMap<String, LockEntry>, String> {
    let mut entries: BTreeMap<String, LockEntry> = BTreeMap::new();
    let mut current_mod: Option<String> = None;

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_comment(line).trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('[') {
            if !trimmed.ends_with(']') {
                return Err(format!("line {}: unclosed section header", line_no));
            }
            let header = trimmed[1..trimmed.len() - 1].trim();
            let Some(rest) = header.strip_prefix("dep.") else {
                return Err(format!("line {}: unknown lock section '[{}]'", line_no, header));
            };
            let (module, trailing) = parse_quoted_string(rest.trim(), line_no)?;
            if !trailing.trim().is_empty() {
                return Err(format!("line {}: invalid lock section '[{}]'", line_no, header));
            }
            entries.insert(
                module.clone(),
                LockEntry {
                    url: String::new(),
                    git_ref: String::new(),
                    commit: String::new(),
                },
            );
            current_mod = Some(module);
            continue;
        }

        let Some(ref mod_name) = current_mod else {
            return Err(format!(
                "line {}: key-value pair must appear inside a [dep.\"...\"] section",
                line_no
            ));
        };
        let Some(eq_pos) = trimmed.find('=') else {
            return Err(format!("line {}: expected 'key = value'", line_no));
        };
        let key = trimmed[..eq_pos].trim();
        let val_raw = trimmed[eq_pos + 1..].trim();
        let (val, trailing) = parse_quoted_string(val_raw, line_no)?;
        if !trailing.trim().is_empty() {
            return Err(format!("line {}: unexpected trailing characters", line_no));
        }

        let entry = entries.get_mut(mod_name).unwrap();
        match key {
            "url" => entry.url = val,
            "ref" => entry.git_ref = val,
            "commit" => entry.commit = val,
            other => return Err(format!("line {}: unknown lock key '{}'", line_no, other)),
        }
    }

    Ok(entries)
}

fn save_lockfile(project_root: &Path, entries: &BTreeMap<String, LockEntry>) -> Result<(), String> {
    let path = project_root.join(LOCK_FILE_NAME);
    let mut out = String::from("# This file is automatically generated by cpm.\n");
    for (module, entry) in entries {
        out.push_str(&format!(
            "\n[dep.\"{}\"]\nurl = \"{}\"\nref = \"{}\"\ncommit = \"{}\"\n",
            escape_toml_string(module),
            escape_toml_string(&entry.url),
            escape_toml_string(&entry.git_ref),
            escape_toml_string(&entry.commit),
        ));
    }
    fs::write(&path, out).map_err(|e| format!("failed to write '{}': {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_shorthand_and_refs() {
        let s1 = parse_repo_spec("github.com/user/mymath").unwrap();
        assert_eq!(s1.module, "github.com/user/mymath");
        assert_eq!(s1.git_url, "https://github.com/user/mymath.git");
        assert_eq!(s1.git_ref, None);

        let s2 = parse_repo_spec("github.com/user/mymath.git@v1.2.3").unwrap();
        assert_eq!(s2.module, "github.com/user/mymath");
        assert_eq!(s2.git_url, "https://github.com/user/mymath.git");
        assert_eq!(s2.git_ref.as_deref(), Some("v1.2.3"));
    }

    #[test]
    fn parses_https_ssh_and_file_urls() {
        let s1 = parse_repo_spec("https://github.com/org/libfoo@main").unwrap();
        assert_eq!(s1.module, "github.com/org/libfoo");
        assert_eq!(s1.git_url, "https://github.com/org/libfoo.git");
        assert_eq!(s1.git_ref.as_deref(), Some("main"));

        let s2 = parse_repo_spec("git@github.com:org/libfoo.git").unwrap();
        assert_eq!(s2.module, "git@github.com:org/libfoo.git");
        assert_eq!(s2.git_url, "git@github.com:org/libfoo.git");
        assert_eq!(s2.git_ref, None);

        let s3 = parse_repo_spec("git@github.com:org/libfoo.git@v0.5.0").unwrap();
        assert_eq!(s3.module, "git@github.com:org/libfoo.git");
        assert_eq!(s3.git_url, "git@github.com:org/libfoo.git");
        assert_eq!(s3.git_ref.as_deref(), Some("v0.5.0"));

        let s4 = parse_repo_spec("file:///tmp/my-lib@v1.0.0").unwrap();
        assert_eq!(s4.module, "file:///tmp/my-lib");
        assert_eq!(s4.git_url, "file:///tmp/my-lib");
        assert_eq!(s4.git_ref.as_deref(), Some("v1.0.0"));
    }

    #[test]
    fn upserts_dependencies_preserving_comments_and_sections() {
        let input = r#"[package]
name = "app"
version = "0.1.0"

[build]
std = "c11"
"#;
        let step1 = upsert_dependency_in_toml(input, "github.com/u/a", "v1.0.0");
        assert!(step1.contains("[dependencies]\n\"github.com/u/a\" = \"v1.0.0\"\n"));

        let step2 = upsert_dependency_in_toml(&step1, "github.com/u/b", "main");
        assert!(step2.contains("\"github.com/u/a\" = \"v1.0.0\"\n\"github.com/u/b\" = \"main\"\n"));

        let step3 = upsert_dependency_in_toml(&step2, "github.com/u/a", "v2.0.0");
        assert!(step3.contains("\"github.com/u/a\" = \"v2.0.0\"\n"));
        assert!(!step3.contains("v1.0.0"));
    }

    #[test]
    fn removes_dependencies_and_cleans_empty_section() {
        let input = r#"[package]
name = "app"
version = "0.1.0"

[dependencies]
"github.com/u/a" = "v1.0.0"
"github.com/u/b" = "main"
"#;
        let after_a = remove_dependency_from_toml(input, "github.com/u/a");
        assert!(!after_a.contains("github.com/u/a"));
        assert!(after_a.contains("[dependencies]\n\"github.com/u/b\" = \"main\"\n"));

        let after_b = remove_dependency_from_toml(&after_a, "github.com/u/b");
        assert!(!after_b.contains("[dependencies]"));
        assert!(!after_b.contains("github.com/u/b"));
        assert!(after_b.contains("version = \"0.1.0\"\n"));
    }

    #[test]
    fn lockfile_roundtrip() {
        let mut map = BTreeMap::new();
        map.insert(
            "github.com/u/lib".to_string(),
            LockEntry {
                url: "https://github.com/u/lib.git".to_string(),
                git_ref: "v1.0.0".to_string(),
                commit: "0123456789abcdef0123456789abcdef01234567".to_string(),
            },
        );
        let mut content = String::from("# This file is automatically generated by cpm.\n");
        for (m, e) in &map {
            content.push_str(&format!(
                "\n[dep.\"{}\"]\nurl = \"{}\"\nref = \"{}\"\ncommit = \"{}\"\n",
                m, e.url, e.git_ref, e.commit
            ));
        }
        let parsed = parse_lockfile(&content).unwrap();
        assert_eq!(parsed, map);
    }
}
