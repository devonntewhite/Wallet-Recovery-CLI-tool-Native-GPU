# recovery-tool-gpu

Native (Rust) wallet recovery scanner with:
- local BIP39 seed derivation
- multi-chain scanning: Bitcoin, Ethereum, Solana, Tron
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

```bash
cargo build --release
```

## Single Scan

```bash
cargo run --release -- \
  --mnemonic-file ./secrets/mnemonic.txt \
  --passphrase-file ./secrets/empty-passphrase.txt \
  --chains bitcoin,ethereum,solana,tron \
  --accounts 0,1,2 \
  --provider public \
  --max-index 50 \
  --parallel 16 \
  --json-out ./out/scan.json
```

## Alchemy Scan

```bash
export ALCHEMY_API_KEY=your_key_here
cargo run --release -- \
  --mnemonic-file ./secrets/mnemonic.txt \
  --passphrase-file ./secrets/empty-passphrase.txt \
  --chains bitcoin,ethereum,solana,tron \
  --accounts 0,1 \
  --provider alchemy \
  --max-index 20 \
  --json-out ./out/alchemy-scan.json
```

Notes:
- Chain URLs are auto-wired from `ALCHEMY_API_KEY`.
- Bitcoin address lookups automatically route through esplora-compatible lookup endpoint to avoid known invalid-request patterns on Alchemy BTC URL.
- `--xpub-out` is supported in single-scan Bitcoin mode only.

## Batch Mode

```bash
cargo run --release -- \
  --batch \
  --runs 10 \
  --concurrency 3 \
  --continue-from-output-dir \
  --output-dir ./batch-out \
  --chains bitcoin,ethereum,solana,tron \
  --accounts 0,1,2 \
  --provider alchemy \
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

```bash
cargo run --release -- \
  --mnemonic-file ./secrets/mnemonic.txt \
  --chains bitcoin \
  --provider public \
  --max-index 200 \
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
- `--gpu` (currently rejected with an explicit error until a CUDA implementation is wired in)
- `--unsafe-show-secrets`
- `--slack-webhook-url`
- `--slack-timeout`
- `--slack-retries`
- `--batch`
- `--runs`
- `--concurrency`
- `--output-dir`
- `--continue-from-output-dir`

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
