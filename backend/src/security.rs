use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

/// Compute RFC 2104 HMAC-SHA256 hex digest for webhook payload signing.
pub fn hmac_sha256_hex(secret: &str, payload: &[u8]) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

/// SSRF Guard: validates scheme (http/https), resolves DNS, and blocks loopback,
/// link-local (including 169.254.169.254 cloud metadata), RFC1918 private, and CGNAT IPs.
pub async fn validate_public_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("Invalid URL: {}", e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http and https URLs are allowed".into());
    }
    let host = parsed.host_str().ok_or_else(|| "URL missing host".to_string())?;
    let host_lower = host.to_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".local") || host_lower.ends_with(".internal") {
        return Err("Blocked internal hostname (SSRF protection)".into());
    }

    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "Failed to resolve host".to_string())?;

    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_private_or_reserved(sock.ip()) {
            return Err("Blocked private, loopback, or metadata IP address (SSRF protection)".into());
        }
    }
    if !resolved_any {
        return Err("Host did not resolve to any IP address".into());
    }

    Ok(parsed)
}

pub fn is_private_or_reserved(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local() // blocks 169.254.169.254 GCP/AWS/Azure IMDS
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 64) // CGNAT 100.64.0.0/10
                || oct[0] == 0
        }
        IpAddr::V6(v6) => {
            let seg = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // Unique local fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
                || v6.to_ipv4_mapped().map(|v4| is_private_or_reserved(IpAddr::V4(v4))).unwrap_or(false)
        }
    }
}

/// Sliding-window login rate limiter (max 10 failed attempts per 5 minutes per key).
#[derive(Clone, Default)]
pub struct LoginRateLimiter {
    attempts: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl LoginRateLimiter {
    pub fn is_blocked(&self, key: &str) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(300);
        let mut map = self.attempts.lock().unwrap();
        if let Some(list) = map.get_mut(key) {
            list.retain(|t| now.duration_since(*t) < window);
            return list.len() >= 10;
        }
        false
    }

    pub fn record_failure(&self, key: &str) {
        let now = Instant::now();
        let window = Duration::from_secs(300);
        let mut map = self.attempts.lock().unwrap();
        let entry = map.entry(key.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < window);
        entry.push(now);
    }

    pub fn clear(&self, key: &str) {
        let mut map = self.attempts.lock().unwrap();
        map.remove(key);
    }
}

/// Server-side ephemeral store for OAuth2 CSRF state tokens (5 min) and
/// single-use login exchange codes (60 sec) so JWTs are never exposed in URLs.
#[derive(Clone, Default)]
pub struct OAuthStore {
    states: Arc<Mutex<HashMap<String, (String, Instant)>>>, // state -> (provider, expires)
    codes: Arc<Mutex<HashMap<String, (String, Instant)>>>,  // opaque_code -> (jwt, expires)
}

impl OAuthStore {
    pub fn issue_state(&self, provider: &str) -> String {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let exp = Instant::now() + Duration::from_secs(300);
        let mut map = self.states.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, (_, e)| *e > now);
        map.insert(token.clone(), (provider.to_string(), exp));
        token
    }

    pub fn consume_state(&self, state: &str, expected_provider: &str) -> bool {
        let mut map = self.states.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, (_, e)| *e > now);
        match map.remove(state) {
            Some((prov, exp)) => prov == expected_provider && exp > now,
            None => false,
        }
    }

    pub fn issue_exchange_code(&self, jwt: String) -> String {
        let code = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let exp = Instant::now() + Duration::from_secs(60);
        let mut map = self.codes.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, (_, e)| *e > now);
        map.insert(code.clone(), (jwt, exp));
        code
    }

    pub fn consume_exchange_code(&self, code: &str) -> Option<String> {
        let mut map = self.codes.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, (_, e)| *e > now);
        map.remove(code).and_then(|(jwt, exp)| if exp > now { Some(jwt) } else { None })
    }
}
