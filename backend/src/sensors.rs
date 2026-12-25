//! Wire semantics: convert only documented system units. Firmware fields
//! stay at their uncalibrated integer widths.
pub const PACKAGE: usize = 1;
fn tenth(v: f64) -> f64 {
    (v * 10.).round_ties_even() / 10.
}
pub fn health(design: Option<u32>, full: Option<u32>) -> Option<f64> {
    Some(tenth(
        full? as f64 * 100. / design.filter(|v| *v != 0)? as f64,
    ))
}
pub fn fields(ac: u8, flags: u8, percent: u8) -> (Option<bool>, Option<u32>, Option<bool>) {
    let battery = flags != 255 && flags & 128 == 0;
    (
        (ac <= 1).then_some(ac == 1),
        (battery && percent <= 100).then_some(percent as u32),
        battery.then_some(flags & 8 != 0),
    )
}
pub fn average(rows: impl ExactSizeIterator<Item = u32>) -> Option<u32> {
    let count = rows.len();
    if count == 0 {
        return None;
    }
    Some((rows.map(f64::from).sum::<f64>() / count as f64).round_ties_even() as u32)
}
pub fn convert(i: usize, alt: bool, v: f64) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    match i {
        0 => Some(tenth(v.clamp(0., 100.))),
        PACKAGE if !alt && v >= 0. => Some(v / 1000.),
        2 => Some(tenth(v / if alt { 10. } else { 1. } - 273.15)),
        _ => None,
    }
}
pub fn rate(
    charging: bool,
    discharging: bool,
    read: impl FnOnce(&str) -> Option<u64>,
) -> Option<f64> {
    let (field, sign) = if charging {
        ("ChargeRate", 1.)
    } else if discharging {
        ("DischargeRate", -1.)
    } else {
        return Some(0.);
    };
    let raw = read(field)?;
    (raw < u64::from(u32::MAX)).then_some(sign * raw as f64 / 1000.)
}
pub fn channel(data: u64, mask: u32) -> Option<u32> {
    (data & 255 == 0).then_some((data >> 16) as u32 & mask)
}
/// Rev05 reports PPMD at byte 2, with the firmware status in byte 0.
/// The getter's performance value (2) differs from the setter selector (3).
pub fn plan_mode(data: u64) -> Option<&'static str> {
    match channel(data, 255)? {
        1 => Some("balanced"),
        2 => Some("performance"),
        _ => None,
    }
}
pub fn oem(bytes: &[u8]) -> Option<u8> {
    match bytes {
        [0, b, ..] => Some(*b),
        _ => None,
    }
}
pub fn touch(value: Option<u8>) -> Option<bool> {
    match value {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    }
}
pub fn verified(model: Option<&str>, bios: Option<&str>) -> bool {
    model.is_some_and(|s| !s.trim().is_empty()) && bios == Some(BIOS)
}
pub const BIOS: &str = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05";

#[cfg(test)]
mod tests {
    use super::*;
    macro_rules! cases {($($name:ident,$actual:expr,$expected:expr;)*)=>{$(#[test]fn $name(){assert_eq!($actual,$expected);})*}}
    cases! {
        plan_balanced,plan_mode(0x10000),Some("balanced");
        plan_performance,plan_mode(0x20000),Some("performance");
        reject_setter_selector_in_getter,plan_mode(0x30000),None;
        reject_unknown_mode,plan_mode(0),None;
        reject_firmware_mode_error,plan_mode(0x20001),None;
        isolate_mode_byte,plan_mode(0x3f02fe00),Some("performance");
        missing_clocks,average([].into_iter()),None;
        all_zero_clocks,average([0,0,0].into_iter()),Some(0);
        clocks_midpoint_even,average([1000,1001].into_iter()),Some(1000);
        clocks_midpoint_odd,average([1001,1002].into_iter()),Some(1002);
        clocks_wide_accumulator,average([u32::MAX;4].into_iter()),Some(u32::MAX);
        missing_design,health(None,Some(0)),None;
        missing_full,health(Some(20),None),None;
        zero_design,health(Some(0),Some(10)),None;
        zero_full,health(Some(100),Some(0)),Some(0.);
        health_one_decimal,health(Some(3000),Some(2500)),Some(83.3);
        health_above_nominal,health(Some(110),Some(120)),Some(109.1);
        power_status_real_zeros,fields(0,0,0),(Some(false),Some(0),Some(false));
        absent_battery,fields(1,128,0),(Some(true),None,None);
        absent_power_source,fields(255,255,255),(None,None,None);
        invalid_percentage,fields(1,8,101),(Some(true),None,Some(true));
        charging_flag,fields(1,9,100),(Some(true),Some(100),Some(true));
        unknown_ac_preserves_percent,fields(255,2,40),(None,Some(40),Some(false));
        rapl_zero,convert(1,false,0.),Some(0.);
        rapl_negative,convert(1,false,-1.),None;
        rapl_not_a_different_meter,convert(1,true,1000.),None;
        rapl_milliwatts,convert(1,false,12345.),Some(12.345);
        cpu_clamp_high,convert(0,false,101.),Some(100.);
        cpu_clamp_low,convert(0,true,-2.),Some(0.);
        nan_unavailable,convert(0,true,f64::NAN),None;
        infinity_unavailable,convert(1,false,f64::INFINITY),None;
        acpi_kelvin,convert(2,false,300.),convert(2,true,3000.);
        acpi_deci_kelvin,convert(2,true,3001.),Some(27.);
        battery_idle_skips_missing_rates,rate(false,false,|_|panic!()),Some(0.);
        charge_rate,rate(true,false,|key|(key=="ChargeRate").then_some(1234)),Some(1.234);
        discharge_rate,rate(false,true,|key|(key=="DischargeRate").then_some(2500)),Some(-2.5);
        battery_rate_absent,rate(false,true,|_|None),None;
        rate_sentinel,rate(true,false,|_|Some(0xffffffff)),None;
        real_zero_charge_rate,rate(true,false,|_|Some(0)),Some(0.);
        fan_raw_word,channel(0x123456780000,0xffff),Some(0x5678);
        ec_temp_unscaled,channel(0x123456780000,255),Some(0x78);
        vbus_zero,channel(0,255),Some(0);
        firmware_error_status,channel(0x1ffff0001,0xffff),None;
        charge_min,channel(0x5a320000,0xffff).map(|n|n&255),Some(0x32);
        charge_max,channel(0x5a320000,0xffff).map(|n|n>>8),Some(0x5a);
        charge_mode,channel(0x770000,255),Some(0x77);
        touch_off,touch(oem(&[0,0])),Some(false);
        touch_on,touch(oem(&[0,1])),Some(true);
        touch_undefined,touch(oem(&[0,2])),None;
        touch_failed,touch(oem(&[1,1])),None;
        touch_truncated,touch(oem(&[0])),None;
        fn_raw_zero,oem(&[0,0]),Some(0);
        fn_raw_ff,oem(&[0,255]),Some(255);
        fn_failed,oem(&[255,0]),None;
        fn_truncated,oem(&[]),None;
    }
    #[test]
    fn bios_is_exact_and_nonempty_model_required() {
        for model in [None, Some(""), Some("  "), Some("Dove4")] {
            for bios in [
                None,
                Some(""),
                Some("WUJIE14Max_Dove4_LNL326_MC_OLED_Rev04"),
                Some("WUJIE14MAX_DOVE4_LNL326_MC_OLED_REV05"),
                Some("WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05 "),
                Some(BIOS),
            ] {
                assert_eq!(
                    verified(model, bios),
                    model == Some("Dove4") && bios == Some(BIOS)
                );
            }
        }
    }
}
