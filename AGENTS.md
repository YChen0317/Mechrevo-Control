# Mechrevo-Control Agent Guide (GitHub & Cloud Codex)

Repository: `YChen0317/Mechrevo-Control`  
Target Hardware Baseline: 机械革命无界 14 MAX（Dove4 Lunar Lake, Intel Core Ultra 7 256V, BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`, zero OEM App components installed — all 5 OEM apps uninstalled, low-level hardware drivers retained）.

This repository is maintained via **GitHub PRs and Cloud Codex** (with **GitHub Actions `windows-latest` CI** as the authoritative build/test gate and the repo owner performing final real-hardware acceptance on Dove4 Rev05).

---

## 1. Current Production Architecture (`v1.1.0` Hybrid)

| Directory | Component | Stack | Role |
|---|---|---|---|
| `backend/` | `MechrevoCheck.exe` (`MechrevoControl` Windows service) | `.NET Framework 4.8` C# 5.0 | Hardware WMI/ACPI/PDH telemetry, `balanced`/`performance` readback switching, Smart Policy, `DailySmooth` (`LATENCYHINTEPP` backup/restore), `OemWMIEvent` hotkey stream, Named Pipe IPC v1 (`\\.\pipe\Mechrevo.Control.v1`). |
| `tray/` | `MechrevoTray.exe` (resident tray & OSD) | Rust (`std` + Win32 FFI, **0 external crates**) | Resident system tray (`~1.0–1.7 MB` private WS), click-through layered GDI OSD, dedicated `WH_KEYBOARD_LL` Win-key lock thread, IPC hotkey listener, single-instance `--open` forwarding & on-demand launcher for WPF. |
| `frontend/` | `MechrevoControl.exe` (main window & standalone demo) | `.NET Framework 4.8` WPF C# 5.0 | Launched on demand (`--window-only` / auto-detected `HostReady`), exits completely (`0 MB`) when closed; 3-tab Simplified Chinese UI, Wi-Fi/Bluetooth WinRT `Radio` + `wlanapi`, CoreAudio, WMI brightness, display refresh rate, `--demo` mode. |
| `installer/` | `Setup.cmd`/`Setup.ps1`, `Uninstall.cmd`/`Uninstall.ps1`, `InstallerCore.ps1`, `InstallerNative.cs`, `ReleaseFiles.cs` | PowerShell 5.1 + C# 5.0 | Two-stage UAC installer/updater/uninstaller (`0.3.1–0.6.0` / `1.0.0` / `1.1.0` in-place upgrade), 15-file `PayloadManifest.psd1` SHA-256 verification, TxF atomic release publish, `DailySmooth` restore guard before SCM delete. |
| `contracts/v1.json` | IPC v1 schema | JSON | Authoritative contract for `\\.\pipe\Mechrevo.Control.v1`. |
| `rust-proto/` | Read-only Rust backend prototype | Rust (`std` + Win32/COM/PDH FFI, **0 external crates**) | Reference benchmark & starting point for future Rust service rewrite (38/38 unit tests). |
| `Build-Release.ps1` | Unified release & test runner | PowerShell 5.1 | Builds & tests all 4 production suites (**991/991** as of `v1.1.0`) and publishes 3 ZIPs atomically via NTFS TxF. |

---

## 2. Mandatory Hardware Safety Redlines (NEVER VIOLATE)

1. **Phase 4 `KEEP_READ_ONLY` Controls (`writable: false`)**:
   - NEVER enable writes for:
     - `WMDA` (battery charge limit — writing `0` underflows `MICP` to `0xFF`),
     - `WMBE` (charge mode),
     - `STPS` (touchpad write),
     - `SFLS` (Fn lock write),
     - `GKBT` / `SKBT` / `WMBD` / `WMBF` (keyboard backlight read/write mutates EC state),
     - `GWLS` / `SWLS` (firmware Win-key lock write — use session `WH_KEYBOARD_LL` instead),
     - `WMAF` (fan control write).
   - Reference: `docs/research/dove4-aml-controls.md`, `docs/research/dove4-oem-il-controls.md`.
2. **Verified Write Scope & No Auto-Retry**:
   - Hardware power mode writes (`balanced` / `performance`) and `DailySmooth` writes are strictly gated to `VerifiedBios = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05"` and `InteractiveSid`.
   - Every write must be serialized, readback-confirmed from firmware/OS state, and **NEVER auto-retried** on timeout or disconnect. (Read-only `getSnapshot` may retry initial `Busy` within its read budget.)
