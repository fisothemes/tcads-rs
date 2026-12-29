use super::error::AdsTimeZoneInfoError;
use super::string::c_string;

/// The time zone set on the target, returned by a
/// [`SYSTEM_SERVICE_TIME_ZONE_INFO`](super::IndexOffset::SYSTEM_SERVICE_TIME_ZONE_INFO) read.
///
/// The offsets use the Windows sign: UTC = local time + bias. Use
/// [`utc_offset_minutes`](Self::utc_offset_minutes) for the usual one.
///
/// # Wire Format
///
/// | Offset | Size | Field                                                    |
/// |--------|------|----------------------------------------------------------|
/// | 0      | 4    | `bias`, `i32` in minutes                                 |
/// | 4      | 32   | `standard_name`                                          |
/// | 36     | 16   | `standard_start`, see [`AdsTimeZoneChange`]              |
/// | 52     | 4    | `standard_bias`, `i32` in minutes                        |
/// | 56     | 32   | `daylight_name`                                          |
/// | 88     | 16   | `daylight_start`, see [`AdsTimeZoneChange`]              |
/// | 104    | 4    | `daylight_bias`, `i32` in minutes                        |
/// | 108    | 4    | `period`, see [`AdsTimeZonePeriod`]                      |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdsTimeZoneInfo {
    bias: i32,
    standard_name: String,
    standard_start: Option<AdsTimeZoneChange>,
    standard_bias: i32,
    daylight_name: String,
    daylight_start: Option<AdsTimeZoneChange>,
    daylight_bias: i32,
    period: AdsTimeZonePeriod,
}

impl AdsTimeZoneInfo {
    /// Wire length of [`AdsTimeZoneInfo`] in bytes.
    pub const LENGTH: usize = 112;

    /// Returns the minutes to add to the local time to get UTC, without `standard_bias` and
    /// `daylight_bias`.
    pub fn bias(&self) -> i32 {
        self.bias
    }

    /// Returns the name of standard time, in the language of the target.
    pub fn standard_name(&self) -> &str {
        &self.standard_name
    }

    /// Returns when standard time starts, or `None` if the time zone has no daylight saving time.
    pub fn standard_start(&self) -> Option<AdsTimeZoneChange> {
        self.standard_start
    }

    /// Returns the minutes added to [`bias`](Self::bias) during standard time, usually `0`.
    pub fn standard_bias(&self) -> i32 {
        self.standard_bias
    }

    /// Returns the name of daylight saving time, in the language of the target.
    pub fn daylight_name(&self) -> &str {
        &self.daylight_name
    }

    /// Returns when daylight saving time starts, or `None` if the time zone does not have it.
    pub fn daylight_start(&self) -> Option<AdsTimeZoneChange> {
        self.daylight_start
    }

    /// Returns the minutes added to [`bias`](Self::bias) during daylight saving time, usually `-60`.
    pub fn daylight_bias(&self) -> i32 {
        self.daylight_bias
    }

    /// Returns whether standard or daylight saving time applied when this was read.
    pub fn period(&self) -> AdsTimeZonePeriod {
        self.period
    }

    /// Returns how many minutes the local time was ahead of UTC when this was read, e.g. `60` for
    /// UTC+1.
    pub fn utc_offset_minutes(&self) -> i32 {
        let extra = match self.period {
            AdsTimeZonePeriod::Standard => self.standard_bias,
            AdsTimeZonePeriod::Daylight => self.daylight_bias,
            AdsTimeZonePeriod::NotUsed | AdsTimeZonePeriod::Unknown(_) => 0,
        };

        self.bias.saturating_add(extra).saturating_neg()
    }

    /// Tries to parse [`AdsTimeZoneInfo`] from a byte slice.
    pub fn try_from_slice(data: &[u8]) -> Result<Self, AdsTimeZoneInfoError> {
        if data.len() != Self::LENGTH {
            return Err(AdsTimeZoneInfoError::UnexpectedLength {
                expected: Self::LENGTH,
                got: data.len(),
            });
        }

        let u32_at =
            |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);

        Ok(Self {
            bias: u32_at(0).cast_signed(),
            standard_name: c_string(&data[4..36]),
            standard_start: AdsTimeZoneChange::parse(&data[36..52]),
            standard_bias: u32_at(52).cast_signed(),
            daylight_name: c_string(&data[56..88]),
            daylight_start: AdsTimeZoneChange::parse(&data[88..104]),
            daylight_bias: u32_at(104).cast_signed(),
            period: u32_at(108).into(),
        })
    }
}

impl TryFrom<&[u8]> for AdsTimeZoneInfo {
    type Error = AdsTimeZoneInfoError;

    fn try_from(data: &[u8]) -> Result<Self, Self::Error> {
        Self::try_from_slice(data)
    }
}

