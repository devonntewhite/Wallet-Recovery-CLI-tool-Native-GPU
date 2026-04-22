use crate::cli::{
    ChainArg, EthereumTypeArg, NetworkArg, ScriptTypeArg, SolanaTypeArg, TronTypeArg,
};
use crate::gpu;
use crate::model::DerivedAddress;
use anyhow::{anyhow, bail, Context, Result};
use bip39::Mnemonic;
use bitcoin::bip32::{DerivationPath, Xpriv, Xpub};
use bitcoin::secp256k1::{PublicKey as SecpPublicKey, Secp256k1, SecretKey};
use bitcoin::{Address, CompressedPublicKey, Network, PrivateKey};
use ed25519_dalek::SigningKey;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest as Sha2Digest, Sha256, Sha512};
use sha3::Keccak256;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::str::FromStr;

const HARDENED_OFFSET: u32 = 0x8000_0000;

type HmacSha512 = Hmac<Sha512>;

#[derive(Debug, Clone)]
pub struct DeriveOptions {
    pub chain: ChainArg,
    pub network: NetworkArg,
    pub script_type: ScriptTypeArg,
    pub ethereum_type: EthereumTypeArg,
    pub tron_type: TronTypeArg,
    pub solana_type: SolanaTypeArg,
}

#[derive(Debug, Clone)]
pub struct EvmAddressCandidate {
    pub chain: ChainArg,
    pub account: u32,
    pub branch: u32,
    pub index: u32,
    pub branch_name: String,
    pub derivation_path: String,
    pub ethereum_type: Option<String>,
    pub tron_type: Option<String>,
    pub private_key_hex: Option<String>,
    pub private_key_hex_0x: Option<String>,
    pub private_scalar_bytes: [u8; 32],
}

#[derive(Debug, Clone)]
struct Slip10Node {
    key: [u8; 32],
    chain_code: [u8; 32],
}

fn read_secret_file(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("failed to read secret file: {}", path.display()))?;
    Ok(text.trim().to_owned())
}

fn read_stdin_trimmed() -> Result<Option<String>> {
    let mut data = String::new();
    io::stdin()
        .read_to_string(&mut data)
        .context("failed reading stdin")?;
    if data.trim().is_empty() {
        Ok(None)
    } else {
        Ok(Some(data.trim().to_owned()))
    }
}

pub fn read_mnemonic(mnemonic_file: Option<&Path>) -> Result<String> {
    if let Some(path) = mnemonic_file {
        return read_secret_file(path);
    }

    if !atty::is(atty::Stream::Stdin) {
        if let Some(stdin_text) = read_stdin_trimmed()? {
            return Ok(stdin_text);
        }
    }

    let hidden = rpassword::prompt_password("Enter BIP39 mnemonic: ")
        .context("failed to read mnemonic from hidden prompt")?;
    Ok(hidden.trim().to_owned())
}

pub fn read_passphrase(passphrase_file: Option<&Path>) -> Result<String> {
    if let Some(path) = passphrase_file {
        return read_secret_file(path);
    }

    let hidden = rpassword::prompt_password("Enter optional BIP39 passphrase (empty for none): ")
        .context("failed to read passphrase from hidden prompt")?;
    Ok(hidden)
}

pub fn validate_mnemonic(mnemonic: &str) -> Result<Mnemonic> {
    let normalized = mnemonic.trim().to_lowercase();
    Mnemonic::parse_normalized(&normalized).context("invalid BIP39 mnemonic")
}

pub fn derive_seed(mnemonic: &Mnemonic, passphrase: &str) -> [u8; 64] {
    mnemonic.to_seed(passphrase)
}

pub fn generate_mnemonic(word_count: usize) -> Result<String> {
    let entropy_len = match word_count {
        12 => 16,
        15 => 20,
        18 => 24,
        21 => 28,
        24 => 32,
        _ => bail!("mnemonic words must be one of 12,15,18,21,24"),
    };

    let mut entropy = vec![0_u8; entropy_len];
    OsRng.fill_bytes(&mut entropy);
    let mnemonic =
        Mnemonic::from_entropy(&entropy).context("failed creating mnemonic from entropy")?;
    Ok(mnemonic.to_string())
}

pub fn bitcoin_network(net: &NetworkArg) -> Network {
    match net {
        NetworkArg::Mainnet => Network::Bitcoin,
        NetworkArg::Testnet => Network::Testnet,
    }
}

fn branch_name(branch: u32) -> String {
    if branch == 0 {
        "external".to_owned()
    } else {
        "change".to_owned()
    }
}

