//! The Win32 calls of the zone reader: the system's time zone and its rules for a year, and,
//! for the tests, the list of every zone and Windows' own conversion to a zone's local time.

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, GetTimeZoneInformationForYear,
    TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
};

use crate::zone::{RuleDate, YearRules, ZoneError, ZoneNow};

fn os_error(call: &'static str, error: &windows::core::Error) -> ZoneError {
    ZoneError::Os { call, detail: error.message() }
}

const fn rule_date(time: &SYSTEMTIME) -> RuleDate {
    RuleDate {
        year: time.wYear,
        month: time.wMonth,
        day_of_week: time.wDayOfWeek,
        day: time.wDay,
        hour: time.wHour,
        minute: time.wMinute,
        second: time.wSecond,
        millisecond: time.wMilliseconds,
    }
}

/// A time zone as Windows describes it: its key name in the registry, where its rules for
/// each year are, and the one rule kept beside them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Zone(DYNAMIC_TIME_ZONE_INFORMATION);

impl Zone {
    /// The system's time zone.
    pub(crate) fn current() -> Result<Self, ZoneError> {
        let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
        // SAFETY: `info` is a writable DYNAMIC_TIME_ZONE_INFORMATION that lives across the
        // call, which is all the call asks of its one argument.
        let id = unsafe { GetDynamicTimeZoneInformation(&raw mut info) };
        if id == TIME_ZONE_ID_INVALID {
            // Read at once, before another call on this thread replaces the error.
            let error = windows::core::Error::from_thread();
            return Err(os_error("GetDynamicTimeZoneInformation", &error));
        }
        Ok(Self(info))
    }

    /// Whether the zone's rules for each year are off, and the one rule kept beside them.
    pub(crate) const fn now(&self) -> ZoneNow {
        ZoneNow {
            dynamic_disabled: self.0.DynamicDaylightTimeDisabled,
            fixed: YearRules {
                bias_min: self.0.Bias,
                standard_date: rule_date(&self.0.StandardDate),
                standard_bias_min: self.0.StandardBias,
                daylight_date: rule_date(&self.0.DaylightDate),
                daylight_bias_min: self.0.DaylightBias,
            },
        }
    }

    /// The zone's rules for the local year `year`.
    pub(crate) fn rules_for(&self, year: u16) -> Result<YearRules, ZoneError> {
        let mut info = TIME_ZONE_INFORMATION::default();
        // SAFETY: the zone is a DYNAMIC_TIME_ZONE_INFORMATION that Windows filled and `info` a
        // writable TIME_ZONE_INFORMATION; both live across the call, which keeps neither.
        unsafe { GetTimeZoneInformationForYear(year, Some(&raw const self.0), &raw mut info) }
            .map_err(|error| os_error("GetTimeZoneInformationForYear", &error))?;
        Ok(YearRules {
            bias_min: info.Bias,
            standard_date: rule_date(&info.StandardDate),
            standard_bias_min: info.StandardBias,
            daylight_date: rule_date(&info.DaylightDate),
            daylight_bias_min: info.DaylightBias,
        })
    }
}

