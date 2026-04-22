use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use recovery_tool_gpu::cli::{ChainArg, Cli, ProviderKind};
use recovery_tool_gpu::derive::{
    derive_seed, export_account_xpub, generate_mnemonic, read_mnemonic, read_passphrase,
    validate_mnemonic, validate_scan_bounds,
};
use recovery_tool_gpu::model::{BatchRunSummary, BatchSummary, ScanResult};
use recovery_tool_gpu::output::{print_rows, print_summary, write_csv, write_json};
use recovery_tool_gpu::provider::build_provider;
use recovery_tool_gpu::scan::{scan_wallet, ScanConfig};
use recovery_tool_gpu::slack::send_slack_message;
use std::collections::BTreeMap;
use std::fs;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tracing_subscriber::EnvFilter;

const CUDA_HELPER_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_HELPER";
const CUDA_EMULATE_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE";
const CUDA_PROFILE_ENV: &str = "RECOVERY_TOOL_GPU_CUDA_PROFILE";

fn provider_name(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Public => "public",
        ProviderKind::Esplora => "esplora",
        ProviderKind::IndexedHttp => "indexed-http",
        ProviderKind::Alchemy => "alchemy",
        ProviderKind::AlchemyBtcRpc => "alchemy-btc-rpc",
        ProviderKind::Mock => "mock",
    }
}

fn parse_env_file_arg() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == OsString::from("--env-file") {
            return args.next().map(PathBuf::from);
        }
        if let Some(text) = arg.to_str() {
            if let Some(value) = text.strip_prefix("--env-file=") {
                if !value.trim().is_empty() {
                    return Some(PathBuf::from(value));
                }
            }
        }
    }
    None
}

fn load_env(env_file: Option<&Path>) -> Result<()> {
    if let Some(path) = env_file {
        dotenvy::from_path_override(path)
            .with_context(|| format!("failed loading env file {}", path.display()))?;
    } else {
        dotenvy::dotenv().ok();
    }
    Ok(())
}

