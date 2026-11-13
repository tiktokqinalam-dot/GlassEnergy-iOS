//! Experimental LFP energy interval: nominal pack + a deliberately uncertain voltage seed,
//! then measured battery watt-hours. Never reads the inverter's reported SOC.
use crate::{
    forecast::{Range, Terminal},
    monitor::Sample,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub nominal_v: f64,
    pub capacity_ah: f64,
    pub charge_a: f64,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            nominal_v: 25.6,
            capacity_ah: 150.,
            charge_a: 60.,
        }
    }
}
impl Profile {
    pub fn nominal_wh(&self) -> f64 {
        self.nominal_v * self.capacity_ah
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub discharge: Range,
    pub charge: Range,
    pub charge_scenario: bool,
    pub discharge_scenario: bool,
    pub power_w: f64,
    pub charge_a: f64,
    pub energy_low_wh: f64,
    pub energy_high_wh: f64,
    pub anchored: bool,
    pub label: String,
}
fn midpoint(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
// Generic illustrative LFP OCV shape, NOT a manufacturer curve for this pack.
// Wide seed bounds and runtime reserve account for unmeasured load sag, hysteresis,
// cell imbalance, health and the absence of rested cell-voltage measurements.
fn fraction(v: f64) -> f64 {
    let points = [
        (2.90, 0.),
        (3.10, 0.03),
        (3.20, 0.10),
        (3.25, 0.22),
        (3.275, 0.38),
        (3.29, 0.52),
        (3.30, 0.64),
        (3.325, 0.80),
        (3.35, 0.90),
        (3.40, 0.97),
        (3.45, 1.),
    ];
    if v <= points[0].0 {
        return 0.;
    }
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if v <= b.0 {
            return a.1 + (b.1 - a.1) * (v - a.0) / (b.0 - a.0);
        }
    }
    1.
}
fn seed(s: &Sample, p: &Profile) -> (f64, f64) {
    let cells = (p.nominal_v / 3.2).round().max(1.);
    let current = s.battery.abs() / s.voltage.max(1.);
    let (low_v, high_v) = if s.battery < -20. {
        (
            s.voltage + current * 0.002 - 0.04,
            s.voltage + current * 0.020 + 0.04,
        )
    } else if s.battery > 20. {
        (
            s.voltage - current * 0.025 - 0.10,
            s.voltage - current * 0.002 + 0.04,
        )
    } else {
        (s.voltage - 0.10, s.voltage + 0.10)
    };
    let lo = (fraction(low_v / cells) - 0.07).clamp(0., 1.) * p.nominal_wh() * 0.85;
    let hi = (fraction(high_v / cells) + 0.07).clamp(0., 1.) * p.nominal_wh();
    (lo, hi)
}
pub fn project(
    history: &[Sample],
    marks: &[Terminal],
    p: &Profile,
    cutoff_high: f64,
) -> Option<Projection> {
    if !p.nominal_v.is_finite()
        || !p.capacity_ah.is_finite()
        || p.capacity_ah <= 0.
        || p.nominal_v <= 0.
        || !p.charge_a.is_finite()
        || p.charge_a <= 0.
    {
        return None;
    }
    let last = history.last()?;
    if !last.voltage.is_finite()
        || last.voltage < 18.
        || last.voltage > 35.
        || !last.battery.is_finite()
    {
        return None;
    }
    let mut start = history.len() - 1;
    while start > 0 {
        let a = &history[start - 1];
        let b = &history[start];
        if b.ts - a.ts > 75. || b.ts <= a.ts || last.ts - a.ts > 172800. {
            break;
        }
        start -= 1;
    }
    let mark = marks
        .iter()
        .filter(|m| {
            m.ts >= history[start].ts && m.ts <= last.ts && (m.kind == "full" || m.kind == "empty")
        })
        .max_by(|a, b| a.ts.total_cmp(&b.ts));
    let (mut lo, mut hi) = seed(&history[start], p);
    let mut anchored = false;
    if let Some(mark) = mark {
        start = history
            .partition_point(|r| r.ts < mark.ts)
            .min(history.len() - 1);
        if mark.kind == "full" {
            lo = p.nominal_wh() * 0.80;
            hi = p.nominal_wh();
        } else {
            lo = 0.;
            hi = p.nominal_wh() * 0.04;
        }
        anchored = true;
    }
    for pair in history[start..].windows(2) {
        let a = &pair[0];
        let b = &pair[1];
        let dt = b.ts - a.ts;
        if dt <= 0. || dt > 75. || !a.battery.is_finite() || !b.battery.is_finite() {
            return None;
        }
        let wh = (a.battery + b.battery) * 0.5 * dt / 3600.;
        let net = if wh > 0. { wh * 0.94 } else { wh };
        let uncertainty = wh.abs() * 0.10 + dt / 3600. * 2.;
        lo = (lo + net - uncertainty).clamp(0., p.nominal_wh());
        hi = (hi + net + uncertainty).clamp(lo, p.nominal_wh());
    }
    let recent: Vec<_> = history
        .iter()
        .rev()
        .take_while(|r| last.ts - r.ts <= 180.)
        .collect();
    let mut powers: Vec<_> = recent
        .iter()
        .map(|r| r.battery)
        .filter(|v| v.is_finite())
        .collect();
    if powers.is_empty() {
        return None;
    }
    let power = midpoint(&mut powers);
    let discharging = power < -20.;
    let charging = power > 20.;
    let mut loads: Vec<_> = recent
        .iter()
        .map(|r| r.load.max(0.))
        .filter(|v| v.is_finite())
        .collect();
    let load = if loads.is_empty() {
        0.
    } else {
        midpoint(&mut loads)
    };
    let power_w = if discharging {
        power.abs()
    } else {
        load / 0.92 + 35.
    }
    .max(20.);
    let charge_w = if charging { power } else { p.charge_a * 27.0 }.max(20.);
    let empty_low = (lo - p.nominal_wh() * 0.06).max(0.);
    let empty_high = (hi - p.nominal_wh() * 0.015).max(0.);
    let mut discharge = Range {
        low: empty_low / (power_w * 1.12) * 3600.,
        high: empty_high / (power_w * 0.88) * 3600.,
        method: "Профиль батареи + учёт измеренных Вт·ч".into(),
    };
    if last.voltage <= cutoff_high {
        discharge.low = 0.;
        discharge.high = discharge.high.min(900.);
    }
    // Explicit heuristic tail, not an assertion of BMS completion. Similar completed
    // charge cycles override this model in the UI when available.
    let charge = Range {
        low: ((p.nominal_wh() * 0.92 - hi).max(0.) / (charge_w * 0.97) * 3600.) + 600.,
        high: ((p.nominal_wh() - lo).max(0.) / (charge_w * 0.80) * 3600.) + 4500.,
        method: "Энергия до номинала + неопределённая завершающая фаза".into(),
    };
    Some(Projection {
        discharge,
        charge,
        charge_scenario: !charging,
        discharge_scenario: !discharging,
        power_w,
        charge_a: if charging {
            power / last.voltage
        } else {
            p.charge_a
        },
        energy_low_wh: lo,
        energy_high_wh: hi,
        anchored,
        label: if anchored {
            "Учёт энергии от отмеченного цикла".into()
        } else {
            "Стартовая модель · высокая погрешность".into()
        },
    })
}
fn plural(number: u64, one: &str, few: &str, many: &str) -> String {
    let suffix = if (11..=14).contains(&(number % 100)) {
        many
    } else {
        match number % 10 {
            1 => one,
            2..=4 => few,
            _ => many,
        }
    };
    format!("{number} {suffix}")
}
pub fn duration_minutes(minutes: u64) -> String {
    if minutes <= 60 {
        return plural(minutes, "минута", "минуты", "минут");
    }
    let hours = plural(minutes / 60, "час", "часа", "часов");
    let rest = minutes % 60;
    if rest == 0 {
        hours
    } else {
        format!("{hours} {}", plural(rest, "минута", "минуты", "минут"))
    }
}
/// Central guide only: rounding is deliberately coarse when bounds are broad.
/// The underlying uncertainty is retained for quality labels and details.
pub fn compact(range: &Range) -> String {
    let seconds = (range.low.max(0.) + range.high.max(0.)) * 0.5;
    let coarse = range.high - range.low > seconds * 0.6;
    let step = if coarse { 15. } else { 5. };
    let minutes = ((seconds / 60. / step).round() * step).max(5.) as u64;
    duration_minutes(minutes)
}
pub fn low_confidence(range: &Range) -> bool {
    let middle = (range.low + range.high) * 0.5;
    range.high - range.low > middle.max(60.) * 0.6
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(ts: f64, power: f64) -> Sample {
        Sample {
            ts,
            voltage: 26.2,
            battery: power,
            load: 400.,
            soc: Some(80.),
            ..Default::default()
        }
    }
    #[test]
    fn series_pack_energy() {
        assert_eq!(Profile::default().nominal_wh(), 3840.);
        assert_eq!(Profile::default().capacity_ah, 150.);
    }
    #[test]
    fn immediate_projection_ignores_soc() {
        let a = project(&[sample(100., -476.)], &[], &Profile::default(), 23.4).unwrap();
        let mut row = sample(100., -476.);
        row.soc = Some(1.);
        let b = project(&[row], &[], &Profile::default(), 23.4).unwrap();
        assert_eq!(a, b);
        assert!(a.discharge.high > a.discharge.low);
        assert!(a.charge_scenario);
    }
    #[test]
    fn greater_load_shortens_runtime() {
        let p = Profile::default();
        let marks = [Terminal {
            ts: 100.,
            kind: "full".into(),
            voltage: 28.2,
        }];
        let a = project(&[sample(100., -400.)], &marks, &p, 23.4).unwrap();
        let b = project(&[sample(100., -800.)], &marks, &p, 23.4).unwrap();
        assert!(b.discharge.high < a.discharge.high);
    }
    #[test]
    fn integrates_measured_energy_from_full() {
        let rows: Vec<_> = (0..=720)
            .map(|i| sample(100. + i as f64 * 5., -400.))
            .collect();
        let mark = Terminal {
            ts: 100.,
            kind: "full".into(),
            voltage: 28.2,
        };
        let a = project(&rows, &[mark], &Profile::default(), 23.4).unwrap();
        assert!(a.anchored);
        assert!((a.energy_high_wh - (3840. - 400. + 40. + 2.)).abs() < 1.);
    }
    #[test]
    fn does_not_bridge_pc_sleep() {
        let rows = [sample(100., -400.), sample(4000., -400.)];
        let mark = Terminal {
            ts: 100.,
            kind: "full".into(),
            voltage: 28.2,
        };
        let a = project(&rows, &[mark], &Profile::default(), 23.4).unwrap();
        assert!(!a.anchored);
    }
    #[test]
    fn active_charge_is_distinct_from_scenario() {
        let a = project(&[sample(100., 1000.)], &[], &Profile::default(), 23.4).unwrap();
        assert!(!a.charge_scenario);
        assert!(a.discharge_scenario);
    }
    #[test]
    fn readable_duration_words() {
        assert_eq!(duration_minutes(60), "60 минут");
        assert_eq!(duration_minutes(80), "1 час 20 минут");
        assert_eq!(duration_minutes(120), "2 часа");
        assert_eq!(duration_minutes(121), "2 часа 1 минута");
        assert_eq!(duration_minutes(311), "5 часов 11 минут");
    }
    #[test]
    fn no_decimal_hours_in_ranges() {
        let r = Range {
            low: 1800.,
            high: 25200.,
            method: String::new(),
        };
        assert_eq!(compact(&r), "3 часа 45 минут");
        assert!(low_confidence(&r));
        assert!(!compact(&r).contains("—"));
    }
}
