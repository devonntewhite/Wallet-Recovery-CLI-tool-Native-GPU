use clap::Parser;
use recovery_tool_gpu::cli::{
    ChainArg, Cli, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg,
    TronTypeArg,
};
use recovery_tool_gpu::derive::{
    derive_batch, derive_seed, export_account_xpub, validate_mnemonic, DeriveOptions,
};
use recovery_tool_gpu::model::{ScanResult, ScanRow, ScanSummary};
use recovery_tool_gpu::output::write_json;
use recovery_tool_gpu::provider::build_provider;
use recovery_tool_gpu::scan::{scan_wallet, ScanConfig};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn default_opts(chain: ChainArg) -> DeriveOptions {
    DeriveOptions {
        chain,
        network: NetworkArg::Mainnet,
        script_type: ScriptTypeArg::Legacy,
        ethereum_type: EthereumTypeArg::WalletIndex,
        tron_type: TronTypeArg::WalletIndex,
        solana_type: SolanaTypeArg::AccountIndex,
    }
}

fn test_mnemonic() -> &'static str {
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
}

#[test]
fn mnemonic_validation_and_seed_derivation() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "TREZOR");
    assert_eq!(seed.len(), 64);
    let hex_seed = hex::encode(seed);
    assert_eq!(
        hex_seed,
        "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04"
    );
}

#[test]
fn bip44_legacy_first_address_matches_vector() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let rows = derive_batch(&seed, &default_opts(ChainArg::Bitcoin), 0, 0, 0, 1, false, false)
        .expect("derive");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].derivation_path, "m/44'/0'/0'/0/0");
    assert_eq!(rows[0].address, "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA");
}

#[test]
fn ethereum_wallet_index_account_alignment() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);
    let a = derive_batch(&seed, &opts, 0, 0, 1, 1, false, false).expect("derive")[0].clone();
    let b = derive_batch(&seed, &opts, 1, 0, 0, 1, false, false).expect("derive")[0].clone();
    assert_eq!(a.address, b.address);
    assert_eq!(b.derivation_path, "m/44'/60'/0'/0/1");
}

#[test]
fn tron_wallet_index_account_alignment() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Tron);
    let a = derive_batch(&seed, &opts, 0, 0, 1, 1, false, false).expect("derive")[0].clone();
    let b = derive_batch(&seed, &opts, 1, 0, 0, 1, false, false).expect("derive")[0].clone();
    assert_eq!(a.address, b.address);
    assert_eq!(b.derivation_path, "m/44'/195'/0'/0/1");
}

#[test]
fn parse_accounts_and_chains_from_cli() {
    let cli = Cli::parse_from([
        "recovery-tool-gpu",
        "--accounts",
        "0,1,2",
        "--chains",
        "bitcoin,ethereum,solana,tron",
    ]);
    assert_eq!(cli.parse_accounts().expect("accounts"), vec![0, 1, 2]);
    let chains = cli.parse_chains().expect("chains");
    assert_eq!(chains.len(), 4);
}

#[test]
fn alchemy_provider_url_resolution_mainnet() {
    let cli = Cli::parse_from([
        "recovery-tool-gpu",
        "--provider",
        "alchemy",
        "--alchemy-key",
        "abc123",
    ]);
    let eth = build_provider(&cli, ChainArg::Ethereum).expect("provider");
    assert_eq!(eth.base_url(), "https://eth-mainnet.g.alchemy.com/v2/abc123");

    // Bitcoin alchemy URLs are intentionally routed through esplora-compatible endpoint
    // to avoid invalid-request patterns on address lookups.
    let btc = build_provider(&cli, ChainArg::Bitcoin).expect("provider");
    assert_eq!(btc.base_url(), "https://blockstream.info/api");
}

