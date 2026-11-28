use std::env;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub edition: String, // "personal" | "enterprise"
    pub host: String,
    pub port: u16,
    pub db_path: String,
    pub jwt_secret: String,
    pub static_dir: String,
    pub max_concurrent_fetches: usize,
    pub poll_interval_secs: u64,
}

impl AppConfig {
    pub fn is_personal(&self) -> bool {
        self.edition.eq_ignore_ascii_case("personal")
    }

    pub fn from_env() -> Self {
        let edition = env::var("PULSEFEED_EDITION")
            .unwrap_or_else(|_| "personal".to_string())
            .to_lowercase();
        let edition = if edition == "enterprise" {
            "enterprise".to_string()
        } else {
            "personal".to_string()
        };

        let jwt_secret = match env::var("PULSEFEED_JWT_SECRET") {
            Ok(s) if s.trim().len() >= 24 => s.trim().to_string(),
            _ if edition == "enterprise" => {
                panic!("SECURITY ERROR: PULSEFEED_JWT_SECRET must be set to at least 24 characters in Enterprise Edition.");
            }
            _ => "pulsefeed-local-personal-only-session-key-0001".to_string(),
        };

        Self {
            edition,
            host: env::var("PULSEFEED_HOST").unwrap_or_else(|_| "127.0.0.1".to_string()),
            port: env::var("PULSEFEED_PORT")
                .or_else(|_| env::var("PORT"))
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8080),
            db_path: env::var("PULSEFEED_DB").unwrap_or_else(|_| "pulsefeed.db".to_string()),
            jwt_secret,
            static_dir: env::var("PULSEFEED_STATIC_DIR")
                .unwrap_or_else(|_| "../frontend/dist".to_string()),
            max_concurrent_fetches: env::var("PULSEFEED_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(24),
            poll_interval_secs: env::var("PULSEFEED_POLL_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(300),
        }
    }
}