fn secret_hex(secret: &SecretKey) -> String {
    hex::encode(secret.secret_bytes())
}

fn derive_secp_child(seed: &[u8], path_text: &str) -> Result<SecretKey> {
    let secp = Secp256k1::new();
    let xpriv = Xpriv::new_master(Network::Bitcoin, seed).context("failed creating master xpriv")?;
    let path = DerivationPath::from_str(path_text).context("invalid derivation path")?;
    let child = xpriv
        .derive_priv(&secp, &path)
        .context("child derivation failed")?;
    Ok(child.private_key)
}

fn ethereum_address_from_secret(secret: &SecretKey) -> String {
    let secp = Secp256k1::new();
    let pubkey = SecpPublicKey::from_secret_key(&secp, secret);
    let uncompressed = pubkey.serialize_uncompressed();
    let hash = Keccak256::digest(&uncompressed[1..]);
    format!("0x{}", hex::encode(&hash[12..]))
}

pub fn ethereum_address_from_hash(hash: &[u8; 32]) -> String {
    format!("0x{}", hex::encode(&hash[12..]))
}

fn tron_hex_from_eth_addr(eth_address: &str) -> Result<String> {
    let normalized = eth_address.trim().trim_start_matches("0x");
    if normalized.len() != 40 {
        bail!("ethereum address length invalid for tron conversion");
    }
    Ok(format!("41{}", normalized.to_ascii_lowercase()))
}

pub fn tron_fields_from_hash(hash: &[u8; 32]) -> Result<(String, String)> {
    let tron_hex = format!("41{}", hex::encode(&hash[12..]));
    let tron_base58 = tron_base58_from_hex41(&tron_hex)?;
    Ok((tron_base58, format!("0x{tron_hex}")))
}

fn double_sha256(data: &[u8]) -> [u8; 32] {
    let first = Sha256::digest(data);
    let second = Sha256::digest(first);
    let mut out = [0_u8; 32];
    out.copy_from_slice(&second);
    out
}

fn tron_base58_from_hex41(hex41: &str) -> Result<String> {
    let payload = hex::decode(hex41).context("invalid tron hex41")?;
    let check = double_sha256(&payload);
    let mut full = Vec::with_capacity(payload.len() + 4);
    full.extend_from_slice(&payload);
    full.extend_from_slice(&check[..4]);
    Ok(bs58::encode(full).into_string())
}

fn slip10_master(seed: &[u8]) -> Result<Slip10Node> {
    let mut mac =
        HmacSha512::new_from_slice(b"ed25519 seed").context("failed to init SLIP10 HMAC")?;
    mac.update(seed);
    let out = mac.finalize().into_bytes();

    let mut key = [0_u8; 32];
    let mut chain_code = [0_u8; 32];
    key.copy_from_slice(&out[..32]);
    chain_code.copy_from_slice(&out[32..64]);
    Ok(Slip10Node { key, chain_code })
}

fn slip10_hardened_child(node: &Slip10Node, index: u32) -> Result<Slip10Node> {
    let child_index = index
        .checked_add(HARDENED_OFFSET)
        .ok_or_else(|| anyhow!("hardened index overflow"))?;

    let mut data = Vec::with_capacity(37);
    data.push(0);
    data.extend_from_slice(&node.key);
    data.extend_from_slice(&child_index.to_be_bytes());

    let mut mac =
        HmacSha512::new_from_slice(&node.chain_code).context("failed to init child HMAC")?;
    mac.update(&data);
    let out = mac.finalize().into_bytes();

    let mut key = [0_u8; 32];
    let mut chain_code = [0_u8; 32];
    key.copy_from_slice(&out[..32]);
    chain_code.copy_from_slice(&out[32..64]);
    Ok(Slip10Node { key, chain_code })
}

fn derive_solana_seed(seed: &[u8], account: u32, branch: u32, index: u32, mode: SolanaTypeArg) -> Result<[u8; 32]> {
    let mut node = slip10_master(seed)?;
    node = slip10_hardened_child(&node, 44)?;
    node = slip10_hardened_child(&node, 501)?;
    node = slip10_hardened_child(&node, account)?;
    if mode == SolanaTypeArg::BranchIndex {
        node = slip10_hardened_child(&node, branch)?;
    }
    node = slip10_hardened_child(&node, index)?;
    Ok(node.key)
}

fn solana_secret_from_seed(seed32: &[u8; 32]) -> [u8; 64] {
    let signing = SigningKey::from_bytes(seed32);
    let mut out = [0_u8; 64];
    out[..32].copy_from_slice(seed32);
    out[32..].copy_from_slice(&signing.verifying_key().to_bytes());
    out
}

