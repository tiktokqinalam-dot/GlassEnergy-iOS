//! Conservative, history-only estimates. Reported SOC is deliberately never read here.
use crate::monitor::Sample;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Terminal {
    pub ts: f64,
    pub kind: String,
    pub voltage: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Range {
    pub low: f64,
    pub high: f64,
    pub method: String,
}
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    pub discharge: Option<Range>,
    pub charge: Option<Range>,
    pub charge_voltage: Option<Range>,
    pub discharge_note: String,
    pub charge_note: String,
    pub voltage_target: Option<f64>,
}
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
pub fn estimate(
    history: &[Sample],
    marks: &[Terminal],
    cutoff_low: f64,
    cutoff_high: f64,
    target: Option<f64>,
) -> Forecast {
    let mut f = Forecast::default();
    let Some(last) = history.last() else {
        f.discharge_note = "Нужна история измерений".into();
        f.charge_note = "Нужна история измерений".into();
        return f;
    };
    let recent: Vec<_> = history
        .iter()
        .rev()
        .take_while(|r| last.ts - r.ts < 180.)
        .map(|r| r.battery)
        .collect();
    let power = median(recent);
    if power < -20. {
        f.charge_note = "Сейчас идёт разряд".into();
        f.discharge = learned(history, marks, "empty", last.voltage, power, last.ts);
        if f.discharge.is_none() {
            f.discharge = trend(history, -1., cutoff_high, cutoff_low);
        }
        f.discharge_note = if last.voltage <= cutoff_high {
            "Близко к наблюдаемому порогу отключения".into()
        } else if let Some(ref r) = f.discharge {
            r.method.clone()
        } else {
            "Нужен устойчивый тренд ≥ 20 мин; на плато прогноз скрыт".into()
        };
    } else if power > 20. {
        f.discharge_note = "Сейчас идёт зарядка".into();
        f.charge = learned(history, marks, "full", last.voltage, power, last.ts);
        f.charge_note = if let Some(ref r) = f.charge {
            r.method.clone()
        } else {
            "Для прогноза полного заряда нужен отмеченный завершённый цикл".into()
        };
        if let Some(target) = target.filter(|v| *v > last.voltage + 0.1 && *v < 35.) {
            f.charge_voltage = trend(history, 1., target, target);
            f.voltage_target = Some(target);
        }
    } else {
        f.discharge_note = "Нет устойчивого разряда".into();
        f.charge_note = "Нет устойчивой зарядки".into();
    }
    f
}

fn learned(
    history: &[Sample],
    marks: &[Terminal],
    kind: &str,
    voltage: f64,
    power: f64,
    current_ts: f64,
) -> Option<Range> {
    let direction = if kind == "full" { 1. } else { -1. };
    let mut predictions = Vec::new();
    for mark in marks
        .iter()
        .filter(|m| m.kind == kind && m.ts < current_ts - 600.)
    {
        let end = history.partition_point(|r| r.ts <= mark.ts);
        if end == 0 {
            continue;
        }
        let mut start = end - 1;
        while start > 0 {
            let row = &history[start - 1];
            let next = &history[start];
            if next.ts - row.ts > 75. || mark.ts - row.ts > 43200. || row.battery * direction < -20.
            {
                break;
            }
            start -= 1;
        }
        if mark.ts - history[start].ts < 600. {
            continue;
        }
        let mut best = None;
        for row in &history[start..end] {
            let relative = ((row.battery - power) / power).abs();
            let dv = (row.voltage - voltage).abs();
            let remaining = mark.ts - row.ts;
            if remaining < 60. || row.battery * direction <= 20. || dv > 0.18 || relative > 0.30 {
                continue;
            }
            let score = dv / 0.18 + relative / 0.30;
            if best.is_none_or(|(_, old)| score < old) {
                best = Some((remaining, score));
            }
        }
        if let Some((remaining, _)) = best {
            predictions.push(remaining);
        }
    }
    if predictions.is_empty() {
        return None;
    }
    predictions.sort_by(f64::total_cmp);
    let n = predictions.len();
    let low = predictions[n / 5] * if n < 3 { 0.55 } else { 0.75 };
    let high = predictions[(n * 4 / 5).min(n - 1)] * if n < 3 { 1.75 } else { 1.3 };
    Some(Range {
        low,
        high,
        method: format!(
            "По {} отмеченным циклам, при сходном напряжении и мощности",
            n
        ),
    })
}

