use crate::cli::ChainArg;
use crate::derive::DeriveOptions;
use crate::model::DerivedAddress;
use anyhow::{bail, Result};

mod cuda;
pub mod native;
pub mod protocol;

pub fn gpu_chain_supported(chain: ChainArg) -> bool {
    matches!(chain, ChainArg::Bitcoin | ChainArg::Ethereum | ChainArg::Tron)
}

pub fn gpu_support_error(opts: &DeriveOptions) -> anyhow::Error {
    if !gpu_chain_supported(opts.chain) {
        return anyhow::anyhow!(
            "--gpu is not supported for {} yet; only bitcoin, ethereum, and tron are eligible for the CUDA backend",
            opts.chain.as_str()
        );
    }

    anyhow::anyhow!(
        "--gpu was requested for {}, but no CUDA helper is configured. Set RECOVERY_TOOL_GPU_CUDA_HELPER to a helper executable that accepts the JSON protocol used by src/gpu/cuda.rs",
        opts.chain.as_str()
    )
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
    if !gpu_chain_supported(opts.chain) {
        bail!("{}", gpu_support_error(opts));
    }

    cuda::derive_batch_cuda(seed, opts, account, branch, start_index, count, include_secrets)
}
