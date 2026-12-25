# Mechrevo-Control Agent Guide (GitHub & Cloud Codex)

Repository: `YChen0317/Mechrevo-Control`  
Target Hardware Baseline: 机械革命无界 14 MAX（Dove4 Lunar Lake, Intel Core Ultra 7 256V, BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`, zero OEM App components installed — all 5 OEM apps uninstalled, low-level hardware drivers retained）.

This repository is maintained via **GitHub PRs and Cloud Codex** (with **GitHub Actions `windows-latest` CI** as the authoritative build/test gate and the repo owner performing final real-hardware acceptance on Dove4 Rev05).

---

## 1. Native Rust architecture (v2.0.0)

The installed service, tray and on-demand window run without a CLR. Keep their toolchains separate.

| Directory | Product | Toolchain and dependencies | Responsibility |
|---|---|---|---|
| `backend/` | `MechrevoCheck.exe` | `stable-x86_64-pc-windows-gnu`, **0 external crates**, std + Win32/COM/PDH/PowrProf FFI | SCM, IPC v1, telemetry, hotkeys, guarded mode, Smart and Daily Smooth. Supersedes the prototype. |
| `tray/` | `MechrevoTray.exe` | `stable-x86_64-pc-windows-gnu`, **0 external crates**, std + Win32 FFI | Single-instance host, GDI OSD, keyboard hook, on-demand window launcher. |
| `frontend/` | `MechrevoControl.exe` | `stable-x86_64-pc-windows-msvc`, Slint 1.19 (winit + **software renderer only**), serde/serde_json and windows | Simplified Chinese UI, isolated demo, session hardware, exits when the managed window closes. |
| `installer/` | Setup and Uninstall | Windows PowerShell 5.1 + C# 5.0 | 15-file manifest, legacy upgrades, rollback, Daily Smooth restore before service deletion. |
| `Build-Release.ps1` | Three versioned ZIPs | Windows PowerShell 5.1 | Four suites, native PE and version checks, SHA-256, CRC-32, TxF publish. |

Measure private working set on Dove4 Rev05. Targets are 6.0–7.5 MB for the service (<250 handles, <12 threads), 1.0–1.7 MB for the tray (<220 handles) and 8–18 MB for the open window (<150 ms cold launch, zero resident after exit).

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
   - Only `setPerformanceMode`, `setPerformancePolicy` and `setDailySmooth` may write. They are strictly gated to `VerifiedBios = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05"` and `InteractiveSid`.
   - Every write must be serialized, rechecked immediately before execution, readback-confirmed from firmware/OS state, and **NEVER auto-retried** on timeout, disconnect or `ReadbackMismatch`. (Read-only `getSnapshot` may retry initial `Busy` within its read budget.)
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
   - Only the installer helpers and transport tests in `installer/*.cs` compile with Windows built-in `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe` using `/langversion:5 /utf8output /codepage:65001 /warnaserror+` (**0 warnings**).
   - **Forbidden syntax**: `$""` string interpolation, `?.` / `?[]`, `nameof`, `using var`, expression-bodied members (`=>`), inline `out var`, pattern matching, target-typed `new()`, `record`.
2. **Rust Zero-Crate & Lean PE Discipline (`tray/` & `backend/`)**:
   - Toolchain: `stable-x86_64-pc-windows-gnu` (zero external crates — `Cargo.toml` `[dependencies]` MUST stay empty).
   - Must pass with `RUSTFLAGS="-D warnings"`, `cargo test --frozen`, `cargo clippy --all-targets --frozen -- -D warnings`, `cargo fmt --check`.
   - `tray/Build.ps1` enforces x64 Windows GUI PE subsystem, embedded `VS_VERSION_INFO`, zero CLR header, and **zero static imports** of `d3d*`, `dxgi`, `d2d*`, `direct2d`, `wbem*`, `wmi*`, `fastprox`, `pdh`, `clr`, `mscoree`, `mscorwks`, `webview2`.
   - All three products must have native version resources, x64 PE headers, no CLR, and no static GPU or WebView2 imports. The MSVC window must embed the index-zero icon, asInvoker PerMonitorV2 manifest and display “Made with Slint”. Use a locked frontend dependency graph and disable Slint defaults.
3. **PowerShell 5.1 & Line-Ending / BOM Rules**:
   - Every `.ps1` (except research scripts explicitly marked `#Requires -Version 7` in `analysis/`) must parse cleanly in **Windows PowerShell 5.1** (`installer/Test-Syntax.ps1`).
   - Any `.ps1` containing CJK characters MUST be saved as **UTF-8 with BOM** (`EF BB BF`).
   - Every `.cmd` file MUST use **CRLF** (`\r\n`) line endings.
4. **Release ZIP Discipline**:
   - Never hand-create, modify or commit release archives. Keep all historical ZIPs byte-for-byte intact for upgrade tests. Only GitHub Actions `windows-latest` may generate v2 packages through `Build-Release.ps1`.

## 4. Verification

1. On Linux run `git diff --check`, check CMD/PS1 bytes, run portable tests and `cargo fmt --check` for every crate. Cross-check Windows code with `cargo check` and Clippy for the corresponding target. Do not link or package Windows executables here.
2. Windows CI on PRs to main is authoritative. It runs PS 5.1 AST checks, builds, tests and lints all three crates, verifies PE resources, exercises the installer including 0.6.0, 1.0.0 and 1.1.0 upgrades and rollback, and uploads only the three current ZIPs and SHA256SUMS.txt.
3. Keep the PR pending until Windows CI is green. Release automation must stop at a draft. Separate Linux results, Windows results and outstanding Dove4 Rev05 hardware checks in PR and release notes.
4. Keep `--demo` isolated from real hardware and settings. Test new cases in the owning Rust crate or installer suite. Keep Smart thresholds covered and preserve the 1.1.0 Daily Smooth backup contract.

## 5. Key Reference Docs

- Protocol & Architecture: `contracts/v1.json`, `README.md`, `docs/collaboration-and-roadmap.md`
- Component Guides: `backend/README.md`, `tray/README.md`, `frontend/README.md`
- Hardware & Research: `docs/dove4-implementation-reference.md`, `docs/research/dove4-aml-controls.md`, `docs/research/dove4-oem-il-controls.md`, `docs/research/dove4-wmi-map.md`, `docs/research/dove4-mode-measurements.md`, `docs/research/dove4-daily-smooth.md`, `docs/research/rust-rewrite-feasibility.md`
