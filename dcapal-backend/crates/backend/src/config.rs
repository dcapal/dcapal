use jsonwebtoken::jwk::JwkSet;
use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, strum_macros::Display)]
#[serde(rename_all = "lowercase")]
pub enum PriceProvider {
    Kraken,
    Yahoo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Log {
    #[serde(default = "default_log_level")]
    pub level: String,
    pub file: Option<String>,
    #[serde(default = "default_enable_stdout")]
    pub enable_stdout: bool,
}

fn default_log_level() -> String {
    "info".to_string()
}

fn default_enable_stdout() -> bool {
    false
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Providers {
    pub price_provider: PriceProvider,
    pub ip_api_key: String,
    pub cmc_api_key: Option<String>,
    /// Root URL that replaces `https://query1.finance.yahoo.com` and
    /// `https://query2.finance.yahoo.com` (for local fakes and proxies).
    #[serde(default)]
    pub yahoo_base_url: Option<String>,
    /// Root URL that replaces `https://api.kraken.com` (for local fakes and proxies).
    #[serde(default)]
    pub kraken_base_url: Option<String>,
    /// Yahoo quote requests per second of the listed-asset price worker; `0` turns the
    /// worker off.
    #[serde(default = "default_listed_refresh_per_second")]
    pub listed_refresh_per_second: u32,
}

/// Supplies the listed-asset request rate when the configuration omits it.
fn default_listed_refresh_per_second() -> u32 {
    5
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Auth {
    pub jwt_secret: String,
    /// Optional Supabase public keys used to validate ES256 access tokens.
    ///
    /// HS256 validation continues to use `jwt_secret`. An empty key set keeps
    /// configurations that only use the shared-secret validation path valid.
    #[serde(default = "default_jwt_jwks")]
    pub jwt_jwks: JwkSet,
}

/// Supplies an empty public-key set when older configuration omits JWKS.
fn default_jwt_jwks() -> JwkSet {
    JwkSet { keys: Vec::new() }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpService {
    pub db_path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Services {
    pub ip: Option<IpService>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Application {
    pub log: Log,
    pub providers: Providers,
    pub services: Option<Services>,
    pub auth: Auth,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Postgres {
    pub hostname: String,
    pub port: u32,
    pub user: String,
    pub password: String,
    pub database: String,
}

impl Postgres {
    pub fn connection_url(&self) -> String {
        format!(
            "postgresql://{}:{}@{}:{}/{}",
            self.user, self.password, self.hostname, self.port, self.database
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Web {
    pub hostname: String,
    pub port: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    pub hostname: String,
    pub port: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Server {
    pub web: Web,
    pub postgres: Postgres,
    pub metrics: Metrics,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub app: Application,
    pub server: Server,
}

impl Config {
    pub fn new() -> Result<Self> {
        let s = config::Config::builder()
            .add_source(config::File::with_name("dcapal.yml").format(config::FileFormat::Yaml))
            .build()?;

        Ok(s.try_deserialize()?)
    }
}
