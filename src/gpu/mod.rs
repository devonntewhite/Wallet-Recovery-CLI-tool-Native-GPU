use crate::cli::NetworkArg;
use crate::model::DerivedAddress;
use anyhow::{bail, Result};

#[cfg(feature = "cuda")]
mod cuda;

pub fn derive_batch_cuda(
    seed: &[u8],
    network: &NetworkArg,
    account: u32,
    branch: u32,
    start_index: u32,
    count: usize,
    include_secrets: bool,
) -> Result<Vec<DerivedAddress>> {
    #[cfg(feature = "cuda")]
    {
        return cuda::derive_batch_cuda(
            seed,
            network,
            account,
            branch,
            start_index,
            count,
            include_secrets,
        );
    }

    #[allow(unreachable_code)]
    {
        let _ = (seed, network, account, branch, start_index, count, include_secrets);
        bail!("binary built without `cuda` feature")
    }
}