#[tokio::test]
async fn mock_multi_chain_scan_runs_to_completion() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let cli = Cli::parse_from([
        "recovery-tool-gpu",
        "--provider",
        "mock",
        "--chains",
        "bitcoin,ethereum",
        "--accounts",
        "0,1",
    ]);
    let mut providers = BTreeMap::new();
    providers.insert(ChainArg::Bitcoin, build_provider(&cli, ChainArg::Bitcoin).expect("btc provider"));
    providers.insert(ChainArg::Ethereum, build_provider(&cli, ChainArg::Ethereum).expect("eth provider"));

    let mut provider_urls = BTreeMap::new();
    provider_urls.insert(
        "bitcoin".to_owned(),
        providers.get(&ChainArg::Bitcoin).unwrap().base_url().to_owned(),
    );
    provider_urls.insert(
        "ethereum".to_owned(),
        providers.get(&ChainArg::Ethereum).unwrap().base_url().to_owned(),
    );

    let cfg = ScanConfig {
        accounts: vec![0, 1],
        chains: vec![ChainArg::Bitcoin, ChainArg::Ethereum],
        script_type: ScriptTypeArg::Legacy,
        ethereum_type: EthereumTypeArg::WalletIndex,
        tron_type: TronTypeArg::WalletIndex,
        solana_type: SolanaTypeArg::AccountIndex,
        scan_change: false,
        start_index: 0,
        max_index: Some(2),
        gap_limit: 20,
        parallel: 4,
        retries: 0,
        include_secrets: false,
        use_gpu: false,
        network: NetworkArg::Mainnet,
        verbose: false,
        provider_name: "mock".to_owned(),
        provider_urls,
    };
    let result = scan_wallet(&seed, &providers, &cfg).await.expect("scan");
    assert_eq!(result.summary.total_scanned, 12);
}

#[test]
fn json_export_includes_secrets_when_enabled() {
    let mut out = std::env::temp_dir();
    out.push(format!(
        "recovery-tool-gpu-test-{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let row = ScanRow {
        chain: "bitcoin".to_owned(),
        account: 0,
        branch: 0,
        branch_name: "external".to_owned(),
        index: 0,
        script_type: "legacy".to_owned(),
        derivation_path: "m/44'/0'/0'/0/0".to_owned(),
        address: "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA".to_owned(),
        provider_lookup_address: None,
        ethereum_type: None,
        tron_type: None,
        solana_type: None,
        funded: 0,
        spent: 0,
        balance: 0,
        tx_count: 0,
        used: false,
        error: None,
        private_key_hex: Some("abcd".to_owned()),
        private_key_hex_0x: None,
        private_key_wif: Some("wif".to_owned()),
        private_key_seed_hex: None,
        private_key_base58: None,
    };
    let result = ScanResult {
        summary: ScanSummary::default(),
        rows: vec![row],
    };
    write_json(&out, &result, true, Some("test mnemonic")).expect("write json");
    let body = fs::read_to_string(&out).expect("read json");
    assert!(body.contains("\"secrets\""));
    assert!(body.contains("test mnemonic"));
    let _ = fs::remove_file(PathBuf::from(&out));
}

#[test]
fn export_account_xpub_creates_parent_directories() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");

    let mut out = std::env::temp_dir();
    out.push(format!(
        "recovery-tool-gpu-test-xpub-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    out.push("nested");
    out.push("account.xpub");

    export_account_xpub(
        &seed,
        &NetworkArg::Mainnet,
        ScriptTypeArg::Legacy,
        0,
        &out,
    )
    .expect("write xpub");

    let body = fs::read_to_string(&out).expect("read xpub");
    assert!(!body.trim().is_empty());

    let _ = fs::remove_file(&out);
    let _ = fs::remove_dir_all(out.parent().unwrap().parent().unwrap());
}

#[test]
fn gpu_flag_fails_explicitly_instead_of_falling_back_to_cpu() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");

    let err = derive_batch(
        &seed,
        &default_opts(ChainArg::Bitcoin),
        0,
        0,
        0,
        1,
        false,
        true,
    )
    .expect_err("gpu path should be rejected");

    assert!(err
        .to_string()
        .contains("--gpu is not implemented yet in this build"));
}
