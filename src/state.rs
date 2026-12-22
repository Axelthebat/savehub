use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use sqlx::PgPool;

use crate::config::Config;
use crate::error::AppError;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub rate_limiter: RateLimiter,
    pub setup_completed: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(pool: PgPool, config: Config, setup_completed: bool) -> Self {
        Self {
            pool,
            config: Arc::new(config),
            rate_limiter: RateLimiter::new(),
            setup_completed: Arc::new(AtomicBool::new(setup_completed)),
        }
    }
}

type RateBuckets = HashMap<(IpAddr, &'static str), VecDeque<Instant>>;

#[derive(Clone, Default)]
pub struct RateLimiter {
    buckets: Arc<Mutex<RateBuckets>>,
}

const MAX_BUCKETS: usize = 20_000;

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn check(
        &self,
        ip: IpAddr,
        action: &'static str,
        max_requests: usize,
        window: Duration,
    ) -> Result<(), AppError> {
        let now = Instant::now();
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if buckets.len() > MAX_BUCKETS {
            buckets.retain(|_, queue| {
                while let Some(&front) = queue.front() {
                    if now.duration_since(front) > window {
                        queue.pop_front();
                    } else {
                        break;
                    }
                }
                !queue.is_empty()
            });
            // If still above cap under extreme flood, clear oldest pressure safely
            if buckets.len() > MAX_BUCKETS {
                buckets.clear();
            }
        }

        let entry = buckets.entry((ip, action)).or_default();
        while let Some(&front) = entry.front() {
            if now.duration_since(front) > window {
                entry.pop_front();
            } else {
                break;
            }
        }

        if entry.len() >= max_requests {
            return Err(AppError::TooManyRequests(
                "Limite de tentativas atingido. Aguarde um minuto e tente novamente.".to_string(),
            ));
        }

        entry.push_back(now);
        Ok(())
    }
}

pub fn extract_client_ip(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    trust_proxy_headers: bool,
) -> IpAddr {
    if trust_proxy_headers {
        if let Some(real_ip) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return real_ip;
        }
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
            && let Some(first) = xff.split(',').next()
            && let Ok(ip) = first.trim().parse::<IpAddr>()
        {
            return ip;
        }
    }

    peer.map(|addr| addr.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_blocks_after_limit() {
        let limiter = RateLimiter::new();
        let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));
        assert!(
            limiter
                .check(ip, "login", 2, Duration::from_secs(60))
                .is_ok()
        );
        assert!(
            limiter
                .check(ip, "login", 2, Duration::from_secs(60))
                .is_ok()
        );
        assert!(
            limiter
                .check(ip, "login", 2, Duration::from_secs(60))
                .is_err()
        );
        assert!(
            limiter
                .check(ip, "register", 2, Duration::from_secs(60))
                .is_ok()
        );
    }

    #[test]
    fn client_ip_respects_trust_proxy_flag() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "203.0.113.10, 10.0.0.1".parse().unwrap());
        let peer: SocketAddr = "172.18.0.2:4321".parse().unwrap();

        assert_eq!(
            extract_client_ip(&headers, Some(peer), true),
            "203.0.113.10".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            extract_client_ip(&headers, Some(peer), false),
            "172.18.0.2".parse::<IpAddr>().unwrap()
        );
    }
}
