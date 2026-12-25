# Environment changes apply only to this process and are restored on completion.
# Quote the separator when forwarding compiler arguments in PowerShell:
# ./scripts/cargo-local.ps1 clippy '--' -D warnings
$ErrorActionPreference = 'Stop'
$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$toolsRoot = Join-Path $projectRoot '.tools'
$toolchainRoot = Join-Path $toolsRoot 'rust'
$cargo = Join-Path $toolchainRoot 'bin/cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) {
    throw 'Toolchain local ausente. Execute ./scripts/bootstrap-rust.ps1 primeiro.'
}

$savedEnvironment = @{}
foreach ($name in @('PATH', 'CARGO_HOME', 'RUSTC', 'CARGO_TARGET_DIR', 'CARGO_ENCODED_RUSTFLAGS')) {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
try {
    $env:PATH = "$(Join-Path $toolchainRoot 'bin');$(Join-Path $toolchainRoot 'lib/rustlib/x86_64-pc-windows-gnu/bin');$(Join-Path $toolchainRoot 'lib/rustlib/x86_64-pc-windows-gnu/bin/self-contained');$env:PATH"
    $env:CARGO_HOME = Join-Path $toolsRoot 'cargo-home'
    $env:RUSTC = Join-Path $toolchainRoot 'bin/rustc.exe'
    $env:CARGO_TARGET_DIR = Join-Path $projectRoot 'target'
    # GNU ld 2.44 produced a pre-main import-table access violation in the
    # native GUI. Rust's bundled LLVM linker passed the same renderer smoke.
    # Use Cargo's encoded form so toolchain paths containing spaces stay intact.
    $rustFlags = @()
    if ($null -ne $savedEnvironment['CARGO_ENCODED_RUSTFLAGS']) {
        $rustFlags = @($savedEnvironment['CARGO_ENCODED_RUSTFLAGS'].Split([char]0x1f, [StringSplitOptions]::RemoveEmptyEntries))
    }
    elseif (-not [string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
        # Cargo itself splits RUSTFLAGS on whitespace.
        $rustFlags = @($env:RUSTFLAGS -split '\s+' | Where-Object { $_.Length -gt 0 })
    }
    $rustFlags += @(
        '-C', "linker=$(Join-Path $toolchainRoot 'lib/rustlib/x86_64-pc-windows-gnu/bin/rust-lld.exe')",
        '-C', 'linker-flavor=ld.lld',
        '-C', 'link-self-contained=yes'
    )
    $env:CARGO_ENCODED_RUSTFLAGS = $rustFlags -join [char]0x1f
    Push-Location -LiteralPath $projectRoot
    try {
        & $cargo @args
        $cargoExitCode = $LASTEXITCODE
    }
    finally { Pop-Location }
}
finally {
    foreach ($name in $savedEnvironment.Keys) {
        if ($null -eq $savedEnvironment[$name]) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        }
        else {
            [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name], 'Process')
        }
    }
}
exit $cargoExitCode
