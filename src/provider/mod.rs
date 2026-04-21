use crate::cli::{ChainArg, Cli, NetworkArg, ProviderKind};
use crate::model::AddressStats;
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;

mod alchemy_btc_rpc;
mod esplora;
mod evm_rpc;
mod indexed_http;
mod mock;
mod solana_rpc;

#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub base_url: String,
    pub timeout: Duration,
    pub tor: bool,
}

#[async_trait]
pub trait BalanceProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn base_url(&self) -> &str;
    async fn lookup_once(&self, address: &str, lookup_address: Option<&str>) -> Result<AddressStats>;
}

fn default_public_url(chain: ChainArg, network: NetworkArg) -> &'static str {
    match (chain, network) {
        (ChainArg::Bitcoin, NetworkArg::Mainnet) => "https://blockstream.info/api",
        (ChainArg::Bitcoin, NetworkArg::Testnet) => "https://blockstream.info/testnet/api",
        (ChainArg::Ethereum, NetworkArg::Mainnet) => "https://cloudflare-eth.com",
        (ChainArg::Ethereum, NetworkArg::Testnet) => "https://ethereum-sepolia-rpc.publicnode.com",
        (ChainArg::Solana, NetworkArg::Mainnet) => "https://api.mainnet-beta.solana.com",
        (ChainArg::Solana, NetworkArg::Testnet) => "https://api.testnet.solana.com",
        (ChainArg::Tron, NetworkArg::Mainnet) => "https://api.trongrid.io/jsonrpc",
        (ChainArg::Tron, NetworkArg::Testnet) => "https://api.shasta.trongrid.io/jsonrpc",
    }
}

fn alchemy_url(chain: ChainArg, network: NetworkArg) -> &'static str {
    match (chain, network) {
        (ChainArg::Bitcoin, NetworkArg::Mainnet) => "https://bitcoin-mainnet.g.alchemy.com/v2/",
        (ChainArg::Bitcoin, NetworkArg::Testnet) => "https://bitcoin-testnet.g.alchemy.com/v2/",
        (ChainArg::Ethereum, NetworkArg::Mainnet) => "https://eth-mainnet.g.alchemy.com/v2/",
        (ChainArg::Ethereum, NetworkArg::Testnet) => "https://eth-sepolia.g.alchemy.com/v2/",
        (ChainArg::Solana, NetworkArg::Mainnet) => "https://solana-mainnet.g.alchemy.com/v2/",
        (ChainArg::Solana, NetworkArg::Testnet) => "https://solana-devnet.g.alchemy.com/v2/",
        (ChainArg::Tron, NetworkArg::Mainnet) => "https://tron-mainnet.g.alchemy.com/v2/",
        (ChainArg::Tron, NetworkArg::Testnet) => "https://tron-shasta.g.alchemy.com/v2/",
    }
}

fn trim_url(v: &str) -> String {
    v.trim().trim_end_matches('/').to_owned()
}

fn is_alchemy_bitcoin_url(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("bitcoin-mainnet.g.alchemy.com/v2/") || u.contains("bitcoin-testnet.g.alchemy.com/v2/")
}

fn chain_override_url(cli: &Cli, chain: ChainArg) -> Option<String> {
    let candidate = match chain {
        ChainArg::Bitcoin => cli.btc_rpc_url.as_ref(),
        ChainArg::Ethereum => cli.eth_rpc_url.as_ref(),
        ChainArg::Solana => cli.sol_rpc_url.as_ref(),
        ChainArg::Tron => cli.tron_rpc_url.as_ref(),
    };
    candidate
        .map(|v| trim_url(v))
        .filter(|v| !v.trim().is_empty())
}

fn env_chain_override(chain: ChainArg) -> Option<String> {
    let name = match chain {
        ChainArg::Bitcoin => "BTC_RECOVERY_PROVIDER_URL_BITCOIN",
        ChainArg::Ethereum => "BTC_RECOVERY_PROVIDER_URL_ETHEREUM",
        ChainArg::Solana => "BTC_RECOVERY_PROVIDER_URL_SOLANA",
        ChainArg::Tron => "BTC_RECOVERY_PROVIDER_URL_TRON",
    };
    std::env::var(name).ok().map(|v| trim_url(&v)).filter(|v| !v.is_empty())
}

