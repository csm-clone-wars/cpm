#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateKind {
    Pair,
    Source,
    Header,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    New {
        path: String,
        name: Option<String>,
        lib: bool,
    },
    Init {
        name: Option<String>,
        lib: bool,
    },
    Create {
        kind: CreateKind,
        names: Vec<String>,
    },
    Build(BuildArgs),
    Check(BuildArgs),
    Run {
        build: BuildArgs,
        args: Vec<String>,
    },
    Test(BuildArgs),
    Get {
        repo: Option<String>,
    },
    Remove {
        repo: String,
    },
    Clean,
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildArgs {
    pub release: bool,
    pub verbose: bool,
    pub jobs: Option<usize>,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn print_help() {
    println!(
        "\
cpm {} — a Cargo-like build tool for C (GCC / C11)

USAGE:
    cpm <COMMAND> [OPTIONS]

COMMANDS:
    new <path>      Create a new C project directory
    init            Initialize a C project in the current directory
    ch <name>...    Create matching .c and .h files (with include and guard)
    c <name>...     Create .c source file(s) in src/
    h <name>...     Create .h header file(s) with project-prefixed guard in include/
    build           Compile the current project
    check           Syntax-check the current project without linking
    run             Build and run the current binary project
    test            Compile and run tests in tests/
    get [repo]      Fetch a git cpm library and add it to [dependencies]
    remove <repo>   Remove a dependency from [dependencies] and update cpm.lock
    clean           Remove the build directory
    help            Print this help message

OPTIONS:
    --release       Build with optimizations (-O2 -DNDEBUG)
    -v, --verbose   Show compiler commands being executed
    -j, --jobs <N>  Number of parallel compile jobs
    --lib           Create a static library project (new/init)
    --name <NAME>   Set the package name (new/init)
    -h, --help      Print help information
    -V, --version   Print version information

EXAMPLES:
    cpm new hello
    cd hello && cpm run
    cpm ch utils
    cpm ch net/http
    cpm c scratch
    cpm h types
    cpm build --release
    cpm test
    cpm get github.com/user/mymath@v1.0.0
    cpm remove github.com/user/mymath
    cpm run -- arg1 arg2",
        VERSION
    );
}

pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut iter = args.into_iter();
    let Some(cmd) = iter.next() else {
        return Ok(Command::Help);
    };

    let rest: Vec<String> = iter.collect();

    match cmd.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "new" => parse_new(&rest),
        "init" => parse_init(&rest),
        "ch" => parse_create(&rest, "ch", CreateKind::Pair),
        "c" => parse_create(&rest, "c", CreateKind::Source),
        "h" => parse_create(&rest, "h", CreateKind::Header),
        "build" => Ok(Command::Build(parse_build_args(&rest, false)?.0)),
        "check" => Ok(Command::Check(parse_build_args(&rest, false)?.0)),
        "test" => Ok(Command::Test(parse_build_args(&rest, false)?.0)),
        "get" => parse_get(&rest),
        "remove" => parse_remove(&rest),
        "run" => {
            let (build, args) = parse_build_args(&rest, true)?;
            Ok(Command::Run { build, args })
        }
        "clean" => {
            if let Some(arg) = rest.first() {
                if arg == "-h" || arg == "--help" {
                    return Ok(Command::Help);
                }
                return Err(format!("unexpected argument '{}' for `cpm clean`", arg));
            }
            Ok(Command::Clean)
        }
        other => Err(format!(
            "unknown command '{}'\nRun `cpm --help` for usage.",
            other
        )),
    }
}

fn parse_new(args: &[String]) -> Result<Command, String> {
    let mut path: Option<String> = None;
    let mut name: Option<String> = None;
    let mut lib = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--lib" => lib = true,
            "--name" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("option '--name' requires a value".to_string());
                };
                name = Some(val.clone());
            }
            s if s.starts_with("--name=") => {
                name = Some(s["--name=".len()..].to_string());
            }
            s if s.starts_with('-') => {
                return Err(format!("unknown option '{}' for `cpm new`", s));
            }
            s => {
                if path.is_some() {
                    return Err(format!("unexpected argument '{}' for `cpm new`", s));
                }
                path = Some(s.to_string());
            }
        }
        i += 1;
    }

    let Some(path) = path else {
        return Err("missing required <path> argument for `cpm new`".to_string());
    };

    Ok(Command::New { path, name, lib })
}

fn parse_init(args: &[String]) -> Result<Command, String> {
    let mut name: Option<String> = None;
    let mut lib = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--lib" => lib = true,
            "--name" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("option '--name' requires a value".to_string());
                };
                name = Some(val.clone());
            }
            s if s.starts_with("--name=") => {
                name = Some(s["--name=".len()..].to_string());
            }
            s => {
                return Err(format!("unknown option '{}' for `cpm init`", s));
            }
        }
        i += 1;
    }

    Ok(Command::Init { name, lib })
}

fn parse_create(args: &[String], cmd_name: &str, kind: CreateKind) -> Result<Command, String> {
    let mut names = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            s if s.starts_with('-') => {
                return Err(format!("unknown option '{}' for `cpm {}`", s, cmd_name));
            }
            s => names.push(s.to_string()),
        }
    }
    if names.is_empty() {
        return Err(format!(
            "missing required <name> argument for `cpm {}`",
            cmd_name
        ));
    }
    Ok(Command::Create { kind, names })
}

