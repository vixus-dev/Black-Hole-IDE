# Local standalone toolchain: no installer, registry changes or persistent PATH edits.
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$projectRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$toolsRoot = Join-Path $projectRoot '.tools'
$toolchainRoot = Join-Path $toolsRoot 'rust'
$downloadRoot = Join-Path $toolsRoot 'downloads'
$unpackRoot = Join-Path $toolsRoot 'unpack'
$rustVersion = '1.100.0'
$rustTarget = 'x86_64-pc-windows-gnu'
$distributionRoot = 'https://static.rust-lang.org/dist/2026-11-12'
$packages = @(
    @{ Name = 'rustc'; Sha256 = '5eead574f663a8800490d1fd28d2a304117e9268af998f5ff7cc45c4c3cedfcb' },
    @{ Name = 'cargo'; Sha256 = '383f167aceeb6726c7cf022e08e0e1aa37cd55620ad50f1f9518d4d067a40c32' },
    @{ Name = 'rust-std'; Sha256 = 'f96259e34f86f270d75944cfd870b40003c9601678269a2751708e5a0000ab06' },
    @{ Name = 'rust-mingw'; Sha256 = '5491d2ad03b0f124307c8b2c4ac840b65e738a348f4381975f0e638b012e4ae9' },
    @{ Name = 'rustfmt'; Sha256 = 'f8727e91a31321bf98d59522e027e8375c127f4a12bd5fb75b3f8216427b38bd' },
    @{ Name = 'clippy'; Sha256 = 'e6a5693ef7ede131329b3223cca8d02956ddb23690e8fdcfd1af7dc8dbc437ad' },
    @{ Name = 'llvm-tools'; Sha256 = 'c74ec1141cdd784003fc5b461f25b0f64ecf69b0f0e8aa43e4e0e7e363e58f34' }
)

if (-not [Environment]::Is64BitProcess -or $env:OS -ne 'Windows_NT') {
    throw 'Este bootstrap requer PowerShell Windows de 64 bits.'
}

foreach ($directory in @($toolsRoot, $toolchainRoot, $downloadRoot, $unpackRoot)) {
    $null = New-Item -ItemType Directory -Path $directory -Force
}

foreach ($package in $packages) {
    $baseName = "$($package.Name)-$rustVersion-$rustTarget"
    $archiveName = "$baseName.tar.xz"
    $archivePath = Join-Path $downloadRoot $archiveName
    if (-not (Test-Path -LiteralPath $archivePath)) {
        $temporaryPath = "$archivePath.$([guid]::NewGuid().ToString('N')).partial"
        Write-Host "Baixando $archiveName de static.rust-lang.org..."
        Invoke-WebRequest -Uri "$distributionRoot/$archiveName" -OutFile $temporaryPath
        $downloadHash = (Get-FileHash -LiteralPath $temporaryPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($downloadHash -ne $package.Sha256) {
            throw "SHA-256 divergente para $archiveName. Arquivo preservado em $temporaryPath; nada foi extraído."
        }
        Move-Item -LiteralPath $temporaryPath -Destination $archivePath
    }
    $archiveHash = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($archiveHash -ne $package.Sha256) {
        throw "SHA-256 divergente para $archivePath. Remova/corrija o arquivo manualmente antes de repetir."
    }

    $packageRoot = Join-Path $unpackRoot $baseName
    & tar.exe -xf $archivePath -C $unpackRoot
    if ($LASTEXITCODE -ne 0) { throw "Falha ao extrair $archiveName." }
    $componentsPath = Join-Path $packageRoot 'components'
    foreach ($component in (Get-Content -LiteralPath $componentsPath)) {
        if ([string]::IsNullOrWhiteSpace($component)) { continue }
        if ($component -notmatch '^[a-zA-Z0-9_.-]+$') { throw 'Nome de componente inválido.' }
        $componentRoot = Join-Path $packageRoot $component
        Get-ChildItem -LiteralPath $componentRoot -Force |
            Where-Object Name -ne 'manifest.in' |
            ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $toolchainRoot -Recurse -Force }
    }
}

# LLVM's ar executable supports its native dlltool driver when invoked as
# dlltool.exe. Prefer that self-contained driver to GNU dlltool, which requires
# an external assembler not included in Rust's minimal Windows GNU components.
$nativeTools = Join-Path $toolchainRoot "lib/rustlib/$rustTarget/bin"
Copy-Item -LiteralPath (Join-Path $nativeTools 'llvm-ar.exe') -Destination (Join-Path $nativeTools 'dlltool.exe') -Force

$compiler = Join-Path $toolchainRoot 'bin/rustc.exe'
$cargo = Join-Path $toolchainRoot 'bin/cargo.exe'
& $compiler --version
if ($LASTEXITCODE -ne 0) { throw 'O compilador local não iniciou.' }
& $cargo --version
if ($LASTEXITCODE -ne 0) { throw 'O Cargo local não iniciou.' }
Write-Host 'Toolchain local pronta. Use: ./scripts/cargo-local.ps1 <comando cargo>'
