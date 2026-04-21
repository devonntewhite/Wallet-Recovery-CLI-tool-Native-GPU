use super::{BalanceProvider, ProviderConfig};
use crate::model::AddressStats;
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, Proxy};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct IndexedAddressResponse {
    funded: u64,
    spent: u64,
    tx_count: u64,
}

pub struct IndexedHttpProvider {
    cfg: ProviderConfig,
    client: Client,
}

impl IndexedHttpProvider {
    pub fn new(cfg: ProviderConfig) -> Result<Self> {
        let mut builder = Client::builder().timeout(cfg.timeout);
        if cfg.tor {
            builder = builder.proxy(Proxy::all("socks5h://127.0.0.1:9050")?);
        }
        let client = builder.build().context("failed building HTTP client")?;
        Ok(Self { cfg, client })
    }
}

#[async_trait]
impl BalanceProvider for IndexedHttpProvider {
    fn name(&self) -> &'static str {
        "indexed-http"
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, _lookup_address: Option<&str>) -> Result<AddressStats> {
        let url = format!("{}/v1/address/{}", self.cfg.base_url, address);
        let body: IndexedAddressResponse = self
            .client
            .get(url)
            .send()
            .await
            .context("indexed backend request failed")?
            .error_for_status()
            .context("indexed backend non-success status")?
            .json()
            .await
            .context("indexed backend response decode failed")?;

        let funded = body.funded as u128;
        let spent = body.spent as u128;
        let balance = funded.saturating_sub(spent);
        Ok(AddressStats {
            funded,
            spent,
            balance,
            tx_count: body.tx_count,
            used: body.tx_count > 0 || body.funded > 0,
            error: None,
        })
    }
}