fn resolve_provider_url(cli: &Cli, chain: ChainArg) -> Result<String> {
    if let Some(v) = chain_override_url(cli, chain) {
        return Ok(v);
    }
    if let Some(v) = &cli.provider_url {
        let trimmed = trim_url(v);
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    if let Some(v) = env_chain_override(chain) {
        return Ok(v);
    }
    if let Ok(v) = std::env::var("BTC_RECOVERY_PROVIDER_URL") {
        let trimmed = trim_url(&v);
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }

    let url = match cli.provider {
        ProviderKind::Mock => "mock://local".to_owned(),
        ProviderKind::IndexedHttp => {
            if chain == ChainArg::Bitcoin {
                "http://127.0.0.1:3002".to_owned()
            } else {
                default_public_url(chain, cli.network).to_owned()
            }
        }
        ProviderKind::Alchemy => {
            let key = cli
                .alchemy_key
                .as_ref()
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| anyhow::anyhow!("provider requires --alchemy-key or ALCHEMY_API_KEY"))?;
            format!("{}{}", alchemy_url(chain, cli.network), key)
        }
        ProviderKind::AlchemyBtcRpc => {
            if chain == ChainArg::Bitcoin {
                let key = cli
                    .alchemy_key
                    .as_ref()
                    .map(|v| v.trim())
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("provider requires --alchemy-key or ALCHEMY_API_KEY"))?;
                format!("{}{}", alchemy_url(chain, cli.network), key)
            } else {
                default_public_url(chain, cli.network).to_owned()
            }
        }
        ProviderKind::Public | ProviderKind::Esplora => default_public_url(chain, cli.network).to_owned(),
    };
    Ok(url)
}

pub fn build_provider(cli: &Cli, chain: ChainArg) -> Result<Arc<dyn BalanceProvider>> {
    let mut base_url = resolve_provider_url(cli, chain)?;

    if chain == ChainArg::Bitcoin
        && cli.provider != ProviderKind::AlchemyBtcRpc
        && is_alchemy_bitcoin_url(&base_url)
    {
        // Avoid Alchemy invalid-request patterns for Bitcoin address lookups; use esplora.
        base_url = default_public_url(ChainArg::Bitcoin, cli.network).to_owned();
    }

    let cfg = ProviderConfig {
        base_url,
        timeout: Duration::from_secs(cli.timeout_secs),
        tor: cli.tor,
    };

    let provider: Arc<dyn BalanceProvider> = match cli.provider {
        ProviderKind::Mock => Arc::new(mock::MockProvider::new(cfg, chain)),
        ProviderKind::AlchemyBtcRpc if chain == ChainArg::Bitcoin => {
            if cli.tor {
                bail!("--tor is not currently supported for alchemy-btc-rpc provider");
            }
            Arc::new(alchemy_btc_rpc::AlchemyBtcRpcProvider::new(cfg)?)
        }
        ProviderKind::IndexedHttp if chain == ChainArg::Bitcoin => {
            Arc::new(indexed_http::IndexedHttpProvider::new(cfg)?)
        }
        _ => match chain {
            ChainArg::Bitcoin => Arc::new(esplora::EsploraProvider::new(cfg)?),
            ChainArg::Ethereum => Arc::new(evm_rpc::EvmRpcProvider::new(cfg, false)?),
            ChainArg::Tron => Arc::new(evm_rpc::EvmRpcProvider::new(cfg, true)?),
            ChainArg::Solana => Arc::new(solana_rpc::SolanaRpcProvider::new(cfg)?),
        },
    };

    Ok(provider)
}

pub async fn lookup_with_retry(
    provider: Arc<dyn BalanceProvider>,
    address: &str,
    lookup_address: Option<&str>,
    retries: u32,
) -> AddressStats {
    let mut last_error = None;
    let max_tries = retries + 1;
    for attempt in 1..=max_tries {
        match provider.lookup_once(address, lookup_address).await {
            Ok(stats) => return stats,
            Err(err) => {
                last_error = Some(err.to_string());
                if attempt < max_tries {
                    tokio::time::sleep(Duration::from_millis((attempt * 200) as u64)).await;
                }
            }
        }
    }

    AddressStats {
        funded: 0,
        spent: 0,
        balance: 0,
        tx_count: 0,
        used: false,
        error: Some(format!(
            "Lookup failed after {} retries: {}",
            retries,
            last_error.unwrap_or_else(|| "unknown error".to_owned())
        )),
    }
}
