# recovery-tool-gpu

Native (Rust) wallet recovery scanner with:
- local BIP39 seed derivation
- multi-chain scanning: Bitcoin, Ethereum, Solana, Tron
- optional CUDA helper backend for GPU derivation
- multi-account scanning in a single run
- batch mode with concurrency and per-run output folders
- Slack webhook notifications (single + batch)
- pluggable provider adapters with Alchemy/public/self-hosted override support

## Security

- Mnemonic/passphrase/seed/private keys are derived locally.
- No secret material is sent to remote providers.
- Secret fields are omitted unless `--unsafe-show-secrets` is explicitly set.
- Public address lookups still leak metadata. Prefer self-hosted backends when possible.

## Build

```powershell
cargo build --release
```

## CUDA Helper Backend

`--gpu` now routes derivation through an external CUDA helper process.

- Supported GPU-eligible chains: `bitcoin`, `ethereum`, `tron`
- Currently unsupported on GPU: `solana`
- Configure the helper path with `RECOVERY_TOOL_GPU_CUDA_HELPER`
- The helper must read a JSON request from `stdin` and write a JSON response to `stdout`
- The request/response schema is defined in `src/gpu/cuda.rs`
- A reference helper binary is included at `src/bin/cuda-helper-mock.rs`
- A native helper entrypoint is included at `src/bin/cuda-helper-native.rs`

If `--gpu` is set and no helper is configured, the scan fails with an explicit error.

`cuda-helper-native` currently does two useful things:
- verifies that an NVIDIA GPU is visible via `nvidia-smi`
- compiles and links a real CUDA translation unit into the helper
- uses a real CUDA kernel to generate derivation work indices on the GPU
- supports `--gpu-emulate` or `RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE=1` to tolerate CUDA runtime/index-generation failures while validating the native helper path
- supports `--profile` or `RECOVERY_TOOL_GPU_CUDA_PROFILE=1` to emit per-stage timing logs from the native helper
- keeps the default hot path focused on the stages whose outputs are consumed; extra secp256k1 prep kernels are only exercised when profiling is enabled

Current limitation:
- address/key derivation still runs on CPU after the GPU produces the batch work indices
- secp256k1 math, Keccak/SHA hashing, and address encoding are not on GPU yet

So the native helper is now "GPU-assisted derivation orchestration", not full end-to-end GPU derivation.

Current native-helper stage status for Ethereum/Tron:
- GPU index generation: implemented
- GPU secp256k1 scalar validation: implemented
- GPU secp256k1 scalar window expansion: implemented for profiling/validation
- GPU secp256k1 scalar word-limb expansion: implemented for profiling/validation
- GPU secp256k1 signed-window recoding: implemented for profiling/validation
- GPU secp256k1 public-key buffer shaping/initialization: implemented for profiling/validation
- GPU secp256k1 public-key generation: correctness-first device kernel is implemented; native reference fallback remains available
- GPU Keccak hashing: implemented
- address assembly/encoding: CPU

With `RECOVERY_TOOL_GPU_CUDA_NATIVE_EMULATE` unset, the native helper currently fails at the GPU secp256k1 stage by design.

Example:

```powershell
$env:RECOVERY_TOOL_GPU_CUDA_HELPER="target\release\cuda-helper-mock.exe"
cargo run --release -- --gpu --chains ethereum --accounts 0 --max-index 5
```

Native-helper emulation example:

```powershell
$env:RECOVERY_TOOL_GPU_CUDA_HELPER="target\release\cuda-helper-native.exe"
cargo run --release -- --gpu --gpu-emulate --chains tron --accounts 0 --max-index 5
```

Native-helper profiling example:

```powershell
$env:RECOVERY_TOOL_GPU_CUDA_HELPER="target\release\cuda-helper-native.exe"
cargo run --release -- --gpu --profile --chains ethereum --accounts 0 --max-index 5
```

## Single Scan

```powershell
cargo run --release -- `
  --mnemonic-file .\secrets\mnemonic.txt `
  --passphrase-file .\secrets\empty-passphrase.txt `
  --chains bitcoin,ethereum,solana,tron `
  --accounts 0,1,2 `
  --provider public `
  --max-index 50 `
  --parallel 16 `
  --json-out .\out\scan.json
```

## Alchemy Scan

```powershell
$env:ALCHEMY_API_KEY="your_key_here"
cargo run --release -- `
  --mnemonic-file .\secrets\mnemonic.txt `
  --passphrase-file .\secrets\empty-passphrase.txt `
  --chains bitcoin,ethereum,solana,tron `
  --accounts 0,1 `
  --provider alchemy `
  --max-index 20 `
  --json-out .\out\alchemy-scan.json
