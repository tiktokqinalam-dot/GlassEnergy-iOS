use crate::monitor::Sample;

/// Register 108 is a bitmask, not a single front-panel error number.
/// Bits 0 and 2 remain vendor-specific in the selected SMG register map.
pub fn warnings(mask: u32) -> Vec<String> {
    let names: [Option<&str>; 21] = [
        None,
        Some("Нестабильная форма напряжения сети"),
        None,
        Some("Низкое напряжение сети"),
        Some("Повышенная частота сети"),
        Some("Пониженная частота сети"),
        Some("Низкое напряжение солнечных панелей"),
        Some("Повышенная температура"),
        Some("Низкое напряжение батареи"),
        Some("Батарея не подключена"),
        Some("Перегрузка"),
        Some("Выравнивающая зарядка батареи"),
        Some("Разряд ниже порога восстановления"),
        Some("Ограничение выходной мощности"),
        Some("Вентилятор заблокирован"),
        Some("Недостаточно солнечной энергии"),
        Some("Нет связи между параллельными инверторами"),
        Some("Не совпадают режимы параллельной работы"),
        Some("Различается напряжение параллельных батарей"),
        Some("Нарушена связь с литиевой батареей"),
        Some("Ток разряда превышает заданный предел"),
    ];
    (0..32)
        .filter(|bit| mask & (1u32 << bit) != 0)
        .map(|bit| {
            names
                .get(bit)
                .copied()
                .flatten()
                .map(str::to_string)
                .unwrap_or_else(|| format!("Нерасшифрованный сигнал прошивки (бит {bit})"))
        })
        .collect()
}

/// Net power imbalance, not a dedicated measurement of inverter idle draw.
/// Battery power is positive on charge, negative on discharge.
pub fn inverter_and_losses(samples: &[Sample]) -> Option<f64> {
    let last = samples.last()?;
    let rows: Vec<_> = samples
        .iter()
        .rev()
        .take_while(|r| last.ts - r.ts <= 30.)
        .collect();
    if rows.is_empty() {
        return None;
    }
    let mut sum = 0.;
    for r in &rows {
        if ![r.grid, r.pv, r.battery, r.load]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        sum += r.grid + r.pv - r.battery - r.load;
    }
    let loss = sum / rows.len() as f64;
    if loss < 0. { None } else { Some(loss) }
}

pub fn chart_tick(seconds_ago: f64) -> String {
    let minutes = (seconds_ago / 60.).round().max(0.) as u64;
    if minutes == 0 {
        return "Сейчас".into();
    }
    if minutes <= 60 {
        return format!("−{minutes} мин");
    }
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours >= 24 && rest == 0 {
        let days = hours / 24;
        let h = hours % 24;
        return if h == 0 {
            format!("−{days} дн")
        } else {
            format!("−{days} дн {h} ч")
        };
    }
    if rest == 0 {
        format!("−{hours} ч")
    } else {
        format!("−{hours} ч {rest} мин")
    }
}

pub fn nice_axis(min: f64, max: f64) -> (f64, f64, f64) {
    let span = (max - min).max(1.);
    let raw = span / 5.;
    let magnitude = 10_f64.powf(raw.log10().floor());
    let fraction = raw / magnitude;
    let unit = if fraction <= 1. {
        1.
    } else if fraction <= 2. {
        2.
    } else if fraction <= 2.5 {
        2.5
    } else if fraction <= 5. {
        5.
    } else {
        10.
    };
    let step = unit * magnitude;
    (
        (min / step).floor() * step,
        (max / step).ceil() * step,
        step,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn warning_65_is_two_flags_not_error_65() {
        let labels = warnings(65);
        assert_eq!(labels.len(), 2);
        assert!(labels[0].contains("Нерасшифрованный"));
        assert!(labels[1].contains("солнечных"));
        assert!(!labels.iter().any(|x| x.contains("батареи")));
    }
    #[test]
    fn warning_zero_is_empty() {
        assert!(warnings(0).is_empty());
    }
    #[test]
    fn loss_is_not_hardcoded_70() {
        let row = Sample {
            battery: -511.,
            load: 420.,
            ..Default::default()
        };
        assert_eq!(inverter_and_losses(&[row]), Some(91.));
    }
    #[test]
    fn loss_accounts_for_charge_and_solar() {
        let row = Sample {
            grid: 1000.,
            pv: 200.,
            battery: 600.,
            load: 500.,
            ..Default::default()
        };
        assert_eq!(inverter_and_losses(&[row]), Some(100.));
    }
    #[test]
    fn negative_imbalance_is_not_zero_idle_draw() {
        let row = Sample {
            battery: -400.,
            load: 420.,
            ..Default::default()
        };
        assert_eq!(inverter_and_losses(&[row]), None);
    }
    #[test]
    fn hour_ticks_dont_repeat_rounded_hours() {
        let labels: Vec<_> = [3600., 2700., 1800., 900., 0.]
            .into_iter()
            .map(chart_tick)
            .collect();
        assert_eq!(
            labels,
            ["−60 мин", "−45 мин", "−30 мин", "−15 мин", "Сейчас"]
        );
    }
    #[test]
    fn plot_axis_uses_round_values() {
        assert_eq!(nice_axis(0., 476.), (0., 500., 100.));
    }
}
