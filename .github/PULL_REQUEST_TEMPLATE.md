## Summary

- What changed and why:

## Hardware Safety & Compatibility Checklist

- [ ] `contracts/v1.json` updated first if any IPC v1 field, method, capability, or event changed
- [ ] Phase 4 `KEEP_READ_ONLY` redlines preserved (`WMDA`/`WMBE`/`STPS`/`SFLS`/`GKBT`/`SKBT`/`WMBD`/`WMBF`/`GWLS`/`SWLS`/`WMAF` remain `writable: false`)
- [ ] `VerifiedBios = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05"` guard, `InteractiveSid` + `Identification` pipe ACL, and no auto-retry on writes preserved
- [ ] `0` / `0.0` / `false` vs `null` semantics preserved; raw sensor fields (`fan1Raw`/`fan2Raw`/`ecTempRaw`/`typeCVbusRaw`) untouched
- [ ] C# files stay strict C# 5.0 (`/langversion:5 /warnaserror+`); Rust stays zero-external-crate (`-D warnings`, Clippy, rustfmt, 0 forbidden PE imports for `tray/`); CJK `.ps1` saved UTF-8 with BOM; `.cmd` saved CRLF

## Verification

### Automated / Simulated Checks
- [ ] Cloud/Linux static checks (e.g., `git diff --check`, `rustfmt`, etc.):
- [ ] GitHub Actions `Windows CI` (`.github/workflows/ci.yml` — backend, frontend, Rust tray, installer, `rust-proto`):

### Real-Hardware Verification (Dove4 Rev05, Zero OEM App)
- [ ] Executed on real hardware / [ ] Not yet executed (cloud PR — pending owner download of CI artifact & live check)
