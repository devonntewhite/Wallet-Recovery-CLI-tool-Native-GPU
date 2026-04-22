use crate::derive::DeriveOptions;
use crate::gpu::protocol::{CudaDeriveRequest, CudaDeriveResponse};
use crate::model::DerivedAddress;
use anyhow::{anyhow, bail, Context, Result};
use std::env;
use std::io::Write;
use std::process::{Command, Stdio};

const CUDA_HELPER_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_HELPER";

fn emit_helper_logs(stderr: &[u8]) {
    let text = String::from_utf8_lossy(stderr);
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        eprintln!("cuda-helper: {line}");
    }
}

fn helper_path() -> Result<String> {
    env::var(CUDA_HELPER_ENV)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "CUDA helper is not configured. Set {} to a helper executable path",
                CUDA_HELPER_ENV
            )
        })
}

fn build_request(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
    include_secrets: bool,
) -> CudaDeriveRequest {
    CudaDeriveRequest {
        protocol_version: 1,
        seed_hex: hex::encode(seed),
        chain: opts.chain.as_str().to_owned(),
        network: opts.network.as_str().to_owned(),
        script_type: opts.script_type.as_str().to_owned(),
        ethereum_type: opts.ethereum_type.as_str().to_owned(),
        tron_type: opts.tron_type.as_str().to_owned(),
        solana_type: opts.solana_type.as_str().to_owned(),
        account,
        branch,
        start_index,
        count,
        include_secrets,
    }
}

fn validate_rows(
    rows: &[DerivedAddress],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
) -> Result<()> {
    if rows.len() != count {
        bail!(
            "CUDA helper returned {} rows, expected {}",
            rows.len(),
            count
        );
    }

    for (offset, row) in rows.iter().enumerate() {
        let expected_index = start_index
            .checked_add(offset as u32)
            .ok_or_else(|| anyhow!("address index overflow while validating CUDA response"))?;
        if row.chain != opts.chain.as_str() {
            bail!(
                "CUDA helper returned chain {}, expected {}",
                row.chain,
                opts.chain.as_str()
            );
        }
        if row.account != account || row.branch != branch || row.index != expected_index {
            bail!(
                "CUDA helper returned mismatched row coordinates account={} branch={} index={}, expected account={} branch={} index={}",
                row.account,
                row.branch,
                row.index,
                account,
                branch,
                expected_index
            );
        }
    }

    Ok(())
}

pub fn derive_batch_cuda(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
    include_secrets: bool,
) -> Result<Vec<DerivedAddress>> {
    let helper = helper_path()?;
    let request = build_request(
        seed,
        opts,
        account,
        branch,
        start_index,
        count,
        include_secrets,
    );
    let body = serde_json::to_vec(&request).context("failed serializing CUDA request")?;

    let mut child = Command::new(&helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed launching CUDA helper: {helper}"))?;

    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(&body)
            .context("failed writing request to CUDA helper stdin")?;
    } else {
        bail!("CUDA helper stdin was not available");
    }

    let output = child
        .wait_with_output()
        .context("failed waiting for CUDA helper process")?;
    emit_helper_logs(&output.stderr);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        bail!(
            "CUDA helper exited with status {}{}",
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        );
    }

    let response: CudaDeriveResponse = serde_json::from_slice(&output.stdout)
        .context("failed decoding CUDA helper JSON response")?;
    validate_rows(&response.rows, opts, account, branch, start_index, count)?;
    Ok(response.rows)
}
