# Regenerates src/shared/protocol.ts and ml-sidecar/cue_sidecar/protocol.py from messages.schema.json.
# -Check: regenerate into a temp folder and fail if the committed files differ.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$schema = Join-Path $PSScriptRoot 'messages.schema.json'
$outTs = Join-Path $root 'src/shared/protocol.ts'
$outPy = Join-Path $root 'ml-sidecar/cue_sidecar/protocol.py'
$py = Join-Path $root 'ml-sidecar/.venv/Scripts/python.exe'
$dst = if ($Check) { Join-Path ([IO.Path]::GetTempPath()) "cue-protocol-$PID" } else { $null }
if ($Check) { New-Item -ItemType Directory -Force $dst | Out-Null }
$tsTarget = if ($Check) { Join-Path $dst 'protocol.ts' } else { $outTs }
$pyTarget = if ($Check) { Join-Path $dst 'protocol.py' } else { $outPy }

& $py -m datamodel_code_generator --input $schema --input-file-type jsonschema --output $pyTarget `
  --output-model-type pydantic_v2.BaseModel --target-python-version 3.12 --disable-timestamp --use-annotated
if ($LASTEXITCODE) { throw 'python generation failed' }
Push-Location $root
pnpm exec json2ts -i $schema -o $tsTarget --no-additionalProperties --bannerComment '/* Generated from protocol/messages.schema.json by protocol/gen.ps1. Do not edit. */'
$code = $LASTEXITCODE
Pop-Location
if ($code) { throw 'ts generation failed' }

if ($Check) {
  $stale = @()
  foreach ($p in @(@($tsTarget, $outTs), @($pyTarget, $outPy))) {
    $a = (Get-Content -Raw $p[0]) -replace "`r`n", "`n"
    $b = (Get-Content -Raw $p[1]) -replace "`r`n", "`n"
    if ($a -ne $b) { $stale += $p[1] }
  }
  Remove-Item -Recurse -Force $dst
  if ($stale) { Write-Error "stale generated files: $($stale -join ', ')"; exit 1 }
  Write-Host 'protocol types are up to date'
}
