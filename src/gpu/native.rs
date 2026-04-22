use anyhow::{anyhow, Result};
use bitcoin::secp256k1::{PublicKey, Secp256k1, SecretKey};

#[link(name = "native_probe", kind = "static")]
unsafe extern "C" {
    fn recovery_tool_gpu_cuda_probe(device_count: *mut i32, runtime_version: *mut i32) -> i32;
    fn recovery_tool_gpu_cuda_generate_indices(
        start_index: u32,
        count: u32,
        out_indices: *mut u32,
    ) -> i32;
    fn recovery_tool_gpu_cuda_keccak_pubkeys(
        pubkeys_xy: *const u8,
        count: u32,
        out_hashes: *mut u8,
    ) -> i32;
    fn recovery_tool_gpu_cuda_validate_secp256k1_scalars(
        private_scalars: *const u8,
        count: u32,
        out_flags: *mut u8,
    ) -> i32;
    fn recovery_tool_gpu_cuda_expand_secp256k1_scalars(
        private_scalars: *const u8,
        count: u32,
        out_nibbles: *mut u8,
    ) -> i32;
    fn recovery_tool_gpu_cuda_expand_secp256k1_scalar_words(
        private_scalars: *const u8,
        count: u32,
        out_words: *mut u32,
    ) -> i32;
    fn recovery_tool_gpu_cuda_recode_secp256k1_signed_nibbles(
        private_scalars: *const u8,
        count: u32,
        out_digits: *mut i8,
    ) -> i32;
    fn recovery_tool_gpu_cuda_initialize_secp256k1_pubkey_buffers(
        count: u32,
        out_pubkeys_xy: *mut u8,
        out_ready_flags: *mut u8,
    ) -> i32;
    fn recovery_tool_gpu_cuda_secp256k1_pubkeys(
        private_scalars: *const u8,
        count: u32,
        out_pubkeys_xy: *mut u8,
    ) -> i32;
}

pub fn probe_cuda_runtime() -> Result<(i32, i32)> {
    let mut device_count = 0_i32;
    let mut runtime_version = 0_i32;
    let status = unsafe { recovery_tool_gpu_cuda_probe(&mut device_count, &mut runtime_version) };
    if status != 0 {
        return Err(anyhow!(
            "CUDA runtime probe failed with status {}",
            status
        ));
    }
    Ok((device_count, runtime_version))
}

pub fn generate_indices(start_index: u32, count: usize) -> Result<Vec<u32>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(count).map_err(|_| anyhow!("count exceeds u32 range"))?;
    let mut out = vec![0_u32; count];
    let status = unsafe {
        recovery_tool_gpu_cuda_generate_indices(start_index, count_u32, out.as_mut_ptr())
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA index generation failed with status {}",
            status
        ));
    }
    Ok(out)
}

pub fn keccak_pubkeys(pubkeys_xy: &[[u8; 64]]) -> Result<Vec<[u8; 32]>> {
    if pubkeys_xy.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 =
        u32::try_from(pubkeys_xy.len()).map_err(|_| anyhow!("pubkey batch exceeds u32 range"))?;
    let mut flat_inputs = Vec::with_capacity(pubkeys_xy.len() * 64);
    for pubkey in pubkeys_xy {
        flat_inputs.extend_from_slice(pubkey);
    }
    let mut flat_hashes = vec![0_u8; pubkeys_xy.len() * 32];
    let status = unsafe {
        recovery_tool_gpu_cuda_keccak_pubkeys(
            flat_inputs.as_ptr(),
            count_u32,
            flat_hashes.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA keccak pubkey hashing failed with status {}",
            status
        ));
    }

    let mut out = Vec::with_capacity(pubkeys_xy.len());
    for chunk in flat_hashes.chunks_exact(32) {
        let mut hash = [0_u8; 32];
        hash.copy_from_slice(chunk);
        out.push(hash);
    }
    Ok(out)
}

pub fn validate_secp256k1_scalars(private_scalars: &[[u8; 32]]) -> Result<Vec<bool>> {
    if private_scalars.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(private_scalars.len())
        .map_err(|_| anyhow!("scalar batch exceeds u32 range"))?;
    let mut flat_scalars = Vec::with_capacity(private_scalars.len() * 32);
    for scalar in private_scalars {
        flat_scalars.extend_from_slice(scalar);
    }
    let mut flags = vec![0_u8; private_scalars.len()];
    let status = unsafe {
        recovery_tool_gpu_cuda_validate_secp256k1_scalars(
            flat_scalars.as_ptr(),
            count_u32,
            flags.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 scalar validation failed with status {}",
            status
        ));
    }
    Ok(flags.into_iter().map(|flag| flag != 0).collect())
}

pub fn expand_secp256k1_scalars(private_scalars: &[[u8; 32]]) -> Result<Vec<[u8; 64]>> {
    if private_scalars.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(private_scalars.len())
        .map_err(|_| anyhow!("scalar batch exceeds u32 range"))?;
    let mut flat_scalars = Vec::with_capacity(private_scalars.len() * 32);
    for scalar in private_scalars {
        flat_scalars.extend_from_slice(scalar);
    }
    let mut flat_nibbles = vec![0_u8; private_scalars.len() * 64];
    let status = unsafe {
        recovery_tool_gpu_cuda_expand_secp256k1_scalars(
            flat_scalars.as_ptr(),
            count_u32,
            flat_nibbles.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 scalar expansion failed with status {}",
            status
        ));
    }

    let mut out = Vec::with_capacity(private_scalars.len());
    for chunk in flat_nibbles.chunks_exact(64) {
        let mut nibbles = [0_u8; 64];
        nibbles.copy_from_slice(chunk);
        out.push(nibbles);
    }
    Ok(out)
}

