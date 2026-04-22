# `main.ps1` auto-loads `.env` for ALCHEMY_API_KEY / Slack webhook values.
# Copy `.env.example` to `.env` and set your local keys.

$env:CUDA_PATH="C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.8"
$env:PATH="$env:CUDA_PATH\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"

cargo run --release -- `
  --gpu `
  --env-file .\.env `
  --mnemonic-file .\secrets\mnemonic.txt `
  --passphrase-file .\secrets\empty-passphrase.txt `
  --chains bitcoin,ethereum `
  --accounts 0,1,2 `
  --max-index 0 `
  --json-out .\out\multi-account.json `
  --profile `
  --unsafe-show-secrets
