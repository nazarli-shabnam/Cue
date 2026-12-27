# Contributing to Cue

Thanks for helping improve Cue. This guide explains how to set up the project, run the same checks as CI, and open a pull request.

## Prerequisites

- Windows (Cue is a Windows desktop app built with Tauri)
- Node.js and pnpm
- Rust toolchain (for `src-tauri`)
- Python (for `ml-sidecar` and `eval`)

See [DEVELOPMENT.md](DEVELOPMENT.md) for detailed setup notes.

## Getting started

1. Fork the repository and clone your fork.
2. Create a branch for your change.
3. Install dependencies:

   ```powershell
   pnpm install --frozen-lockfile
   ```

## Run the checks

CI (`.github/workflows/ci.yml`) runs these checks; run the ones that apply to your change before opening a pull request:

```powershell
pnpm typecheck
pnpm test
```

For Rust changes in `src-tauri`:

```powershell
cargo test --lib --manifest-path src-tauri/Cargo.toml
```

For Python changes in `ml-sidecar` or `eval`:

```powershell
python -m pytest ml-sidecar eval -q
```

If you change the protocol, regenerate and verify the bindings:

```powershell
./protocol/gen.ps1 -Check
```

## Pull requests

- Keep each pull request focused on one change.
- Link the related issue and fill in the pull request template.
- Say what you tested, and honestly note anything you could not run (for example Windows-only behavior).
- Do not commit secrets, API keys, or personal data.
