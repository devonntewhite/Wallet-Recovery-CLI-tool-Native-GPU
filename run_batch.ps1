# `main.ps1` auto-loads `.env` for ALCHEMY_API_KEY / Slack webhook values.
# Copy `.env.example` to `.env` and set your local keys.

$env:CUDA_PATH="C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.8"
$env:PATH="$env:CUDA_PATH\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"

$parallel = 32
$concurrency = 2

cargo run --release -- `
  --gpu `
  --env-file .\.env `
  --batch `
  --runs 1000 `
  --concurrency $concurrency `
  --parallel $parallel `
  --continue-from-output-dir `
  --chains ethereum `
  --accounts 0,1,2,3 `
  --max-index 0 `
  --timeout 20 `
  --retries 4 `
  --output-dir .\batch-out `
  --profile `
  --unsafe-show-secrets
