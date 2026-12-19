# `cpm` Tutorial: A Complete Guide

`cpm` (C Projects Manager) is a Cargo-like build tool for C projects powered by **GCC** and targeting the **C11** standard by default. It has zero external Rust dependencies, a minimal `cpm.toml` configuration file, parallel incremental builds, automatic header dependency tracking, and a built-in test runner.

---

## Table of Contents

1. [Prerequisites & Installation](#1-prerequisites--installation)
2. [Quick Start: Your First C11 Project](#2-quick-start-your-first-c11-project)
3. [Project Layout](#3-project-layout)
4. [All CLI Commands & Options](#4-all-cli-commands--options)
5. [Complete `cpm.toml` Reference](#5-complete-cpmtoml-reference)
6. [Working with Multi-File Projects & Headers](#6-working-with-multi-file-projects--headers)
7. [Writing C11 Code with `cpm`](#7-writing-c11-code-with-cpm)
8. [Passing Command-Line Arguments with `cpm run`](#8-passing-command-line-arguments-with-cpm-run)
9. [Writing and Running Tests with `cpm test`](#9-writing-and-running-tests-with-cpm-test)
10. [Debug vs. Release Builds & Custom Profiles](#10-debug-vs-release-builds--custom-profiles)
11. [Linking System & External Libraries](#11-linking-system--external-libraries)
12. [Building a Static Library (`type = "lib"`)](#12-building-a-static-library-type--lib)
13. [Using a Static Library from a Binary Project](#13-using-a-static-library-from-a-binary-project)
14. [Managing Git Dependencies (`cpm get` & `cpm remove`)](#14-managing-git-dependencies-cpm-get--cpm-remove)
15. [Initializing an Existing C Project (`cpm init`)](#15-initializing-an-existing-c-project-cpm-init)
16. [How Incremental & Parallel Builds Work](#16-how-incremental--parallel-builds-work)
17. [Subdirectory Discovery & Environment Variables](#17-subdirectory-discovery--environment-variables)
18. [Cleaning & Troubleshooting](#18-cleaning--troubleshooting)

---

## 1. Prerequisites & Installation

You need:

- **GCC** (and `ar` from binutils for static libraries)
- **Git** (optional, required only for `cpm get` and git dependencies)
- **Rust / Cargo** (to compile `cpm` itself)

Check that they are available:

```sh
gcc --version
ar --version
cargo --version
```

Build and install `cpm` from the repository root:

```sh
# Option A: build a release binary at target/release/cpm
cargo build --release

# Option B: install `cpm` into ~/.cargo/bin (so it is on your PATH)
cargo install --path .
```

Verify the installation:

```sh
cpm --version
# cpm 0.1.0

cpm --help
```

---

## 2. Quick Start: Your First C11 Project

Create a new binary project:

```sh
cpm new hello
cd hello
```

Output:

```text
    Creating binary (application) `hello` package
```

Build and run it in one step:

```sh
cpm run
```

Output:

```text
   Compiling src/main.c
     Linking build/debug/hello
    Finished `debug [unoptimized + debuginfo]` target(s) in 0.18s
     Running `build/debug/hello`
Hello, world!
```

Run `cpm run` again without changing anything:

```sh
cpm run
```

Because nothing changed, `cpm` skips compiling and linking and runs immediately:

```text
    Finished `debug [unoptimized + debuginfo]` target(s) in 0.00s
     Running `build/debug/hello`
Hello, world!
```

---

## 3. Project Layout

A newly created binary project looks like this:

```text
hello/
├── cpm.toml        # Project configuration
├── .gitignore      # Ignores /build
├── include/        # Header files (.h), automatically passed with -Iinclude
├── src/            # C source files (.c)
│   └── main.c
├── tests/          # Optional — test programs (.c) run by `cpm test`
└── build/          # Created automatically on build (gitignored)
    ├── debug/
    │   ├── .compile_stamp
    │   ├── .link_stamp
    │   ├── obj/
    │   │   └── src/
    │   │       ├── main.o
    │   │       └── main.d
    │   ├── tests/  # Compiled test binaries (when using `cpm test`)
    │   └── hello   # Executable (or lib<name>.a for library projects)
    └── release/
        └── ...
```

A newly created library project (`cpm new mylib --lib`) scaffolds:

```text
mylib/
├── cpm.toml
├── .gitignore
├── include/
│   └── mylib.h     # Header guard + sample `mylib_add(int a, int b)` declaration
└── src/
    └── mylib.c     # Sample implementation including "mylib.h"
```

---

## 4. All CLI Commands & Options

### Commands

| Command | Usage | Purpose |
| --- | --- | --- |
| `new` | `cpm new <path> [--name <NAME>] [--lib]` | Create a new project directory with starter files |
| `init` | `cpm init [--name <NAME>] [--lib]` | Initialize `cpm.toml` and missing starter files in the current directory |
| `ch` | `cpm ch <name>...` | Create matching `.c` and `.h` files (`.c` includes `.h`; `.h` has a project-prefixed guard) |
| `c` | `cpm c <name>...` | Create `.c` source file(s) in the first configured `src` directory |
| `h` | `cpm h <name>...` | Create `.h` header file(s) with a project-prefixed guard in the first configured `include` directory |
| `build` | `cpm build [BUILD_OPTS]` | Compile sources and link executable (or archive static library) |
| `check` | `cpm check [BUILD_OPTS]` | Run `gcc -fsyntax-only` on all sources without linking |
| `run` | `cpm run [BUILD_OPTS] [-- <args>...]` | Build (if needed) and execute a binary project |
| `test` | `cpm test [BUILD_OPTS]` | Compile and run every `.c` file under `tests/` |
| `get` | `cpm get [<repo>[@<ref>]]` | Fetch a git `cpm` library and add it to `[dependencies]` (or sync all with no args) |
| `remove` | `cpm remove <repo>` | Remove a dependency from `[dependencies]` and update/prune `cpm.lock` |
| `clean` | `cpm clean` | Delete the configured `output_dir` (default: `build/`) |
| `help` | `cpm help`, `cpm -h`, `cpm --help` | Print usage information |
| `version` | `cpm version`, `cpm -V`, `cpm --version` | Print version string |

### Build Options (`build`, `check`, `run`, `test`)

| Option | Effect |
| --- | --- |
| `--release` | Use the `release` profile (`-O2 -DNDEBUG` by default) instead of `debug` (`-g -O0`) |
| `-v`, `--verbose` | Print every `gcc` / `ar` command executed, and show test stdout/stderr even when tests pass |
| `-j <N>`, `--jobs <N>`, `--jobs=<N>`, `-j<N>` | Limit parallel compile workers to `N` (must be `>= 1`; defaults to CPU count) |

### Scaffolding Options (`new`, `init`)

| Option | Effect |
| --- | --- |
| `--lib` | Create a static library project (`type = "lib"`) instead of a binary (`type = "bin"`) |
| `--name <NAME>`, `--name=<NAME>` | Override the inferred package name |
| `-h`, `--help` | Print help information |

### Naming Rules

Package names must:
- Be non-empty
- Start with an ASCII letter (`a-z`, `A-Z`) or underscore (`_`)
- Contain only ASCII letters, digits (`0-9`), hyphens (`-`), or underscores (`_`)

For library projects, hyphens in the package name are converted to underscores for the generated C header filename, include guard, and function prefix (for example, `my-lib` generates `include/my_lib.h` with `MY_LIB_H` and `my_lib_add`).

---

## 5. Complete `cpm.toml` Reference

When `cpm new` or `cpm init` creates a project, it writes:

```toml
[package]
name = "hello"
version = "0.1.0"
type = "bin"

[build]
compiler = "gcc"
std = "c11"
src = ["src"]
include = ["include"]
cflags = ["-Wall", "-Wextra"]
ldflags = []
libs = []
output_dir = "build"
```

The smallest valid `cpm.toml` only needs `[package]` with `name` — everything else has defaults:

```toml
[package]
name = "minimal"
```

### Supported Sections and Keys

#### `[package]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `name` | string | *(required)* | Package name and default output binary / library name |
| `version` | string | `"0.1.0"` | Package version |
| `type` | string | `"bin"` | `"bin"` (executable) or `"lib"` (static archive `lib<name>.a`) |
| `entry` | string | `"src/main.c"` for `bin`, none for `lib` | Path to the binary's entry file containing `main()`. Excluded when compiling `tests/` so test files can define their own `main()`. |

#### `[build]`

| Key | Type | Default | Description |
| --- | --- | --- | --- |
| `compiler` | string | `"gcc"` | Compiler executable used for compiling, checking, and linking |
| `std` | string | `"c11"` | Passed as `-std=<std>` (e.g. `"c11"`, `"gnu11"`, `"c17"`, `"c99"`) |
| `src` | string[] | `["src"]` | Source directories (or individual `.c` files) scanned recursively for `.c` files |
| `include` | string[] | `["include"]` | Header directories passed as `-I<dir>`. Default `"include"` is silently skipped if absent; explicitly configured missing directories print a warning. |
| `cflags` | string[] | `["-Wall", "-Wextra"]` | Extra flags passed during compilation and `cpm check` |
| `ldflags` | string[] | `[]` | Extra linker flags placed *after* object files |
| `libs` | string[] | `[]` | Libraries to link (`"m"` becomes `-lm`; `"-lm"` is passed as-is) |
| `output_dir` | string | `"build"` | Root directory for build artifacts and `cpm clean` |

#### `[dependencies]`

Maps git repository specs (quoted when they contain `/`, `.`, or `:`) to a branch, tag, commit SHA, or `"HEAD"`:

```toml
[dependencies]
"github.com/user/mymath" = "v1.0.0"
"github.com/user/utils" = "main"
```

Managed automatically by `cpm get` and `cpm remove`. Resolved exact commits are pinned in `cpm.lock`.

#### `[profile.debug]` and `[profile.release]`

| Key | Type | Default (`debug`) | Default (`release`) | Description |
| --- | --- | --- | --- | --- |
| `cflags` | string[] | `["-g", "-O0"]` | `["-O2", "-DNDEBUG"]` | Profile-specific compiler flags (appended after `[build].cflags`) |
| `ldflags` | string[] | `[]` | `[]` | Profile-specific linker flags (appended after `[build].ldflags`) |

> **Important:** Setting `cflags` or `ldflags` inside `[profile.debug]` or `[profile.release]` **replaces** that profile's default list rather than appending to it. For example, if you customize `[profile.release]` with `cflags = ["-O3"]` and still want `NDEBUG`, write `cflags = ["-O3", "-DNDEBUG"]`.

### `cpm.toml` Syntax Rules

`cpm` uses a clean, strict subset of TOML:

- **Comments:** `#` starts a comment anywhere outside double quotes (both full-line and inline).
- **Strings:** Double-quoted strings supporting escapes `\"`, `\\`, `\n`, `\r`, and `\t`.
- **Arrays:** Single-line or multi-line arrays of strings, with optional trailing commas:
  ```toml
  cflags = [
      "-Wall",
      "-Wextra",
      "-Wpedantic", # trailing comma is allowed
  ]
  ```
- **Strict validation:** Unknown sections, unknown keys, duplicate keys in the same section, wrong value types, and invalid escapes all fail with line-numbered error messages.

---

## 6. Working with Multi-File Projects & Headers

`cpm` recursively finds every `.c` file under every directory listed in `[build].src` (in sorted order). Subdirectories inside `src/` and `include/` work automatically.

### Generating Source & Header Files (`cpm ch`, `cpm c`, `cpm h`)

Scaffold new `.c` and `.h` files quickly from anywhere inside your project:

```sh
cpm ch utils          # creates include/utils.h and src/utils.c
cpm ch net/http parser # creates multiple pairs (nested dirs are created automatically)
cpm c scratch         # creates src/scratch.c only (also accepts scratch.c)
cpm h types           # creates include/types.h only (also accepts types.h)
```

For a project named `my-app`, running `cpm ch net/http` generates:

`include/net/http.h`:

```c
#ifndef MY_APP_NET_HTTP_H
#define MY_APP_NET_HTTP_H

#endif /* MY_APP_NET_HTTP_H */
```

`src/net/http.c`:

```c
#include "net/http.h"
```

Key behaviors:
- **Header guards:** Formatted as `<PROJECT>_<PATH>_H` in uppercase, with non-alphanumeric characters (such as `-`, `/`, and `.`) replaced by `_`.
- **Target directories:** Uses the first entry in `[build].src` and `[build].include` (falling back to `src/` and `include/` if empty, or the parent directory if the first `src` entry points to a file).
- **Safe batch creation:** Validates every argument and checks for duplicates and existing files before writing anything, so a failing `cpm ch` never leaves a half-created pair.
- **Name rules:** Names must be relative paths containing only letters, digits, `-`, `_`, or `.` (no `..`, absolute paths, or trailing slashes). Trailing `.c`/`.h` extensions are stripped automatically where matching; passing `.h` to `cpm c` or `.c` to `cpm h` returns an error.
- **Empty source files:** `cpm c` creates an empty `.c` file with no boilerplate `#include`.

Example layout:

```text
calc/
├── cpm.toml
├── include/
│   └── calc/
│       └── ops.h
└── src/
    ├── main.c
    └── calc/
        └── ops.c
```

`include/calc/ops.h`:

```c
#ifndef CALC_OPS_H
#define CALC_OPS_H

int ops_add(int a, int b);
int ops_mul(int a, int b);

#endif
```

`src/calc/ops.c`:

```c
#include "calc/ops.h"

int ops_add(int a, int b) {
    return a + b;
}

int ops_mul(int a, int b) {
    return a * b;
}
```

`src/main.c`:

```c
#include <stdio.h>
#include "calc/ops.h"

int main(void) {
    printf("3 + 4 = %d\n", ops_add(3, 4));
    printf("3 * 4 = %d\n", ops_mul(3, 4));
    return 0;
}
```

Build and run:

```sh
cpm run
```

Now edit `include/calc/ops.h` (for example, `touch include/calc/ops.h`) and run `cpm build`:

- Both `src/calc/ops.c` and `src/main.c` recompile because GCC's generated `.d` dependency files recorded `include/calc/ops.h` as a dependency of both.
- If you had a third file `src/banner.c` that did *not* include `calc/ops.h`, `cpm` would leave `banner.o` untouched and skip recompiling it.

### Quick Syntax Checking with `cpm check`

Use `cpm check` to validate types and syntax across your project without producing object files or linking:

```sh
cpm check
cpm check --release -v
```

### Custom Entry Point or Extra Source Directories

If your `main()` is not in `src/main.c` or you have extra source/header directories:

```toml
[package]
name = "app"
entry = "src/app.c"

[build]
src = ["src", "third_party"]
include = ["include", "third_party/include"]
```

---

## 7. Writing C11 Code with `cpm`

Every compile and check invocation passes `-std=c11` by default. You can use standard C11 features right away:

```c
#include <stdio.h>
#include <stdalign.h>

_Static_assert(sizeof(int) >= 4, "int must be at least 32 bits");

#define type_name(x) _Generic((x), \
    int: "int",                    \
    double: "double",              \
    default: "other"               \
)

int main(void) {
    int x = 42;
    double y = 3.14;
    printf("x is %s (align %zu)\n", type_name(x), alignof(int));
    printf("y is %s (align %zu)\n", type_name(y), alignof(double));
    return 0;
}
```

To inspect the exact GCC command line, add `-v`:

```sh
cpm build -v
```

```text
   Compiling src/main.c
  gcc -std=c11 -Iinclude -Wall -Wextra -g -O0 -MMD -MP -MF .../build/debug/obj/src/main.d -c .../src/main.c -o .../build/debug/obj/src/main.o
     Linking build/debug/demo
  gcc .../build/debug/obj/src/main.o -o .../build/debug/demo
    Finished `debug [unoptimized + debuginfo]` target(s) in 0.14s
```

If you need POSIX/GNU extensions (such as `clock_gettime` or `strdup`) while staying on C11 semantics, either define a feature test macro in `cflags` or set `std = "gnu11"`:

```toml
[build]
std = "c11"
cflags = ["-Wall", "-Wextra", "-D_POSIX_C_SOURCE=200809L"]
```

---

## 8. Passing Command-Line Arguments with `cpm run`

Everything after `--` is forwarded verbatim to your compiled program, and `cpm` exits with the program's exit code (or `128 + signal` if terminated by a signal on Unix):

```sh
cpm run -- --greeting "hello world" 42
```

Combine with `cpm` flags before `--`:

```sh
cpm run --release -v -- --input data.txt
```

If you run `cpm run` on a `type = "lib"` project, `cpm` stops with an error explaining that a library cannot be executed.

---

## 9. Writing and Running Tests with `cpm test`

Put test programs as `.c` files inside `tests/` (subdirectories are allowed, e.g. `tests/unit/test_ops.c`).

For each test file, `cpm test`:

1. Compiles all project source files **except** the binary entry file (`src/main.c` or `[package].entry`) into `<output_dir>/<profile>/obj/` (incrementally shared with `cpm build`).
2. Compiles the test file together with those project object files, `-I` include directories, `cflags`, `profile.cflags`, `ldflags`, `profile.ldflags`, and `libs` into `<output_dir>/<profile>/tests/<name>`.
3. Executes the test binary and reports `ok` (exit code 0) or `FAILED` (non-zero exit code).

Example `tests/test_ops.c`:

```c
#include <assert.h>
#include <stdio.h>
#include "calc/ops.h"

int main(void) {
    assert(ops_add(2, 3) == 5);
    assert(ops_add(-4, 4) == 0);
    assert(ops_mul(3, 7) == 21);
    puts("all assertions passed");
    return 0;
}
```

Run tests:

```sh
cpm test
```

Output:

```text
   Compiling tests/test_ops.c
     Running tests/test_ops.c
test tests/test_ops.c ... ok

test result: ok. 1 passed; 0 failed
```

Tips:
- On **pass**, captured stdout/stderr is hidden for clean output. Pass `-v` (`cpm test -v`) to print it along with compiler commands.
- On **failure**, captured stdout/stderr is always printed so you can see failed assertions immediately, and `cpm` exits with a non-zero status.
- Run optimized tests with `cpm test --release`.
- Library projects (`type = "lib"`) also support `cpm test` — all library sources are linked into each test binary automatically.

---

## 10. Debug vs. Release Builds & Custom Profiles

By default, `cpm` builds in **debug** mode under `build/debug/`:
- `-g -O0` (debug symbols, no optimizations)

Pass `--release` to build in **release** mode under `build/release/`:
- `-O2 -DNDEBUG` (optimized, `assert()` disabled)

Debug and release builds have completely separate object directories, depfiles, stamps, and output binaries, so switching between them never forces you to rebuild the other.

To customize profiles in `cpm.toml`:

```toml
[profile.debug]
cflags = ["-g", "-O0", "-fsanitize=address,undefined"]
ldflags = ["-fsanitize=address,undefined"]

[profile.release]
cflags = ["-O3", "-march=native", "-DNDEBUG"]
ldflags = ["-flto"]
```

Then run:

```sh
cpm build            # uses [profile.debug]
cpm build --release  # uses [profile.release]
```

> Remember: defining `cflags` or `ldflags` in a profile replaces that profile's default list.

---

## 11. Linking System & External Libraries

Add library names to `[build].libs` (with or without the `-l` prefix):

```toml
[build]
libs = ["m", "pthread"]
```

`cpm` places `-lm -lpthread` **after** the object files during linking, which matches GCC's single-pass linker order:

```text
gcc obj/src/main.o -o build/debug/app -lm -lpthread
```

For libraries in non-standard locations, combine `include`, `ldflags`, and `libs`:

```toml
[build]
include = ["include", "/opt/mylib/include"]
ldflags = ["-L/opt/mylib/lib", "-Wl,-rpath,/opt/mylib/lib"]
libs = ["mylib"]
```

---

## 12. Building a Static Library (`type = "lib"`)

Create a static library project:

```sh
cpm new mymath --lib
cd mymath
```

Generated `cpm.toml`:

```toml
[package]
name = "mymath"
version = "0.1.0"
type = "lib"

[build]
compiler = "gcc"
std = "c11"
src = ["src"]
include = ["include"]
cflags = ["-Wall", "-Wextra"]
ldflags = []
libs = []
output_dir = "build"
```

Build it:

```sh
cpm build -v
```

Output:

```text
   Compiling src/mymath.c
  gcc -std=c11 -Iinclude -Wall -Wextra -g -O0 -MMD -MP -MF .../build/debug/obj/src/mymath.d -c .../src/mymath.c -o .../build/debug/obj/src/mymath.o
   Archiving build/debug/libmymath.a
  ar rcs .../build/debug/libmymath.a .../build/debug/obj/src/mymath.o
    Finished `debug [unoptimized + debuginfo]` target(s) in 0.12s
```

When re-archiving, `cpm` deletes the old `.a` file before running `ar rcs` so deleted source files never leave stale object members inside the archive.

Inspect the archive with `ar`:

```sh
ar t build/debug/libmymath.a
```

---

## 13. Using a Static Library from a Binary Project

Suppose you have two sibling directories:

```text
workspace/
├── mymath/     # type = "lib" -> mymath/build/debug/libmymath.a
└── app/        # type = "bin"
```

Build `mymath` first:

```sh
cd workspace/mymath
cpm build
```

Then configure `workspace/app/cpm.toml`:

```toml
[package]
name = "app"
version = "0.1.0"
type = "bin"

[build]
compiler = "gcc"
std = "c11"
src = ["src"]
include = ["include", "../mymath/include"]
cflags = ["-Wall", "-Wextra"]
ldflags = ["-L../mymath/build/debug"]
libs = ["mymath"]
output_dir = "build"
```

In `workspace/app/src/main.c`:

```c
#include <stdio.h>
#include "mymath.h"

int main(void) {
    printf("%d\n", mymath_add(10, 32));
    return 0;
}
```

Run it:

```sh
cd workspace/app
cpm run
# 42
```

For release builds, point `ldflags` at `../mymath/build/release` inside `[profile.release]` (and `debug` inside `[profile.debug]`):

```toml
[build]
include = ["include", "../mymath/include"]
libs = ["mymath"]

[profile.debug]
cflags = ["-g", "-O0"]
ldflags = ["-L../mymath/build/debug"]

[profile.release]
cflags = ["-O2", "-DNDEBUG"]
ldflags = ["-L../mymath/build/release"]
```

---

## 14. Managing Git Dependencies (`cpm get` & `cpm remove`)

`cpm` can fetch `type = "lib"` packages directly from git repositories (such as GitHub, GitLab, self-hosted git, or local `file://` repos), cache them globally, pin exact commits in `cpm.lock`, and compile/link them automatically.

### Adding a Dependency

```sh
# Fetch latest HEAD from GitHub
cpm get github.com/user/mymath

# Pin to a tag, branch, or commit SHA
cpm get github.com/user/mymath@v1.0.0
cpm get github.com/user/utils@main
cpm get https://github.com/user/foo.git@0123456789ab
```

Supported repository formats:
- Go-style shorthand: `github.com/user/repo[@ref]` (expanded to `https://github.com/user/repo.git`)
- Full URLs: `https://...`, `http://...`, `ssh://...`, `git://...`, `file://...`
- SCP-style SSH: `git@github.com:user/repo.git[@ref]`
- Local paths: `/path/to/repo`, `./repo`, `../repo`

When you run `cpm get <repo>[@<ref>]`:
1. `cpm` clones the repository into the global cache (using `--depth 1` where possible).
2. Verifies the repository contains a `cpm.toml` with `type = "lib"` (binary projects are rejected).
3. Adds or updates the entry under `[dependencies]` in `cpm.toml` (preserving comments and other sections).
4. Recursively resolves any transitive dependencies and writes exact 40-character commit SHAs to `cpm.lock`.

### Syncing Dependencies on a Fresh Machine

Run `cpm get` with no arguments to download all dependencies listed in `cpm.toml` into the global cache (using the commits pinned in `cpm.lock` when present):

```sh
cpm get
```

`cpm build`, `cpm check`, `cpm run`, and `cpm test` also fetch missing dependencies automatically, compile static archives into `<output_dir>/<profile>/deps/<name>-<short_commit>/lib<name>.a`, pass `-I` header directories, and link archives in topological order (dependents before dependencies) along with transitive `ldflags` and `libs`.

Header-only `type = "lib"` repositories (no `.c` files) are supported — their `include/` paths and link flags are propagated without creating an archive.

### Overriding a Transitive Dependency

If a library depends on `corelib@v1.0.0` and your application wants `corelib@v2.0.0`, add it directly to your application:

```sh
cpm get github.com/user/corelib@v2.0.0
```

Direct entries in the root project's `cpm.toml` take precedence over transitive versions.

### Removing a Dependency

```sh
cpm remove github.com/user/mymath
```

`cpm remove`:
- Matches by exact key, canonical module path (e.g. `https://github.com/user/mymath.git` matches `github.com/user/mymath`), or with an optional `@ref` suffix.
- Removes the entry from `[dependencies]` in `cpm.toml` (and removes the `[dependencies]` header itself if no entries or comments remain).
- Re-syncs `cpm.lock` to prune orphaned transitive dependencies, or deletes `cpm.lock` entirely if no dependencies remain.

### Global Cache Location

`cpm` stores fetched repositories in the first set location:

| Variable | Cache Directory |
| --- | --- |
| `CPM_HOME` | `$CPM_HOME/pkg` |
| `XDG_CACHE_HOME` | `$XDG_CACHE_HOME/cpm/pkg` |
| `HOME` | `$HOME/.cpm/pkg` |

---

## 15. Initializing an Existing C Project (`cpm init`)

If you already have a folder containing C code:

```sh
cd my-existing-project
cpm init
```

`cpm init`:
- Fails safely if `cpm.toml` already exists.
- Uses the current directory's name as the package name (or `--name <NAME>`).
- Creates `cpm.toml`, `src/` (if missing), and `include/` (if missing).
- Does **not** overwrite existing `.gitignore`, `src/main.c`, or library starter files.

To initialize as a library:

```sh
cpm init --lib --name my_existing_lib
```

---

## 16. How Incremental & Parallel Builds Work

`cpm` uses three mechanisms to keep rebuilds fast and reliable:

1. **Header dependency tracking (`.d` files):** Every compilation passes `-MMD -MP -MF <obj>.d`. On subsequent builds, `cpm` parses the depfile (handling line continuations and escaped spaces) and recompiles a `.c` file whenever the `.c` file itself or any included header is missing or newer than the `.o` file.
2. **Split compile and link stamps:**
   - `.compile_stamp` records the compiler, `std`, profile, and full compile flags (including `-I` paths). Changing any of these triggers a full recompile.
   - `.link_stamp` records everything in `.compile_stamp` plus `ldflags`, `libs`, project type, package name, and the sorted list of source files. Changing `libs` or `ldflags`, or adding/removing a `.c` file, re-links without unnecessarily recompiling unchanged `.o` files.
3. **Parallel compilation:** By default, `cpm` compiles across all available CPU cores using Rust scoped threads. Compiler output is synchronized per translation unit so diagnostics never interleave. Pass `-j 1` for sequential compilation or `-j N` to cap concurrency.

Object files mirror your source tree under `<output_dir>/<profile>/obj/` (for example, `src/net/http.c` → `build/debug/obj/src/net/http.o`), avoiding filename collisions between directories. Any `..` path component is mapped to `_parent_`.

---

## 17. Subdirectory Discovery & Environment Variables

### Running from Subdirectories

Like Cargo, `cpm` walks upward from your current working directory to find `cpm.toml`. You can run `cpm ch`, `cpm c`, `cpm h`, `cpm build`, `cpm check`, `cpm run`, `cpm test`, `cpm get`, `cpm remove`, or `cpm clean` from `src/`, `include/`, or any nested folder inside your project.

### Disabling Colors

Status output on stderr uses ANSI colors when connected to a terminal. Set `NO_COLOR` to disable colors:

```sh
NO_COLOR=1 cpm build
```

### Customizing the Dependency Cache

Override the global git dependency cache location with `CPM_HOME` (or `XDG_CACHE_HOME`):

```sh
CPM_HOME=/tmp/cpm-cache cpm get github.com/user/mymath@v1.0.0
```

---

## 18. Cleaning & Troubleshooting

### Clean All Build Artifacts

```sh
cpm clean
```

Removes `output_dir` (default: `build/`).

### Common Issues

| Error / Symptom | Cause & Fix |
| --- | --- |
| `could not find 'cpm.toml' in ... or any parent directory` | Run `cpm` inside a project directory, or create one with `cpm new` / `cpm init`. |
| `invalid package name '...'` | Package names must start with a letter or `_` and contain only letters, digits, `-`, or `_`. Use `--name` if the directory name doesn't match (e.g. starts with a digit). |
| `undefined reference to 'sin'` (or similar) | Add the required library to `[build].libs`, e.g. `libs = ["m"]`. |
| `multiple definition of 'main'` during `cpm test` | Your `main()` lives in a file other than `src/main.c`. Set `entry = "path/to/main.c"` in `[package]` so `cpm test` excludes it. |
| `implicit declaration of function ...` (POSIX APIs) | Pure `-std=c11` hides POSIX extensions. Add `"-D_POSIX_C_SOURCE=200809L"` to `cflags`, or set `std = "gnu11"`. |
| `warning: include directory '...' does not exist` | An explicitly listed path in `[build].include` is missing. Create the directory or fix the path in `cpm.toml`. |
| `warning: source path '...' does not exist` | A path in `[build].src` is missing. Create the directory or fix the path in `cpm.toml`. |
| `failed to invoke compiler 'gcc'` | GCC is not installed or not on `PATH`. Install `gcc` or set `[build].compiler` to the full path of your compiler. |
| `failed to invoke 'ar'` | `ar` (from GNU `binutils`) is missing. Install `binutils` to build `type = "lib"` projects. |
| Unexpected flags missing in release/debug | Remember `[profile.debug]` / `[profile.release]` replace defaults rather than appending — include `-g -O0` or `-O2 -DNDEBUG` explicitly if you still want them. |
| `cpm run` fails on a library project | Libraries produce `lib<name>.a`, not an executable. Use `cpm build` or add tests in `tests/` and run `cpm test`. |
| `dependency '...' is a binary project, not a library` | `cpm get` only accepts `type = "lib"` repositories. |
| `failed to invoke 'git'` | Install `git` and ensure it is on `PATH` when fetching git dependencies. |
| `dependency '...' is not listed in [dependencies]` | Check the exact key in `cpm.toml` before running `cpm remove`. |
| `file '...' already exists` | `cpm ch`, `cpm c`, and `cpm h` refuse to overwrite existing files. Pick another name or remove the existing file first. |
| `expected a .c file name, not '.h'` (or vice versa) | Use `cpm h` for headers, `cpm c` for sources, or `cpm ch` to create a matching pair. |

### Debugging a Build

When something looks wrong, run with `-v` to see the exact compiler/linker invocations, or reset state completely:

```sh
cpm clean && cpm build -v
```
