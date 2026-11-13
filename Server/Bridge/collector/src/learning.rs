//! Uses marked real cycle endings; never learns from the inverter's SOC gauge.
use glass_energy::{
    battery,
    forecast::{self, Terminal},
    monitor::Sample,
};
use serde_json::{Value, json};
fn cycles_from_method(method: &str) -> usize {
    if method.starts_with("По ") {
        method
            .split_whitespace()
            .nth(1)
            .and_then(|x| x.parse().ok())
            .unwrap_or(0)
    } else {
        0
    }
}
pub fn predict(history: &[Sample], marks: &[Terminal]) -> Option<Value> {
    let mut model = battery::project(history, marks, &battery::Profile::default(), 23.4)?;
    let learned = forecast::estimate(history, marks, 23., 23.4, None);
    let mut runtime_method = model.label.clone();
    let mut charge_method = model.label.clone();
    let mut runtime_matches = 0;
    let mut charge_matches = 0;
    if let Some(range) = learned.discharge.filter(|r| r.method.starts_with("По ")) {
        runtime_matches = cycles_from_method(&range.method);
        runtime_method = range.method.clone();
        model.discharge = range;
    }
    if let Some(range) = learned.charge.filter(|r| r.method.starts_with("По ")) {
        charge_matches = cycles_from_method(&range.method);
        charge_method = range.method.clone();
        model.charge = range;
    }
    let last = history.last()?;
    let complete = marks
        .iter()
        .filter(|m| m.kind == "full")
        .max_by(|a, b| a.ts.total_cmp(&b.ts))
        .is_some_and(|m| {
            last.ts - m.ts <= 900.
                && last.ts >= m.ts
                && last.voltage >= 27.
                && last.battery.abs() < 50.
        });
    let matching = if last.battery > 20. {
        charge_matches
    } else {
        runtime_matches
    };
    let quality = if matching >= 3 { "medium" } else { "low" };
    let method = if last.battery > 20. {
        charge_method.clone()
    } else {
        runtime_method.clone()
    };
    let observed_hours = history
        .windows(2)
        .map(|p| {
            let dt = p[1].ts - p[0].ts;
            if dt > 0. && dt <= 75. { dt } else { 0. }
        })
        .sum::<f64>()
        / 3600.;
    Some(
        json!({"runtime_minutes":(model.discharge.low+model.discharge.high)/120.,"charge_minutes":if complete{0.}else{(model.charge.low+model.charge.high)/120.},
 "runtime_low_minutes":model.discharge.low/60.,"runtime_high_minutes":model.discharge.high/60.,"charge_low_minutes":model.charge.low/60.,"charge_high_minutes":model.charge.high/60.,
 "runtime_scenario":model.discharge_scenario,"charge_scenario":model.charge_scenario,"charge_complete":complete,"low_confidence":quality=="low","confidence":quality,
 "method":method,"runtime_method":runtime_method,"charge_method":charge_method,"matching_cycles":matching,"calibration_marks":marks.len(),"observed_hours":observed_hours,"samples":history.len()}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample(ts: f64, power: f64, voltage: f64, soc: f64) -> Sample {
        Sample {
            ts,
            battery: power,
            voltage,
            soc: Some(soc),
            load: 350.,
            ..Default::default()
        }
    }
    #[test]
    fn reported_soc_cannot_train_prediction() {
        let a = vec![sample(1000., -400., 26.2, 1.)];
        let b = vec![sample(1000., -400., 26.2, 100.)];
        assert_eq!(
            predict(&a, &[]).unwrap()["runtime_minutes"],
            predict(&b, &[]).unwrap()["runtime_minutes"]
        );
    }
    #[test]
    fn confirmed_full_changes_energy_anchor() {
        let h = vec![
            sample(1000., -400., 26.2, 40.),
            sample(1005., -400., 26.2, 40.),
        ];
        let m = vec![Terminal {
            ts: 1000.,
            kind: "full".into(),
            voltage: 28.2,
        }];
        assert!(
            predict(&h, &m).unwrap()["runtime_minutes"]
                .as_f64()
                .unwrap()
                > predict(&h, &[]).unwrap()["runtime_minutes"]
                    .as_f64()
                    .unwrap()
        );
    }
    #[test]
    fn gaps_do_not_count_as_observed_time() {
        let h = vec![
            sample(1000., -400., 26.2, 40.),
            sample(1005., -400., 26.2, 40.),
            sample(10000., -400., 26.2, 40.),
        ];
        assert!(
            (predict(&h, &[]).unwrap()["observed_hours"]
                .as_f64()
                .unwrap()
                - 5. / 3600.)
                .abs()
                < 1e-6
        );
    }
    #[test]
    fn matches_real_marked_discharge_cycle() {
        let mut h: Vec<_> = (0..=360)
            .map(|i| {
                sample(
                    1000. + i as f64 * 5.,
                    -400.,
                    26.5 - i as f64 / 360. * 3.2,
                    99.,
                )
            })
            .collect();
        let m = vec![Terminal {
            ts: 2800.,
            kind: "empty".into(),
            voltage: 23.3,
        }];
        h.push(sample(10000., -400., 25., 10.));
        let p = predict(&h, &m).unwrap();
        assert_eq!(p["matching_cycles"], 1);
        assert!(p["runtime_method"].as_str().unwrap().starts_with("По 1"));
        assert_eq!(p["confidence"], "low");
    }
}