3. **Named Pipe Security & Contract-First IPC (`contracts/v1.json`)**:
   - Pipe: `\\.\pipe\Mechrevo.Control.v1`, UTF-8 without BOM, LF-terminated JSON Lines (`v: 1`, max request 4096 bytes).
   - Client access rights MUST stay `PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize` (`0x0012019B`) with `TokenImpersonationLevel.Identification` (`SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`).
   - Update `contracts/v1.json` BEFORE wiring any new IPC field, method, capability, or event.
4. **Strict `null` vs `0` & Raw Telemetry Semantics**:
   - `null` means unavailable/unknown (`不可用` / `未知`); `0`, `0.0`, and `false` are valid measurements and must render normally.
   - Keep `fan1Raw`, `fan2Raw`, `ecTempRaw`, `typeCVbusRaw` as raw uncalibrated values.

---

## 3. Build, Compiler & Encoding Constraints

1. **C# 5.0 Strict Compatibility (`.NET Framework 4.8`)**:
   - `backend/`, `frontend/`, and `installer/*.cs` compile with Windows built-in `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe` using `/langversion:5 /utf8output /codepage:65001 /warnaserror+` (**0 warnings**).
   - **Forbidden syntax**: `$""` string interpolation, `?.` / `?[]`, `nameof`, `using var`, expression-bodied members (`=>`), inline `out var`, pattern matching, target-typed `new()`, `record`.
2. **Rust Zero-Crate & Lean PE Discipline (`tray/` & `rust-proto/`)**:
   - Toolchain: `stable-x86_64-pc-windows-gnu` (zero external crates — `Cargo.toml` `[dependencies]` MUST stay empty unless explicitly approved by the user).
   - Must pass with `RUSTFLAGS="-D warnings"`, `cargo test --frozen`, `cargo clippy --all-targets --frozen -- -D warnings`, `cargo fmt --check`.
   - `tray/Build.ps1` enforces x64 Windows GUI PE subsystem, embedded `VS_VERSION_INFO`, zero CLR header, and **zero static imports** of `d3d*`, `dxgi`, `d2d*`, `direct2d`, `wbem*`, `wmi*`, `fastprox`, `pdh`, `clr`, `mscoree`, `mscorwks`, `webview2`.
3. **PowerShell 5.1 & Line-Ending / BOM Rules**:
   - Every `.ps1` (except research scripts explicitly marked `#Requires -Version 7` in `analysis/`) must parse cleanly in **Windows PowerShell 5.1** (`installer/Test-Syntax.ps1`).
   - Any `.ps1` containing CJK characters MUST be saved as **UTF-8 with BOM** (`EF BB BF`).
   - Every `.cmd` file MUST use **CRLF** (`\r\n`) line endings.
4. **Release ZIP Discipline**:
   - Do **NOT** manually edit or commit regenerated `dist/*.zip`, `backend/dist/*.zip`, or `frontend/dist/*.zip` in ordinary feature/bugfix/UI PRs. Only update tracked release ZIPs and README SHA-256 tables when explicitly cutting a new versioned release via `Build-Release.ps1` on Windows.

---

## 4. Working in Cloud Codex (Linux Container) + GitHub Actions Windows CI

Because Cloud Codex runs in a **Linux container** while this product targets **Windows**, follow this workflow strictly:

