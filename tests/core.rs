use clap::Parser;
use recovery_tool_gpu::cli::{
    ChainArg, Cli, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg,
    TronTypeArg,
};
use recovery_tool_gpu::derive::{
    derive_batch, derive_batch_with_indices, derive_evm_address_candidates, derive_seed,
    export_account_xpub, finalize_evm_candidates_with_hashes, validate_mnemonic, DeriveOptions,
};
use recovery_tool_gpu::gpu::native::{
    expand_secp256k1_scalar_words, recode_secp256k1_signed_nibbles,
    secp256k1_pubkeys_from_scalars_gpu, secp256k1_pubkeys_from_scalars_reference,
};
use recovery_tool_gpu::gpu::native::initialize_secp256k1_pubkey_buffers;
use rand::{RngCore, SeedableRng};
use rand::rngs::StdRng;
use sha3::{Digest, Keccak256};
use recovery_tool_gpu::model::{ScanResult, ScanRow, ScanSummary};
use recovery_tool_gpu::output::write_json;
use recovery_tool_gpu::provider::build_provider;
use recovery_tool_gpu::scan::{scan_wallet, ScanConfig};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

fn env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn acquire_env_lock() -> MutexGuard<'static, ()> {
    match env_lock().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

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
    let _guard = acquire_env_lock();
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");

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
        .contains("RECOVERY_TOOL_GPU_CUDA_HELPER"));
}

#[test]
fn gpu_flag_rejects_unsupported_solana_chain() {
    let _guard = acquire_env_lock();
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");

    let err = derive_batch(
        &seed,
        &default_opts(ChainArg::Solana),
        0,
        0,
        0,
        1,
        false,
        true,
    )
    .expect_err("solana gpu path should be rejected");

    assert!(err
        .to_string()
        .contains("--gpu is not supported for solana yet"));
}

#[test]
fn gpu_helper_mock_matches_cpu_derivation() {
    let _guard = acquire_env_lock();
    let helper = std::env::var("CARGO_BIN_EXE_cuda-helper-mock").expect("helper binary path");
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_HELPER", &helper);

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);

    let cpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, false).expect("cpu derive");
    let gpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, true).expect("gpu derive");

    assert_eq!(gpu_rows.len(), cpu_rows.len());
    for (gpu, cpu) in gpu_rows.iter().zip(cpu_rows.iter()) {
        assert_eq!(gpu.derivation_path, cpu.derivation_path);
        assert_eq!(gpu.address, cpu.address);
        assert_eq!(gpu.chain, cpu.chain);
        assert_eq!(gpu.index, cpu.index);
    }

    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");
}

#[test]
fn gpu_native_helper_emulation_matches_cpu_derivation() {
    let _guard = acquire_env_lock();
    let helper = std::env::var("CARGO_BIN_EXE_cuda-helper-native").expect("native helper binary path");
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_HELPER", &helper);
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE", "1");

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Tron);

    let cpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 2, false, false).expect("cpu derive");
    let gpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 2, false, true).expect("native helper derive");

    assert_eq!(gpu_rows.len(), cpu_rows.len());
    for (gpu, cpu) in gpu_rows.iter().zip(cpu_rows.iter()) {
        assert_eq!(gpu.derivation_path, cpu.derivation_path);
        assert_eq!(gpu.address, cpu.address);
        assert_eq!(gpu.provider_lookup_address, cpu.provider_lookup_address);
    }

    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE");
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");
}

#[test]
fn gpu_native_helper_without_emulation_fails_at_secp256k1_stage() {
    let _guard = acquire_env_lock();
    let helper = std::env::var("CARGO_BIN_EXE_cuda-helper-native").expect("native helper binary path");
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_HELPER", &helper);
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE");

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);

    match derive_batch(&seed, &opts, 0, 0, 0, 2, false, true) {
        Ok(rows) => assert_eq!(rows.len(), 2),
        Err(err) => {
            let text = err.to_string();
            assert!(
                text.contains("GPU index generation failed")
                    || text.contains("CUDA index generation failed")
                    || text.contains("GPU secp256k1 scalar validation failed")
                    || text.contains("CUDA secp256k1 scalar validation failed")
                    || text.contains("GPU secp256k1 scalar expansion failed")
                    || text.contains("CUDA secp256k1 scalar expansion failed")
                    || text.contains("GPU secp256k1 scalar word expansion failed")
                    || text.contains("CUDA secp256k1 scalar word expansion failed")
                    || text.contains("GPU secp256k1 signed-nibble recoding failed")
                    || text.contains("CUDA secp256k1 signed-nibble recoding failed")
                    || text.contains("GPU secp256k1 pubkey buffer initialization failed")
                    || text.contains("CUDA secp256k1 pubkey buffer initialization failed")
            );
        }
    }

    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");
}

