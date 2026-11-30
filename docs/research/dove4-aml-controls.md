# Dove4 Rev05 AML controls and read-only policy

This audit applies to BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`. The WMI mapping and observed getter results are recorded in [dove4-wmi-map.md](dove4-wmi-map.md). Firmware controls below are **READ_ONLY_ONLY**; no corresponding setter is exposed by the service.

The [OEM IL and control audit](dove4-oem-il-controls.md) traces the sensor units, setter payloads and side effects of status reads against the Rev05 DSDT.

- **WMDA**: getter returns MICP in byte 2 and MXCP in byte 3. The setter writes the input to MXCP and `Arg - 1` to MICP without a zero guard: input zero underflows to `0xFF` in the byte field. Readback of MXCP does not prove restoration of MICP. Bounds and restore semantics are unverified; never write it.
- **WMBE**: getter returns the independent EBCM charge-mode byte at offset 2. Its setter and restoration behavior remain unverified; never write it or interpret it as a WMDA threshold.
- **WMCD / OemWMIfun**: GTPS (`03 07`) and GFLS (`03 03`) are non-mutating getters. GTPS returns a touchpad state only for output status zero and byte 1 equal to 0 or 1. GFLS returns a raw byte; Fn-lock polarity is unverified. STPS persistence and SFLS polarity are unverified, so both setters remain disabled. GKBT and SKBT mutate `ZZTT`/`TIZZ`, and keyboard bytes are unverified: do not call either. Keyboard backlight state is inferred only from observed hotkey events, and is unknown before observation.
- **WMAD**: EC information includes a CPU-temperature getter; its raw EC field is not a calibrated Celsius reading. Its existence does not establish safe write semantics for other controls.
- **Windows `root\wmi` battery schemas**: active `BatteryStaticData.DesignedCapacity`, `BatteryFullChargedCapacity.FullChargedCapacity` and `BatteryCycleCount.CycleCount` expose unsigned capacity in mWh and cycle count. Health is full capacity divided by design capacity, rounded to one decimal percentage point when design is positive. Zero is a measurement, not missing data.

The service gates Dove4 firmware getters on the verified BIOS and isolates failures. These raw observations do not establish charge behavior, setter bounds, persistence, or clean restore-to-initial semantics. No firmware write experiment is authorized by this audit.
