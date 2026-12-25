# Dove4 Rev05 OEM IL and firmware control audit

**All audited items are `KEEP_READ_ONLY`.** The two fan words, EC temperature byte and USB-C VBUS byte have verified locations. Their physical units remain unverified. None of the candidate setters has both an OEM call path and a Rev05 AML path that demonstrate the payload, meaning, restoration of the initial state and independent readback.

## Evidence and notation

The baseline is `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`, Control Center 5.56.1.24. The supplied `oem-il-dump.txt` was checked against the installed PE files with the repository's metadata reader. Only static files and the Windows-cached DSDT were read. No OEM method, WMI method or firmware writer was invoked. [IL reader](../../analysis/Read-OemIl.ps1) · [WMI class and method map](dove4-wmi-map.md) · [AML safety rules](dove4-aml-controls.md)

| Inspected image | File version | SHA-256 |
|---|---|---|
| `AiStoneService\MyControlCenter\GCUService.exe` | 1.0.2.70 | `5F347A905B5E5FC62D18169B00F2DD4533EEECA12742D5801C3127F453FE6CC0` |
| `AiStoneService\GCUBridge.exe` | 1.0.1.10 | `52B9E579986F84066E5FE5D2B2C4059110628EE4B005391CE0B2F7A6283437FD` |
| `EmOSDFunction\EmOSDFunction.exe` | 1.0.0.10 | `A87B5872B6EBC9B6EEF72A1620A1F14EDE665DDAB9F2E2418A5962F3ADD6D83F` |

`IL_xxxx` is a byte offset from the first instruction of the named method. Byte sequences and IL reader operands such as `ldc.i4.s 40` are hexadecimal (`0x40` = 64). DSDT offsets are measured from the first byte of the ACPI table, including its header. The cached table at `HKLM\HARDWARE\ACPI\DSDT\BDSYB_\BDSYB_\01072009`, value `00000000`, is 164143 bytes, SHA-256 `46CCAD1C826A0911A1D2C69BE98793521B24796F1AAB99292FFB37D57FDF6DD6`. Buffer indices start at zero.

## What the OEM assemblies establish

**GCUService.** The metadata for `MyControlCenter.OemWmiCtrl` contains the exact field literals `WmiNamespace = root\WMI`, `WmiInstancePath = OemWMIMethod.InstanceName='ACPI\PNP0C14\HWMI_0'`, `WmiMethodName = OemWMIfun`, `WmiInputParam = u8Input` and `WmiOutputParam = u8Output`. The Int32 constants include `InputArraySize = 64`, `SUCCESSFUL = 0` and `NOT_SUPPORT = 2`. The class thus names the WMCD interface. Its on-disk methods all point to the same 11-byte body at RVA `0x00909B40`.

```text
IL_0000  72 6E 5F 03 70  ldstr  "Runtime exception"
IL_0005  73 A7 05 00 0A  newobj System.Exception::.ctor
IL_000a  7A              throw
```

| `OemWmiCtrl` method(s), in metadata order | MethodDef token(s) |
|---|---|
| `GetWmiInstance()`, `ExecuteWmiMethod(byte[] inputData)`, `BuildInput(byte funcId, byte subCmd, byte param, byte param2)` | `0x06000BC6–0x06000BC8` |
| `GetCPUTemp()`, `GetFANStatus(int n)` | `0x06000BC9–0x06000BCA` |
| `GetWINKey()`, `SetWINKey(bool lockStatus)` | `0x06000BCB–0x06000BCC` |
| `GetFnKey()`, `SetFnKey(bool lockStatus)` | `0x06000BCD–0x06000BCE` |
| `GetTachpadStatus()`, `SetTachpadStatus(bool enable)` | `0x06000BD1–0x06000BD2` |
| `GetLightTime()`, `SetLightTime(int time)` | `0x06000BD5–0x06000BD6` |
| `GetBatteryMode()`, `SetBatteryMode(int mode)` | `0x06000BD7–0x06000BD8` |

The signatures in the last six rows return Int32. Their bodies reveal no payload construction, argument checks, return shifts, units or setter/getter pairing. GCUService also declares `MyECIO.AcpiCtrl::SMAPCTable` as an import from `ACPIDriverDll.dll`. Its `ReadACPI` overloads and `WriteACPI` share the exception body above. Selection among generic WMI, dedicated `EmdAcpi_*` methods and Intel/ECIO on this machine remains unproven for these GCU methods. GCUBridge produced no matching MethodDefs for the named control families. The bridge entry in the supplied dump, `MQTTService.ProjectInstaller::get_NativeSystemPath`, has an unreadable method header (`0x7B 0x26`). Its static evidence supplies no additional binding.

