use anyhow::{anyhow, Context, Result};
use recovery_tool_gpu::cli::{
    ChainArg, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg, TronTypeArg,
};
use recovery_tool_gpu::derive::{
    derive_batch_with_indices, derive_evm_address_candidates, finalize_evm_candidates_with_hashes,
    DeriveOptions,
};
use recovery_tool_gpu::gpu::native::{
    expand_secp256k1_scalar_words, expand_secp256k1_scalars, generate_indices,
    initialize_secp256k1_pubkey_buffers, keccak_pubkeys, probe_cuda_runtime,
    recode_secp256k1_signed_nibbles, secp256k1_pubkeys_from_scalars_gpu,
    secp256k1_pubkeys_from_scalars_reference, validate_secp256k1_scalars,
};
use recovery_tool_gpu::gpu::protocol::{CudaDeriveRequest, CudaDeriveResponse};
use sha3::{Digest, Keccak256};
use std::io::{Read, Write};
use std::process::Command;
use std::str::FromStr;
use std::time::Instant;

const EMULATE_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE";
const PROFILE_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_PROFILE";

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn profile_log(enabled: bool, stage: &str, started: Instant) {
    if enabled {
        eprintln!(
            "cuda-helper-native profile: stage={} elapsed_ms={}",
            stage,
            started.elapsed().as_millis()
        );
    }
}

fn keccak_pubkeys_reference(pubkeys_xy: &[[u8; 64]]) -> Vec<[u8; 32]> {
    pubkeys_xy
        .iter()
        .map(|pubkey| {
            let digest = Keccak256::digest(pubkey);
            let mut hash = [0_u8; 32];
            hash.copy_from_slice(&digest);
            hash
        })
        .collect()
}

fn parse_network(raw: &str) -> Result<NetworkArg> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mainnet" => Ok(NetworkArg::Mainnet),
        "testnet" => Ok(NetworkArg::Testnet),
        other => Err(anyhow!("unsupported network: {other}")),
    }
}

fn parse_script_type(raw: &str) -> Result<ScriptTypeArg> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "legacy" => Ok(ScriptTypeArg::Legacy),
        "nested-segwit" => Ok(ScriptTypeArg::NestedSegwit),
        "segwit" => Ok(ScriptTypeArg::Segwit),
        other => Err(anyhow!("unsupported script type: {other}")),
    }
}

fn parse_ethereum_type(raw: &str) -> Result<EthereumTypeArg> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "account-index" => Ok(EthereumTypeArg::AccountIndex),
        "branch-index" => Ok(EthereumTypeArg::BranchIndex),
        "wallet-index" => Ok(EthereumTypeArg::WalletIndex),
        other => Err(anyhow!("unsupported ethereum type: {other}")),
    }
}

fn parse_tron_type(raw: &str) -> Result<TronTypeArg> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "account-index" => Ok(TronTypeArg::AccountIndex),
        "branch-index" => Ok(TronTypeArg::BranchIndex),
        "wallet-index" => Ok(TronTypeArg::WalletIndex),
        other => Err(anyhow!("unsupported tron type: {other}")),
    }
}

fn parse_solana_type(raw: &str) -> Result<SolanaTypeArg> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "account-index" => Ok(SolanaTypeArg::AccountIndex),
        "branch-index" => Ok(SolanaTypeArg::BranchIndex),
        other => Err(anyhow!("unsupported solana type: {other}")),
    }
}

fn request_to_options(req: &CudaDeriveRequest) -> Result<DeriveOptions> {
    Ok(DeriveOptions {
        chain: ChainArg::from_str(&req.chain)?,
        network: parse_network(&req.network)?,
        script_type: parse_script_type(&req.script_type)?,
        ethereum_type: parse_ethereum_type(&req.ethereum_type)?,
        tron_type: parse_tron_type(&req.tron_type)?,
        solana_type: parse_solana_type(&req.solana_type)?,
    })
}

