use std::{env, str::FromStr};

use chrono_tz::Tz;

/// Settings read once from environment variables at startup.
#[derive(Debug)]
pub struct Config {
    pub token: String,
    pub desired_retention: f64,
    pub new_per_day: u32,
    pub tz: Tz,
    pub db_path: String,
    pub listen_addr: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let token = var("FSRS_TOKEN").ok_or("FSRS_TOKEN must be set to a non-empty token")?;
        let desired_retention = parse("DESIRED_RETENTION", 0.9)?;
        if !(desired_retention > 0.0 && desired_retention < 1.0) {
            return Err(format!(
                "DESIRED_RETENTION must be between 0 and 1, got {desired_retention}"
            ));
        }
        Ok(Self {
            token,
            desired_retention,
            new_per_day: parse("NEW_PER_DAY", 20)?,
            tz: parse("TZ", Tz::UTC)?,
            db_path: var("DB_PATH").unwrap_or_else(|| "/data/fsrs-items.db".into()),
            listen_addr: var("LISTEN_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into()),
        })
    }
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn parse<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match var(name) {
        None => Ok(default),
        Some(v) => v
            .trim()
            .parse()
            .map_err(|_| format!("{name} has an invalid value: {v:?}")),
    }
}