fn derive_one_bitcoin(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    index: u32,
    include_secrets: bool,
) -> Result<DerivedAddress> {
    let secp = Secp256k1::new();
    let btc_network = bitcoin_network(&opts.network);
    let xpriv = Xpriv::new_master(btc_network, seed).context("failed creating master xpriv")?;
    let purpose = opts.script_type.purpose();
    let path_text = format!(
        "m/{}'/{}'/{}'/{}/{}",
        purpose,
        opts.network.coin_type(),
        account,
        branch,
        index
    );
    let path = DerivationPath::from_str(&path_text).context("invalid derivation path")?;
    let child = xpriv
        .derive_priv(&secp, &path)
        .context("child derivation failed")?;

    let private_key = PrivateKey::new(child.private_key, btc_network);
    let public_key = private_key.public_key(&secp);
    let compressed =
        CompressedPublicKey::try_from(public_key).context("expected compressed public key")?;
    let address = match opts.script_type {
        ScriptTypeArg::Legacy => Address::p2pkh(public_key, btc_network).to_string(),
        ScriptTypeArg::NestedSegwit => Address::p2shwpkh(&compressed, btc_network).to_string(),
        ScriptTypeArg::Segwit => Address::p2wpkh(&compressed, btc_network).to_string(),
    };

    let private_key_hex = include_secrets.then(|| hex::encode(child.private_key.secret_bytes()));
    let private_key_wif = include_secrets.then(|| private_key.to_wif());

    Ok(DerivedAddress {
        chain: ChainArg::Bitcoin.as_str().to_owned(),
        account,
        branch,
        index,
        branch_name: branch_name(branch),
        script_type: opts.script_type.as_str().to_owned(),
        derivation_path: path_text,
        address,
        provider_lookup_address: None,
        ethereum_type: None,
        tron_type: None,
        solana_type: None,
        private_key_hex,
        private_key_hex_0x: None,
        private_key_wif,
        private_key_seed_hex: None,
        private_key_base58: None,
    })
}

fn derive_one_ethereum(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    index: u32,
    include_secrets: bool,
) -> Result<DerivedAddress> {
    let path_text = ethereum_path_text(opts, account, branch, index)?;
    let child_secret = derive_secp_child(seed, &path_text)?;
    let address = ethereum_address_from_secret(&child_secret);
    let private_hex = include_secrets.then(|| secret_hex(&child_secret));

    Ok(DerivedAddress {
        chain: ChainArg::Ethereum.as_str().to_owned(),
        account,
        branch,
        index,
        branch_name: branch_name(branch),
        script_type: "evm".to_owned(),
        derivation_path: path_text,
        address,
        provider_lookup_address: None,
        ethereum_type: Some(opts.ethereum_type.as_str().to_owned()),
        tron_type: None,
        solana_type: None,
        private_key_hex_0x: private_hex.as_ref().map(|v| format!("0x{v}")),
        private_key_hex: private_hex,
        private_key_wif: None,
        private_key_seed_hex: None,
        private_key_base58: None,
    })
}

fn derive_one_tron(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    index: u32,
    include_secrets: bool,
) -> Result<DerivedAddress> {
    let path_text = tron_path_text(opts, account, branch, index)?;

    let child_secret = derive_secp_child(seed, &path_text)?;
    let eth_address = ethereum_address_from_secret(&child_secret);
    let tron_hex = tron_hex_from_eth_addr(&eth_address)?;
    let tron_base58 = tron_base58_from_hex41(&tron_hex)?;
    let private_hex = include_secrets.then(|| secret_hex(&child_secret));

    Ok(DerivedAddress {
        chain: ChainArg::Tron.as_str().to_owned(),
        account,
        branch,
        index,
        branch_name: branch_name(branch),
        script_type: "tron".to_owned(),
        derivation_path: path_text,
        address: tron_base58,
        provider_lookup_address: Some(format!("0x{tron_hex}")),
        ethereum_type: None,
        tron_type: Some(opts.tron_type.as_str().to_owned()),
        solana_type: None,
        private_key_hex_0x: private_hex.as_ref().map(|v| format!("0x{v}")),
        private_key_hex: private_hex,
        private_key_wif: None,
        private_key_seed_hex: None,
        private_key_base58: None,
    })
}

