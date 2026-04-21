use crate::cli::NetworkArg;
use crate::model::DerivedAddress;
use anyhow::{bail, Result};

pub fn derive_batch_cuda(
    seed: &[u8],
    network: &NetworkArg,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
    include_secrets: bool,
) -> Result<Vec<DerivedAddress>> {
    let _ = (seed, network, account, branch, start_index, count, include_secrets);
    bail!(
        "CUDA derivation kernel is scaffolded but not linked yet. Implement your kernel/FFI in src/gpu/cuda.rs."
    )
}

