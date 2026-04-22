use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DerivedAddress {
    pub chain: String,
    pub account: u32,
    pub branch: u32,
    pub index: u32,
    pub branch_name: String,
    pub script_type: String,
    pub derivation_path: String,
    pub address: String,
    pub provider_lookup_address: Option<String>,
    pub ethereum_type: Option<String>,
    pub tron_type: Option<String>,
    pub solana_type: Option<String>,
    pub private_key_hex: Option<String>,
    pub private_key_hex_0x: Option<String>,
    pub private_key_wif: Option<String>,
    pub private_key_seed_hex: Option<String>,
    pub private_key_base58: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddressStats {
    pub funded: u128,
    pub spent: u128,
    pub balance: u128,
    pub tx_count: u64,
    pub used: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRow {
    pub chain: String,
    pub account: u32,
    pub branch: u32,
    pub branch_name: String,
    pub index: u32,
    pub script_type: String,
    pub derivation_path: String,
    pub address: String,
    pub provider_lookup_address: Option<String>,
    pub ethereum_type: Option<String>,
    pub tron_type: Option<String>,
    pub solana_type: Option<String>,
    pub funded: u128,
    pub spent: u128,
    pub balance: u128,
    pub tx_count: u64,
    pub used: bool,
    pub error: Option<String>,
    pub private_key_hex: Option<String>,
    pub private_key_hex_0x: Option<String>,
    pub private_key_wif: Option<String>,
    pub private_key_seed_hex: Option<String>,
    pub private_key_base58: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PerChainSummary {
    pub chain: String,
    pub balance_unit: String,
    pub total_balance: u128,
    pub total_scanned: u64,
    pub used_addresses: u64,
    pub error_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PerChainAccountSummary {
    pub chain: String,
    pub account: u32,
    pub balance_unit: String,
    pub total_balance: u128,
    pub total_scanned: u64,
    pub used_addresses: u64,
    pub error_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScanSummary {
    pub provider: String,
    pub provider_url: String,
    pub provider_urls: BTreeMap<String, String>,
    pub network: String,
    pub chains: Vec<String>,
    pub accounts: Vec<u32>,
    pub scan_change: bool,
    pub start_index: u32,
    pub max_index: Option<u32>,
    pub gap_limit: u32,
    pub total_scanned: u64,
    pub used_addresses: u64,
    pub total_balance: u128,
    pub error_count: u64,
    pub per_chain: Vec<PerChainSummary>,
    pub per_chain_account: Vec<PerChainAccountSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScanResult {
    pub summary: ScanSummary,
    pub rows: Vec<ScanRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SecretsPayload {
    pub mnemonic: String,
    pub private_keys: Vec<ScanRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct JsonExportPayload {
    pub summary: ScanSummary,
    pub rows: Vec<ScanRow>,
    pub secrets: Option<SecretsPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BatchRunSummary {
    pub run: u32,
    pub success: bool,
    pub exit: i32,
    pub derivation: String,
    pub used_addresses: u64,
    pub lookup_errors: u64,
    pub total_balance: u128,
    pub json_file: String,
    pub slack_notified: bool,
    pub slack_error: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BatchSummary {
    pub created_at: String,
    pub runs: u32,
    pub run_start: u32,
    pub run_end: u32,
    pub continue_from_output_dir: bool,
    pub concurrency: usize,
    pub derivation: String,
    pub provider: String,
    pub network: String,
    pub chains: Vec<String>,
    pub accounts: Vec<u32>,
    pub success_count: u32,
    pub failure_count: u32,
    pub slack_notifications_enabled: bool,
    pub slack_notifications_sent: u32,
    pub slack_notification_failures: u32,
    pub results: Vec<BatchRunSummary>,
}
