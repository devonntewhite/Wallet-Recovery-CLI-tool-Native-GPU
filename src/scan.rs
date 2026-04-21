use crate::cli::{ChainArg, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg, TronTypeArg};
use crate::derive::{derive_batch, DeriveOptions};
use crate::model::{
    PerChainAccountSummary, PerChainSummary, ScanResult, ScanRow, ScanSummary,
};
use crate::provider::{lookup_with_retry, BalanceProvider};
use anyhow::{anyhow, Result};
use futures::stream::{self, StreamExt};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tracing::info;

#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub accounts: Vec<u32>,
    pub chains: Vec<ChainArg>,
    pub script_type: ScriptTypeArg,
    pub ethereum_type: EthereumTypeArg,
    pub tron_type: TronTypeArg,
    pub solana_type: SolanaTypeArg,
    pub scan_change: bool,
    pub start_index: u32,
    pub max_index: Option<u32>,
    pub gap_limit: u32,
    pub parallel: usize,
    pub retries: u32,
    pub include_secrets: bool,
    pub use_gpu: bool,
    pub network: NetworkArg,
    pub verbose: bool,
    pub provider_name: String,
    pub provider_urls: BTreeMap<String, String>,
}

fn effective_branches(chain: ChainArg, cfg: &ScanConfig) -> Vec<u32> {
    if !cfg.scan_change {
        return vec![0];
    }

    match chain {
        ChainArg::Bitcoin => vec![0, 1],
        ChainArg::Ethereum => {
            if cfg.ethereum_type == EthereumTypeArg::BranchIndex {
                vec![0, 1]
            } else {
                vec![0]
            }
        }
        ChainArg::Tron => {
            if cfg.tron_type == TronTypeArg::BranchIndex {
                vec![0, 1]
            } else {
                vec![0]
            }
        }
        ChainArg::Solana => {
            if cfg.solana_type == SolanaTypeArg::BranchIndex {
                vec![0, 1]
            } else {
                vec![0]
            }
        }
    }
}

