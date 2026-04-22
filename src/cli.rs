use anyhow::{anyhow, Result};
use clap::{Parser, ValueEnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum NetworkArg {
    Mainnet,
    Testnet,
}

impl NetworkArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
        }
    }

    pub fn coin_type(&self) -> u32 {
        match self {
            Self::Mainnet => 0,
            Self::Testnet => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChainArg {
    Bitcoin,
    Ethereum,
    Solana,
    Tron,
}

impl ChainArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bitcoin => "bitcoin",
            Self::Ethereum => "ethereum",
            Self::Solana => "solana",
            Self::Tron => "tron",
        }
    }

    pub fn balance_unit(&self) -> &'static str {
        match self {
            Self::Bitcoin => "sats",
            Self::Ethereum => "wei",
            Self::Solana => "lamports",
            Self::Tron => "sun",
        }
    }
}

impl FromStr for ChainArg {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bitcoin" | "btc" => Ok(Self::Bitcoin),
            "ethereum" | "eth" => Ok(Self::Ethereum),
            "solana" | "sol" => Ok(Self::Solana),
            "tron" | "trx" => Ok(Self::Tron),
            other => Err(anyhow!("unsupported chain: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ProviderKind {
    Public,
    Esplora,
    IndexedHttp,
    Alchemy,
    AlchemyBtcRpc,
    Mock,
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum ScriptTypeArg {
    Legacy,
    NestedSegwit,
    Segwit,
}

impl ScriptTypeArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::NestedSegwit => "nested-segwit",
            Self::Segwit => "segwit",
        }
    }

    pub fn purpose(&self) -> u32 {
        match self {
            Self::Legacy => 44,
            Self::NestedSegwit => 49,
            Self::Segwit => 84,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum EthereumTypeArg {
    AccountIndex,
    BranchIndex,
    WalletIndex,
}

impl EthereumTypeArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AccountIndex => "account-index",
            Self::BranchIndex => "branch-index",
            Self::WalletIndex => "wallet-index",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum TronTypeArg {
    AccountIndex,
    BranchIndex,
    WalletIndex,
}

impl TronTypeArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AccountIndex => "account-index",
            Self::BranchIndex => "branch-index",
            Self::WalletIndex => "wallet-index",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize, PartialEq, Eq)]
pub enum SolanaTypeArg {
    AccountIndex,
    BranchIndex,
}

impl SolanaTypeArg {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AccountIndex => "account-index",
            Self::BranchIndex => "branch-index",
        }
    }
}

fn parse_csv(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c.is_whitespace())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .collect()
}

