# Development
Layout: `apps/desktop` (workspace, crates in `crates/`), `packages/gpui` (vendored GPUI), `docs/` (plan, architecture, design).

```
bun install
bun run setup    # once: downloads the pinned CPython runtime + yt-dlp into apps/desktop/runtime (needs network)
bun run dev      # cargo run -p ytdlpd (debug build; first gpui build takes 10-20 minutes)
bun run check    # cargo check --workspace
cd apps/desktop && cargo test --workspace
```
`bun run setup` writes `runtime/pyo3.cfg`; `.cargo/config.toml` points `PYO3_CONFIG_FILE` at it, and `build.rs` makes libpython findable at run time (Windows: the Python DLLs are copied next to the exe in `target/<profile>/`; macOS/Linux: an rpath into `runtime/`). Re-run it after a `runtime.lock.json` change (`--force` rebuilds).

## Prerequisites
- All: [rustup](https://rustup.rs) (the toolchain in `apps/desktop/rust-toolchain.toml` installs itself), [bun](https://bun.sh), git, tar (bundled with Windows 10+ and macOS/Linux), network for `setup`.
- Windows 10/11: Visual Studio Build Tools (MSVC, "Desktop development with C++") and the Windows 11 SDK. PowerShell or Git Bash.
- macOS 13+ (Apple Silicon or Intel): Xcode Command Line Tools (`xcode-select --install`). Full Xcode is only needed if the Metal shader step asks for it (`sudo xcode-select -s /Applications/Xcode.app`, then `xcodebuild -downloadComponent MetalToolchain`).
- Linux x64/arm64 (Ubuntu/Debian names): `sudo apt install build-essential pkg-config cmake libfontconfig1-dev libfreetype-dev libx11-dev libxcb1-dev libxcursor-dev libxi-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libdbus-1-dev`, plus a Vulkan driver. The linker is the system default; to use mold set `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=mold"`.

## Where things live
Debug builds use `ytdlpd.dev`, release builds `ytdlpd` as the folder name.
| | Windows | macOS | Linux |
|---|---|---|---|
| settings.json | `%APPDATA%\ytdlpd.dev` | `~/Library/Application Support/ytdlpd.dev` | `~/.config/ytdlpd.dev` |
| database, tools, logs (`logs/`) | `%LOCALAPPDATA%\ytdlpd.dev` | `~/Library/Application Support/ytdlpd.dev` | `~/.local/share/ytdlpd.dev` |
| cache | `%LOCALAPPDATA%\ytdlpd.dev\cache` | `~/Library/Caches/ytdlpd.dev` | `~/.cache/ytdlpd.dev` |

`--data-dir <dir>` puts everything under `<dir>/{config,data,cache}` (separate instance, no deep-link registration). A file `portable.txt` beside the exe does the same with `<exe folder>/data`; `--data-dir` wins over it. Log level: `RUST_LOG=ytdlpd=debug,engine=debug bun run dev`.

## Demo scenes and self-test
```
cargo run -p ytdlpd -- --demo downloading      # also: empty, mixed (10k rows), failed, first-run; in-memory data, fake backend
cargo run -p ytdlpd -- --self-test             # headless: starts the embedded Python, prints versions, exit 0 when yt-dlp imports
cargo run -p ytdlpd -- --frame-stats           # frame time log
```

## Troubleshooting
- `PYO3_CONFIG_FILE` / "no such file runtime/pyo3.cfg" or pyo3 build errors: run `bun run setup`. In a git worktree `runtime/` is not shared: run setup there too (or junction/symlink `apps/desktop/runtime`).
- "python runtime not found" at start or `--self-test` fails: setup was skipped or the runtime moved; `bun run setup -- --force`. `YTDLPD_PYTHON_HOME=<dir>` overrides the location.
- Windows `python314.dll` not found when running an exe by hand: copy it from `runtime/x86_64-pc-windows-msvc/python/` next to the exe (cargo run/test do this for you).
- macOS "image not found libpython3.14.dylib": the dev rpath is absolute, so a moved `runtime/` breaks it; run setup again and `cargo clean -p ytdlpd -p engine`.
- Build without Python (fake backend, no setup needed, no real downloads): `cargo run -p ytdlpd --no-default-features`; the `engine` crate itself always needs the runtime, so use `-p ytdlpd` (and `-p state` etc.) instead of `--workspace` without setup.
- Linux `libxkbcommon` / `vulkan` link errors: install the packages above.

## Local release builds
From the repo root (output in `apps/desktop/dist/`):
- Windows x64: `bun run release:win` builds the release exe, stages it with the Python runtime, runs `--self-test` on the staged tree and writes `ytdlpd-<version>-windows-x64-portable.zip` (self-tested again after unpacking) and `ytdlpd-<version>-windows-x64-setup.exe`. The setup is the app's own (`crates/install`), packed from the same stage and checked by unpacking it, so nothing else is needed. A setup built for a local run must have `YTDLPD_SETUP_KIND=test` set, so that it installs "ytdlpd Test" and never meets the installed ytdlpd. On the dev box set `CARGO_TARGET_DIR`, `TMP` and `TEMP` to a non-C: drive first.
- macOS arm64 (run on an Apple Silicon Mac): `bun run release:mac` builds `ytdlpd.app` and `ytdlpd-<version>-macos-arm64.dmg`, ad-hoc signed, and runs `--self-test`. Needs Xcode (command line tools) and bun. Set `CODESIGN_IDENTITY` / `NOTARY_PROFILE` for a signed, notarised build.

The update card swaps files differently on each system: CI runs `cargo test -p state --lib updates::` and `--test updates` on Ubuntu and macOS too, beside the Windows tests.

## The changelog and a release
`CHANGELOG.md` in the repo root is what users read: the app shows it in the "What's new" sheet and the GitHub release opens with it. Before a `vX.Y.Z` tag, give it an entry, newest first, in this format and nothing else:
```
## 1.2.0 - 2027-01-04

### New

- One sentence in a user's words. No code, no links, no commit names.

### Fixed

- One sentence.
```
While the work goes on the date reads `Unreleased`; only a pre-release tag may still have that. The `release` workflow stops when the tag's version (a pre-release: its base version) has no dated entry. The draft release opens with the entry; below it, folded up, stands every `feat`, `fix`, `perf` and untyped or `docs` commit since the last release, then the link GitHub generates. From `apps/desktop`: `bash scripts/release-notes.sh 1.2.0` checks the entry, `bash scripts/release-draft.sh v1.2.0` prints the whole text for an existing tag, `bash scripts/release-notes.test.sh` tests both. The workspace version must have an entry too, or the tests fail.

## Packaging
Per OS, producing the installer (on Windows also the portable zip) in `apps/desktop/dist/`: `pwsh scripts/package-windows.ps1`, `bash scripts/package-macos.sh` (`.app` + dmg, ad-hoc signed; set `CODESIGN_IDENTITY` and `NOTARY_PROFILE` to ship), `bash scripts/package-linux.sh` (AppImage). A `v*` tag builds them all in `.github/workflows/release.yml`. Third-party licenses: `THIRD-PARTY.md` (regenerate with `python scripts/gen-third-party.py`).
