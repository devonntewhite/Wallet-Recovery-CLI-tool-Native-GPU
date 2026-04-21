use super::{BalanceProvider, ProviderConfig};
use crate::cli::ChainArg;
use crate::model::AddressStats;
use anyhow::Result;
use async_trait::async_trait;

pub struct MockProvider {
    cfg: ProviderConfig,
    chain: ChainArg,
}

impl MockProvider {
    pub fn new(cfg: ProviderConfig, chain: ChainArg) -> Self {
        Self { cfg, chain }
    }
}

#[async_trait]
impl BalanceProvider for MockProvider {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn base_url(&self) -> &str {
        &self.cfg.base_url
    }

    async fn lookup_once(&self, address: &str, _lookup_address: Option<&str>) -> Result<AddressStats> {
        let last = address.bytes().last().unwrap_or_default();
        let used = (last % 7) == 0;
        let funded = match (self.chain, used) {
            (_, false) => 0_u128,
            (ChainArg::Bitcoin, true) => 100_000_u128,
            (ChainArg::Ethereum, true) => 1_000_000_000_000_000_000_u128,
            (ChainArg::Solana, true) => 2_000_000_000_u128,
            (ChainArg::Tron, true) => 5_000_000_u128,
        };
        let spent = match (self.chain, used) {
            (_, false) => 0_u128,
            (ChainArg::Bitcoin, true) => 25_000_u128,
            (ChainArg::Ethereum, true) => 0_u128,
            (ChainArg::Solana, true) => 0_u128,
            (ChainArg::Tron, true) => 0_u128,
        };
        Ok(AddressStats {
            funded,
            spent,
            balance: funded.saturating_sub(spent),
            tx_count: if used { 1 } else { 0 },
            used,
            error: None,
        })
    }
}
