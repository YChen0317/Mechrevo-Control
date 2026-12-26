# Use the installed x64 GNU toolchain without changing the caller's environment.
param([Parameter(Mandatory)][string]$Project, [switch]$Tests)
$ErrorActionPreference = 'Stop'
$cargo = Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (!$cargo) { $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
if (!(Test-Path -LiteralPath $cargo -PathType Leaf)) { throw 'Install Rust stable-x86_64-pc-windows-gnu.' }

$original = @{}
foreach ($key in 'PATH','RUSTUP_TOOLCHAIN','CARGO_HOME','CARGO_TARGET_DIR','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') {
    $original[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location -LiteralPath $Project
try {
    $env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'
    $rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
    $bin = Join-Path $rustup "toolchains\$env:RUSTUP_TOOLCHAIN\bin"
    # Direct binaries also work in sandboxes that cannot canonicalize USERPROFILE.
    if (Test-Path -LiteralPath "$bin\cargo.exe") { $cargo = Join-Path $bin 'cargo.exe' }
    $env:PATH = "$(Split-Path -Parent $cargo);$env:PATH"
    $env:CARGO_TARGET_DIR = Join-Path $Project 'target'
    $env:CARGO_HOME = Join-Path $env:CARGO_TARGET_DIR 'cargo-home'
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    $env:RUSTFLAGS = '-D warnings'
    if ($Tests) {
        & $cargo test --frozen
        if ($LASTEXITCODE) { throw "cargo test failed ($LASTEXITCODE)" }
        & $cargo clippy --all-targets --frozen -- -D warnings
        if ($LASTEXITCODE) { throw "cargo clippy failed ($LASTEXITCODE)" }
        & $cargo fmt --check
        if ($LASTEXITCODE) { throw "cargo fmt failed ($LASTEXITCODE)" }
        Write-Output 'Clippy and rustfmt passed.'
    } else {
        & $cargo build --release --frozen
        if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
    }
} finally {
    Pop-Location
    foreach ($key in $original.Keys) { [Environment]::SetEnvironmentVariable($key, $original[$key]) }
}
