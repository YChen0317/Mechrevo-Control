param([switch]$Tests, [switch]$ReleaseTests)
$ErrorActionPreference = 'Stop'
$original = @{}
foreach ($key in 'RUSTUP_TOOLCHAIN','CARGO_TARGET_DIR','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') {
    $original[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location -LiteralPath $PSScriptRoot
try {
    $target = 'x86_64-pc-windows-msvc'
    $env:RUSTUP_TOOLCHAIN = "stable-$target"
    $env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    $env:RUSTFLAGS = '-D warnings -C target-feature=+crt-static'
    # Pass the target explicitly so host proc macros are built with the host CRT.
    if ($Tests) {
        $features = @()
        if ($ReleaseTests) { $features = @('--features','release-tests') }
        & cargo.exe test --target $target --locked @features
        if ($LASTEXITCODE) { throw "cargo test failed ($LASTEXITCODE)" }
        & cargo.exe clippy --target $target --all-targets --locked @features -- -D warnings
        if ($LASTEXITCODE) { throw "cargo clippy failed ($LASTEXITCODE)" }
        & cargo.exe fmt --check
        if ($LASTEXITCODE) { throw "cargo fmt failed ($LASTEXITCODE)" }
    } else {
        $features = & cargo.exe tree --locked --target $target -e features
        if ($LASTEXITCODE -or !($features -match 'slint feature "renderer-software"') -or
            ($features -match 'feature "renderer-(femtovg|skia|vello|wgpu)|i-slint-renderer-(skia|femtovg|vello) v')) {
            throw 'Slint must use only the software renderer'
        }
        & cargo.exe build --target $target --release --locked
        if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
    }
} finally {
    Pop-Location
    foreach ($key in $original.Keys) { [Environment]::SetEnvironmentVariable($key, $original[$key]) }
}
