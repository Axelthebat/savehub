use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;

pub const PLATFORMS: &[&str] = &[
    "Steam",
    "Epic Games",
    "GOG",
    "PC / DRM-free",
    "PlayStation 2",
    "PlayStation 3",
    "PlayStation 4",
    "Nintendo Switch",
    "Nintendo 3DS",
    "Nintendo DS",
    "GameCube / Wii",
    "Xbox 360",
    "Retro / Emulador",
    "Outro",
];

pub const PC_PLATFORMS: &[&str] = &["Steam", "Epic Games", "GOG", "PC / DRM-free"];

pub const CONSOLE_PLATFORMS: &[&str] = &[
    "PlayStation 2",
    "PlayStation 3",
    "PlayStation 4",
    "Nintendo Switch",
    "Nintendo 3DS",
    "Nintendo DS",
    "GameCube / Wii",
    "Xbox 360",
    "Retro / Emulador",
    "Outro",
];

pub const SUGGESTED_TAGS: &[&str] = &[
    "100%",
    "ng+",
    "vanilla",
    "modded",
    "pre-dlc",
    "dlc",
    "platinum",
    "boss-rush",
    "speedrun",
    "co-op",
    "starter",
    "endgame",
];

pub const SUGGESTED_TITLES: &[&str] = &[
    "100% Completo",
    "Pré-DLC",
    "NG+ Pronto",
    "Campanha Finalizada",
    "Início Otimizado",
    "Boss Rush",
];

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub data_dir: PathBuf,
    pub static_dir: PathBuf,
    pub bind_addr: SocketAddr,
    pub allow_registration: bool,
    pub cookie_secure: bool,
    pub trust_proxy_headers: bool,
    pub max_save_size_bytes: u64,
    pub max_image_size_bytes: u64,
    pub max_images_per_save: usize,
    pub session_ttl_days: i64,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let database_url =
            env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required".to_string())?;
        let data_dir = PathBuf::from(env::var("DATA_DIR").unwrap_or_else(|_| "/data".to_string()));
        let static_dir =
            PathBuf::from(env::var("STATIC_DIR").unwrap_or_else(|_| "static".to_string()));
        let bind_raw = env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:3000".to_string());
        let bind_addr: SocketAddr = bind_raw
            .parse()
            .map_err(|e| format!("invalid BIND_ADDR '{bind_raw}': {e}"))?;

        let allow_registration = parse_bool_env("ALLOW_REGISTRATION", true)?;
        let cookie_secure = parse_bool_env("COOKIE_SECURE", true)?;
        let trust_proxy_headers = parse_bool_env("TRUST_PROXY_HEADERS", true)?;

        let max_save_mb = parse_u64_env("MAX_SAVE_SIZE_MB", 200)?;
        if max_save_mb == 0 {
            return Err("MAX_SAVE_SIZE_MB must be greater than 0".to_string());
        }
        let max_image_mb = parse_u64_env("MAX_IMAGE_SIZE_MB", 10)?;
        if max_image_mb == 0 {
            return Err("MAX_IMAGE_SIZE_MB must be greater than 0".to_string());
        }
        let max_images_per_save = parse_u64_env("MAX_IMAGES_PER_SAVE", 8)? as usize;
        if max_images_per_save == 0 || max_images_per_save > 20 {
            return Err("MAX_IMAGES_PER_SAVE must be between 1 and 20".to_string());
        }
        let session_ttl_days = parse_u64_env("SESSION_TTL_DAYS", 30)? as i64;
        if session_ttl_days <= 0 {
            return Err("SESSION_TTL_DAYS must be greater than 0".to_string());
        }

        Ok(Self {
            database_url,
            data_dir,
            static_dir,
            bind_addr,
            allow_registration,
            cookie_secure,
            trust_proxy_headers,
            max_save_size_bytes: max_save_mb.saturating_mul(1024 * 1024),
            max_image_size_bytes: max_image_mb.saturating_mul(1024 * 1024),
            max_images_per_save,
            session_ttl_days,
        })
    }

    pub fn saves_dir(&self) -> PathBuf {
        self.data_dir.join("saves")
    }

    pub fn images_dir(&self) -> PathBuf {
        self.data_dir.join("images")
    }

    pub fn avatars_dir(&self) -> PathBuf {
        self.data_dir.join("avatars")
    }
}

fn parse_bool_env(key: &str, default: bool) -> Result<bool, String> {
    match env::var(key) {
        Ok(val) => match val.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(format!("invalid boolean for {key}: '{val}'")),
        },
        Err(env::VarError::NotPresent) => Ok(default),
        Err(e) => Err(format!("failed to read {key}: {e}")),
    }
}

fn parse_u64_env(key: &str, default: u64) -> Result<u64, String> {
    match env::var(key) {
        Ok(val) => val
            .trim()
            .parse::<u64>()
            .map_err(|e| format!("invalid integer for {key}: '{val}' ({e})")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(e) => Err(format!("failed to read {key}: {e}")),
    }
}
