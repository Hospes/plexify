# Setting up Rust for Plexify

This guide installs Rust and explains how the project is built.

## 1. Install Rust

Rust is installed with **rustup**, the official installer and version manager. It brings `rustc` (the compiler) and `cargo` (build tool, test runner and package manager). The default profile also installs `rustfmt` (formatter) and `clippy` (linter).

### Windows

Rust's default Windows target (`msvc`) needs the Microsoft C++ linker and the Windows SDK. They come with Visual Studio.

1. Download `rustup-init.exe` (x64) from <https://www.rust-lang.org/tools/install>.
2. Run it. If Visual Studio is missing, it offers to install the prerequisites. Accept: it installs **Visual Studio Community** with the C++ build tools and the Windows SDK.

   If you prefer to install Visual Studio yourself, do it before step 2. Open the Visual Studio Installer and pick the workload **Desktop development with C++**. Also add the English language pack, so that error messages are in English. The rustup docs also give a winget command:

   ```powershell
   winget install --id Microsoft.VisualStudio.Community --source winget --force --override "--add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.Windows11SDK.28000 --addProductLang En-us"
   ```

   The docs add: "You can replace 'Community' with 'BuildTools' in the above command if you already have a Visual Studio license."

3. When rustup asks for the installation type, keep the default (`1) Proceed with standard installation`).
4. Close the terminal and open a new one, so the new `PATH` is loaded.

### macOS, Linux and WSL

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Keep the default installation, then open a new terminal.

Rust also needs a linker, which a C compiler provides:

- macOS: `xcode-select --install`
- Ubuntu (and WSL Ubuntu): `sudo apt install build-essential`

Rust installs into `~/.cargo/bin`, and the installer adds that folder to `PATH` in your shell's startup files. A script that doesn't read them (for example `wsl … -- bash script.sh`) must load Rust's environment itself:

```bash
. "$HOME/.cargo/env"
```

### Check the install

```powershell
rustc --version
```

```powershell
cargo --version
```

Each prints a version number.

## 2. The project

```text
plexify/
├── Cargo.toml            project file: dependencies and build profiles
├── Cargo.lock            exact dependency versions, committed
├── rust-toolchain.toml   the pinned Rust version
├── build.rs              runs before each build: the version and the built-in TMDB key
├── .cargo/config.toml    build settings: the static C runtime on Windows
├── src/                  the program
├── tests/                tests that use it from outside, unit tests are in src/
└── testdata/             recorded results the tests compare with
```

Cargo builds into `target/`, which git ignores.

### The pinned Rust version

`rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.100.1"
components = ["rustfmt", "clippy"]
profile = "minimal"
```

Every machine and CI job uses the same compiler. When you run `cargo` in the project, this file makes 1.100.1 the active toolchain. If it is not installed yet, rustup installs it (the `RUSTUP_AUTO_INSTALL` setting, on by default). To upgrade Rust, change `channel` in one commit.

### Small release binaries

The end of `Cargo.toml`:

```toml
[profile.release]
opt-level = "z"     # optimize for size
lto = true          # link-time optimization across all crates
codegen-units = 1   # slower build, smaller and faster binary
strip = true        # remove symbols
panic = "abort"     # no unwinding code: a panic ends the program
```

By default the release profile has none of these (`opt-level = 3`, `lto = false`, `strip = "none"`, `panic = "unwind"`). They aim at a small binary, but they also change other things:

- `opt-level = "z"` also turns off loop vectorization.
- `panic = "abort"` ends the program at once on a panic, without cleanup.

Each of them makes the binary smaller (measured on 2026-12-20: 2.64 MB with all of them, 4.41 MB with none, on Windows).

## 3. Build, run, test

| Task | Command |
|---|---|
| Debug build | `cargo build` |
| Run with arguments | `cargo run -- --test <src> <dest>` |
| Release build | `cargo build --release` |
| All tests | `cargo test` |
| Tests whose name contains a text | `cargo test numbered` |
| Lint | `cargo clippy --all-targets` |
| Format | `cargo fmt` |
| Check format only | `cargo fmt --check` |

Binaries:

- Debug: `target/debug/plexify.exe` (Windows) or `target/debug/plexify` (macOS, Linux)
- Release: `target/release/plexify.exe` or `target/release/plexify`

### Release binaries

The release workflow (`.github/workflows/release.yml`) builds them, and CI builds the same ones on every pull request:

- **Windows:** the C runtime is linked statically, set in `.cargo/config.toml`, so the exe doesn't need the Visual C++ Redistributable. Every Windows build uses it, tests included. A `RUSTFLAGS` variable replaces that setting: if you set one, add `-C target-feature=+crt-static` to it.
- **Linux:** a static musl binary, which runs on any Linux. To build one yourself (Ubuntu; `musl-tools` gives `musl-gcc`, which compiles `ring`'s C code):

  ```bash
  sudo apt install musl-tools
  rustup target add x86_64-unknown-linux-musl    # aarch64-unknown-linux-musl on arm64
  cargo build --release --target x86_64-unknown-linux-musl
  ```

  The binary is `target/x86_64-unknown-linux-musl/release/plexify`.

### What the build bakes in

`build.rs` gives the binary:

- **The version**, from `git describe --tags --always`, with `-RC` on a `release/…` branch and `-FEATURE` on a `feature/…` one. The build needs git: it fails without it.
- **The built-in TMDB key**: `TMDB_API_KEY` and `TMDB_API_ACCESS_TOKEN` from the environment, else from `local.properties` in the repository root. A build with none of them has no built-in key; the user then passes their own.

The test build bakes in the same values, but the tests give the command their own. Cargo builds again when that file or a variable changes, but it doesn't notice a file that didn't exist at the last build: after creating one, run `touch build.rs` (PowerShell: `(Get-Item build.rs).LastWriteTime = Get-Date`).

A git worktree made on Windows can't be built from WSL as it is: its `.git` file names a Windows path, which Linux git can't follow. Point git at the worktree's folder first:

```bash
export GIT_DIR=/mnt/d/workspace/plexify/.git/worktrees/<worktree name>
export GIT_WORK_TREE=/mnt/d/workspace/plexify/.claude/worktrees/<worktree name>
```

## 4. IDE

**RustRover** (JetBrains) is free for non-commercial use. Install it from JetBrains Toolbox and open the project's folder.

## 5. Keep Rust up to date

```powershell
rustup update
```

With `rust-toolchain.toml`, the project still uses the pinned version until you change the file.

To remove Rust completely:

```powershell
rustup self uninstall
```

`rustup doc` opens the offline Rust documentation in your browser. Run it outside the project: the pinned toolchain has no documentation (its `minimal` profile leaves it out).

## Sources

- [Install Rust](https://www.rust-lang.org/tools/install)
- [The Rust Book: Installation](https://doc.rust-lang.org/book/ch01-01-installation.html)
- [rustup: Windows MSVC prerequisites](https://rust-lang.github.io/rustup/installation/windows-msvc.html)
- [rustup: profiles](https://rust-lang.github.io/rustup/concepts/profiles.html)
- [rustup: rust-toolchain.toml](https://rust-lang.github.io/rustup/overrides.html)
- [rustup: environment variables](https://rust-lang.github.io/rustup/environment-variables.html)
- [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)
- [Cargo FAQ: Cargo.lock](https://doc.rust-lang.org/cargo/faq.html)
- [RustRover](https://www.jetbrains.com/rust/)