1. **What to run locally in Cloud Codex (Linux)**:
   - `git diff --check`
   - Verify all `.cmd` files have CRLF and all CJK `.ps1` files start with UTF-8 BOM (`EF BB BF`) using Python.
   - For Rust edits (`tray/`, `rust-proto/`): run `rustfmt --check` and, if `x86_64-pc-windows-gnu` is installed, `cargo check --target x86_64-pc-windows-gnu`; keep pure-logic unit tests portable where practical.
   - Static audit of C# edits against C# 5.0 syntax rules and `contracts/v1.json`.
2. **Authoritative Build & Test Gate — GitHub Actions (`Windows CI`)**:
   - Every PR targeting `main` automatically runs `.github/workflows/ci.yml` on `windows-latest`:
     - CRLF + UTF-8 BOM + Windows PowerShell 5.1 AST (`installer/Test-Syntax.ps1`),
     - Full `Build-Release.ps1` (`backend/Test.ps1` + `frontend/Test.ps1` + `tray/Test.ps1` + `installer/Test-Installer.ps1` + TxF atomic packaging + PE checks),
     - `rust-proto/` `cargo test`, `clippy`, `rustfmt`,
     - Uploads ready-to-test Windows ZIP artifacts for the owner to download and verify on Dove4 Rev05.
   - Wait for `Windows CI` to turn green before considering a PR ready for merge.
3. **Strict Honesty in PR Descriptions**:
   - Clearly separate **Cloud/Linux static checks**, **GitHub Actions `Windows CI` results**, and **Real-Hardware Dove4 Rev05 verification** (never claim live hardware testing was performed from a cloud container).

---

## 5. Upcoming Workstreams for Cloud Codex

When picking up future tasks from issues or user prompts, preserve the baseline architecture and follow these workstream notes:

1. **Full / Incremental Rust Rewrite** (see `docs/research/rust-rewrite-feasibility.md` & `rust-proto/`):
   - Note that COM WMI + PDH imposes a `~5.6 MB` native OS floor on the backend service, so prioritize stability, zero-regression IPC v1 compatibility, clean SCM lifecycle, and `DailySmooth` atomic backup safety before replacing `.NET 4.8` `MechrevoCheck.exe`.
   - Any Rust UI / tray expansion must preserve the ultra-lean resident footprint (`< 2 MB` private WS idle) and zero forbidden GPU/CLR/WebView2 imports in `tray/`.
2. **UI Visual & UX Polish (`frontend/` & `tray/`)**:
   - Keep `frontend/` `MechrevoControl.exe` clean in `--window-only` mode (exits cleanly to `0 MB` on close) and `--demo` mode (no live service required for visual iteration).
   - Maintain `RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly` in WPF unless an explicit benchmark proves GPU acceleration is worthwhile without bloating resident/peak RAM.
   - Ensure all UI strings remain clean, natural Simplified Chinese matching the existing visual tone.
3. **Bug Fixes, Smart Policy Tuning & Feature Updates**:
   - Add regression tests in the corresponding suite (`backend/tests/`, `frontend/tests/ClientTests.cs`, `tray/src/`, `installer/Test-Installer.ps1`) for every fix or feature.
   - For Smart Policy hysteresis/threshold tuning, keep thresholds configurable or cleanly isolated and verify against `docs/research/dove4-mode-measurements.md` before real-hardware dual-burn validation.

---

## 6. Key Reference Docs

- Protocol & Architecture: `contracts/v1.json`, `README.md`, `docs/collaboration-and-roadmap.md`
- Component Guides: `backend/README.md`, `tray/README.md`, `frontend/README.md`
- Hardware & Research: `docs/dove4-implementation-reference.md`, `docs/research/dove4-aml-controls.md`, `docs/research/dove4-oem-il-controls.md`, `docs/research/dove4-wmi-map.md`, `docs/research/dove4-mode-measurements.md`, `docs/research/dove4-daily-smooth.md`, `docs/research/rust-rewrite-feasibility.md`