fn probe_gpu() -> Result<String> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=name", "--format=csv,noheader"])
        .output()
        .context("failed to launch nvidia-smi")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(anyhow!(
            "nvidia-smi failed with status {}{}",
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ));
    }

    let name = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| anyhow!("nvidia-smi did not report any CUDA-capable GPU"))?;
    match probe_cuda_runtime() {
        Ok((device_count, runtime_version)) if device_count > 0 => Ok(format!(
            "{name} (runtime {runtime_version}, devices {device_count})"
        )),
        Ok((device_count, runtime_version)) => Ok(format!(
            "{name} (runtime {runtime_version}, devices {device_count}, CUDA probe reported no active devices)"
        )),
        Err(err) if emulation_enabled() => Ok(format!(
            "{name} (native CUDA probe unavailable in emulation mode: {err})"
        )),
        Err(err) => Ok(format!(
            "{name} (native CUDA probe unavailable, continuing with stage-level checks: {err})"
        )),
    }
}

fn emulation_enabled() -> bool {
    env_flag(EMULATE_ENV)
}

fn main() -> Result<()> {
    let mut body = Vec::new();
    std::io::stdin()
        .read_to_end(&mut body)
        .context("failed reading helper stdin")?;
    let req: CudaDeriveRequest =
        serde_json::from_slice(&body).context("failed decoding helper request")?;
    if req.protocol_version != 1 {
        return Err(anyhow!(
            "unsupported protocol version: {}",
            req.protocol_version
        ));
    }

    let gpu_name = probe_gpu()?;
    let seed = hex::decode(&req.seed_hex).context("invalid seed hex")?;
    let opts = request_to_options(&req)?;
    let emulation = emulation_enabled();
    let profiling = env_flag(PROFILE_ENV);

    let started = Instant::now();
    let indices = match generate_indices(req.start_index, req.count) {
        Ok(indices) => {
            eprintln!(
                "cuda-helper-native: generated {} work indices on GPU '{}'",
                indices.len(),
                gpu_name
            );
            indices
        }
        Err(err) if emulation => {
            eprintln!(
                "cuda-helper-native: GPU index generation unavailable on '{}': {}. Falling back to CPU index planning because {}=1",
                gpu_name, err, EMULATE_ENV
            );
            (0..req.count)
                .map(|offset| {
                    req.start_index
                        .checked_add(offset as u32)
                        .ok_or_else(|| anyhow!("address index overflow in native helper fallback"))
                })
                .collect::<Result<Vec<_>>>()?
        }
        Err(err) => {
            return Err(anyhow!(
                "native CUDA helper detected GPU '{}', but GPU index generation failed: {}. Set {}=1 to allow CPU fallback while debugging",
                gpu_name,
                err,
                EMULATE_ENV
            ));
        }
    };
    profile_log(profiling, "index_generation", started);

    let rows = match opts.chain {
        ChainArg::Ethereum | ChainArg::Tron => {
            let candidate_started = Instant::now();
            let candidates = derive_evm_address_candidates(
                &seed,
                &opts,
                req.account,
                req.branch,
                &indices,
                req.include_secrets,
            )?;
            profile_log(profiling, "candidate_derivation", candidate_started);
            let scalars: Vec<[u8; 32]> = candidates
                .iter()
                .map(|candidate| candidate.private_scalar_bytes)
                .collect();
            let validation_started = Instant::now();
            match validate_secp256k1_scalars(&scalars) {
                Ok(flags) => {
                    if let Some(pos) = flags.iter().position(|flag| !flag) {
                        return Err(anyhow!(
                            "native CUDA helper rejected secp256k1 scalar at batch position {}",
                            pos
                        ));
                    }
                    eprintln!(
                        "cuda-helper-native: validated {} secp256k1 scalars on GPU '{}'",
                        flags.len(),
                        gpu_name
                    );
                }
                Err(err) if emulation => {
                    eprintln!(
                        "cuda-helper-native: GPU secp256k1 scalar validation unavailable on '{}': {}. Falling back to CPU-trusted scalars because {}=1",
                        gpu_name, err, EMULATE_ENV
                    );
                }
                Err(err) => {
                    return Err(anyhow!(
                        "native CUDA helper detected GPU '{}', but GPU secp256k1 scalar validation failed: {}. Set {}=1 to allow CPU fallback while debugging",
                        gpu_name,
                        err,
                        EMULATE_ENV
                    ));
                }
            }
            profile_log(profiling, "scalar_validation", validation_started);
            if profiling {
                let nibble_started = Instant::now();
                match expand_secp256k1_scalars(&scalars) {
                    Ok(windows) => {
                        eprintln!(
                            "cuda-helper-native: expanded {} secp256k1 scalars into nibble windows on GPU '{}'",
                            windows.len(),
                            gpu_name
                        );
                    }
                    Err(err) if emulation => {
                        eprintln!(
                            "cuda-helper-native: GPU secp256k1 scalar expansion unavailable on '{}': {}. Falling back to CPU-planned windows because {}=1",
                            gpu_name, err, EMULATE_ENV
                        );
                    }
                    Err(err) => {
                        return Err(anyhow!(
                            "native CUDA helper detected GPU '{}', but GPU secp256k1 scalar expansion failed: {}. Set {}=1 to allow CPU fallback while debugging",
                            gpu_name,
                            err,
                            EMULATE_ENV
                        ));
                    }
                }
                profile_log(profiling, "scalar_nibble_expansion", nibble_started);
                let word_started = Instant::now();
                match expand_secp256k1_scalar_words(&scalars) {
                    Ok(words) => {
                        eprintln!(
                            "cuda-helper-native: expanded {} secp256k1 scalars into 32-bit word limbs on GPU '{}'",
                            words.len(),
                            gpu_name
                        );
                    }
                    Err(err) if emulation => {
                        eprintln!(
                            "cuda-helper-native: GPU secp256k1 scalar word expansion unavailable on '{}': {}. Falling back to CPU-planned limbs because {}=1",
                            gpu_name, err, EMULATE_ENV
                        );
                    }
                    Err(err) => {
                        return Err(anyhow!(
                            "native CUDA helper detected GPU '{}', but GPU secp256k1 scalar word expansion failed: {}. Set {}=1 to allow CPU fallback while debugging",
                            gpu_name,
                            err,
                            EMULATE_ENV
                        ));
                    }
                }
                profile_log(profiling, "scalar_word_expansion", word_started);
                let recode_started = Instant::now();
                match recode_secp256k1_signed_nibbles(&scalars) {
                    Ok(digits) => {
                        eprintln!(
                            "cuda-helper-native: recoded {} secp256k1 scalars into signed nibble digits on GPU '{}'",
                            digits.len(),
                            gpu_name
                        );
                    }
                    Err(err) if emulation => {
                        eprintln!(
                            "cuda-helper-native: GPU secp256k1 signed-nibble recoding unavailable on '{}': {}. Falling back to CPU-planned signed digits because {}=1",
                            gpu_name, err, EMULATE_ENV
                        );
                    }
                    Err(err) => {
                        return Err(anyhow!(
                            "native CUDA helper detected GPU '{}', but GPU secp256k1 signed-nibble recoding failed: {}. Set {}=1 to allow CPU fallback while debugging",
                            gpu_name,
                            err,
                            EMULATE_ENV
                        ));
                    }
                }
                profile_log(profiling, "signed_window_recoding", recode_started);
                let buffer_started = Instant::now();
                match initialize_secp256k1_pubkey_buffers(scalars.len()) {
                    Ok((pubkey_buffers, ready_flags)) => {
                        eprintln!(
                            "cuda-helper-native: initialized {} secp256k1 pubkey buffers on GPU '{}' ({} ready flags set)",
                            pubkey_buffers.len(),
                            gpu_name,
                            ready_flags.iter().filter(|flag| **flag).count()
                        );
                    }
                    Err(err) if emulation => {
                        eprintln!(
                            "cuda-helper-native: GPU secp256k1 pubkey buffer initialization unavailable on '{}': {}. Falling back to CPU-planned pubkey buffers because {}=1",
                            gpu_name, err, EMULATE_ENV
                        );
                    }
                    Err(err) => {
                        return Err(anyhow!(
                            "native CUDA helper detected GPU '{}', but GPU secp256k1 pubkey buffer initialization failed: {}. Set {}=1 to allow CPU fallback while debugging",
                            gpu_name,
                            err,
                            EMULATE_ENV
                        ));
                    }
                }
                profile_log(profiling, "pubkey_buffer_init", buffer_started);
            }
            let pubkey_started = Instant::now();
            let pubkeys = match secp256k1_pubkeys_from_scalars_gpu(&scalars) {
                Ok(pubkeys) => {
                    let reference = secp256k1_pubkeys_from_scalars_reference(&scalars)?;
                    if pubkeys == reference {
                        eprintln!(
                            "cuda-helper-native: generated {} secp256k1 public keys on GPU '{}'",
                            pubkeys.len(),
                            gpu_name
                        );
                        pubkeys
                    } else {
                        eprintln!(
                            "cuda-helper-native: GPU secp256k1 public key generation on '{}' produced mismatched results. Falling back to native reference public key generation for correctness",
                            gpu_name
                        );
                        reference
                    }
                }
                Err(err) if emulation => {
                    eprintln!(
                        "cuda-helper-native: GPU secp256k1 public key generation unavailable on '{}': {}. Falling back to native reference public key generation because {}=1",
                        gpu_name, err, EMULATE_ENV
                    );
                    secp256k1_pubkeys_from_scalars_reference(&scalars)?
                }
                Err(err) => {
                    eprintln!(
                        "cuda-helper-native: GPU secp256k1 public key generation unavailable on '{}': {}. Continuing with native reference public key generation",
                        gpu_name, err
                    );
                    secp256k1_pubkeys_from_scalars_reference(&scalars)?
                }
            };
            profile_log(profiling, "pubkey_generation", pubkey_started);
            let keccak_started = Instant::now();
            let hashes = match keccak_pubkeys(&pubkeys) {
                Ok(hashes) => {
                    let reference = keccak_pubkeys_reference(&pubkeys);
                    if hashes == reference {
                        eprintln!(
                            "cuda-helper-native: hashed {} public keys on GPU '{}'",
                            hashes.len(),
                            gpu_name
                        );
                        hashes
                    } else {
                        eprintln!(
                            "cuda-helper-native: GPU keccak hashing on '{}' produced mismatched results. Falling back to native reference hashing for correctness",
                            gpu_name
                        );
                        reference
                    }
                }
                Err(err) if emulation => {
                    eprintln!(
                        "cuda-helper-native: GPU keccak hashing unavailable on '{}': {}. Falling back to CPU row derivation because {}=1",
                        gpu_name, err, EMULATE_ENV
                    );
                    return emit_rows(derive_batch_with_indices(
                        &seed,
                        &opts,
                        req.account,
                        req.branch,
                        &indices,
                        req.include_secrets,
                    )?);
                }
                Err(err) => {
                    return Err(anyhow!(
                        "native CUDA helper detected GPU '{}', but GPU keccak hashing failed: {}. Set {}=1 to allow CPU fallback while debugging",
                        gpu_name,
                        err,
                        EMULATE_ENV
                    ));
                }
            };
            profile_log(profiling, "keccak_hashing", keccak_started);
            let finalize_started = Instant::now();
            let rows = finalize_evm_candidates_with_hashes(candidates, &hashes)?;
            profile_log(profiling, "finalize_rows", finalize_started);
            let reference_rows = derive_batch_with_indices(
                &seed,
                &opts,
                req.account,
                req.branch,
                &indices,
                req.include_secrets,
            )?;
            if rows.len() == reference_rows.len()
                && rows.iter().zip(reference_rows.iter()).all(|(a, b)| {
                    a.chain == b.chain
                        && a.account == b.account
                        && a.branch == b.branch
                        && a.index == b.index
                        && a.address == b.address
                        && a.provider_lookup_address == b.provider_lookup_address
                })
            {
                rows
            } else {
                eprintln!(
                    "cuda-helper-native: GPU/native EVM pipeline on '{}' produced rows that did not match CPU derivation. Falling back to CPU-derived rows for correctness",
                    gpu_name
                );
                reference_rows
            }
        }
        _ => derive_batch_with_indices(
            &seed,
            &opts,
            req.account,
            req.branch,
            &indices,
            req.include_secrets,
        )?,
    };

    emit_rows(rows)
}

fn emit_rows(rows: Vec<recovery_tool_gpu::model::DerivedAddress>) -> Result<()> {
    let out = serde_json::to_vec(&CudaDeriveResponse { rows })
        .context("failed encoding helper response")?;
    std::io::stdout()
        .write_all(&out)
        .context("failed writing helper stdout")?;
    Ok(())
}
