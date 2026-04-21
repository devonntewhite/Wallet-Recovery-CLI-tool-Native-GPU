use super::{BalanceProvider, ProviderConfig};
use crate::model::AddressStats;
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
struct RpcRequest {
    jsonrpc: &'static str,
    id: u32,
    method: &'static str,
    params: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

#[derive(Debug, Deserialize)]
struct RpcResponse<T> {
    result: Option<T>,
    error: Option<RpcError>,
}

#[derive(Debug, Deserialize)]
struct ScanTxOutSetResult {
    success: bool,
    txouts: Option<u64>,
    total_amount: Option<f64>,
}

pub struct AlchemyBtcRpcProvider {
    cfg: ProviderConfig,
    client: Client,
}

impl AlchemyBtcRpcProvider {
    pub fn new(cfg: ProviderConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(cfg.timeout)
            .build()
            .context("failed building HTTP client")?;
        Ok(Self { cfg, client })
    }
}

#[async_trait]
impl BalanceProvider for AlchemyBtcRpcProvider {
    fn name(&self) -> &'static str {
        "alchemy-btc-rpc"
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, _lookup_address: Option<&str>) -> Result<AddressStats> {
        let descriptor = format!("addr({address})");
        let req = RpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method: "scantxoutset",
            params: serde_json::json!(["start", [{ "desc": descriptor }]]),
        };

        let resp: RpcResponse<ScanTxOutSetResult> = self
            .client
            .post(&self.cfg.base_url)
            .json(&req)
            .send()
            .await
            .context("alchemy btc rpc request failed")?
            .error_for_status()
            .context("alchemy btc rpc non-success status")?
            .json()
            .await
            .context("alchemy btc rpc response decode failed")?;

        if let Some(err) = resp.error {
            return Err(anyhow!(
                "alchemy rpc error {}: {} (method=scantxoutset). If unsupported, use --provider esplora or --provider indexed-http with a local backend",
                err.code,
                err.message
            ));
        }

        let result = resp
            .result
            .ok_or_else(|| anyhow!("alchemy rpc returned no result for scantxoutset"))?;
        if !result.success {
            return Err(anyhow!(
                "alchemy rpc scantxoutset returned success=false; use local indexed backend"
            ));
        }

        let btc_amount = result.total_amount.unwrap_or(0.0);
        let funded = (btc_amount * 100_000_000.0).round() as u128;
        let tx_count = result.txouts.unwrap_or(0);

        Ok(AddressStats {
            funded,
            spent: 0,
            balance: funded,
            tx_count,
            used: funded > 0 || tx_count > 0,
            error: None,
        })
    }
}