**EmOSDFunction.** In `EmOSDFunction.Helper.WMIHelper::SetWmiFunctionForFan`, the `ldstr` instructions at `IL_0000` and `IL_0010` load `root\wmi` and `SELECT * FROM OemWMIMethod WHERE Active = TRUE`. The method loads `OemWMIfun` at `IL_0041`, assigns the caller's array to `u8Input` at `IL_004f–0055`, invokes `OemWMIfun` at `IL_005a–0062` and reads `u8Output` at `IL_006f–0074`. At `IL_0086–0089` it checks length against 4 (`ldlen, conv.i4, ldc.i4.4, blt.s`). It returns the accepted array at `IL_0153–0155`. This is a concrete WMCD call.

| Caller in the same class | Payload and result in IL |
|---|---|
| `SetFanSpeed` | `IL_0000 ldc.i4.s 40`, `IL_0002 newarr System.Byte`. The `stelem.i1` instructions at `000a, 000f, 0013, 0017` set indices 0–3 to `03 0F 01 01`. Remaining bytes are zero. `IL_0018 call SetWmiFunctionForFan`, `001d pop`, `001e ret`. Rev05 WMCD dispatches `03 0F` to `TEST` (callee name at DSDT `0x24C9B`). This method returns no fan measurement. |
| `GetPowerMode` | Same allocation and store offsets, prefix `03 09 00 00`. `IL_0020` and `0028 ldelem.u1` load output[1]. Comparisons `0021 ldc.i4.1 / 0022 bne.un.s` and `0029 ldc.i4.2 / 002a bne.un.s` select returns 1, 2 or fallback 3. These comparisons belong to the power-mode caller. |
| `.cctor` | `IL_0020 ldc.i4.s 0B / 0022 stsfld GetKeyboardBacklight` and `0027 ldc.i4.s 0C / 0029 stsfld SetKeyboardBacklight`. These are field initializations. Neither instruction sends a keyboard payload. |

## Sensor units

The service requests a UInt64 `Data` and checks WMI `ReturnValue` and firmware status `(Data & 0xff) == 0`. In the repository's `backend/MechrevoCheck.exe`, `SensorMath::Word` and `::Byte` use `IL_0002 ldc.i4.s 10`, `0004 shr.un`, then `0005 ldc.i4 FF-FF-00-00` or `FF-00-00-00`, respectively. `::HighByte` uses `0002 ldc.i4.s 18` and the byte mask. All three use `000a conv.i8 / 000b and / 000c conv.i4`. These shifts extract bytes from a little-endian reply. Successful zero is a value, and an unavailable reading is `null`. [Service source](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/backend/ControlService.cs) · [Rev05 sensor branches](dove4-validation.md)

| Service field and dedicated getter | Firmware and OEM evidence | Physical unit |
|---|---|---|
| `fan1Raw`, `fan2Raw` · `EmdAcpi_FanControl.GetFanSpeed` | WMAF ID 1, `Data=1/2`. At DSDT `0x231A0`, `8C 60 0A 02 … 8C 60 0A 03 …` creates the low/high byte fields. The branches copy `F1RL/F1RH` or `F2RL/F2RH` there. The service extracts `(Data >> 16) & 0xffff`. The generic WMCD `02 01` path calls `GFNS` (`0x24D1A`), with selectors **0/1** at input[2] and low/high at output[1]/[2]. It reads the same EC byte pairs. Neither layout establishes RPM. | Raw word per channel. RPM, including any multiplier or divisor, is unverified. |
| `ecTempRaw` · `EmdAcpi_ECInformation.GetCpuTemperature` | WMAD ID 3, `Data=0x62`, copies `TSR4` into byte 2 (field reference at `0x223BA`). The service extracts `(Data >> 16) & 0xff`. Generic WMCD `02 02` calls `GFCT` (`0x24E34`), which reads **TSR1** into output[1]. Both GCU's `GetCPUTemp` and `MyControlCenter.MySystemManager_Intel::GetCpuTemperature` contain the exception body. | Raw TSR4 byte. Sensor location, direct °C, Kelvin and any offset are unverified. |
| `typeCVbusRaw` · `EmdAcpi_GetTypeCVBUS.GetTypeCVbus` | WMBA ID 1, service input `Data=0`. At `0x235ED` the EC `VBUS` read targets `ECVN` (return byte 2). The service extracts `(Data >> 16) & 0xff`. A search of the three images’ visible method names, user strings and string constants yielded no `GetTypeCVbus` or `VBUS` binding or conversion. Recorded values were `0xC8` (200) on AC and 0 on battery. [Measurements](dove4-mode-measurements.md) | Raw VBUS byte. Even with a nominal 20 V PD supply, a single nonzero value cannot verify `raw × 0.1` volts or `raw × 100` millivolts. |

