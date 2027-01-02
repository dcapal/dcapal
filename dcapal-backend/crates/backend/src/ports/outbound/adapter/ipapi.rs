use serde::{Deserialize, Serialize};

use super::request_diagnostics::{
    log_provider_request_failure, log_reqwest_error_without_url, log_unsuccessful_provider_response,
};

use crate::{
    app::infra::stats::{MetricProvider, ProviderOp, ProviderOutcome, observe_provider},
    config,
    error::Result,
};

#[derive(Clone)]
pub struct IpApi {
    http: reqwest::Client,
    api_key: String,
}

impl IpApi {
    pub fn new(http: reqwest::Client, config: &config::Providers) -> Self {
        Self {
            http,
            api_key: config.ip_api_key.clone(),
        }
    }

    /// Looks up the location of `ip`; `Ok(None)` when the service has no data for it.
    /// Recorded as one `lookup` provider call.
    pub async fn fetch_geo(&self, ip: &str) -> Result<Option<GeoData>> {
        observe_provider(
            MetricProvider::IpApi,
            ProviderOp::Lookup,
            self.request_geo(ip),
            |result| match result {
                Ok((_, outcome)) => *outcome,
                Err(e) if e.is_timeout() => ProviderOutcome::Timeout,
                Err(_) => ProviderOutcome::Error,
            },
        )
        .await
        .map(|(geo, _)| geo)
        .map_err(Into::into)
    }

    /// Asks the service and reports what it answered, with the outcome of the call.
    async fn request_geo(
        &self,
        ip: &str,
    ) -> std::result::Result<(Option<GeoData>, ProviderOutcome), reqwest::Error> {
        let api_key = &self.api_key;
        let url = format!("http://api.ipapi.com/{ip}?access_key={api_key}&format=1");

        let res = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| log_reqwest_error_without_url("ip_api", &url, e))?;
        let outcome = ProviderOutcome::from_status(res.status());
        if res.status().is_success() {
            return Ok(
                match res
                    .json::<res::IpApiResult>()
                    .await
                    .map_err(|e| log_reqwest_error_without_url("ip_api", &url, e))?
                {
                    res::IpApiResult::GeoIP(geo) => (Some(geo.into()), outcome),
                    res::IpApiResult::Error(_) => {
                        log_provider_request_failure("ip_api", &url, "Provider reported an error");
                        (None, outcome)
                    }
                },
            );
        }

        log_unsuccessful_provider_response("ip_api", &url, res.status().as_u16());
        Ok((None, outcome))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoData {
    pub ip: String,
    pub continent_code: String,
    pub continent_name: String,
    pub country_code: String,
    pub country_name: String,
    pub region_name: String,
    pub city: String,
    pub zip: String,
    pub latitude: String,
    pub longitude: String,
}

impl From<res::GeoIp> for GeoData {
    fn from(geo: res::GeoIp) -> Self {
        Self {
            ip: geo.ip,
            continent_code: geo.continent_code.unwrap_or_default(),
            continent_name: geo.continent_name.unwrap_or_default(),
            country_code: geo.country_code.unwrap_or_default(),
            country_name: geo.country_name.unwrap_or_default(),
            region_name: geo.region_name.unwrap_or_default(),
            city: geo.city.unwrap_or_default(),
            zip: geo.zip.unwrap_or_default(),
            latitude: geo.latitude.unwrap_or_default().to_string(),
            longitude: geo.longitude.unwrap_or_default().to_string(),
        }
    }
}

mod res {
    use serde::Deserialize;

    #[derive(Debug, Clone, Deserialize)]
    #[serde(untagged)]
    #[allow(clippy::large_enum_variant)]
    pub enum IpApiResult {
        GeoIP(GeoIp),
        Error(()),
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct GeoIp {
        pub ip: String,
        pub continent_code: Option<String>,
        pub continent_name: Option<String>,
        pub country_code: Option<String>,
        pub country_name: Option<String>,
        pub region_name: Option<String>,
        pub city: Option<String>,
        pub zip: Option<String>,
        pub latitude: Option<f64>,
        pub longitude: Option<f64>,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[allow(dead_code)]
    pub struct Error {
        success: bool,
    }
}
