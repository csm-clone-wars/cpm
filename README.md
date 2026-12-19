# cpm

`cpm` (C Projects Manager) is a Cargo-like build tool for C projects using **GCC** and the **C11** standard by default. Zero external Rust dependencies.

See [TUTORIAL.md](TUTORIAL.md) for a complete walkthrough and reference.

## Features

- Simple `cpm.toml` project configuration file
- Defaults to `gcc` and `-std=c11`
- Incremental parallel builds with automatic header dependency tracking (`-MMD -MP`)
- Supports both binary (`bin`) and static library (`lib`, archived with `ar`) projects
- Debug (`-g -O0`) and release (`-O2 -DNDEBUG`) profiles
- Built-in `check` (`-fsyntax-only`) and `test` runner for `tests/*.c`
- Discovers `cpm.toml` automatically in the current or any parent directory

## Build

```sh
cargo build --release
```

The binary is placed at `target/release/cpm`. You can install it to your Cargo bin directory with:

```sh
cargo install --path .
```

## Quick Start

```sh
cpm new hello
cd hello
cpm run
```

For a static library:

```sh
cpm new mylib --lib
cd mylib
cpm build
```

## Commands

| Command | Description |
| --- | --- |
| `cpm new <path> [--name <name>] [--lib]` | Create a new C project directory |
| `cpm init [--name <name>] [--lib]` | Initialize a project in the current directory |
| `cpm build [--release] [-v] [-j N]` | Compile and link the project |
| `cpm check [--release] [-v] [-j N]` | Syntax-check sources without linking |
| `cpm run [--release] [-v] [-- <args>...]` | Build and run the binary |
| `cpm test [--release] [-v]` | Compile and run tests in `tests/` |
| `cpm clean` | Remove the build output directory |

## Configuration (`cpm.toml`)

```toml
[package]
name = "hello"
version = "0.1.0"
type = "bin"          # "bin" (default) or "lib"
# entry = "src/main.c"

[build]
compiler = "gcc"
std = "c11"
src = ["src"]
include = ["include"]
cflags = ["-Wall", "-Wextra"]
ldflags = []
libs = []             # e.g. ["m", "pthread"] -> -lm -lpthread
output_dir = "build"

# Optional profile overrides:
# [profile.debug]
# cflags = ["-g", "-O0"]
# ldflags = []
#
# [profile.release]
# cflags = ["-O2", "-DNDEBUG"]
# ldflags = []
```

## Development Environment

- OS: Linux Mint
- Rust Toolchain
- GCC Toolchain

## License

MIT
