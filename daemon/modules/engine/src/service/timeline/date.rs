use jiff::{
    Timestamp,
    civil::{Date, DateTime as CivilDateTime},
};

use crate::prelude::*;

/// Which value a timeline date was obtained from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineDateSource {
    Exif,
    CreationTime,
    Modified,
    ArchiveModified,
    FileName,
}

impl TimelineDateSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exif => "exif",
            Self::CreationTime => "creationTime",
            Self::Modified => "modified",
            Self::ArchiveModified => "archiveModified",
            Self::FileName => "fileName",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "exif" => Ok(Self::Exif),
            "creationTime" => Ok(Self::CreationTime),
            "modified" => Ok(Self::Modified),
            "archiveModified" => Ok(Self::ArchiveModified),
            "fileName" => Ok(Self::FileName),
            _ => Err(Error::new(ErrorKind::InvalidFormat).with_message(format!("unknown timeline date source: {value}"))),
        }
    }
}

/// The date and time without a time zone that orders an Entry in the timeline, and where it was obtained from.
///
/// A date obtained from a UTC instant also holds the instant, so that it can be converted again when the time zone is changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineDate {
    pub value: CivilDateTime,
    pub source: TimelineDateSource,
    pub instant: Option<Timestamp>,
}

impl TimelineDate {
    /// The form used in the index and the API. For years of 4 digits, the order of the strings is the order of the dates.
    pub const FORMAT: &'static str = "%Y-%m-%dT%H:%M:%S";

    /// Use the first value out of the file name, the contents, the Entry's modification time, and the containing archive's modification time.
    pub fn choose(zone: &TimelineZone, file_name: Option<Self>, content: Option<Self>, modified: Option<Timestamp>, archive_modified: Option<Timestamp>) -> Option<Self> {
        file_name
            .or(content)
            .or_else(|| modified.and_then(|time| Self::from_instant(zone, time, TimelineDateSource::Modified)))
            .or_else(|| archive_modified.and_then(|time| Self::from_instant(zone, time, TimelineDateSource::ArchiveModified)))
    }

    /// A value read by a file name rule. A rule time zone makes the value an instant in that zone.
    pub fn from_file_name(display: &TimelineZone, rule_zone: Option<&TimelineZone>, value: CivilDateTime) -> Option<Self> {
        match rule_zone {
            Some(rule_zone) => rule_zone.to_utc(value).and_then(|time| Self::from_instant(display, time, TimelineDateSource::FileName)),
            None => Self::in_range(value).then_some(Self {
                value,
                source: TimelineDateSource::FileName,
                instant: None,
            }),
        }
    }

    /// From the date an Exif was taken at (`YYYY-MM-DDTHH:MM:SS`). An unreadable value and a year that does not have 4 digits are `None`.
    pub fn from_exif(taken_at: &str) -> Option<Self> {
        let value = CivilDateTime::strptime(Self::FORMAT, taken_at).ok()?;
        Self::in_range(value).then_some(Self {
            value,
            source: TimelineDateSource::Exif,
            instant: None,
        })
    }

    pub fn from_creation_time(zone: &TimelineZone, time: Timestamp) -> Option<Self> {
        Self::from_instant(zone, time, TimelineDateSource::CreationTime)
    }

    fn from_instant(zone: &TimelineZone, time: Timestamp, source: TimelineDateSource) -> Option<Self> {
        let value = zone.local(time);
        Self::in_range(value).then_some(Self {
            value,
            source,
            instant: Some(time),
        })
    }

    /// From the values read from the index.
    pub fn parse(value: &str, source: &str, instant: Option<i64>) -> Result<Self> {
        let value = CivilDateTime::strptime(Self::FORMAT, value).map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message("unreadable timeline date"))?;
        let instant = instant.and_then(|nanos| Timestamp::from_nanosecond(i128::from(nanos)).ok());
        Ok(Self {
            value,
            source: TimelineDateSource::parse(source)?,
            instant,
        })
    }

    /// The same instant converted to another time zone. A value without an instant is returned unchanged.
    pub fn in_zone(self, zone: &TimelineZone) -> Self {
        match self.instant {
            Some(time) => Self { value: zone.local(time), ..self },
            None => self,
        }
    }

    pub fn text(&self) -> String {
        self.value.strftime(Self::FORMAT).to_string()
    }

    /// The original instant as the index holds it, in nanoseconds of UNIX time.
    pub fn instant_nanos(&self) -> Option<i64> {
        self.instant.and_then(|time| i64::try_from(time.as_nanosecond()).ok())
    }

    /// Midnight of the first day of the month after `YYYY-MM`. Every Entry of the month is dated before it.
    pub fn month_end(month: &str) -> Result<String> {
        let invalid = || Error::new(ErrorKind::InvalidInput).with_public_message("month must be YYYY-MM");
        let first = Date::strptime("%Y-%m-%d", format!("{month}-01")).map_err(|_| invalid())?;
        if month.len() != 7 {
            return Err(invalid());
        }
        let next = first.checked_add(jiff::Span::new().months(1)).map_err(|_| invalid())?;
        Ok(format!("{}T00:00:00", next.strftime("%Y-%m-%d")))
    }

    fn in_range(value: CivilDateTime) -> bool {
        (1000..=9999).contains(&value.year())
    }
}