fn env_trimmed(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn apply_env_fallbacks(cli: &mut Cli) {
    if cli.provider_url.is_none() {
        cli.provider_url = env_trimmed("NATIVE_RECOVER_PROVIDER_URL")
            .or_else(|| env_trimmed("BTC_RECOVERY_PROVIDER_URL"));
    }
    if cli.btc_rpc_url.is_none() {
        cli.btc_rpc_url = env_trimmed("BTC_RECOVERY_PROVIDER_URL_BITCOIN");
    }
    if cli.eth_rpc_url.is_none() {
        cli.eth_rpc_url = env_trimmed("BTC_RECOVERY_PROVIDER_URL_ETHEREUM");
    }
    if cli.sol_rpc_url.is_none() {
        cli.sol_rpc_url = env_trimmed("BTC_RECOVERY_PROVIDER_URL_SOLANA");
    }
    if cli.tron_rpc_url.is_none() {
        cli.tron_rpc_url = env_trimmed("BTC_RECOVERY_PROVIDER_URL_TRON");
    }
    if cli.alchemy_key.is_none() {
        cli.alchemy_key = env_trimmed("ALCHEMY_API_KEY");
    }
    if cli.slack_webhook_url.is_none() {
        cli.slack_webhook_url = env_trimmed("BTC_RECOVERY_SLACK_WEBHOOK_URL")
            .or_else(|| env_trimmed("SLACK_WEBHOOK_URL"));
    }
}

fn gpu_helper_path() -> Option<String> {
    std::env::var(CUDA_HELPER_ENV)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn derivation_mode_summary(cli: &Cli) -> String {
    if !cli.gpu {
        return "CPU".to_owned();
    }

    let mode = match gpu_helper_path() {
        Some(helper) => format!("GPU via helper {}", helper),
        None => format!("GPU requested ({} is not set)", CUDA_HELPER_ENV),
    };
    if cli.gpu_emulate {
        format!("{mode} [native emulation fallback enabled]")
    } else {
        mode
    }
}

fn configure_runtime_flags(cli: &Cli) {
    if cli.gpu_emulate {
        std::env::set_var(CUDA_EMULATE_ENV, "1");
    }
    if cli.profile {
        std::env::set_var(CUDA_PROFILE_ENV, "1");
    }
}

fn normalize_mnemonic_file_for_single(cli: &Cli) -> Result<Option<PathBuf>> {
    if cli.mnemonic_file.is_some() && cli.generate_mnemonic_file.is_some() {
        bail!("use either --mnemonic-file or --generate-mnemonic-file, not both");
    }

    if let Some(path) = &cli.generate_mnemonic_file {
        let generated = generate_mnemonic(cli.mnemonic_words)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed creating directory {}", parent.display()))?;
        }
        fs::write(path, &generated)
            .with_context(|| format!("failed writing generated mnemonic file {}", path.display()))?;
        println!("Generated mnemonic file: {}", path.display());
        return Ok(Some(path.clone()));
    }

    Ok(cli.mnemonic_file.clone())
}

fn next_run_number(output_dir: &Path) -> u32 {
    let mut max_run = 0_u32;
    if let Ok(entries) = fs::read_dir(output_dir) {
        for ent in entries.flatten() {
            if let Ok(ft) = ent.file_type() {
                if !ft.is_dir() {
                    continue;
                }
            }
            let name = ent.file_name();
            let text = name.to_string_lossy();
            if let Some(suffix) = text.strip_prefix("run-") {
                if let Ok(n) = suffix.parse::<u32>() {
                    max_run = max_run.max(n);
                }
            }
        }
    }
    max_run.saturating_add(1)
}

async fn execute_scan(
    cli: &Cli,
    mnemonic_text: &str,
    passphrase: &str,
    chains: &[ChainArg],
    accounts: &[u32],
    csv_out: Option<&Path>,
    json_out: Option<&Path>,
    print_console: bool,
) -> Result<ScanResult> {
    let mnemonic = validate_mnemonic(mnemonic_text)?;
    let seed = derive_seed(&mnemonic, passphrase);

    if let Some(path) = &cli.xpub_out {
        if chains.len() != 1 || chains[0] != ChainArg::Bitcoin {
            bail!("--xpub-out is only supported when --chains=bitcoin");
        }
        if accounts.len() != 1 {
            bail!("--xpub-out currently supports a single account");
        }
        export_account_xpub(
            &seed,
            &cli.network,
            cli.script_type,
            accounts[0],
            path,
        )
        .with_context(|| format!("failed writing xpub to {}", path.display()))?;
        if print_console {
            println!("xpub exported: {}", path.display());
        }
    }

    let mut providers: BTreeMap<ChainArg, Arc<dyn recovery_tool_gpu::provider::BalanceProvider>> =
        BTreeMap::new();
    let mut provider_urls = BTreeMap::new();
    for chain in chains {
        let provider = build_provider(cli, *chain)?;
        provider_urls.insert(chain.as_str().to_owned(), provider.base_url().to_owned());
        providers.insert(*chain, provider);
    }

    let scan_cfg = ScanConfig {
        accounts: accounts.to_vec(),
        chains: chains.to_vec(),
        script_type: cli.script_type,
        ethereum_type: cli.ethereum_type,
        tron_type: cli.tron_type,
        solana_type: cli.solana_type,
        scan_change: cli.change,
        start_index: cli.start_index,
        max_index: cli.max_index,
        gap_limit: cli.gap_limit,
        parallel: cli.parallel,
        retries: cli.retries,
        include_secrets: cli.unsafe_show_secrets,
        use_gpu: cli.gpu,
        network: cli.network,
        verbose: cli.verbose,
        provider_name: provider_name(cli.provider).to_owned(),
        provider_urls,
    };

    let result = scan_wallet(&seed, &providers, &scan_cfg).await?;

    if print_console {
        let display_rows: Vec<_> = result
            .rows
            .iter()
            .filter(|row| cli.show_zero || row.used || row.balance > 0 || row.error.is_some())
            .cloned()
            .collect();
        print_rows(&display_rows);
        print_summary(&result);
    }

    if let Some(csv_path) = csv_out {
        write_csv(csv_path, &result.rows)?;
        if print_console {
            println!("CSV exported: {}", csv_path.display());
        }
    }
    if let Some(json_path) = json_out {
        write_json(
            json_path,
            &result,
            cli.unsafe_show_secrets,
            if cli.unsafe_show_secrets {
                Some(mnemonic_text)
            } else {
                None
            },
        )?;
        if print_console {
            println!("JSON exported: {}", json_path.display());
        }
    }

    if cli.provider != ProviderKind::Mock
        && result.summary.total_scanned > 0
        && result.summary.error_count >= result.summary.total_scanned
    {
        let sample = result
            .rows
            .iter()
            .find_map(|row| row.error.clone())
            .unwrap_or_else(|| "unknown lookup error".to_owned());
        bail!(
            "all address lookups failed ({}/{}). sample error: {}",
            result.summary.error_count,
            result.summary.total_scanned,
            sample
        );
    }

    Ok(result)
}

async fn notify_slack_if_needed(
    webhook: Option<&str>,
    message: String,
    should_send: bool,
    timeout_secs: u64,
    retries: u32,
) -> Result<(bool, Option<String>)> {
    if !should_send {
        return Ok((false, None));
    }
    let Some(url) = webhook else {
        return Ok((false, None));
    };

    let sent = send_slack_message(url, &message, Duration::from_secs(timeout_secs), retries).await?;
    if sent.success {
        Ok((true, None))
    } else {
        Ok((false, sent.error))
    }
}

async fn run_single(cli: &Cli, chains: &[ChainArg], accounts: &[u32]) -> Result<()> {
    println!(
        "Privacy warning: querying public addresses can leak wallet metadata. Prefer self-hosted backends."
    );
    println!("Derivation mode: {}", derivation_mode_summary(cli));
    let mnemonic_file = normalize_mnemonic_file_for_single(cli)?;
    let mnemonic_text = read_mnemonic(mnemonic_file.as_deref())?;
    let passphrase = read_passphrase(cli.passphrase_file.as_deref())?;

    let result = execute_scan(
        cli,
        &mnemonic_text,
        &passphrase,
        chains,
        accounts,
        cli.csv_out.as_deref(),
        cli.json_out.as_deref(),
        true,
    )
    .await?;

    let webhook = cli.slack_webhook_resolved();
    let should_notify = result.summary.used_addresses > 0 || result.summary.error_count > 0;
    let reasons = {
        let mut r = Vec::new();
        if result.summary.used_addresses > 0 {
            r.push("used_addresses");
        }
        if result.summary.error_count > 0 {
            r.push("lookup_errors");
        }
        if r.is_empty() {
            "none".to_owned()
        } else {
            r.join(",")
        }
    };
    let message = format!(
        "recovery-tool-gpu single event: reasons={} used_addresses={} lookup_errors={} total_scanned={} provider={} network={} chains={}",
        reasons,
        result.summary.used_addresses,
        result.summary.error_count,
        result.summary.total_scanned,
        result.summary.provider,
        result.summary.network,
        result.summary.chains.join(",")
    );
    let (sent, send_err) = notify_slack_if_needed(
        webhook.as_deref(),
        message,
        should_notify,
        cli.slack_timeout,
        cli.slack_retries,
    )
    .await?;
    if webhook.is_some() {
        if sent {
            println!("- Slack notification: sent");
        } else if should_notify {
            if let Some(err) = send_err {
                println!("- Slack notification failed: {}", err);
            } else {
                println!("- Slack notification: skipped");
            }
        } else {
            println!("- Slack notification: skipped (used addresses = 0, lookup errors = 0)");
        }
    }
    Ok(())
}

async fn run_batch(cli: &Cli, chains: &[ChainArg], accounts: &[u32]) -> Result<()> {
    if cli.runs == 0 {
        bail!("--runs must be >= 1 in batch mode");
    }
    if cli.concurrency == 0 {
        bail!("--concurrency must be >= 1 in batch mode");
    }
    if cli.mnemonic_file.is_some() && cli.generate_mnemonic_file.is_some() {
        bail!("use either --mnemonic-file or --generate-mnemonic-file, not both");
    }
    if cli.generate_mnemonic_file.is_some() {
        bail!("--generate-mnemonic-file is single-mode only; batch writes per-run mnemonic files automatically");
    }
    if cli.xpub_out.is_some() {
        bail!("--xpub-out is single-mode only; batch mode would overwrite the same output file");
    }

    fs::create_dir_all(&cli.output_dir)
        .with_context(|| format!("failed creating output dir {}", cli.output_dir.display()))?;
    let output_dir = cli
        .output_dir
        .canonicalize()
        .with_context(|| format!("failed resolving output dir {}", cli.output_dir.display()))?;

    let run_start = if cli.continue_from_output_dir {
        next_run_number(&output_dir)
    } else {
        1
    };
    let run_end = run_start
        .checked_add(cli.runs.saturating_sub(1))
        .ok_or_else(|| anyhow!("run number overflow"))?;

    println!(
        "Starting batch: runs={} run-range=#{}..#{} concurrency={} chains={} accounts={} derivation={}",
        cli.runs,
        run_start,
        run_end,
        cli.concurrency,
        chains
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>()
            .join(","),
        accounts
            .iter()
            .map(|a| a.to_string())
            .collect::<Vec<_>>()
            .join(","),
        derivation_mode_summary(cli)
    );

    let webhook = cli.slack_webhook_resolved();
    let semaphore = Arc::new(Semaphore::new(cli.concurrency.max(1)));
    let mut joinset = tokio::task::JoinSet::new();

    for run in run_start..=run_end {
        let permit = semaphore.clone().acquire_owned().await?;
        let run_cli = cli.clone();
        let run_chains = chains.to_vec();
        let run_accounts = accounts.to_vec();
        let run_output = output_dir.clone();
        let run_webhook = webhook.clone();

        joinset.spawn(async move {
            let _permit = permit;
            run_batch_job(run, run_cli, run_chains, run_accounts, run_output, run_webhook).await
        });
    }

    let mut run_results: Vec<BatchRunSummary> = Vec::new();
    while let Some(res) = joinset.join_next().await {
        let row = res.map_err(|e| anyhow!("batch worker join error: {}", e))??;
        println!(
            "Completed run #{} (success={} used={} errors={})",
            row.run, row.success, row.used_addresses, row.lookup_errors
        );
        run_results.push(row);
    }

    run_results.sort_by_key(|r| r.run);
    let success_count = run_results.iter().filter(|r| r.success).count() as u32;
    let failure_count = run_results.len() as u32 - success_count;
    let slack_sent_count = run_results.iter().filter(|r| r.slack_notified).count() as u32;
    let slack_failed_count = run_results
        .iter()
        .filter(|r| r.slack_error.as_ref().map(|e| !e.is_empty()).unwrap_or(false))
        .count() as u32;

    let summary = BatchSummary {
        created_at: chrono_like_now(),
        runs: cli.runs,
        run_start,
        run_end,
        continue_from_output_dir: cli.continue_from_output_dir,
        concurrency: cli.concurrency,
        derivation: derivation_mode_summary(cli),
        provider: provider_name(cli.provider).to_owned(),
        network: cli.network.as_str().to_owned(),
        chains: chains.iter().map(|c| c.as_str().to_owned()).collect(),
        accounts: accounts.to_vec(),
        success_count,
        failure_count,
        slack_notifications_enabled: webhook.is_some(),
        slack_notifications_sent: slack_sent_count,
        slack_notification_failures: slack_failed_count,
        results: run_results,
    };

    let summary_path = output_dir.join("batch-summary.json");
    let json = serde_json::to_string_pretty(&summary)?;
    fs::write(&summary_path, json)
        .with_context(|| format!("failed writing batch summary: {}", summary_path.display()))?;

    println!();
    println!("Batch Summary");
    println!("- Runs: {}", summary.runs);
    println!("- Success: {}", summary.success_count);
    println!("- Failed: {}", summary.failure_count);
    if summary.slack_notifications_enabled {
        println!(
            "- Slack notifications: sent={}, failed={}",
            summary.slack_notifications_sent, summary.slack_notification_failures
        );
    }
    println!("- Summary JSON: {}", summary_path.display());
    Ok(())
}

fn chrono_like_now() -> String {
    // RFC3339-like UTC timestamp without adding chrono dependency.
    let now = std::time::SystemTime::now();
    let dt: chrono_shim::DateTime = now.into();
    dt.to_rfc3339()
}

async fn run_batch_job(
    run: u32,
    cli: Cli,
    chains: Vec<ChainArg>,
    accounts: Vec<u32>,
    output_dir: PathBuf,
    webhook: Option<String>,
) -> Result<BatchRunSummary> {
    let run_dir = output_dir.join(format!("run-{run:04}"));
    fs::create_dir_all(&run_dir)
        .with_context(|| format!("failed creating run directory {}", run_dir.display()))?;
    let mnemonic_path = run_dir.join("mnemonic.txt");
    let passphrase_path = run_dir.join("passphrase.txt");
    let json_path = run_dir.join("scan.json");

    let passphrase = if let Some(path) = &cli.passphrase_file {
        read_passphrase(Some(path))?
    } else {
        String::new()
    };
    fs::write(&passphrase_path, &passphrase)
        .with_context(|| format!("failed writing {}", passphrase_path.display()))?;

    let mnemonic_text = if let Some(path) = &cli.mnemonic_file {
        read_mnemonic(Some(path))?
    } else {
        let generated = generate_mnemonic(cli.mnemonic_words)?;
        fs::write(&mnemonic_path, &generated)
            .with_context(|| format!("failed writing {}", mnemonic_path.display()))?;
        generated
    };
    if cli.mnemonic_file.is_some() {
        fs::write(&mnemonic_path, &mnemonic_text)
            .with_context(|| format!("failed writing {}", mnemonic_path.display()))?;
    }

    println!(
        "Run #{} starting: derivation={}",
        run,
        derivation_mode_summary(&cli)
    );

    let scan = execute_scan(
        &cli,
        &mnemonic_text,
        &passphrase,
        &chains,
        &accounts,
        None,
        Some(&json_path),
        false,
    )
    .await;

    match scan {
        Ok(result) => {
            let should_notify = result.summary.used_addresses > 0 || result.summary.error_count > 0;
            let reasons = {
                let mut r = Vec::new();
                if result.summary.used_addresses > 0 {
                    r.push("used_addresses");
                }
                if result.summary.error_count > 0 {
                    r.push("lookup_errors");
                }
                if r.is_empty() {
                    "none".to_owned()
                } else {
                    r.join(",")
                }
            };
            let message = format!(
                "recovery-tool-gpu batch run={} event: reasons={} used_addresses={} lookup_errors={} total_scanned={} network={} chains={} json_file={}",
                run,
                reasons,
                result.summary.used_addresses,
                result.summary.error_count,
                result.summary.total_scanned,
                result.summary.network,
                result.summary.chains.join(","),
                json_path.display()
            );
            let (slack_notified, slack_error) = notify_slack_if_needed(
                webhook.as_deref(),
                message,
                should_notify,
                cli.slack_timeout,
                cli.slack_retries,
            )
            .await?;

            Ok(BatchRunSummary {
                run,
                success: true,
                exit: 0,
                derivation: derivation_mode_summary(&cli),
                used_addresses: result.summary.used_addresses,
                lookup_errors: result.summary.error_count,
                total_balance: result.summary.total_balance,
                json_file: json_path.display().to_string(),
                slack_notified,
                slack_error,
                error: None,
            })
        }
        Err(err) => {
            let msg = format!(
                "recovery-tool-gpu batch run={} error: network={} chains={} error={}",
                run,
                cli.network.as_str(),
                chains
                    .iter()
                    .map(|c| c.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                err
            );
            let (slack_notified, slack_error) = notify_slack_if_needed(
                webhook.as_deref(),
                msg,
                true,
                cli.slack_timeout,
                cli.slack_retries,
            )
            .await?;

            Ok(BatchRunSummary {
                run,
                success: false,
                exit: 1,
                derivation: derivation_mode_summary(&cli),
                used_addresses: 0,
                lookup_errors: 1,
                total_balance: 0,
                json_file: json_path.display().to_string(),
                slack_notified,
                slack_error,
                error: Some(err.to_string()),
            })
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let env_file = parse_env_file_arg();
    load_env(env_file.as_deref())?;

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_target(false)
        .init();

    let mut cli = Cli::parse();
    apply_env_fallbacks(&mut cli);
    configure_runtime_flags(&cli);

    validate_scan_bounds(
        cli.start_index,
        cli.max_index,
        cli.gap_limit,
        cli.parallel,
        cli.timeout_secs,
        cli.retries,
    )?;
    if cli.slack_timeout == 0 {
        bail!("--slack-timeout must be >= 1");
    }

    let accounts = cli.parse_accounts()?;
    let chains = cli.parse_chains()?;
    if chains.is_empty() || accounts.is_empty() {
        bail!("no chains/accounts to scan");
    }

    let result = if cli.batch {
        run_batch(&cli, &chains, &accounts).await
    } else {
        run_single(&cli, &chains, &accounts).await
    };

    if let Err(err) = result {
        if let Some(webhook) = cli.slack_webhook_resolved() {
            let msg = format!(
                "recovery-tool-gpu fatal error: network={} chains={} error={}",
                cli.network.as_str(),
                chains
                    .iter()
                    .map(|c| c.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                err
            );
            let _ = send_slack_message(
                &webhook,
                &msg,
                Duration::from_secs(cli.slack_timeout.max(1)),
                cli.slack_retries,
            )
            .await;
        }
        return Err(err);
    }

    Ok(())
}

mod chrono_shim {
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Debug, Clone, Copy)]
    pub struct DateTime {
        secs: i64,
    }

    impl From<SystemTime> for DateTime {
        fn from(value: SystemTime) -> Self {
            let secs = match value.duration_since(UNIX_EPOCH) {
                Ok(d) => d.as_secs() as i64,
                Err(e) => -(e.duration().as_secs() as i64),
            };
            Self { secs }
        }
    }

    impl DateTime {
        pub fn to_rfc3339(self) -> String {
            // Minimal UTC formatter to avoid extra dependency in this project state.
            let days = self.secs.div_euclid(86_400);
            let secs_of_day = self.secs.rem_euclid(86_400);
            let (year, month, day) = civil_from_days(days);
            let hour = secs_of_day / 3600;
            let min = (secs_of_day % 3600) / 60;
            let sec = secs_of_day % 60;
            format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
        }
    }

    // Howard Hinnant civil date conversion.
    fn civil_from_days(z: i64) -> (i32, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = mp + if mp < 10 { 3 } else { -9 };
        let year = y + if m <= 2 { 1 } else { 0 };
        (year as i32, m as u32, d as u32)
    }
}
