use super::{BalanceProvider, ProviderConfig};
use crate::model::AddressStats;
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, Proxy};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize)]
struct RpcRequest<'a> {
    jsonrpc: &'static str,
    id: u32,
    method: &'a str,
    params: Value,
}

#[derive(Debug, Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

#[derive(Debug, Deserialize)]
struct RpcResponse {
    result: Option<Value>,
    error: Option<RpcError>,
}

pub struct SolanaRpcProvider {
    cfg: ProviderConfig,
    client: Client,
}

impl SolanaRpcProvider {
    pub fn new(cfg: ProviderConfig) -> Result<Self> {
        let mut builder = Client::builder().timeout(cfg.timeout);
        if cfg.tor {
            builder = builder.proxy(Proxy::all("socks5h://127.0.0.1:9050")?);
        }
        let client = builder.build().context("failed building HTTP client")?;
        Ok(Self { cfg, client })
    }

    async fn rpc_call(&self, method: &str, params: Value) -> Result<Value> {
        let req = RpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method,
            params,
        };
        let resp: RpcResponse = self
            .client
            .post(&self.cfg.base_url)
            .json(&req)
            .send()
            .await
            .context("solana rpc request failed")?
            .error_for_status()
            .context("solana rpc non-success status")?
            .json()
            .await
            .context("solana rpc response decode failed")?;

        if let Some(err) = resp.error {
            return Err(anyhow!("RPC error {}: {}", err.code, err.message));
        }
        resp.result
            .ok_or_else(|| anyhow!("RPC response missing result for method {}", method))
    }
}

#[async_trait]
impl BalanceProvider for SolanaRpcProvider {
    fn name(&self) -> &'static str {
        "solana-rpc"
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, _lookup_address: Option<&str>) -> Result<AddressStats> {
        let balance_value = self
            .rpc_call(
                "getBalance",
                serde_json::json!([address, { "commitment": "finalized" }]),
            )
            .await?;
        let balance = balance_value
            .get("value")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow!("getBalance returned unexpected payload"))? as u128;

        let sigs = self
            .rpc_call(
                "getSignaturesForAddress",
                serde_json::json!([address, { "limit": 1000, "commitment": "finalized" }]),
            )
            .await?;
        let tx_count = sigs.as_array().map(|v| v.len() as u64).unwrap_or(0);

        Ok(AddressStats {
            funded: balance,
            spent: 0,
            balance,
            tx_count,
            used: balance > 0 || tx_count > 0,
            error: None,
        })
    }
}