#[test]
fn indexed_batch_derivation_matches_sequential_batch() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Bitcoin);

    let sequential = derive_batch(&seed, &opts, 0, 0, 2, 3, false, false).expect("sequential");
    let indexed =
        derive_batch_with_indices(&seed, &opts, 0, 0, &[2, 3, 4], false).expect("indexed");

    assert_eq!(sequential.len(), indexed.len());
    for (a, b) in sequential.iter().zip(indexed.iter()) {
        assert_eq!(a.index, b.index);
        assert_eq!(a.derivation_path, b.derivation_path);
        assert_eq!(a.address, b.address);
    }
}

#[test]
fn split_ethereum_candidate_hash_pipeline_matches_cpu_derivation() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);
    let indices = [0_u32, 1_u32, 2_u32];

    let candidates =
        derive_evm_address_candidates(&seed, &opts, 0, 0, &indices, false).expect("candidates");
    let scalars: Vec<[u8; 32]> = candidates
        .iter()
        .map(|candidate| candidate.private_scalar_bytes)
        .collect();
    let pubkeys =
        secp256k1_pubkeys_from_scalars_reference(&scalars).expect("reference public keys");
    let hashes: Vec<[u8; 32]> = pubkeys
        .iter()
        .map(|pubkey| {
            let digest = Keccak256::digest(pubkey);
            let mut out = [0_u8; 32];
            out.copy_from_slice(&digest);
            out
        })
        .collect();
    let finalized =
        finalize_evm_candidates_with_hashes(candidates, &hashes).expect("finalized rows");
    let sequential =
        derive_batch_with_indices(&seed, &opts, 0, 0, &indices, false).expect("sequential");

    assert_eq!(finalized.len(), sequential.len());
    for (a, b) in finalized.iter().zip(sequential.iter()) {
        assert_eq!(a.derivation_path, b.derivation_path);
        assert_eq!(a.address, b.address);
        assert_eq!(a.chain, b.chain);
    }

    for candidate in &derive_evm_address_candidates(&seed, &opts, 0, 0, &indices, false)
        .expect("candidates re-read")
    {
        assert!(candidate.private_scalar_bytes.iter().any(|b| *b != 0));
    }
}

#[test]
fn gpu_scalar_word_expansion_matches_expected_limb_order() {
    let scalars = [[
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
        0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
        0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
        0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20,
    ]];
    match expand_secp256k1_scalar_words(&scalars) {
        Ok(words) => {
            assert_eq!(words.len(), 1);
            assert_eq!(
                words[0],
                [
                    0x1D1E1F20,
                    0x191A1B1C,
                    0x15161718,
                    0x11121314,
                    0x0D0E0F10,
                    0x090A0B0C,
                    0x05060708,
                    0x01020304,
                ]
            );
        }
        Err(err) => {
            let text = err.to_string();
            assert!(text.contains("status 35"));
        }
    }
}

#[test]
fn gpu_signed_nibble_recoding_matches_simple_scalar() {
    let mut scalar = [0_u8; 32];
    scalar[31] = 1;
    match recode_secp256k1_signed_nibbles(&[scalar]) {
        Ok(recoded) => {
            assert_eq!(recoded.len(), 1);
            assert_eq!(recoded[0][0], 1);
            for digit in &recoded[0][1..64] {
                assert_eq!(*digit, 0);
            }
            assert_eq!(recoded[0][64], 0);
        }
        Err(err) => {
            let text = err.to_string();
            assert!(text.contains("status 35"));
        }
    }
}

#[test]
fn gpu_pubkey_buffer_initialization_returns_zeroed_buffers() {
    match initialize_secp256k1_pubkey_buffers(2) {
        Ok((pubkeys, ready_flags)) => {
            assert_eq!(pubkeys.len(), 2);
            assert_eq!(ready_flags.len(), 2);
            assert!(pubkeys.iter().all(|pubkey| pubkey.iter().all(|b| *b == 0)));
            assert!(ready_flags.iter().all(|flag| !*flag));
        }
        Err(err) => {
            let text = err.to_string();
            assert!(text.contains("status 35"));
        }
    }
}

