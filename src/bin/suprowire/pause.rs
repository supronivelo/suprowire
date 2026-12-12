//! A deadline belongs to the calling chat. Only use absolute times with an
//! explicit offset, including on machines in a different time zone.
use crate::pairing::{self, Host};
use clap::Args;
use serde_json::Value;
use suprowire::{Error, Result};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Args)]
pub struct Pause {
    /// Duration, e.g. 30m, 2h or 1d.
    #[arg(
        long = "for",
        required_unless_present = "until",
        conflicts_with = "until"
    )]
    duration: Option<String>,
    /// Future RFC 3339 timestamp with an explicit UTC offset.
    #[arg(long)]
    until: Option<String>,
    #[arg(long)]
    client: Option<Host>,
}

pub fn timestamp(seconds: i64) -> Result<String> {
    OffsetDateTime::from_unix_timestamp(seconds)
        .map_err(|_| Error::invalid("pause deadline"))?
        .format(&Rfc3339)
        .map_err(|_| Error::invalid("pause deadline"))
}

impl Pause {
    fn deadline(&self, now: i64) -> Result<i64> {
        let invalid = || {
            Error::local(
                "invalid_deadline",
                "Use a positive duration such as 2h or a future RFC 3339 time with an offset.",
            )
        };
        let seconds = match (self.duration.as_deref(), self.until.as_deref()) {
            (Some(value), None) => {
                let scale = match value.as_bytes().last() {
                    Some(b's') => 1,
                    Some(b'm') => 60,
                    Some(b'h') => 3600,
                    Some(b'd') => 86400,
                    _ => return Err(invalid()),
                };
                value[..value.len() - 1]
                    .parse::<i64>()
                    .ok()
                    .and_then(|v| v.checked_mul(scale))
                    .and_then(|v| now.checked_add(v))
                    .ok_or_else(invalid)?
            }
            (None, Some(at)) => OffsetDateTime::parse(at, &Rfc3339)
                .map_err(|_| invalid())?
                .unix_timestamp(),
            _ => return Err(invalid()),
        };
        if seconds <= now {
            return Err(invalid());
        }
        timestamp(seconds)?;
        Ok(seconds)
    }

    pub fn run(self) -> Result<Value> {
        let end = self.deadline(OffsetDateTime::now_utc().unix_timestamp())?;
        pairing::set_pause(Host::detect(self.client)?, Some(end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadlines_are_explicit_and_bounded() {
        let parse = |duration: Option<&str>, until: Option<&str>| {
            Pause {
                duration: duration.map(str::to_owned),
                until: until.map(str::to_owned),
                client: None,
            }
            .deadline(100)
        };
        assert_eq!(parse(Some("2h"), None).unwrap(), 7300);
        assert_eq!(
            parse(None, Some("1970-01-01T04:00:00+02:00")).unwrap(),
            7200
        );
        for bad in ["0s", "3", "-1h", "2x", "9223372036854775807d", "99😀"] {
            assert!(parse(Some(bad), None).is_err());
        }
        for bad in ["1970-01-01T00:01:00Z", "2030-01-01T09:00:00"] {
            assert!(parse(None, Some(bad)).is_err());
        }
    }
}
