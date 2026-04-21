use crate::model::{JsonExportPayload, ScanResult, ScanRow, SecretsPayload};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

pub fn print_summary(result: &ScanResult) {
    println!();
    println!("Summary");
    println!("- Provider: {}", result.summary.provider);
    println!("- Network: {}", result.summary.network);
    println!("- Chains: {}", result.summary.chains.join(","));
    println!(
        "- Accounts: {}",
        result
            .summary
            .accounts
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    println!("- Scan change branch: {}", result.summary.scan_change);
    println!("- Start index: {}", result.summary.start_index);
    println!(
        "- Max index: {}",
        result
            .summary
            .max_index
            .map(|v| v.to_string())
            .unwrap_or_else(|| "auto (gap-limit)".to_owned())
    );
    println!("- Gap limit: {}", result.summary.gap_limit);
    println!("- Total scanned: {}", result.summary.total_scanned);
    println!("- Used addresses: {}", result.summary.used_addresses);
    println!("- Error count: {}", result.summary.error_count);
    println!("- Total balance (raw mixed units): {}", result.summary.total_balance);

    if !result.summary.per_chain.is_empty() {
        println!("- Per-chain balances:");
        for chain in &result.summary.per_chain {
            println!(
                "  - {}: {} {} (used={}, scanned={}, errors={})",
                chain.chain,
                chain.total_balance,
                chain.balance_unit,
                chain.used_addresses,
                chain.total_scanned,
                chain.error_count
            );
        }
    }
}

pub fn print_rows(rows: &[ScanRow]) {
    for row in rows {
        println!(
            "chain={} acct={} branch={} idx={} path={} address={} funded={} spent={} balance={} tx_count={} used={}{}",
            row.chain,
            row.account,
            row.branch,
            row.index,
            row.derivation_path,
            row.address,
            row.funded,
            row.spent,
            row.balance,
            row.tx_count,
            row.used,
            row.error
                .as_ref()
                .map(|e| format!(" error={}", e))
                .unwrap_or_default()
        );
    }
}

pub fn write_csv(path: &Path, rows: &[ScanRow]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating directory: {}", parent.display()))?;
    }
    let mut writer = csv::Writer::from_path(path)
        .with_context(|| format!("failed creating csv: {}", path.display()))?;
    for row in rows {
        writer.serialize(row)?;
    }
    writer.flush()?;
    Ok(())
}

fn build_secrets(result: &ScanResult, mnemonic: &str) -> Option<SecretsPayload> {
    let private_keys: Vec<ScanRow> = result
        .rows
        .iter()
        .filter(|row| row.private_key_hex.as_ref().map(|v| !v.trim().is_empty()).unwrap_or(false))
        .cloned()
        .collect();
    if private_keys.is_empty() {
        return None;
    }
    Some(SecretsPayload {
        mnemonic: mnemonic.to_owned(),
        private_keys,
    })
}

pub fn write_json(
    path: &Path,
    result: &ScanResult,
    include_secrets: bool,
    mnemonic: Option<&str>,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating directory: {}", parent.display()))?;
    }

    let secrets = if include_secrets {
        mnemonic.and_then(|m| build_secrets(result, m))
    } else {
        None
    };
    let payload = JsonExportPayload {
        summary: result.summary.clone(),
        rows: result.rows.clone(),
        secrets,
    };

    let json = serde_json::to_string_pretty(&payload)?;
    fs::write(path, json).with_context(|| format!("failed writing json: {}", path.display()))?;
    Ok(())
}
