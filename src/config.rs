use std::env;
use std::time::Duration;

pub struct Config {
    pub database: String,
    pub listen: String,
    pub meili_url: String,
    pub meili_key: Option<String>,
    pub healthcheck: Option<String>,
}

fn var(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_string())
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            database: var("DATABASE_PATH", "hylla.db"),
            listen: var("LISTEN_ADDR", "0.0.0.0:3000"),
            meili_url: var("MEILI_URL", "http://localhost:7700"),
            meili_key: env::var("MEILI_MASTER_KEY").ok().filter(|k| !k.is_empty()),
            healthcheck: env::var("HEALTHCHECK_URL").ok().filter(|u| !u.is_empty()),
        }
    }
}

pub fn delay(source: &str) -> Duration {
    let ms = env::var(format!("{}_DELAY_MS", source.to_uppercase())).ok();
    Duration::from_millis(ms.and_then(|ms| ms.parse().ok()).unwrap_or(300))
}