pub fn expand_secp256k1_scalar_words(private_scalars: &[[u8; 32]]) -> Result<Vec<[u32; 8]>> {
    if private_scalars.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(private_scalars.len())
        .map_err(|_| anyhow!("scalar batch exceeds u32 range"))?;
    let mut flat_scalars = Vec::with_capacity(private_scalars.len() * 32);
    for scalar in private_scalars {
        flat_scalars.extend_from_slice(scalar);
    }
    let mut flat_words = vec![0_u32; private_scalars.len() * 8];
    let status = unsafe {
        recovery_tool_gpu_cuda_expand_secp256k1_scalar_words(
            flat_scalars.as_ptr(),
            count_u32,
            flat_words.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 scalar word expansion failed with status {}",
            status
        ));
    }

    let mut out = Vec::with_capacity(private_scalars.len());
    for chunk in flat_words.chunks_exact(8) {
        let mut words = [0_u32; 8];
        words.copy_from_slice(chunk);
        out.push(words);
    }
    Ok(out)
}

pub fn recode_secp256k1_signed_nibbles(private_scalars: &[[u8; 32]]) -> Result<Vec<[i8; 65]>> {
    if private_scalars.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(private_scalars.len())
        .map_err(|_| anyhow!("scalar batch exceeds u32 range"))?;
    let mut flat_scalars = Vec::with_capacity(private_scalars.len() * 32);
    for scalar in private_scalars {
        flat_scalars.extend_from_slice(scalar);
    }
    let mut flat_digits = vec![0_i8; private_scalars.len() * 65];
    let status = unsafe {
        recovery_tool_gpu_cuda_recode_secp256k1_signed_nibbles(
            flat_scalars.as_ptr(),
            count_u32,
            flat_digits.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 signed-nibble recoding failed with status {}",
            status
        ));
    }

    let mut out = Vec::with_capacity(private_scalars.len());
    for chunk in flat_digits.chunks_exact(65) {
        let mut digits = [0_i8; 65];
        digits.copy_from_slice(chunk);
        out.push(digits);
    }
    Ok(out)
}

pub fn initialize_secp256k1_pubkey_buffers(count: usize) -> Result<(Vec<[u8; 64]>, Vec<bool>)> {
    if count == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let count_u32 = u32::try_from(count).map_err(|_| anyhow!("pubkey batch exceeds u32 range"))?;
    let mut flat_pubkeys = vec![0_u8; count * 64];
    let mut flat_flags = vec![0_u8; count];
    let status = unsafe {
        recovery_tool_gpu_cuda_initialize_secp256k1_pubkey_buffers(
            count_u32,
            flat_pubkeys.as_mut_ptr(),
            flat_flags.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 pubkey buffer initialization failed with status {}",
            status
        ));
    }

    let mut pubkeys = Vec::with_capacity(count);
    for chunk in flat_pubkeys.chunks_exact(64) {
        let mut pubkey = [0_u8; 64];
        pubkey.copy_from_slice(chunk);
        pubkeys.push(pubkey);
    }
    let ready_flags = flat_flags.into_iter().map(|flag| flag != 0).collect();
    Ok((pubkeys, ready_flags))
}

pub fn secp256k1_pubkeys_from_scalars_gpu(private_scalars: &[[u8; 32]]) -> Result<Vec<[u8; 64]>> {
    if private_scalars.is_empty() {
        return Ok(Vec::new());
    }
    let count_u32 = u32::try_from(private_scalars.len())
        .map_err(|_| anyhow!("scalar batch exceeds u32 range"))?;
    let mut flat_scalars = Vec::with_capacity(private_scalars.len() * 32);
    for scalar in private_scalars {
        flat_scalars.extend_from_slice(scalar);
    }
    let mut flat_pubkeys = vec![0_u8; private_scalars.len() * 64];
    let status = unsafe {
        recovery_tool_gpu_cuda_secp256k1_pubkeys(
            flat_scalars.as_ptr(),
            count_u32,
            flat_pubkeys.as_mut_ptr(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "CUDA secp256k1 public key generation failed with status {}",
            status
        ));
    }

    let mut out = Vec::with_capacity(private_scalars.len());
    for chunk in flat_pubkeys.chunks_exact(64) {
        let mut pubkey = [0_u8; 64];
        pubkey.copy_from_slice(chunk);
        out.push(pubkey);
    }
    Ok(out)
}

pub fn secp256k1_pubkeys_from_scalars_reference(
    private_scalars: &[[u8; 32]],
) -> Result<Vec<[u8; 64]>> {
    let secp = Secp256k1::new();
    let mut out = Vec::with_capacity(private_scalars.len());
    for scalar in private_scalars {
        let secret =
            SecretKey::from_slice(scalar).map_err(|e| anyhow!("invalid secp256k1 scalar: {e}"))?;
        let pubkey = PublicKey::from_secret_key(&secp, &secret);
        let uncompressed = pubkey.serialize_uncompressed();
        let mut xy = [0_u8; 64];
        xy.copy_from_slice(&uncompressed[1..]);
        out.push(xy);
    }
    Ok(out)
}