fn ethereum_path_text(opts: &DeriveOptions, account: u32, branch: u32, index: u32) -> Result<String> {
    Ok(match opts.ethereum_type {
        EthereumTypeArg::WalletIndex => {
            let wallet_index = account
                .checked_add(index)
                .ok_or_else(|| anyhow!("ethereum wallet-index overflow"))?;
            format!("m/44'/60'/0'/0/{wallet_index}")
        }
        EthereumTypeArg::BranchIndex => format!("m/44'/60'/{account}'/{branch}/{index}"),
        EthereumTypeArg::AccountIndex => format!("m/44'/60'/{account}'/{index}"),
    })
}

fn tron_path_text(opts: &DeriveOptions, account: u32, branch: u32, index: u32) -> Result<String> {
    Ok(match opts.tron_type {
        TronTypeArg::WalletIndex => {
            let wallet_index = account
                .checked_add(index)
                .ok_or_else(|| anyhow!("tron wallet-index overflow"))?;
            format!("m/44'/195'/0'/0/{wallet_index}")
        }
        TronTypeArg::BranchIndex => format!("m/44'/195'/{account}'/{branch}/{index}"),
        TronTypeArg::AccountIndex => format!("m/44'/195'/{account}'/{index}"),
    })
}

pub fn derive_evm_address_candidates(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    indices: &[u32],
    include_secrets: bool,
) -> Result<Vec<EvmAddressCandidate>> {
    let mut out = Vec::with_capacity(indices.len());
    for &index in indices {
        let (path_text, chain, ethereum_type, tron_type) = match opts.chain {
            ChainArg::Ethereum => (
                ethereum_path_text(opts, account, branch, index)?,
                ChainArg::Ethereum,
                Some(opts.ethereum_type.as_str().to_owned()),
                None,
            ),
            ChainArg::Tron => (
                tron_path_text(opts, account, branch, index)?,
                ChainArg::Tron,
                None,
                Some(opts.tron_type.as_str().to_owned()),
            ),
            other => bail!("evm candidate derivation is unsupported for {}", other.as_str()),
        };

        let child_secret = derive_secp_child(seed, &path_text)?;
        let private_hex = include_secrets.then(|| secret_hex(&child_secret));
        out.push(EvmAddressCandidate {
            chain,
            account,
            branch,
            index,
            branch_name: branch_name(branch),
            derivation_path: path_text,
            ethereum_type,
            tron_type,
            private_key_hex_0x: private_hex.as_ref().map(|v| format!("0x{v}")),
            private_key_hex: private_hex,
            private_scalar_bytes: child_secret.secret_bytes(),
        });
    }
    Ok(out)
}

pub fn finalize_evm_candidates_with_hashes(
    candidates: Vec<EvmAddressCandidate>,
    hashes: &[[u8; 32]],
) -> Result<Vec<DerivedAddress>> {
    if candidates.len() != hashes.len() {
        bail!(
            "candidate/hash length mismatch: {} candidates vs {} hashes",
            candidates.len(),
            hashes.len()
        );
    }

    let mut out = Vec::with_capacity(candidates.len());
    for (candidate, hash) in candidates.into_iter().zip(hashes.iter()) {
        let (chain, script_type, address, provider_lookup_address) = match candidate.chain {
            ChainArg::Ethereum => (
                ChainArg::Ethereum.as_str().to_owned(),
                "evm".to_owned(),
                ethereum_address_from_hash(hash),
                None,
            ),
            ChainArg::Tron => {
                let (address, lookup) = tron_fields_from_hash(hash)?;
                (
                    ChainArg::Tron.as_str().to_owned(),
                    "tron".to_owned(),
                    address,
                    Some(lookup),
                )
            }
            other => bail!("evm candidate finalization is unsupported for {}", other.as_str()),
        };

        out.push(DerivedAddress {
            chain,
            account: candidate.account,
            branch: candidate.branch,
            index: candidate.index,
            branch_name: candidate.branch_name,
            script_type,
            derivation_path: candidate.derivation_path,
            address,
            provider_lookup_address,
            ethereum_type: candidate.ethereum_type,
            tron_type: candidate.tron_type,
            solana_type: None,
            private_key_hex: candidate.private_key_hex,
            private_key_hex_0x: candidate.private_key_hex_0x,
            private_key_wif: None,
            private_key_seed_hex: None,
            private_key_base58: None,
        });
    }

    Ok(out)
}

