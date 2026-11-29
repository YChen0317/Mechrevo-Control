# Mechrevo-Control Agent Collaboration Guide

Repository: `YChen0317/Mechrevo-Control`  
Target Hardware Baseline: 机械革命无界 14 MAX（Dove4 Lunar Lake, Intel Core Ultra 7 256V, BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`, OEM Control Center `5.56.1.24`, EmOSDFunction `1.0.0.10`）.

## Ownership & Division of Labor

| Role | Agent | Primary Scope |
|---|---|---|
| **Planning & Frontend Lead** | **Gemini** | Overall roadmap & milestone planning, UX/capability specifications, `frontend/` (WPF main window, system tray, click-through OSD, standalone demo mode), frontend tests, and user acceptance walkthroughs. |
| **Backend, Performance & Bugfix Lead** | **Codex** | `backend/` (`MechrevoControl` Windows service & `MechrevoCheck.exe`), WMI/ACPI/HID/PnP hardware adapters, `Mechrevo.Control.v1` server extensions, CPU/memory performance optimization (backend telemetry loops & requested frontend hotspots), OEM-independence experiments, and targeted bug/feature fixes. |

See [docs/collaboration-and-roadmap.md](docs/collaboration-and-roadmap.md) for the full roadmap, desktop artifact inventory, and validation status.

## Engineering Guardrails (Mandatory for All Agents)

1. **Contract-First IPC (`contracts/v1.json`)**:
   - Pipe: `\\.\pipe\Mechrevo.Control.v1`, UTF-8 without BOM, LF-terminated JSON Lines (`v: 1`, max request 4096 bytes).
   - Client connects with `PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize` and `TokenImpersonationLevel.Identification`.
   - Any new field, method, capability key, or event must be added to `contracts/v1.json` and documented before UI wiring.
2. **Firmware Readback & Restore Safety**:
   - Hardware mode changes accept only `balanced` or `performance` (serial execution, readback verification, no auto-retry on timeout/disconnect).
   - Never assume PL1/PL2 limits from the ~17 W / ~30 W dual-burn observations; never enable writes for charge limit (`WMDA`/`WMBE`), fan control (`WMAF`), or other firmware methods until bounds and clean restore-to-initial semantics are verified on Dove4 Rev05.
3. **Strict `null` vs `0` Semantics**:
   - `null` means unavailable/unknown (`不可用` / `未知`); `0`, `0.0`, and `false` are valid measurements and must render normally (`0%`, `0.0 W`, `0 MHz`, `未充电`).
4. **C# 5.0 Build Compatibility**:
   - Both `backend/Build.ps1` and `frontend/Build.ps1` compile directly with Windows built-in `.NET Framework 4.8` (`C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe`, `/utf8output /codepage:65001`). Keep C# source files strictly compatible with C# 5.0 syntax (no `$""`, `?.`, `nameof`, `using var`, expression-bodied members, or inline `out var`).
5. **Dual-Agent Review Loop**:
   - Frontend PRs and contract-facing changes are cross-audited via `codex exec` (read-only audit); backend & optimization PRs are reviewed against `contracts/v1.json` and `docs/collaboration-and-roadmap.md`.

## Key Reference Paths

- **Protocol & Service**: `contracts/v1.json`, `backend/ControlService.cs`, `backend/README.md`
- **Frontend**: `frontend/README.md`, `frontend/Build.ps1`, `frontend/Test.ps1`
- **Planning & Handoffs**: `docs/collaboration-and-roadmap.md`, `docs/frontend-handoff.md`, `docs/backend-handoff.md`
- **Hardware Research**: `docs/dove4-implementation-reference.md`, `docs/research/dove4-wmi-map.md`, `docs/research/dove4-hotkeys-and-lighting.md`, `docs/research/dove4-mode-measurements.md`, `docs/research/dove4-daily-smooth.md`
- **Local Machine Unified Workspace (Outside Git Repo)**:
  - `C:\Users\Carbon\Desktop\Mechrevo-Control\repo\` — Git repository working copy (`main`).
  - `C:\Users\Carbon\Desktop\Mechrevo-Control\app\` — Ready-to-run frontend (`MechrevoControl.exe`, `Start-Demo.cmd`) & `backend-tools\` (`MechrevoCheck.exe`, `Install.cmd`, `OemPowerTest.cmd`, etc.).
  - `C:\Users\Carbon\Desktop\Mechrevo-Control\Driver\Package\` — 25 OEM driver/utility packages (`20_OSD`, `21_机械革命控制中心`, Intel IPF/DTT/PPM/HID, etc.) for read-only reference.