**Where the OEM fan arithmetic actually occurs.** In GCUService, `MyControlCenter.FanInfo::GetEcCpuFanRpm` and `GetEcGpuFanRpm` load string token `0x70019A4E` at `IL_0000`, call a helper at `0005`, then execute `000a ldc.i4.0 / 000b call NvramVariable::GetLCWMI / 0010 callvirt …::get_Result / 0015 ret`. Both `GetLCWMI` overloads have the exception body. The RPM-named wrappers return their provider's result directly, but the visible IL does not bind it to WMAF or GFNS. The sibling `GetEcCpuFanDuty` and `GetEcGpuFanDuty` use `0016 ldc.r8 8000 / 001f div / 0020 ldc.r8 100 / 0029 mul / 002a conv.i4`. That formula belongs to duty. `MyControlCenter.MyFanManager_Intel::GetBitFromByte` uses `0002 ldc.i4.s 1F / 0004 and / 0005 shr / 0006 ldc.i4.1 / 0007 and` to extract one bit. None of these instructions calibrates the service's fan words.

## Control payloads, state and restoration

WMCD at `0x24AAF` takes the main function and subcommand from input[0] and [1]. The service constructs a zero-filled 64-byte request for the two audited non-mutating getters, GTPS and GFLS. The following offsets identify AML method starts unless a specific instruction or field is named.

| Control | Rev05 AML and independent OEM evidence | Readback and restoration |
|---|---|---|
| Fan control | WMAF ID 2, input 1, writes `0x11` to `XXTT` and conditionally writes 1 to `TLID` (branch starting at `0x232C2`). The WMI map lists `EmdAcpi_FanControl.FanControl`. EmOSDFunction’s `SetFanSpeed` uses the separate WMCD `TEST` command and discards its result. | No inspected OEM path reads an initial fan-control setting, restores it and checks it. The speed words measure fan activity. |
| Touchpad | `03 07` → GTPS (`0x25372`) reads `TPEN` and returns status 0 with output[1] = 0 or 1. `03 08` → STPS (`0x253EB`) reads input[2], sets `TPEN` and calls `CMSW` on the accepted 0/1 branches. GCU's `SetTachpadStatus(bool enable)` has only the exception body. | The service requires length ≥2, status 0 and output[1] ≤1. It reports enabled for 1. GTPS observes `TPEN` alone. Restoration of the state affected by `CMSW` and persistence are unverified. |
| Fn lock | `03 03` → GFLS (`0x25084`) reads `ECA0` into output[1]. `03 04` → SFLS (`0x2510B`) branches on input[2] = 0 or 1, writes the corresponding `ECA0` value and sets success. The GCU `GetFnKey/SetFnKey` bodies give no Boolean-to-payload mapping. `EmdAcpi_FunctionKey` is a separate WMBC class. | The service requires length ≥2 and status 0 and returns the raw byte. The hotkey path associates `ECA0=1/0` with lock/unlock icons (below). End-to-end setter polarity, restoration and independent readback on that route remain unverified. |
| Win-key firmware lock | `03 01` → GWLS (`0x24EB8`) writes `0xD0` to `ZZTT` and `0xD3` to `TIZZ`, then maps raw `TIZT` 0/2 to output[1] 0/1. `03 02` → SWLS (`0x24F9A`) writes `ZZTT` before branching on input[2]. GCU's `GetWINKey/SetWINKey` and `MySettingManager_Intel::SetWinKey` have the exception body. | The candidate getter itself mutates EC state. The OEM UI/registry observation documents key suppression, but cannot confirm this firmware route, its polarity or a clean restore. [Win-key observation](dove4-hotkeys-and-lighting.md) |
| Keyboard backlight level and timeout | `03 0B/0C` → GKBT/SKBT (`0x255AC/0x25710`). GKBT writes `ZZTT/TIZZ` before reading `EC5D/TIZT` into output[1]/[2]. SKBT takes input[2]/[3] and writes those fields as well as `ZZTT/TIZZ`. On the dedicated route, `EmdAcpi_Keyboard_BackLight` exposes `Keyboard_BackLight` and `Keyboard_BackLightByAPP`. WMBD (`0x24046`) writes `XXTT/TLID` in its ID 1 branch. Even `EmdAcpi_Keyboard_BackLight_Status.Keyboard_BackLight_Status` (WMBF, `0x24678`) writes `ZZTT/TIZZ` on its ID 1 selector 1/2 branches before returning a `TIZT` byte. | Neither status route supplies a non-mutating baseline for restoring all touched fields. `GetLightTime/SetLightTime(int time)` reveal no unit, range or binding to brightness or timeout bytes. The service derives level only from hotkey events and reports unknown before observation. |
| Battery charge mode | `EmdAcpi_Battery_Charge_Mode.Get_Battery_Charge_Mode` (WMBE, `0x2441D`) uses ID 2, `Data=0`, and returns `EBCM` at byte 2. The class also exposes `Battery_Charge_Mode`. ID 1 has explicit comparisons for 0, 1, 2, 3 and checks `EBCM` after each write. In the generic path, `03 0D/0E` → GBMM/SBMM (`0x2582E/0x25900`) use `TIZT` and write `ZZTT/TIZZ`. GCU declares constants `BatteryHightCapacityMode=0`, `BatteryBalanceMode=1`, `BatteryStationatyMode=2` (OEM spellings). `GetBatteryMode/SetBatteryMode` have only the exception body. | No visible GCU call binds those labels to WMBE's four values. A matching `EBCM` byte after a write cannot establish charging behavior or restoration of the original policy. The documented successful read of zero remains a raw mode. |
| Battery charge limits | `EmdAcpi_BatteryChargeRationing.GetBatteryChargeRationing` (WMDA, `0x25CA5`) uses ID 1, `Data=0`, with `MICP` at byte 2 and `MXCP` at byte 3. The class also exposes `SetBatteryChargeRationing`. ID 2 writes the input to `MXCP`. At `0x25E13`, `74 99 6A 00 01 00` computes `Subtract(ToInteger(Arg2), One)` for the write to `MICP`. The final comparison at the `MXCP` reference `0x25E45` checks only that field against the input. | The recorded initial pair was `(MICP, MXCP)=(0,0)`. For input zero, the AML computes `(0xFF,0)` at byte width and can report success on `MXCP` alone. This setter cannot restore the initial pair. |

