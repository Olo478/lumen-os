//! Дата/время без внешних зависимостей. Время отображается в UTC+3 (МСК).

use std::time::{SystemTime, UNIX_EPOCH};

pub const TZ_OFFSET: i64 = 3 * 3600;

const MONTHS: [&str; 12] = [
    "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября",
    "октября", "ноября", "декабря",
];
const WEEKDAYS: [&str; 7] = ["вс", "пн", "вт", "ср", "чт", "пт", "сб"];

pub fn now_local() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    secs + TZ_OFFSET
}

/// Дни от эпохи -> (год, месяц 1..12, день 1..31).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as i64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn weekday_index(local_secs: i64) -> usize {
    let days = local_secs.div_euclid(86400);
    ((days + 4).rem_euclid(7)) as usize
}

pub fn fmt_hhmm(local_secs: i64) -> String {
    let s = local_secs.rem_euclid(86400);
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}

pub fn fmt_date_full(local_secs: i64) -> String {
    let days = local_secs.div_euclid(86400);
    let (_, m, d) = civil_from_days(days);
    let wd = weekday_index(local_secs);
    format!("{}, {} {}", WEEKDAYS[wd], d, MONTHS[(m - 1) as usize])
}

pub fn fmt_datetime_short(local_secs: i64) -> String {
    let days = local_secs.div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let s = local_secs.rem_euclid(86400);
    format!(
        "{:02}.{:02}.{} {:02}:{:02}",
        d,
        m,
        y % 100,
        s / 3600,
        (s % 3600) / 60
    )
}

const MONTHS_NOM: [&str; 12] = [
    "Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август",
    "Сентябрь", "Октябрь", "Ноябрь", "Декабрь",
];

pub fn month_name_nom(m: u32) -> &'static str {
    MONTHS_NOM[((m.max(1) - 1) % 12) as usize]
}

pub fn month_name_gen(m: u32) -> &'static str {
    MONTHS[((m.max(1) - 1) % 12) as usize]
}

pub const WEEKDAYS_MON: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];

/// Дни от эпохи -> дата (обратная к civil_from_days).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m as i64 - 3 } else { m as i64 + 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// День недели: понедельник = 0 .. воскресенье = 6.
pub fn weekday_mon0(y: i64, m: u32, d: u32) -> usize {
    let days = days_from_civil(y, m, d);
    ((days + 3).rem_euclid(7)) as usize
}

pub fn ymd_local(local_secs: i64) -> (i64, u32, u32) {
    civil_from_days(local_secs.div_euclid(86400))
}

pub fn fmt_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{} ч {} мин", h, m)
    } else {
        format!("{} мин", m)
    }
}
