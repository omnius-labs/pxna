use jiff::Timestamp;
use serde::Deserialize;

/// ffprobe が返す、コンテナと stream の `creation_time`。
pub(super) struct CreationTime;

impl CreationTime {
    /// MP4 と QuickTime の時刻の起点（1904-01-01 0 時 UTC）の UNIX 時刻。
    const QUICKTIME_EPOCH_SECS: i64 = -2_082_844_800;

    /// コンテナの値を先に、なければ値を持つ最初の stream の値を使う。
    /// 時刻を書かなかった file に現れる、時刻の起点ちょうどの値は、書かれていないものとみなす。
    pub(super) fn parse(output: &[u8]) -> Option<Timestamp> {
        #[derive(Deserialize)]
        struct ParsedCreationTimeProbe {
            format: Option<ParsedTagged>,
            #[serde(default)]
            streams: Vec<ParsedTagged>,
        }
        #[derive(Deserialize)]
        struct ParsedTagged {
            tags: Option<ParsedTags>,
        }
        #[derive(Deserialize)]
        struct ParsedTags {
            creation_time: Option<String>,
        }

        let probe: ParsedCreationTimeProbe = serde_json::from_slice(output).ok()?;
        probe
            .format
            .into_iter()
            .chain(probe.streams)
            .filter_map(|tagged| tagged.tags?.creation_time)
            .find_map(|value| Self::instant(&value))
    }

    fn instant(value: &str) -> Option<Timestamp> {
        let value = value.trim();
        let time = value.parse::<Timestamp>().ok().or_else(|| {
            jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", value)
                .ok()
                .and_then(|time| time.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok())
                .map(|time| time.timestamp())
        })?;
        (time.as_second() != Self::QUICKTIME_EPOCH_SECS && time.as_second() != 0).then_some(time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_time_prefers_the_container_and_ignores_epoch_values() {
        let both = br#"{"streams":[{"tags":{"creation_time":"2023-01-02T03:04:05.000000Z"}}],"format":{"tags":{"creation_time":"2024-05-01T12:34:56.000000Z"}}}"#;
        assert_eq!(CreationTime::parse(both).map(|time| time.to_string()), Some("2024-05-01T12:34:56Z".to_string()));
        let stream_only = br#"{"streams":[{},{"tags":{"creation_time":"2023-01-02T03:04:05Z"}}],"format":{"tags":{}}}"#;
        assert_eq!(CreationTime::parse(stream_only).map(|time| time.to_string()), Some("2023-01-02T03:04:05Z".to_string()));
        let epoch = br#"{"streams":[],"format":{"tags":{"creation_time":"1904-01-01T00:00:00.000000Z"}}}"#;
        assert_eq!(CreationTime::parse(epoch), None);
        let unix_epoch = br#"{"streams":[],"format":{"tags":{"creation_time":"1970-01-01T00:00:00Z"}}}"#;
        assert_eq!(CreationTime::parse(unix_epoch), None);
        assert_eq!(CreationTime::parse(br#"{"streams":[],"format":{}}"#), None);
        assert_eq!(CreationTime::parse(b"not json"), None);
    }
}
