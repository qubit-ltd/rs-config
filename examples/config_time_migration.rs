// =============================================================================
//    Copyright (c) 2025 - 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

use qubit_config::Config;
use serde::Deserialize;
use time::Date;
use time::PrimitiveDateTime;
use time::Time;
use time::UtcDateTime;

mod temporal_text {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::de::Error;
    use time::Date;
    use time::PrimitiveDateTime;
    use time::Time;
    use time::UtcDateTime;

    pub fn date<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
        Date::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Time, D::Error> {
        Time::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn datetime<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PrimitiveDateTime, D::Error> {
        PrimitiveDateTime::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Iso8601::DEFAULT,
        )
        .map_err(D::Error::custom)
    }

    pub fn instant<'de, D: Deserializer<'de>>(deserializer: D) -> Result<UtcDateTime, D::Error> {
        UtcDateTime::parse(
            &String::deserialize(deserializer)?,
            &time::format_description::well_known::Rfc3339,
        )
        .map_err(D::Error::custom)
    }
}

#[derive(Deserialize)]
struct Schedule {
    #[serde(deserialize_with = "temporal_text::date")]
    date: Date,
    #[serde(deserialize_with = "temporal_text::time")]
    time: Time,
    #[serde(deserialize_with = "temporal_text::datetime")]
    starts_at: PrimitiveDateTime,
    #[serde(deserialize_with = "temporal_text::instant")]
    published_at: UtcDateTime,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::new();
    config.set("schedule.date", "2026-04-09")?;
    config.set("schedule.time", "12:34:56")?;
    config.set("schedule.starts_at", "2026-04-09T12:34:56")?;
    config.set("schedule.published_at", "2026-04-09T12:34:56Z")?;

    let date: Date = config.get("schedule.date")?;
    let time: Time = config.get("schedule.time")?;
    let starts_at: PrimitiveDateTime = config.get("schedule.starts_at")?;
    let published_at: UtcDateTime = config.get("schedule.published_at")?;
    assert_eq!((date.year(), date.month() as u8, date.day()), (2026, 4, 9));
    assert_eq!((time.hour(), time.minute(), time.second()), (12, 34, 56));
    assert_eq!(starts_at.date(), date);
    assert_eq!(starts_at.time(), time);
    assert_eq!(published_at.date(), date);
    assert_eq!(published_at.time(), time);

    let schedule: Schedule = config.deserialize("schedule")?;
    assert_eq!(schedule.date, date);
    assert_eq!(schedule.time, time);
    assert_eq!(schedule.starts_at, starts_at);
    assert_eq!(schedule.published_at, published_at);

    config.set("schedule.date", "not-a-date")?;
    assert!(config.get::<Date>("schedule.date").is_err());
    assert!(config.deserialize::<Schedule>("schedule").is_err());
    Ok(())
}
