use anyhow::{anyhow, Context, Result};
use recovery_tool_gpu::cli::{
    ChainArg, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg, TronTypeArg,
};
use recovery_tool_gpu::derive::{derive_batch, DeriveOptions};
use recovery_tool_gpu::gpu::protocol::{CudaDeriveRequest, CudaDeriveResponse};
use std::io::{Read, Write};
use std::str::FromStr;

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

    let seed = hex::decode(&req.seed_hex).context("invalid seed hex")?;
    let opts = request_to_options(&req)?;
    let rows = derive_batch(
        &seed,
        &opts,
        req.account,
        req.branch,
        req.start_index,
        req.count,
        req.include_secrets,
        false,
    )?;

    let out = serde_json::to_vec(&CudaDeriveResponse { rows })
        .context("failed encoding helper response")?;
    std::io::stdout()
        .write_all(&out)
        .context("failed writing helper stdout")?;
    Ok(())
}