```

Notes:
- Chain URLs are auto-wired from `ALCHEMY_API_KEY`.
- Bitcoin address lookups automatically route through esplora-compatible lookup endpoint to avoid known invalid-request patterns on Alchemy BTC URL.
- `--xpub-out` is supported in single-scan Bitcoin mode only.

## Batch Mode

```powershell
cargo run --release -- `
  --batch `
  --runs 10 `
  --concurrency 3 `
  --continue-from-output-dir `
  --output-dir .\batch-out `
  --chains bitcoin,ethereum,solana,tron `
  --accounts 0,1,2 `
  --provider alchemy `
  --max-index 20
```

Batch outputs:
- `./batch-out/run-0001/mnemonic.txt`
- `./batch-out/run-0001/passphrase.txt`
- `./batch-out/run-0001/scan.json`
- `./batch-out/batch-summary.json`

## Slack Notifications

Notify on:
- `used_addresses > 0`, or
- lookup errors, or
- run failure.

Single mode:

```powershell
cargo run --release -- `
  --mnemonic-file .\secrets\mnemonic.txt `
  --chains bitcoin `
  --provider public `
  --max-index 200 `
  --slack-webhook-url https://hooks.slack.com/services/XXX/YYY/ZZZ
```

Environment fallback:
- `BTC_RECOVERY_SLACK_WEBHOOK_URL`
- `SLACK_WEBHOOK_URL`

## Provider URL Overrides

General:
- `--provider-url`
- `BTC_RECOVERY_PROVIDER_URL`

Chain-specific:
- `--btc-rpc-url` / `BTC_RECOVERY_PROVIDER_URL_BITCOIN`
- `--eth-rpc-url` / `BTC_RECOVERY_PROVIDER_URL_ETHEREUM`
- `--sol-rpc-url` / `BTC_RECOVERY_PROVIDER_URL_SOLANA`
- `--tron-rpc-url` / `BTC_RECOVERY_PROVIDER_URL_TRON`

## Derivation Modes

- Bitcoin `--script-type`: `legacy|nested-segwit|segwit`
- Ethereum `--ethereum-type`: `account-index|branch-index|wallet-index` (default `wallet-index`)
- Tron `--tron-type`: `account-index|branch-index|wallet-index` (default `wallet-index`)
- Solana `--solana-type`: `account-index|branch-index` (default `account-index`)

## Key Flags

- `--mnemonic-file`
- `--generate-mnemonic-file`
- `--mnemonic-words 12|15|18|21|24`
- `--passphrase-file`
- `--chains`
- `--account`
- `--accounts`
- `--change`
- `--start-index`
- `--max-index`
- `--gap-limit`
- `--parallel`
- `--provider`
- `--provider-url`
- `--timeout`
- `--retries`
- `--tor`
- `--csv-out`
- `--json-out`
- `--xpub-out`
- `--gpu` (routes eligible chains through the external CUDA helper backend configured by `RECOVERY_TOOL_GPU_CUDA_HELPER`)
- `--gpu-emulate` (allows the native helper to fall back when this machine hits CUDA runtime failures such as status 35)
- `--profile` (enables native-helper per-stage GPU timing logs; also available through `RECOVERY_TOOL_GPU_CUDA_PROFILE=1`)
- `--unsafe-show-secrets`
- `--slack-webhook-url`
- `--slack-timeout`
- `--slack-retries`
- `--batch`
- `--runs`
- `--concurrency`
- `--output-dir`
- `--continue-from-output-dir`

## Recommended Presets

`--parallel` controls both derivation batch size and concurrent address lookups inside a scan.

`--concurrency` only applies to `--batch`, and controls how many whole runs execute at once.

Recommended starting points:
- CPU single scan: `--parallel 16`
- GPU single scan: `--parallel 16` or `--parallel 32`
- Batch CPU: `--parallel 16 --concurrency 2`
- Batch GPU: `--parallel 16 --concurrency 1`

Provider-oriented guidance:
- public endpoints: start with `--parallel 8` to `16`, and keep batch `--concurrency 1`
- alchemy or self-hosted backends: `--parallel 16` to `32`, batch `--concurrency 1` to `2`
- maximum stability: `--parallel 8 --concurrency 1`
- more aggressive mode: `--parallel 32 --concurrency 2`

Example GPU single scan:

```powershell
$env:RECOVERY_TOOL_GPU_CUDA_HELPER="target\release\cuda-helper-native.exe"
cargo run --release -- `
  --gpu `
  --gpu-emulate `
  --profile `
  --parallel 16 `
  --chains ethereum,tron `
  --accounts 0 `
  --max-index 50
```

Example GPU batch scan:

```powershell
$env:RECOVERY_TOOL_GPU_CUDA_HELPER="target\release\cuda-helper-native.exe"
cargo run --release -- `
  --batch `
  --gpu `
  --gpu-emulate `
  --profile `
  --parallel 16 `
  --concurrency 1 `
  --runs 10 `
  --chains ethereum,tron `
  --accounts 0 `
  --max-index 50
```

## Tests

```bash
cargo test
```

Current tests cover:
- mnemonic validation + seed vector
- derivation path/address consistency for BTC/ETH/TRON
- CLI parsing for chains/accounts
- provider URL resolution behavior
- multi-chain mock scan
- JSON export with secrets
