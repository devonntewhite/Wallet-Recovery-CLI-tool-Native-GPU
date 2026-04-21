use super::{BalanceProvider, ProviderConfig};
use crate::model::AddressStats;
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, Proxy};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct EsploraStats {
    funded_txo_sum: u64,
    spent_txo_sum: u64,
    tx_count: u64,
}

#[derive(Debug, Deserialize)]
struct EsploraAddressResponse {
    chain_stats: EsploraStats,
    mempool_stats: EsploraStats,
}

pub struct EsploraProvider {
    cfg: ProviderConfig,
    client: Client,
}

impl EsploraProvider {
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
impl BalanceProvider for EsploraProvider {
    fn name(&self) -> &'static str {
        "esplora"
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, _lookup_address: Option<&str>) -> Result<AddressStats> {
        let url = format!("{}/address/{}", self.cfg.base_url, address);
        let body: EsploraAddressResponse = self
            .client
            .get(url)
            .send()
            .await
            .context("esplora request failed")?
            .error_for_status()
            .context("esplora non-success status")?
            .json()
            .await
            .context("esplora response decode failed")?;

        let funded = (body.chain_stats.funded_txo_sum + body.mempool_stats.funded_txo_sum) as u128;
        let spent = (body.chain_stats.spent_txo_sum + body.mempool_stats.spent_txo_sum) as u128;
        let balance = funded.saturating_sub(spent);
        let tx_count = body.chain_stats.tx_count + body.mempool_stats.tx_count;
        Ok(AddressStats {
            funded,
            spent,
            balance,
            tx_count,
            used: tx_count > 0 || funded > 0,
            error: None,
        })
    }
}