fn trend(history: &[Sample], direction: f64, near: f64, far: f64) -> Option<Range> {
    let last = history.last()?;
    let mut recent = Vec::new();
    let mut previous = last.ts;
    for row in history.iter().rev() {
        if last.ts - row.ts > 1800. || previous - row.ts > 75. || row.battery * direction <= 20. {
            break;
        }
        recent.push(row);
        previous = row.ts;
    }
    if recent.len() < 30 || last.ts - recent.last()?.ts < 1200. {
        return None;
    }
    let average = recent.iter().map(|r| r.battery.abs()).sum::<f64>() / recent.len() as f64;
    let cv = (recent
        .iter()
        .map(|r| (r.battery.abs() - average).powi(2))
        .sum::<f64>()
        / recent.len() as f64)
        .sqrt()
        / average;
    if cv > 0.25 {
        return None;
    }
    let mut minutes: BTreeMap<i64, (f64, f64, usize)> = BTreeMap::new();
    for row in recent {
        let e = minutes.entry((row.ts / 60.) as i64).or_default();
        e.0 += row.ts;
        e.1 += row.voltage;
        e.2 += 1;
    }
    let points: Vec<(f64, f64)> = minutes
        .values()
        .map(|(t, v, n)| (t / *n as f64, v / *n as f64))
        .collect();
    if points.len() < 15 {
        return None;
    }
    let spread = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max)
        - points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    if spread < 0.14 {
        return None;
    }
    let mut slopes = Vec::new();
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            if b.0 - a.0 >= 300. {
                slopes.push((b.1 - a.1) / (b.0 - a.0) * direction);
            }
        }
    }
    if slopes.len() < 10 {
        return None;
    }
    slopes.sort_by(f64::total_cmp);
    let slow = slopes[slopes.len() / 4];
    let fast = slopes[slopes.len() * 3 / 4];
    if slow <= 0.000008 || fast <= 0. || fast / slow > 3. {
        return None;
    }
    let low = ((near - last.voltage) * direction).max(0.) / fast * 0.65;
    let high = ((far - last.voltage) * direction).max(0.) / slow * 1.5;
    let span = points.last()?.0 - points[0].0;
    // Do not extrapolate a short voltage slope far across an unknown discharge curve.
    if high > span * 3. || high > 21600. {
        return None;
    }
    Some(Range {
        low,
        high,
        method: "Грубый прогноз по тренду напряжения при стабильной мощности".into(),
    })
}
pub fn format_range(range: &Range) -> String {
    format!("≈ {} – {}", duration(range.low), duration(range.high))
}
fn duration(seconds: f64) -> String {
    let min = (seconds / 60.).round().max(0.) as u64;
    if min < 60 {
        format!("{min} мин")
    } else {
        format!("{} ч {:02} мин", min / 60, min % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn discharge() -> Vec<Sample> {
        (0..=360)
            .map(|i| Sample {
                ts: 10000. + i as f64 * 5.,
                voltage: 24.1 - i as f64 / 360. * 0.6,
                battery: -400.,
                load: 350.,
                soc: Some(99.),
                ..Default::default()
            })
            .collect()
    }
    #[test]
    fn independent_of_soc() {
        let history = discharge();
        let a = estimate(&history, &[], 23., 23.4, None);
        let mut altered = history.clone();
        for (i, r) in altered.iter_mut().enumerate() {
            r.soc = Some((i % 100) as f64);
        }
        let b = estimate(&altered, &[], 23., 23.4, None);
        assert_eq!(a.discharge, b.discharge);
        assert!(a.discharge.is_some());
    }
    #[test]
    fn plateau_is_not_a_countdown() {
        let mut history = discharge();
        for r in &mut history {
            r.voltage = 26.3;
        }
        assert!(estimate(&history, &[], 23., 23.4, None).discharge.is_none());
    }
    #[test]
    fn rejects_load_changes() {
        let mut history = discharge();
        for (i, r) in history.iter_mut().enumerate() {
            r.battery = if i % 2 == 0 { -100. } else { -1000. };
        }
        assert!(estimate(&history, &[], 23., 23.4, None).discharge.is_none());
    }
    #[test]
    fn charging_target_is_not_full() {
        let history: Vec<_> = discharge()
            .into_iter()
            .map(|mut r| {
                r.battery = 400.;
                r.voltage = 26. + (r.ts - 10000.) / 1800. * 0.6;
                r
            })
            .collect();
        let f = estimate(&history, &[], 23., 23.4, Some(26.8));
        assert!(f.charge.is_none());
        assert!(f.charge_voltage.is_some());
    }
    #[test]
    fn gaps_are_not_training() {
        let mut history = discharge();
        history.last_mut().unwrap().ts += 1000.;
        assert!(estimate(&history, &[], 23., 23.4, None).discharge.is_none());
    }
    #[test]
    fn learns_charge_from_marked_cycle() {
        let mut history: Vec<_> = (0..=360)
            .map(|i| Sample {
                ts: 10000. + i as f64 * 5.,
                voltage: 26. + i as f64 / 360.,
                battery: 400.,
                ..Default::default()
            })
            .collect();
        let mark = Terminal {
            ts: 11800.,
            kind: "full".into(),
            voltage: 27.,
        };
        history.push(Sample {
            ts: 20000.,
            voltage: 26.5,
            battery: 400.,
            ..Default::default()
        });
        let f = estimate(&history, &[mark], 23., 23.4, None);
        assert!(f.charge.is_some());
        assert!(f.discharge.is_none());
    }
}