**Hotkey polarity evidence.** The DSDT's `_QF6` at `0x06A41` selects event `0x51` for `ECA0=1` and `0x50` for `ECA0=0`. In EmOSDFunction's `ShowOSD::Window_Loaded`, `IL_0109/012e ldc.i4.s 51/50` and `010b/0130 bne.un.s` lead to the image literals ending in `FnLock.png` and `FnUnlock.png` at `0113/0138`. The same method compares `31/30` at `0153/0178` for `TouchPadOn.png/TouchPadOff.png`, and `20/21/22` at `009a/00bf/00e4` for `KeyboardLedOff.png/KeyboardLedHalf.png/KeyboardLedOn.png`. These branches decode notifications. They do not call the GCU setters or verify a write. [Hotkey evidence](dove4-hotkeys-and-lighting.md)

**Battery protection IL.** In `GCUService.MySystem.BatteryProtection`, `SetProtectionHigh/Middle/Low` and `Reset` have the 11-byte exception body. In `BatteryProtection2`, `SetBatteryChargingLimit_Up/Down` and `ReadBatteryChargingLimit_Up/Down` (MethodDefs `0x0600097B–0x0600097E`) have the same body. Its `SetHealthProtectionHigh/Middle/Low` bodies consist solely of `IL_0000 ret` (byte `2A`). None supplies a WMDA bound, zero-value exception, or restoring readback.

## Verdicts

| Item | Classification | Service treatment |
|---|---|---|
| Fan 1 and fan 2 speed, WMAF | `KEEP_READ_ONLY` | Both raw words. |
| Fan control | `KEEP_READ_ONLY` | No firmware fan writes. |
| EC temperature, WMAD | `KEEP_READ_ONLY` | Raw TSR4 byte. |
| USB-C VBUS, WMBA | `KEEP_READ_ONLY` | Raw VBUS byte. |
| Touchpad | `KEEP_READ_ONLY` | Guarded GTPS state and observed events. |
| Fn lock | `KEEP_READ_ONLY` | Raw GFLS byte and observed events. |
| Win-key firmware lock | `KEEP_READ_ONLY` | No GWLS poll or firmware write. |
| Keyboard backlight level | `KEEP_READ_ONLY` | Observed events only. |
| Keyboard backlight timeout | `KEEP_READ_ONLY` | No firmware read/write path established in OEM IL. |
| Battery charge mode, WMBE | `KEEP_READ_ONLY` | Raw EBCM byte. |
| Battery charge limits, WMDA | `KEEP_READ_ONLY` | Raw MICP/MXCP pair. |

No item qualifies as `CALIBRATED_UNIT` or `SAFE_WRITABLE`. All audited control writes remain disabled (`writable: false`). [IPC contract](../../contracts/v1.json)
