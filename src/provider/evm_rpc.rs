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

pub struct EvmRpcProvider {
    cfg: ProviderConfig,
    client: Client,
    tron_mode: bool,
}

impl EvmRpcProvider {
    pub fn new(cfg: ProviderConfig, tron_mode: bool) -> Result<Self> {
        let mut builder = Client::builder().timeout(cfg.timeout);
        if cfg.tor {
            builder = builder.proxy(Proxy::all("socks5h://127.0.0.1:9050")?);
        }
        let client = builder.build().context("failed building HTTP client")?;
        Ok(Self {
            cfg,
            client,
            tron_mode,
        })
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
            .context("evm rpc request failed")?
            .error_for_status()
            .context("evm rpc non-success status")?
            .json()
            .await
            .context("evm rpc response decode failed")?;

        if let Some(err) = resp.error {
            return Err(anyhow!("RPC error {}: {}", err.code, err.message));
        }
        resp.result
            .ok_or_else(|| anyhow!("RPC response missing result for method {}", method))
    }
}

fn parse_hex_u128(raw: &str) -> Result<u128> {
    let stripped = raw.trim().trim_start_matches("0x");
    if stripped.is_empty() {
        return Ok(0);
    }
    u128::from_str_radix(stripped, 16).with_context(|| format!("invalid hex quantity: {}", raw))
}

fn parse_hex_u64(raw: &str) -> Result<u64> {
    let val = parse_hex_u128(raw)?;
    u64::try_from(val).context("hex quantity exceeds u64 range")
}

#[async_trait]
impl BalanceProvider for EvmRpcProvider {
    fn name(&self) -> &'static str {
        if self.tron_mode {
            "tron-rpc"
        } else {
            "evm-rpc"
        }
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, lookup_address: Option<&str>) -> Result<AddressStats> {
        let query_address = lookup_address.unwrap_or(address);
        let balance_raw = self
            .rpc_call(
                "eth_getBalance",
                serde_json::json!([query_address, "latest"]),
            )
            .await?;
        let balance_hex = balance_raw
            .as_str()
            .ok_or_else(|| anyhow!("eth_getBalance result was not a string"))?;
        let balance = parse_hex_u128(balance_hex)?;

        let tx_count = if self.tron_mode {
            match self
                .rpc_call(
                    "eth_getTransactionCount",
                    serde_json::json!([query_address, "latest"]),
                )
                .await
            {
                Ok(v) => {
                    let s = v
                        .as_str()
                        .ok_or_else(|| anyhow!("eth_getTransactionCount result was not a string"))?;
                    parse_hex_u64(s)?
                }
                Err(err) => {
                    let text = err.to_string();
                    if text.contains("RPC error -32601") {
                        let acct = self
                            .rpc_call("eth_getAccount", serde_json::json!([query_address, "latest"]))
                            .await
                            .ok();
                        if let Some(obj) = acct.and_then(|v| v.as_object().cloned()) {
                            if let Some(nonce) = obj.get("nonce").and_then(|v| v.as_str()) {
                                parse_hex_u64(nonce).unwrap_or(0)
                            } else {
                                0
                            }
                        } else {
                            0
                        }
                    } else {
                        return Err(err);
                    }
                }
            }
        } else {
            let tx_raw = self
                .rpc_call(
                    "eth_getTransactionCount",
                    serde_json::json!([query_address, "latest"]),
                )
                .await?;
            let tx_hex = tx_raw
                .as_str()
                .ok_or_else(|| anyhow!("eth_getTransactionCount result was not a string"))?;
            parse_hex_u64(tx_hex)?
        };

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