/// The time zone that modification times and `creation_time` are converted to as timeline dates.
#[derive(Debug, Clone)]
pub struct TimelineZone {
    zone: jiff::tz::TimeZone,
    name: String,
}

impl TimelineZone {
    /// By its IANA name. Without one, it is taken from the environment variable `TZ` or the OS setting, and is UTC when neither gives one.
    pub fn new(name: Option<&str>) -> Result<Self> {
        let zone = match name {
            Some(name) => jiff::tz::TimeZone::get(name).map_err(|error| Error::from_error(error, ErrorKind::InvalidFormat).with_message(format!("unknown time zone: {name}")))?,
            None => jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC),
        };
        let name = zone.iana_name().map(str::to_string).unwrap_or_else(|| name.unwrap_or("UTC").to_string());
        Ok(Self { zone, name })
    }

    /// The name recorded in the index.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn local(&self, time: Timestamp) -> CivilDateTime {
        let local = self.zone.to_datetime(time);
        local.with().subsec_nanosecond(0).build().unwrap_or(local)
    }

    /// Turn a naive time in this zone into a UTC instant. A nonexistent or ambiguous time is resolved by jiff's default.
    pub fn to_utc(&self, value: CivilDateTime) -> Option<Timestamp> {
        self.zone.to_zoned_datetime(value).ok().map(|zoned| zoned.timestamp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> Timestamp {
        text.parse::<Timestamp>().unwrap()
    }

    #[test]
    fn choose_uses_the_first_available_value() -> testresult::TestResult {
        let zone = TimelineZone::new(Some("UTC"))?;
        let exif = TimelineDate::from_exif("2024-05-01T12:34:56");
        let modified = Some(utc("2025-01-02T03:04:05Z"));
        let archive = Some(utc("2026-01-01T00:00:00Z"));

        let chosen = TimelineDate::choose(&zone, exif, None, modified, archive).unwrap();
        assert_eq!((chosen.text(), chosen.source), ("2024-05-01T12:34:56".to_string(), TimelineDateSource::Exif));
        let chosen = TimelineDate::choose(&zone, None, None, modified, archive).unwrap();
        assert_eq!((chosen.text(), chosen.source), ("2025-01-02T03:04:05".to_string(), TimelineDateSource::Modified));
        let chosen = TimelineDate::choose(&zone, None, None, None, archive).unwrap();
        assert_eq!((chosen.text(), chosen.source), ("2026-01-01T00:00:00".to_string(), TimelineDateSource::ArchiveModified));
        assert_eq!(TimelineDate::choose(&zone, None, None, None, None), None);

        let file_name = TimelineDate::from_file_name(&zone, None, jiff::civil::date(2024, 4, 3).at(2, 1, 0, 0)).unwrap();
        let chosen = TimelineDate::choose(&zone, Some(file_name), exif, modified, archive).unwrap();
        assert_eq!((chosen.text(), chosen.source), ("2024-04-03T02:01:00".to_string(), TimelineDateSource::FileName));
        Ok(())
    }

    #[test]
    fn unreadable_exif_values_are_ignored() {
        assert_eq!(TimelineDate::from_exif("0000-00-00T00:00:00"), None);
        assert_eq!(TimelineDate::from_exif("2024:05:01 12:34:56"), None);
        assert_eq!(TimelineDate::from_exif("0999-01-01T00:00:00"), None);
    }

    #[test]
    fn an_unknown_time_zone_is_refused() {
        assert!(TimelineZone::new(Some("Not/AZone")).is_err());
    }
}