/// When a time zone changes between standard and daylight saving time.
///
/// If [`year`](Self::year) is `0`, the change happens every year and [`day`](Self::day) counts
/// weekdays: `1` is the first [`day_of_week`](Self::day_of_week) of the month and `5` the last.
/// Otherwise it happens once, on the given day of the month.
///
/// # Wire Format
///
/// A Windows `SYSTEMTIME`. All fields are `u16`. The month is `0` if there is no change.
///
/// | Offset | Size | Field                              |
/// |--------|------|------------------------------------|
/// | 0      | 2    | `year`                             |
/// | 2      | 2    | `month`                            |
/// | 4      | 2    | `day_of_week`                      |
/// | 6      | 2    | `day`                              |
/// | 8      | 2    | `hour`                             |
/// | 10     | 2    | `minute`                           |
/// | 12     | 4    | seconds and milliseconds, not used |
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdsTimeZoneChange {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
}

impl AdsTimeZoneChange {
    /// Returns the year of the change, or `0` if it happens every year.
    pub fn year(&self) -> u16 {
        self.year
    }

    /// Returns the month, from `1` to `12`.
    pub fn month(&self) -> u16 {
        self.month
    }

    /// Returns the weekday, from `0` for Sunday to `6` for Saturday.
    pub fn day_of_week(&self) -> u16 {
        self.day_of_week
    }

    /// Returns which weekday of the month it is, or the day of the month if [`year`](Self::year) is
    /// not `0`.
    pub fn day(&self) -> u16 {
        self.day
    }

    /// Returns the hour in local time before the change.
    pub fn hour(&self) -> u16 {
        self.hour
    }

    /// Returns the minute in local time before the change.
    pub fn minute(&self) -> u16 {
        self.minute
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);

        (u16_at(2) != 0).then(|| Self {
            year: u16_at(0),
            month: u16_at(2),
            day_of_week: u16_at(4),
            day: u16_at(6),
            hour: u16_at(8),
            minute: u16_at(10),
        })
    }
}

/// Which part of its time zone the target was in.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdsTimeZonePeriod {
    /// The time zone has no daylight saving time.
    NotUsed,
    /// Standard time.
    Standard,
    /// Daylight saving time.
    Daylight,
    /// A value not defined in the library.
    Unknown(u32),
}

impl From<u32> for AdsTimeZonePeriod {
    fn from(value: u32) -> Self {
        match value {
            0 => Self::NotUsed,
            1 => Self::Standard,
            2 => Self::Daylight,
            value => Self::Unknown(value),
        }
    }
}

impl From<AdsTimeZonePeriod> for u32 {
    fn from(value: AdsTimeZonePeriod) -> Self {
        match value {
            AdsTimeZonePeriod::NotUsed => 0,
            AdsTimeZonePeriod::Standard => 1,
            AdsTimeZonePeriod::Daylight => 2,
            AdsTimeZonePeriod::Unknown(value) => value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(bias: i32, months: [u16; 2], period: u32) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&bias.to_le_bytes());
        for (name, month, extra) in [
            ("Standard Time", months[0], 0i32),
            ("Daylight Time", months[1], -60),
        ] {
            data.extend_from_slice(name.as_bytes());
            data.resize(data.len() + 32 - name.len(), 0);
            for value in [0, month, 0, 5, 2, 30, 0, 0] {
                data.extend_from_slice(&u16::to_le_bytes(value));
            }
            data.extend_from_slice(&extra.to_le_bytes());
        }
        data.extend_from_slice(&period.to_le_bytes());
        data
    }

    #[test]
    fn decodes_all_fields() {
        let info = AdsTimeZoneInfo::try_from_slice(&sample(-60, [10, 3], 2)).unwrap();

        assert_eq!(info.bias(), -60);
        assert_eq!(info.standard_name(), "Standard Time");
        assert_eq!(info.standard_bias(), 0);
        assert_eq!(info.standard_start().unwrap().month(), 10);
        assert_eq!(info.daylight_name(), "Daylight Time");
        assert_eq!(info.daylight_bias(), -60);
        assert_eq!(info.period(), AdsTimeZonePeriod::Daylight);

        let start = info.daylight_start().unwrap();
        assert_eq!((start.year(), start.month()), (0, 3));
        assert_eq!((start.day_of_week(), start.day()), (0, 5));
        assert_eq!((start.hour(), start.minute()), (2, 30));
    }

    #[test]
    fn utc_offset_depends_on_the_period() {
        let offset = |bias, period| {
            AdsTimeZoneInfo::try_from_slice(&sample(bias, [10, 3], period))
                .unwrap()
                .utc_offset_minutes()
        };

        assert_eq!(offset(-60, 1), 60);
        assert_eq!(offset(-60, 2), 120);
        assert_eq!(offset(300, 1), -300);
        assert_eq!(offset(300, 2), -240);
        assert_eq!(offset(-330, 0), 330);
        assert_eq!(offset(i32::MIN, 0), i32::MAX);
    }

    #[test]
    fn no_daylight_saving_time() {
        let info = AdsTimeZoneInfo::try_from_slice(&sample(0, [0, 0], 0)).unwrap();
        assert_eq!((info.standard_start(), info.daylight_start()), (None, None));
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(
            AdsTimeZoneInfo::try_from_slice(&[0; 108]),
            Err(AdsTimeZoneInfoError::UnexpectedLength {
                expected: 112,
                got: 108
            })
        );
    }
}