/// What the tests check the reader against: every zone Windows ships, and Windows' own
/// conversion of a UTC time to a zone's local time.
#[cfg(test)]
mod oracle {
    use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, SYSTEMTIME, WIN32_ERROR};
    use windows::Win32::System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
        SystemTimeToTzSpecificLocalTime, SystemTimeToTzSpecificLocalTimeEx, TIME_ZONE_INFORMATION,
    };

    use super::{Zone, os_error, rule_date};
    use crate::zone::{RuleDate, ZoneError};

    /// More zones than Windows has ever shipped, so a list that never ends stops.
    const MAX_ZONES: u32 = 4096;

    impl Zone {
        /// Every time zone in this PC's registry.
        pub(crate) fn all() -> Result<Vec<Self>, ZoneError> {
            let mut zones = Vec::new();
            for index in 0..MAX_ZONES {
                let mut info = DYNAMIC_TIME_ZONE_INFORMATION::default();
                // SAFETY: `info` is a writable DYNAMIC_TIME_ZONE_INFORMATION that lives across
                // the call, and any index is allowed: one past the end is answered with
                // ERROR_NO_MORE_ITEMS.
                let status =
                    WIN32_ERROR(unsafe { EnumDynamicTimeZoneInformation(index, &raw mut info) });
                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status != ERROR_SUCCESS {
                    let error = windows::core::Error::from(status);
                    return Err(os_error("EnumDynamicTimeZoneInformation", &error));
                }
                zones.push(Self(info));
            }
            Ok(zones)
        }

        /// This zone as Windows keeps it with "Adjust for daylight saving time automatically"
        /// off: the rules per year disabled, and a fixed rule with no change dates.
        pub(crate) fn with_daylight_off(mut self) -> Self {
            self.0.DynamicDaylightTimeDisabled = true;
            self.0.StandardDate = SYSTEMTIME::default();
            self.0.DaylightDate = SYSTEMTIME::default();
            self
        }

        /// The one rule kept beside the rules per year, without the key name that leads to them.
        const fn fixed_rule(&self) -> TIME_ZONE_INFORMATION {
            TIME_ZONE_INFORMATION {
                Bias: self.0.Bias,
                StandardName: self.0.StandardName,
                StandardDate: self.0.StandardDate,
                StandardBias: self.0.StandardBias,
                DaylightName: self.0.DaylightName,
                DaylightDate: self.0.DaylightDate,
                DaylightBias: self.0.DaylightBias,
            }
        }

        /// The zone's key name in the registry, such as `Eastern Standard Time`.
        pub(crate) fn key_name(&self) -> String {
            let name = &self.0.TimeZoneKeyName;
            let length = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
            String::from_utf16_lossy(name.get(..length).unwrap_or_default())
        }

        /// The zone's local time at the UTC time `utc`, as Windows converts it: with the zone's
        /// rules for that year, or with its one fixed rule when those are disabled. Then the
        /// conversion is given only the fixed rule, because `SystemTimeToTzSpecificLocalTimeEx`
        /// still applies the registry's daylight time to a zone marked disabled, which the
        /// system's own clock does not. `day_of_week` is not read.
        pub(crate) fn local_time(&self, utc: &RuleDate) -> Result<RuleDate, ZoneError> {
            let utc = SYSTEMTIME {
                wYear: utc.year,
                wMonth: utc.month,
                wDayOfWeek: 0,
                wDay: utc.day,
                wHour: utc.hour,
                wMinute: utc.minute,
                wSecond: utc.second,
                wMilliseconds: utc.millisecond,
            };
            let mut local = SYSTEMTIME::default();
            if self.0.DynamicDaylightTimeDisabled {
                let fixed = self.fixed_rule();
                // SAFETY: `fixed` is a TIME_ZONE_INFORMATION, `utc` a SYSTEMTIME and `local` a
                // writable one; all three live across the call, which keeps none of them.
                unsafe {
                    SystemTimeToTzSpecificLocalTime(
                        Some(&raw const fixed),
                        &raw const utc,
                        &raw mut local,
                    )
                }
                .map_err(|error| os_error("SystemTimeToTzSpecificLocalTime", &error))?;
                return Ok(rule_date(&local));
            }
            // SAFETY: the zone is a DYNAMIC_TIME_ZONE_INFORMATION that Windows filled, `utc` a
            // SYSTEMTIME and `local` a writable one; all three live across the call, which
            // keeps none of them.
            unsafe {
                SystemTimeToTzSpecificLocalTimeEx(
                    Some(&raw const self.0),
                    &raw const utc,
                    &raw mut local,
                )
            }
            .map_err(|error| os_error("SystemTimeToTzSpecificLocalTimeEx", &error))?;
            Ok(rule_date(&local))
        }
    }
}