#[derive(Debug, Clone, Parser)]
#[command(name = "recovery-tool-gpu")]
#[command(about = "Native wallet recovery scanner with multi-chain + batch mode.")]
pub struct Cli {
    #[arg(long)]
    pub env_file: Option<PathBuf>,
    #[arg(long)]
    pub mnemonic_file: Option<PathBuf>,
    #[arg(long)]
    pub generate_mnemonic_file: Option<PathBuf>,
    #[arg(long, default_value_t = 12)]
    pub mnemonic_words: usize,
    #[arg(long)]
    pub passphrase_file: Option<PathBuf>,
    #[arg(long, default_value_t = 0)]
    pub account: u32,
    #[arg(long)]
    pub accounts: Option<String>,
    #[arg(long, default_value = "bitcoin")]
    pub chains: String,
    #[arg(long, value_enum, default_value_t = ScriptTypeArg::Segwit)]
    pub script_type: ScriptTypeArg,
    #[arg(long, value_enum, default_value_t = EthereumTypeArg::WalletIndex)]
    pub ethereum_type: EthereumTypeArg,
    #[arg(long, value_enum, default_value_t = TronTypeArg::WalletIndex)]
    pub tron_type: TronTypeArg,
    #[arg(long, value_enum, default_value_t = SolanaTypeArg::AccountIndex)]
    pub solana_type: SolanaTypeArg,
    #[arg(long, default_value_t = false)]
    pub change: bool,
    #[arg(long, default_value_t = 0)]
    pub start_index: u32,
    #[arg(long)]
    pub max_index: Option<u32>,
    #[arg(long, default_value_t = 20)]
    pub gap_limit: u32,
    #[arg(long, default_value_t = 32)]
    pub parallel: usize,
    #[arg(long, value_enum, default_value_t = ProviderKind::Public)]
    pub provider: ProviderKind,
    #[arg(long, env = "NATIVE_RECOVER_PROVIDER_URL")]
    pub provider_url: Option<String>,
    #[arg(long, env = "BTC_RECOVERY_PROVIDER_URL_BITCOIN")]
    pub btc_rpc_url: Option<String>,
    #[arg(long, env = "BTC_RECOVERY_PROVIDER_URL_ETHEREUM")]
    pub eth_rpc_url: Option<String>,
    #[arg(long, env = "BTC_RECOVERY_PROVIDER_URL_SOLANA")]
    pub sol_rpc_url: Option<String>,
    #[arg(long, env = "BTC_RECOVERY_PROVIDER_URL_TRON")]
    pub tron_rpc_url: Option<String>,
    #[arg(long, env = "ALCHEMY_API_KEY")]
    pub alchemy_key: Option<String>,
    #[arg(long = "timeout", default_value_t = 15)]
    pub timeout_secs: u64,
    #[arg(long, default_value_t = 2)]
    pub retries: u32,
    #[arg(long, default_value_t = false)]
    pub tor: bool,
    #[arg(long)]
    pub csv_out: Option<PathBuf>,
    #[arg(long)]
    pub json_out: Option<PathBuf>,
    #[arg(long, default_value_t = false)]
    pub show_zero: bool,
    #[arg(long, value_enum, default_value_t = NetworkArg::Mainnet)]
    pub network: NetworkArg,
    #[arg(long, default_value_t = false)]
    pub verbose: bool,
    #[arg(long, default_value_t = false)]
    pub unsafe_show_secrets: bool,
    #[arg(long)]
    pub xpub_out: Option<PathBuf>,
    #[arg(long, default_value_t = false)]
    pub gpu: bool,
    #[arg(long, default_value_t = false)]
    pub gpu_emulate: bool,
    #[arg(long, default_value_t = false)]
    pub profile: bool,
    #[arg(long)]
    pub slack_webhook_url: Option<String>,
    #[arg(long, default_value_t = 10)]
    pub slack_timeout: u64,
    #[arg(long, default_value_t = 1)]
    pub slack_retries: u32,
    #[arg(long, default_value_t = false)]
    pub batch: bool,
    #[arg(long, default_value_t = 1)]
    pub runs: u32,
    #[arg(long, default_value_t = 1)]
    pub concurrency: usize,
    #[arg(long, default_value = "./batch-out")]
    pub output_dir: PathBuf,
    #[arg(long, default_value_t = false)]
    pub continue_from_output_dir: bool,
}

impl Cli {
    pub fn parse_accounts(&self) -> Result<Vec<u32>> {
        if let Some(raw) = &self.accounts {
            let mut set = BTreeSet::new();
            for part in parse_csv(raw) {
                let parsed: u32 = part
                    .parse()
                    .map_err(|_| anyhow!("invalid account index in --accounts: {}", part))?;
                set.insert(parsed);
            }
            if set.is_empty() {
                return Err(anyhow!("--accounts was provided but no indexes were parsed"));
            }
            return Ok(set.into_iter().collect());
        }
        Ok(vec![self.account])
    }

    pub fn parse_chains(&self) -> Result<Vec<ChainArg>> {
        let mut set = BTreeSet::new();
        for part in parse_csv(&self.chains) {
            set.insert(<ChainArg as FromStr>::from_str(&part)?);
        }
        if set.is_empty() {
            return Err(anyhow!("--chains was provided but no values were parsed"));
        }
        Ok(set.into_iter().collect())
    }

    pub fn slack_webhook_resolved(&self) -> Option<String> {
        if let Some(v) = &self.slack_webhook_url {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }

        if let Ok(v) = std::env::var("BTC_RECOVERY_SLACK_WEBHOOK_URL") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if let Ok(v) = std::env::var("SLACK_WEBHOOK_URL") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        None
    }
}
