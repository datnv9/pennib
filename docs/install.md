# Install, distribution and uninstall

## What the release is

Each GitHub release has `pennib-<version>-windows-x64.zip` and a `.sha256` file with its checksum. They are built by `.github/workflows/release.yml` (push a tag such as `v0.1.0`, or run the workflow by hand to get a `dev-` build as a workflow artifact). Verify a download with `certutil -hashfile pennib-<version>-windows-x64.zip SHA256` and compare with the `.sha256` file. The zip holds `pennib.exe`, `pennib-web.exe`, the READMEs and `docs\`. The table below describes the files from a `target\release` build (version 0.1.0).

| File | Size | Role | Required |
|---|---|---|---|
| `pennib.exe` | about 38.7 MB | The editor and the whole CLI (`serve`, `preview`, `changes`, `status`, `stop`, menu and PATH commands). The tiny shell handler DLL and a stub exe are embedded inside it (`include_bytes!`). | Yes. The only required file. |
| `pennib_shell.dll` | about 205 KB | Explorer context-menu handler (COM, IExplorerCommand). Built by `crates/pennib-shell`. | No. Already embedded in `pennib.exe`; written to disk only by `--install-menu` on Windows 11. The loose copy in `target\release` is a build by-product. |
| `pennib_menu.exe` | about 100 KB | Do-nothing stub that the sparse package manifest needs as its "Application executable". Embedded in `pennib.exe`; written as `pennib-menu.exe`. | No. Same as above. |
| `pennib-web.exe` | about 10.5 MB | Headless build of the same web server and CLI, no GUI code. Useful on a machine without a desktop session. Also used by integration tests. | No. `pennib.exe` already does everything it does. |
| `crates/pennib/pkg/AppxManifest.xml` | source only | Template for the sparse MSIX identity (Windows 11 top-level menu). Compiled into `pennib.exe` and written next to it at install time. | No (not shipped). |

Answer: the product is a single exe (`pennib.exe`). It is not a set of files you must keep together. There is no installer today.

When you run `pennib --install-menu` on Windows 11, pennib.exe creates a folder `pennib-shell\` next to itself containing `pennib_shell.dll`, `pennib-menu.exe`, `AppxManifest.xml`, `logo.png`, and registers it as a sparse package. Therefore after installing the menu, do not move or delete `pennib.exe` or that folder: run `pennib --uninstall-menu` first.

## Requirements on the target PC

- Windows 10 version 1903 or later, or Windows 11, x64.
- No Visual C++ Redistributable: the C runtime is linked statically (`.cargo/config.toml`, `+crt-static`), so a clean Windows PC is enough.
- Other system DLLs it imports (all part of Windows): d3d11, dxgi, dcomp, dwrite, dwmapi, icuuc, uiautomationcore, comctl32 and similar. A GPU or the Windows software renderer (WARP) with DirectX 11 is needed.
- WebView2 Runtime, only for HTML and Mermaid preview in the desktop app. It is preinstalled on Windows 11 and on current Windows 10 with Microsoft Edge. It is probed on first use, not at startup. Without it, only those previews are unavailable.
- git for the Changes, diff and blame features. Pennib uses, in order: `git.exe` on PATH, `%ProgramFiles%\Git`, `%LOCALAPPDATA%\Programs\Git`, then a portable Git it downloaded itself. Without any, the app (when a repository is opened, or Help > Get Git…) and `pennib setup git` download the official MinGit (version pinned in `crates/pennib-web/src/gitbin.rs`, about 52 MB, SHA-256 checked, fetched with the Windows `curl.exe` and unpacked with `tar.exe`) into `pennib-git\` next to `pennib.exe`, or `%LOCALAPPDATA%\Pennib\git` when that folder is not writable. If the download fails, or with `--winget`, it installs Git for Windows system-wide with winget (Windows asks for admin). `pennib changes` / `pennib serve` in a console ask before downloading; from a script or agent they print the hint instead. `pennib setup git --status` shows which git is used.
- For the Windows 11 top-level right-click entry: Developer Mode turned on (Settings > System > For developers). No admin rights and no certificate are needed.

## Install on another PC (portable copy)

1. Copy `pennib.exe` to a folder you own, for example `C:\Tools\pennib\`.
2. Run `pennib.exe`. It works immediately.
3. Optional, for the right-click entry and a `pennib` command in every terminal:
   ```
   C:\Tools\pennib\pennib.exe --install-menu --add-to-path
   ```
   Open a new terminal afterwards so PATH is re-read. `pennib --status` prints the state of the menu, package identity and PATH; `pennib --path-status` prints the PATH state only.
4. Optional portable mode: create an empty file named `pennib.portable` (or `portable.flag`) next to `pennib.exe`. Settings then live in `pennib-data\` next to the exe instead of `%APPDATA%\Pennib`.

5. Optional, Pennib as the default editor for code and text files: `pennib --associate` (or Help > Default Editor for Code Files…). See "Default editor" below.

No registry or file outside the folder is touched unless you run step 3 or 5.

## Default editor

`pennib --associate` writes, under `HKCU` only (no admin): a ProgID `Pennib.<ext>` per type (open command = this `pennib.exe`), the type's `OpenWithProgids`, `Applications\pennib.exe` and `Software\Pennib\Capabilities` + `RegisteredApplications` (so Settings > Default apps lists Pennib), and the per-user default of each type (an earlier per-user value is saved in `HKCU\Software\Pennib\Previous` and put back by `--unassociate`). The list is `TYPES` in `crates/pennib/src/assoc.rs`.

What double-click does afterwards is Windows' decision, and Pennib does not work around it:
- a type no other app claims opens in Pennib at once;
- a type several apps claim shows Windows' "Select an app" box once (pick Pennib, Always), after which it opens in Pennib;
- a type you already gave to another app (Windows' `UserChoice`) stays with it until you change it in Settings > Apps > Default apps > Pennib (the dialog's "Open Windows Settings" button) or with Open with > Always;
- never taken: scripts whose registered program runs them (.py, .js, .ps1, .sh, .bat, .cmd, .vbs, .reg...) and browser / Excel / database types (.html, .svg, .csv, .db...); Pennib is only added to their Open with list.

`pennib --assoc-status` lists each group. Each double-click starts a new Pennib window. Moving `pennib.exe` breaks the open command: run `pennib --associate` again from the new place (or `--unassociate` first).

## Where data is stored

| Mode | Settings | Web server state files |
|---|---|---|
| Installed (default) | `%APPDATA%\Pennib\settings.ini` | the same data directory when started from the app; the standalone `pennib-web.exe` uses `%LOCALAPPDATA%\Pennib` unless `PENNIB_DATA_DIR` is set (not verified for every launch path) |
| Portable (marker file next to exe) | `<exe folder>\pennib-data\settings.ini` | `<exe folder>\pennib-data\` |

The downloaded Git lives in `pennib-git\` next to the exe (or `%LOCALAPPDATA%\Pennib\git`).

Settings hold window size, sidebar width, theme, file-list columns, blame toggles and search include/exclude. Server state files contain the bearer token and are restricted to your user account. The WebView2 preview uses a temporary data folder.

## Updates

Pennib checks GitHub Releases for a newer version at start-up (at most every 12 hours) and shows "Update X available" in the status bar, with a dialog the first time. Update now downloads the package for your OS, checks its SHA-256 against the release's `.sha256` file, test-runs the new binary, replaces the installed copy (the old files are kept as `.old` until the next start) and restarts. Skip this version silences that version; Help > Check for updates checks on demand; Help > Check for updates automatically turns the start-up check off (also `update_check=0` in settings.ini or the environment variable `PENNIB_NO_UPDATE_CHECK=1`). Nothing is sent except the plain GitHub request.

- Windows: the running exe is renamed aside and the new one copied in (portable copies and installed copies alike).
- Linux: the binaries are replaced atomically when the folder is writable; otherwise Pennib shows the release link instead of failing.
- macOS: `Pennib.app` is swapped as a whole (or the bare binary). The build stays unsigned / not notarized; curl downloads carry no quarantine flag.
- CLI: `pennib update` reports; `pennib update --yes` installs.
- The SHA-256 comes from the same release, so it guards against corrupt downloads, not against a compromised release.

## Uninstall

1. `pennib uninstall` (asks first; `--yes` for scripts) removes everything pennib created or downloaded:
   - the right-click entry (Windows 11 package, `pennib-shell\` and classic keys), the PATH entry and the default-editor file types (`--force`: also a registration owned by another copy);
   - running web servers (stopped);
   - the portable Git (`pennib-git\`, `%LOCALAPPDATA%\Pennib\git`) and the `pennib.portable` / `portable.flag` marker;
   - in `%APPDATA%\Pennib`, `%LOCALAPPDATA%\Pennib` and `pennib-data\`: `settings.ini`, server state files, arm-code files and `audit.log`, then the folder when it is empty. A file pennib did not write is kept and reported;
   - WebView2 temp folders of closed pennib windows.
   Git installed with winget is kept (other programs may use it); the command prints `winget uninstall --id Git.Git -e`. `pennib --purge` and Help > Delete all data do the same without the question.
2. Delete `pennib.exe`. Nothing else is left.

`pennib --uninstall-menu` alone removes only the right-click entry, the PATH entry and the file types.

Individual pieces: `pennib --remove-path`, `pennib --uninstall-menu`, `pennib --unassociate`. In the app: hamburger menu > Help > Remove right-click menu / Remove from PATH / Delete all data.

## Build from source

Requirements: Windows, the Rust toolchain named in `rust-toolchain.toml` (rustup installs it automatically), a C compiler for the bundled SQLite (MSVC build tools), git.

```
cargo build --release --workspace
```

Outputs in `target\release\`: `pennib.exe` (use this), `pennib-web.exe`, `pennib_shell.dll`, `pennib_menu.exe`. `crates/pennib/build.rs` also builds `pennib-shell` in a nested cargo run with `--locked --offline`, so dependencies must already be fetched (run one normal `cargo fetch` or build first). Release profile: fat LTO, one codegen unit, panic abort, symbols stripped.

Optional heavy grammars: `cargo build --release -p pennib --features grammar-sql,grammar-cpp,grammar-csharp`.

Tests: `cargo test --workspace`. The hidden `testhooks` feature (`--features testhooks`) adds scripted UI hooks for E2E tests and is off in release.

## Packaging gaps

Honest list of what does not exist yet:

- No installer (MSI, MSIX, NSIS, winget, scoop). Installation is "unzip, run `pennib --install-menu`".
- The exe is not code-signed. SmartScreen may warn on first run of a downloaded copy.
- No auto-update.
- The exe version is 0.1.1 and no changelog exists.
- `crates/pennib/pkg/AppxManifest.xml` is a sparse-package template for the shell menu only; it is not an app package.