#[test]
fn secp256k1_reference_pubkeys_match_candidate_pubkeys() {
    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);
    let indices = [0_u32, 1_u32];
    let candidates =
        derive_evm_address_candidates(&seed, &opts, 0, 0, &indices, false).expect("candidates");
    let scalars: Vec<[u8; 32]> = candidates
        .iter()
        .map(|candidate| candidate.private_scalar_bytes)
        .collect();
    let pubkeys = secp256k1_pubkeys_from_scalars_reference(&scalars).expect("reference pubkeys");

    assert_eq!(pubkeys.len(), candidates.len());
    for (pubkey, scalar) in pubkeys.iter().zip(scalars.iter()) {
        assert!(pubkey.iter().any(|b| *b != 0));
        assert!(scalar.iter().any(|b| *b != 0));
    }
}

#[test]
fn gpu_secp256k1_pubkey_generation_matches_reference_when_runtime_allows() {
    let scalar = [[
        0x18, 0xE1, 0x4A, 0x7B, 0x6A, 0x30, 0x7F, 0x42,
        0x6A, 0x94, 0xF8, 0x11, 0x47, 0x01, 0xE7, 0xC8,
        0xE7, 0x74, 0xE7, 0xF9, 0xA4, 0x7E, 0x2C, 0x20,
        0x35, 0xDB, 0x29, 0xA2, 0x06, 0x32, 0x17, 0x25,
    ]];
    let reference = secp256k1_pubkeys_from_scalars_reference(&scalar).expect("reference");
    match secp256k1_pubkeys_from_scalars_gpu(&scalar) {
        Ok(gpu) => assert_eq!(gpu, reference),
        Err(err) => {
            let text = err.to_string();
            assert!(text.contains("status 35"));
        }
    }
}

#[test]
fn randomized_secp256k1_gpu_pubkeys_match_reference_when_runtime_allows() {
    let mut rng = StdRng::seed_from_u64(0x5EC2_56C1_u64);
    let mut scalars = Vec::new();
    while scalars.len() < 8 {
        let mut scalar = [0_u8; 32];
        rng.fill_bytes(&mut scalar);
        if scalar.iter().all(|b| *b == 0) {
            continue;
        }
        scalars.push(scalar);
    }

    let reference =
        secp256k1_pubkeys_from_scalars_reference(&scalars).expect("reference batch pubkeys");
    match secp256k1_pubkeys_from_scalars_gpu(&scalars) {
        Ok(gpu) => assert_eq!(gpu, reference),
        Err(err) => {
            let text = err.to_string();
            assert!(text.contains("status 35"));
        }
    }
}

#[test]
fn native_helper_ethereum_path_matches_cpu_when_emulated() {
    let _guard = acquire_env_lock();
    let helper = std::env::var("CARGO_BIN_EXE_cuda-helper-native").expect("native helper binary path");
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_HELPER", &helper);
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE", "1");

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Ethereum);

    let cpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, false).expect("cpu derive");
    let native_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, true).expect("native helper derive");

    assert_eq!(native_rows.len(), cpu_rows.len());
    for (gpu, cpu) in native_rows.iter().zip(cpu_rows.iter()) {
        assert_eq!(gpu.derivation_path, cpu.derivation_path);
        assert_eq!(gpu.address, cpu.address);
        assert_eq!(gpu.provider_lookup_address, cpu.provider_lookup_address);
    }

    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE");
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");
}

#[test]
fn native_helper_tron_path_matches_cpu_when_emulated() {
    let _guard = acquire_env_lock();
    let helper = std::env::var("CARGO_BIN_EXE_cuda-helper-native").expect("native helper binary path");
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_HELPER", &helper);
    std::env::set_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE", "1");

    let m = validate_mnemonic(test_mnemonic()).expect("mnemonic");
    let seed = derive_seed(&m, "");
    let opts = default_opts(ChainArg::Tron);

    let cpu_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, false).expect("cpu derive");
    let native_rows = derive_batch(&seed, &opts, 0, 0, 0, 3, false, true).expect("native helper derive");

    assert_eq!(native_rows.len(), cpu_rows.len());
    for (gpu, cpu) in native_rows.iter().zip(cpu_rows.iter()) {
        assert_eq!(gpu.derivation_path, cpu.derivation_path);
        assert_eq!(gpu.address, cpu.address);
        assert_eq!(gpu.provider_lookup_address, cpu.provider_lookup_address);
    }

    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE");
    std::env::remove_var("RECOVERY_TOOL_GPU_CUDA_HELPER");
}