fn derive_one_solana(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    index: u32,
    include_secrets: bool,
) -> Result<DerivedAddress> {
    let path_text = match opts.solana_type {
        SolanaTypeArg::AccountIndex => format!("m/44'/501'/{account}'/{index}'"),
        SolanaTypeArg::BranchIndex => format!("m/44'/501'/{account}'/{branch}'/{index}'"),
    };
    let private_seed = derive_solana_seed(seed, account, branch, index, opts.solana_type)?;
    let signing = SigningKey::from_bytes(&private_seed);
    let pubkey = signing.verifying_key().to_bytes();
    let address = bs58::encode(pubkey).into_string();

    let mut private_key_hex = None;
    let mut private_key_seed_hex = None;
    let mut private_key_base58 = None;
    if include_secrets {
        let secret64 = solana_secret_from_seed(&private_seed);
        private_key_hex = Some(hex::encode(secret64));
        private_key_seed_hex = Some(hex::encode(private_seed));
        private_key_base58 = Some(bs58::encode(secret64).into_string());
    }

    Ok(DerivedAddress {
        chain: ChainArg::Solana.as_str().to_owned(),
        account,
        branch,
        index,
        branch_name: branch_name(branch),
        script_type: "ed25519".to_owned(),
        derivation_path: path_text,
        address,
        provider_lookup_address: None,
        ethereum_type: None,
        tron_type: None,
        solana_type: Some(opts.solana_type.as_str().to_owned()),
        private_key_hex,
        private_key_hex_0x: None,
        private_key_wif: None,
        private_key_seed_hex,
        private_key_base58,
    })
}

pub fn derive_batch(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
    include_secrets: bool,
    use_gpu: bool,
) -> Result<Vec<DerivedAddress>> {
    if count == 0 {
        return Ok(Vec::new());
    }

    if use_gpu {
        return gpu::derive_batch_cuda(
            seed,
            opts,
            account,
            branch,
            start_index,
            count,
            include_secrets,
        );
    }

    let indices: Vec<u32> = (0..count)
        .map(|offset| {
            start_index
                .checked_add(offset as u32)
                .context("address index overflow")
        })
        .collect::<Result<Vec<_>>>()?;

    derive_batch_with_indices(seed, opts, account, branch, &indices, include_secrets)
}

pub fn derive_batch_with_indices(
    seed: &[u8],
    opts: &DeriveOptions,
    account: u32,
    branch: u32,
    indices: &[u32],
    include_secrets: bool,
) -> Result<Vec<DerivedAddress>> {
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        let row = match opts.chain {
            ChainArg::Bitcoin => derive_one_bitcoin(seed, opts, account, branch, idx, include_secrets)?,
            ChainArg::Ethereum => {
                derive_one_ethereum(seed, opts, account, branch, idx, include_secrets)?
            }
            ChainArg::Solana => derive_one_solana(seed, opts, account, branch, idx, include_secrets)?,
            ChainArg::Tron => derive_one_tron(seed, opts, account, branch, idx, include_secrets)?,
        };
        out.push(row);
    }
    Ok(out)
}

pub fn export_account_xpub(
    seed: &[u8],
    network: &NetworkArg,
    script_type: ScriptTypeArg,
    account: u32,
    out_path: &Path,
) -> Result<()> {
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating xpub directory: {}", parent.display()))?;
    }

    let secp = Secp256k1::new();
    let btc_network = bitcoin_network(network);
    let master = Xpriv::new_master(btc_network, seed).context("failed creating master xpriv")?;
    let path_text = format!(
        "m/{}'/{}'/{}'",
        script_type.purpose(),
        network.coin_type(),
        account
    );
    let path = DerivationPath::from_str(&path_text).context("invalid account path")?;
    let account_xpriv = master
        .derive_priv(&secp, &path)
        .context("failed deriving account xpriv")?;
    let xpub = Xpub::from_priv(&secp, &account_xpriv);
    fs::write(out_path, xpub.to_string())
        .with_context(|| format!("failed writing xpub file: {}", out_path.display()))?;
    Ok(())
}

pub fn validate_scan_bounds(
    start_index: u32,
    max_index: Option<u32>,
    gap_limit: u32,
    parallel: usize,
    timeout_secs: u64,
    retries: u32,
) -> Result<()> {
    if gap_limit == 0 {
        bail!("gap-limit must be >= 1");
    }
    if parallel == 0 {
        bail!("parallel must be >= 1");
    }
    if timeout_secs == 0 {
        bail!("timeout must be >= 1 second");
    }
    if retries > 50 {
        bail!("retries is unexpectedly high; use a value <= 50");
    }
    if let Some(max) = max_index {
        if max < start_index {
            bail!("max-index cannot be smaller than start-index");
        }
    }
    Ok(())
}
