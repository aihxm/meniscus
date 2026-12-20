//! Dates, and the appointments of the calendars Windows knows.

use windows::ApplicationModel::Appointments::{AppointmentManager, AppointmentStoreAccessType};
use windows::Foundation::{DateTime, TimeSpan};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime,
};
use windows::core::Result;

/// A day, without time zone trouble.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Appointment {
    pub title: String,
    pub place: String,
    pub day: Day,
    /// "09:30", empty for the whole day.
    pub time: String,
}

const TICKS_PER_SECOND: i64 = 10_000_000;

fn local(ticks: i64) -> SYSTEMTIME {
    let f = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut out) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&f, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut out);
    }
    out
}

fn ticks(local: &SYSTEMTIME) -> i64 {
    let (mut utc, mut f) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        let _ = TzSpecificLocalTimeToSystemTime(None, local, &mut utc);
        let _ = SystemTimeToFileTime(&utc, &mut f);
    }
    (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64
}

pub fn now_ticks() -> i64 {
    let f = unsafe { GetSystemTimeAsFileTime() };
    (f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64
}

/// Hour, minute and second of the wall clock, with the fraction of the second.
pub fn wall_clock() -> (u32, u32, f32) {
    let t = unsafe { GetLocalTime() };
    (t.wHour as u32, t.wMinute as u32, t.wSecond as f32 + t.wMilliseconds as f32 / 1000.0)
}

/// "now", "5 min", "3 h", "Tue", "4 Mar".
pub fn age(at: i64) -> String {
    let s = ((now_ticks() - at) / TICKS_PER_SECOND).max(0);
    match s {
        0..60 => "now".into(),
        60..3600 => format!("{} min", s / 60),
        3600..86_400 => format!("{} h", s / 3600),
        86_400..518_400 => WEEKDAYS[local(at).wDayOfWeek as usize][..3].into(),
        _ => {
            let t = local(at);
            format!("{} {}", t.wDay, &MONTHS[(t.wMonth as usize).clamp(1, 12) - 1][..3])
        }
    }
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

impl Day {
    pub fn today() -> Self {
        let t = unsafe { GetLocalTime() };
        Self { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32 }
    }

    /// 0 is Sunday. Sakamoto's method.
    pub fn weekday(&self) -> u32 {
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.month < 3 { self.year - 1 } else { self.year };
        (y + y / 4 - y / 100 + y / 400 + T[self.month as usize - 1] + self.day as i32).rem_euclid(7) as u32
    }

    pub fn days_in_month(&self) -> u32 {
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0) => 29,
            2 => 28,
            _ => 31,
        }
    }

    pub fn add_months(&self, n: i32) -> Self {
        let m = self.year * 12 + self.month as i32 - 1 + n;
        let mut d = Self { year: m.div_euclid(12), month: m.rem_euclid(12) as u32 + 1, day: 1 };
        d.day = self.day.min(d.days_in_month());
        d
    }

    /// Number of the week by ISO 8601.
    pub fn week(&self) -> u32 {
        let first = Self { month: 1, day: 1, ..*self };
        let of_year = (1..self.month).map(|m| Self { month: m, ..first }.days_in_month()).sum::<u32>() + self.day;
        let weekday = (self.weekday() + 6) % 7 + 1;
        let w = (of_year + 10 - weekday) / 7;
        let long = |y: i32| {
            let p = |y: i32| (y + y / 4 - y / 100 + y / 400) % 7;
            p(y) == 4 || p(y - 1) == 3
        };
        match w {
            0 if long(self.year - 1) => 53,
            0 => 52,
            53 if !long(self.year) => 1,
            w => w,
        }
    }

    pub fn weekday_name(&self) -> &'static str {
        WEEKDAYS[self.weekday() as usize]
    }

    pub fn month_name(&self) -> &'static str {
        MONTHS[self.month as usize - 1]
    }

    fn start(&self) -> i64 {
        ticks(&SYSTEMTIME {
            wYear: self.year as u16,
            wMonth: self.month as u16,
            wDay: self.day as u16,
            ..Default::default()
        })
    }
}

/// Appointments of a month, from every calendar the user has connected to Windows. Blocks.
pub fn appointments(month: Day) -> Vec<Appointment> {
    let read = || -> Result<Vec<Appointment>> {
        let store = AppointmentManager::RequestStoreAsync(AppointmentStoreAccessType::AllCalendarsReadOnly)?.join()?;
        let first = Day { day: 1, ..month };
        let from = first.start();
        let span = TimeSpan { Duration: first.add_months(1).start() - from };
        let mut out = Vec::new();
        for a in store.FindAppointmentsAsync(DateTime { UniversalTime: from }, span)?.join()? {
            let t = local(a.StartTime()?.UniversalTime.max(from));
            let time = if a.AllDay()? { String::new() } else { format!("{:02}:{:02}", t.wHour, t.wMinute) };
            out.push(Appointment {
                title: a.Subject()?.to_string(),
                place: a.Location()?.to_string(),
                day: Day { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32 },
                time,
            });
        }
        out.sort_by(|a, b| (a.day, &a.time).cmp(&(b.day, &b.time)));
        Ok(out)
    };
    read().unwrap_or_else(|e| {
        crate::utils::log::warn(format!("calendar of Windows: {}", e.message()));
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn d(year: i32, month: u32, day: u32) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn weekdays_and_lengths() {
        assert_eq!(d(2026, 12, 20).weekday_name(), "Sunday");
        assert_eq!(d(2000, 2, 29).weekday_name(), "Tuesday");
        assert_eq!((d(2028, 2, 1).days_in_month(), d(2100, 2, 1).days_in_month()), (29, 28));
        assert_eq!(d(2026, 1, 31).add_months(1), d(2026, 2, 28));
        assert_eq!(d(2026, 1, 15).add_months(-1), d(2025, 12, 15));
    }

    #[test]
    fn weeks_follow_iso() {
        assert_eq!(d(2026, 12, 20).week(), 51);
        assert_eq!(d(2026, 1, 1).week(), 1);
        assert_eq!(d(2027, 1, 1).week(), 53);
        assert_eq!(d(2024, 12, 30).week(), 1);
        assert_eq!(d(2022, 1, 1).week(), 52);
    }

    #[test]
    fn ages_are_short() {
        let n = now_ticks();
        assert_eq!(age(n), "now");
        assert_eq!(age(n - 300 * TICKS_PER_SECOND), "5 min");
        assert_eq!(age(n - 7300 * TICKS_PER_SECOND), "2 h");
    }
}