pub async fn scan_wallet(
    seed: &[u8],
    providers: &BTreeMap<ChainArg, Arc<dyn BalanceProvider>>,
    cfg: &ScanConfig,
) -> Result<ScanResult> {
    let mut rows: Vec<ScanRow> = Vec::new();

    for chain in &cfg.chains {
        let provider = providers
            .get(chain)
            .cloned()
            .ok_or_else(|| anyhow!("missing provider for chain {}", chain.as_str()))?;
        let derive_opts = DeriveOptions {
            chain: *chain,
            network: cfg.network,
            script_type: cfg.script_type,
            ethereum_type: cfg.ethereum_type,
            tron_type: cfg.tron_type,
            solana_type: cfg.solana_type,
        };

        for account in &cfg.accounts {
            let branches = effective_branches(*chain, cfg);
            for branch in branches {
                let mut next_index = cfg.start_index;
                let mut consecutive_unused = 0_u32;

                loop {
                    if let Some(max_idx) = cfg.max_index {
                        if next_index > max_idx {
                            break;
                        }
                    }

                    let batch_size = if let Some(max_idx) = cfg.max_index {
                        ((max_idx - next_index + 1) as usize).min(cfg.parallel.max(1))
                    } else {
                        cfg.parallel.max(1)
                    };
                    if batch_size == 0 {
                        break;
                    }

                    let derived = derive_batch(
                        seed,
                        &derive_opts,
                        *account,
                        branch,
                        next_index,
                        batch_size,
                        cfg.include_secrets,
                        cfg.use_gpu,
                    )?;

                    let provider_ref = provider.clone();
                    let mut resolved: Vec<(crate::model::DerivedAddress, crate::model::AddressStats)> =
                        stream::iter(derived)
                            .map(|record| {
                                let p = provider_ref.clone();
                                let retries = cfg.retries;
                                async move {
                                    let stats = lookup_with_retry(
                                        p,
                                        &record.address,
                                        record.provider_lookup_address.as_deref(),
                                        retries,
                                    )
                                    .await;
                                    (record, stats)
                                }
                            })
                            .buffer_unordered(cfg.parallel.max(1))
                            .collect()
                            .await;

                    resolved.sort_by_key(|(addr, _)| addr.index);

                    for (record, stats) in resolved {
                        let used = stats.used;
                        if used {
                            consecutive_unused = 0;
                        } else {
                            consecutive_unused = consecutive_unused.saturating_add(1);
                        }

                        rows.push(ScanRow {
                            chain: record.chain,
                            account: record.account,
                            branch: record.branch,
                            branch_name: record.branch_name,
                            index: record.index,
                            script_type: record.script_type,
                            derivation_path: record.derivation_path,
                            address: record.address,
                            provider_lookup_address: record.provider_lookup_address,
                            ethereum_type: record.ethereum_type,
                            tron_type: record.tron_type,
                            solana_type: record.solana_type,
                            funded: stats.funded,
                            spent: stats.spent,
                            balance: stats.balance,
                            tx_count: stats.tx_count,
                            used,
                            error: stats.error,
                            private_key_hex: record.private_key_hex,
                            private_key_hex_0x: record.private_key_hex_0x,
                            private_key_wif: record.private_key_wif,
                            private_key_seed_hex: record.private_key_seed_hex,
                            private_key_base58: record.private_key_base58,
                        });
                    }

                    if cfg.verbose {
                        info!(
                            "chain={} account={} branch={} scanned={} consecutive_unused={}",
                            chain.as_str(),
                            account,
                            branch,
                            rows.len(),
                            consecutive_unused
                        );
                    }

                    next_index = next_index.saturating_add(batch_size as u32);
                    if cfg.max_index.is_none() && consecutive_unused >= cfg.gap_limit {
                        break;
                    }
                }
            }
        }
    }

    let total_scanned = rows.len() as u64;
    let mut used_addresses = 0_u64;
    let mut total_balance = 0_u128;
    let mut error_count = 0_u64;

    let mut per_chain: BTreeMap<String, PerChainSummary> = BTreeMap::new();
    let mut per_chain_account: BTreeMap<(String, u32), PerChainAccountSummary> = BTreeMap::new();

    for row in &rows {
        if row.used {
            used_addresses += 1;
        }
        total_balance = total_balance.saturating_add(row.balance);
        if row.error.is_some() {
            error_count += 1;
        }

        let chain_unit = match row.chain.as_str() {
            "bitcoin" => "sats",
            "ethereum" => "wei",
            "solana" => "lamports",
            "tron" => "sun",
            _ => "base_units",
        };

        let pc = per_chain.entry(row.chain.clone()).or_insert_with(|| PerChainSummary {
            chain: row.chain.clone(),
            balance_unit: chain_unit.to_owned(),
            total_balance: 0,
            total_scanned: 0,
            used_addresses: 0,
            error_count: 0,
        });
        pc.total_balance = pc.total_balance.saturating_add(row.balance);
        pc.total_scanned = pc.total_scanned.saturating_add(1);
        if row.used {
            pc.used_addresses = pc.used_addresses.saturating_add(1);
        }
        if row.error.is_some() {
            pc.error_count = pc.error_count.saturating_add(1);
        }

        let key = (row.chain.clone(), row.account);
        let pca = per_chain_account
            .entry(key)
            .or_insert_with(|| PerChainAccountSummary {
                chain: row.chain.clone(),
                account: row.account,
                balance_unit: chain_unit.to_owned(),
                total_balance: 0,
                total_scanned: 0,
                used_addresses: 0,
                error_count: 0,
            });
        pca.total_balance = pca.total_balance.saturating_add(row.balance);
        pca.total_scanned = pca.total_scanned.saturating_add(1);
        if row.used {
            pca.used_addresses = pca.used_addresses.saturating_add(1);
        }
        if row.error.is_some() {
            pca.error_count = pca.error_count.saturating_add(1);
        }
    }

    let mut chain_set = BTreeSet::new();
    for chain in &cfg.chains {
        chain_set.insert(chain.as_str().to_owned());
    }

    let summary = ScanSummary {
        provider: cfg.provider_name.clone(),
        provider_url: cfg
            .provider_urls
            .values()
            .next()
            .cloned()
            .unwrap_or_else(|| "".to_owned()),
        provider_urls: cfg.provider_urls.clone(),
        network: cfg.network.as_str().to_owned(),
        chains: chain_set.into_iter().collect(),
        accounts: cfg.accounts.clone(),
        scan_change: cfg.scan_change,
        start_index: cfg.start_index,
        max_index: cfg.max_index,
        gap_limit: cfg.gap_limit,
        total_scanned,
        used_addresses,
        total_balance,
        error_count,
        per_chain: per_chain.into_values().collect(),
        per_chain_account: per_chain_account.into_values().collect(),
    };

    Ok(ScanResult {
        summary,
        rows,
    })
}
