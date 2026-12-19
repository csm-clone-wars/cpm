mod builder;
mod cli;
mod config;
mod deps;
mod project;
mod util;

use std::process::ExitCode;

use cli::{Command, VERSION, parse_args, print_help};
use config::{find_project_root, load_config};
use util::error;

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(msg) => {
            error(&msg);
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<i32, String> {
    let cmd = parse_args(std::env::args().skip(1))?;
    match cmd {
        Command::Help => {
            print_help();
            Ok(0)
        }
        Command::Version => {
            println!("cpm {}", VERSION);
            Ok(0)
        }
        Command::New { path, name, lib } => {
            project::cmd_new(&path, name.as_deref(), lib)?;
            Ok(0)
        }
        Command::Init { name, lib } => {
            let cwd =
                std::env::current_dir().map_err(|e| format!("failed to get cwd: {}", e))?;
            project::cmd_init(&cwd, name.as_deref(), lib)?;
            Ok(0)
        }
        Command::Create { kind, names } => {
            let (root, cfg) = load_current_project()?;
            project::cmd_create(&root, &cfg, kind, &names)?;
            Ok(0)
        }
        Command::Build(opts) => {
            let (root, cfg) = load_current_project()?;
            builder::cmd_build(&root, &cfg, &opts)?;
            Ok(0)
        }
        Command::Check(opts) => {
            let (root, cfg) = load_current_project()?;
            builder::cmd_check(&root, &cfg, &opts)?;
            Ok(0)
        }
        Command::Run { build, args } => {
            let (root, cfg) = load_current_project()?;
            builder::cmd_run(&root, &cfg, &build, &args)
        }
        Command::Test(opts) => {
            let (root, cfg) = load_current_project()?;
            builder::cmd_test(&root, &cfg, &opts)?;
            Ok(0)
        }
        Command::Get { repo } => {
            let (root, cfg) = load_current_project()?;
            deps::cmd_get(&root, &cfg, repo.as_deref())?;
            Ok(0)
        }
        Command::Remove { repo } => {
            let (root, cfg) = load_current_project()?;
            deps::cmd_remove(&root, &cfg, &repo)?;
            Ok(0)
        }
        Command::Clean => {
            let (root, cfg) = load_current_project()?;
            builder::cmd_clean(&root, &cfg)?;
            Ok(0)
        }
    }
}

fn load_current_project() -> Result<(std::path::PathBuf, config::Config), String> {
    let cwd = std::env::current_dir().map_err(|e| format!("failed to get cwd: {}", e))?;
    let root = find_project_root(&cwd)?;
    let cfg = load_config(&root)?;
    Ok((root, cfg))
}