fn parse_get(args: &[String]) -> Result<Command, String> {
    let mut repo: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            s if s.starts_with('-') => {
                return Err(format!("unknown option '{}' for `cpm get`", s));
            }
            s => {
                if repo.is_some() {
                    return Err(format!("unexpected argument '{}' for `cpm get`", s));
                }
                repo = Some(s.to_string());
            }
        }
    }
    Ok(Command::Get { repo })
}

fn parse_remove(args: &[String]) -> Result<Command, String> {
    let mut repo: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            s if s.starts_with('-') => {
                return Err(format!("unknown option '{}' for `cpm remove`", s));
            }
            s => {
                if repo.is_some() {
                    return Err(format!("unexpected argument '{}' for `cpm remove`", s));
                }
                repo = Some(s.to_string());
            }
        }
    }
    let Some(repo) = repo else {
        return Err("missing required <repo> argument for `cpm remove`".to_string());
    };
    Ok(Command::Remove { repo })
}

fn parse_build_args(args: &[String], allow_passthrough: bool) -> Result<(BuildArgs, Vec<String>), String> {
    let mut opts = BuildArgs::default();
    let mut passthrough = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" if allow_passthrough => {
                passthrough.extend(args[i + 1..].iter().cloned());
                break;
            }
            "--release" => opts.release = true,
            "-v" | "--verbose" => opts.verbose = true,
            "-j" | "--jobs" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("option '--jobs' requires a positive integer".to_string());
                };
                opts.jobs = Some(parse_jobs(val)?);
            }
            s if s.starts_with("--jobs=") => {
                opts.jobs = Some(parse_jobs(&s["--jobs=".len()..])?);
            }
            s if s.starts_with("-j") && s.len() > 2 => {
                opts.jobs = Some(parse_jobs(&s[2..])?);
            }
            s => {
                return Err(format!("unexpected option '{}'", s));
            }
        }
        i += 1;
    }

    Ok((opts, passthrough))
}

fn parse_jobs(val: &str) -> Result<usize, String> {
    let n: usize = val
        .parse()
        .map_err(|_| format!("invalid value '{}' for --jobs (expected positive integer)", val))?;
    if n == 0 {
        return Err("--jobs must be at least 1".to_string());
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_s(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_run_with_passthrough_args() {
        let cmd = parse_args(vec_s(&["run", "--release", "-v", "--", "--flag", "val"])).unwrap();
        assert_eq!(
            cmd,
            Command::Run {
                build: BuildArgs {
                    release: true,
                    verbose: true,
                    jobs: None,
                },
                args: vec_s(&["--flag", "val"]),
            }
        );
    }

    #[test]
    fn parse_new_lib_with_name() {
        let cmd = parse_args(vec_s(&["new", "mylib", "--lib", "--name=custom"])).unwrap();
        assert_eq!(
            cmd,
            Command::New {
                path: "mylib".to_string(),
                name: Some("custom".to_string()),
                lib: true,
            }
        );
    }

    #[test]
    fn parse_build_jobs() {
        let cmd = parse_args(vec_s(&["build", "-j4"])).unwrap();
        assert_eq!(
            cmd,
            Command::Build(BuildArgs {
                release: false,
                verbose: false,
                jobs: Some(4),
            })
        );
    }

    #[test]
    fn parse_get_command() {
        assert_eq!(
            parse_args(vec_s(&["get"])).unwrap(),
            Command::Get { repo: None }
        );
        assert_eq!(
            parse_args(vec_s(&["get", "github.com/user/mymath@v1.0.0"])).unwrap(),
            Command::Get {
                repo: Some("github.com/user/mymath@v1.0.0".to_string())
            }
        );
        assert!(parse_args(vec_s(&["get", "a", "b"])).is_err());
    }

    #[test]
    fn parse_remove_command() {
        assert_eq!(
            parse_args(vec_s(&["remove", "github.com/user/mymath"])).unwrap(),
            Command::Remove {
                repo: "github.com/user/mymath".to_string()
            }
        );
        assert!(parse_args(vec_s(&["remove"])).is_err());
        assert!(parse_args(vec_s(&["remove", "a", "b"])).is_err());
    }

    #[test]
    fn parse_create_commands() {
        assert_eq!(
            parse_args(vec_s(&["ch", "utils"])).unwrap(),
            Command::Create {
                kind: CreateKind::Pair,
                names: vec_s(&["utils"]),
            }
        );
        assert_eq!(
            parse_args(vec_s(&["ch", "net/http", "parser"])).unwrap(),
            Command::Create {
                kind: CreateKind::Pair,
                names: vec_s(&["net/http", "parser"]),
            }
        );
        assert_eq!(
            parse_args(vec_s(&["c", "scratch.c"])).unwrap(),
            Command::Create {
                kind: CreateKind::Source,
                names: vec_s(&["scratch.c"]),
            }
        );
        assert_eq!(
            parse_args(vec_s(&["h", "types.h"])).unwrap(),
            Command::Create {
                kind: CreateKind::Header,
                names: vec_s(&["types.h"]),
            }
        );
        assert_eq!(parse_args(vec_s(&["ch", "--help"])).unwrap(), Command::Help);
        assert_eq!(parse_args(vec_s(&["c", "-h"])).unwrap(), Command::Help);
        assert_eq!(parse_args(vec_s(&["h", "--help"])).unwrap(), Command::Help);
        assert!(parse_args(vec_s(&["ch"])).is_err());
        assert!(parse_args(vec_s(&["c"])).is_err());
        assert!(parse_args(vec_s(&["h"])).is_err());
        assert!(parse_args(vec_s(&["ch", "--unknown"])).is_err());
    }
}
