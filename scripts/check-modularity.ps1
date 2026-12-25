# Verificador somente leitura de modularidade e orçamento de linhas para arquivos .rs.
# Compatível com Windows PowerShell 5.1 (sem recursos exclusivos de PS 7+).
[CmdletBinding()]
param(
    [ValidateSet('WorkingTree', 'Diff')]
    [string]$Mode = 'WorkingTree',
    [string]$BaseRef = 'develop',
    [int]$TargetMax = 600,
    [int]$HardLimit = 800,
    [string]$BaselinePath = '',
    [switch]$ShowAll,
    [switch]$StrictWarnings
)

$ErrorActionPreference = 'Stop'

$scriptDir = $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($scriptDir)) {
    $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
}
if ([string]::IsNullOrWhiteSpace($BaselinePath)) {
    $BaselinePath = Join-Path $scriptDir 'modularity-baseline.json'
}

$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $scriptDir '..'))
$srcRoot = Join-Path $projectRoot 'src'

if (-not (Test-Path -LiteralPath $srcRoot)) {
    Write-Error "Diretorio src nao encontrado em: $srcRoot"
    exit 1
}

if (-not (Test-Path -LiteralPath $BaselinePath)) {
    Write-Error "Baseline de modularidade nao encontrado em: $BaselinePath"
    exit 1
}

function ConvertTo-RelativeUnixPath {
    param(
        [Parameter(Mandatory = $true)]
        [string]$FullPath,
        [Parameter(Mandatory = $true)]
        [string]$RootPath
    )

    $normalizedRoot = $RootPath.TrimEnd('\', '/')
    $relative = $FullPath.Substring($normalizedRoot.Length + 1)
    return $relative.Replace('\', '/')
}

function Get-FileLineCount {
    param(
        [Parameter(Mandatory = $true)]
        [string]$FullPath
    )

    return [System.IO.File]::ReadAllLines($FullPath, [System.Text.Encoding]::UTF8).Length
}

function Get-StringLineCount {
    param(
        [Parameter(Mandatory = $true)]
        [AllowEmptyString()]
        [string]$Text
    )

    $reader = New-Object System.IO.StringReader($Text)
    try {
        $count = 0
        while ($null -ne $reader.ReadLine()) {
            $count++
        }
        return $count
    }
    finally {
        $reader.Dispose()
    }
}

function Invoke-GitCapture {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$GitArgs,
        [Parameter(Mandatory = $true)]
        [string]$WorkingDirectory
    )

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'git'
    $escapedArgs = @()
    foreach ($arg in $GitArgs) {
        if ($arg -match '[\s"]') {
            $escaped = $arg.Replace('"', '\"')
            $escapedArgs += "`"$escaped`""
        }
        else {
            $escapedArgs += $arg
        }
    }
    $psi.Arguments = $escapedArgs -join ' '
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    $psi.CreateNoWindow = $true

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $stdout = $proc.StandardOutput.ReadToEnd()
    $stderr = $proc.StandardError.ReadToEnd()
    $proc.WaitForExit()

    return [PSCustomObject]@{
        ExitCode = $proc.ExitCode
        StdOut   = $stdout
        StdErr   = $stderr
    }
}

function Get-BaselineData {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $rawJson = [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
    $parsed = ConvertFrom-Json -InputObject $rawJson

    $legacyFrozen = @{}
    if ($null -ne $parsed.legacy_frozen) {
        foreach ($prop in $parsed.legacy_frozen.PSObject.Properties) {
            $legacyFrozen[$prop.Name] = [int]$prop.Value
        }
    }

    $exemptions = @{}
    if ($null -ne $parsed.exemptions) {
        foreach ($prop in $parsed.exemptions.PSObject.Properties) {
            $exemptions[$prop.Name] = [PSCustomObject]@{
                MaxLines  = [int]$prop.Value.max_lines
                Condition = [string]$prop.Value.condition
            }
        }
    }

    return [PSCustomObject]@{
        LegacyFrozen = $legacyFrozen
        Exemptions   = $exemptions
    }
}

function Get-ModuleLayoutConflicts {
    param(
        [Parameter(Mandatory = $true)]
        [string]$RootPath,
        [Parameter(Mandatory = $true)]
        [string]$SrcPath
    )

    $conflicts = @()
    $rsFiles = Get-ChildItem -LiteralPath $SrcPath -Recurse -Filter '*.rs' -File
    foreach ($file in $rsFiles) {
        $baseName = [System.IO.Path]::GetFileNameWithoutExtension($file.Name)
        if ($baseName -eq 'mod' -or $baseName -eq 'main' -or $baseName -eq 'lib') {
            continue
        }
        $siblingDir = Join-Path $file.DirectoryName $baseName
        if (Test-Path -LiteralPath $siblingDir -PathType Container) {
            $relFile = ConvertTo-RelativeUnixPath -FullPath $file.FullName -RootPath $RootPath
            $relDir = ConvertTo-RelativeUnixPath -FullPath $siblingDir -RootPath $RootPath
            $conflicts += [PSCustomObject]@{
                File      = $relFile
                Directory = $relDir
            }
        }
    }
    return $conflicts
}

function Format-ReportTable {
    param(
        [Parameter(Mandatory = $true)]
        [AllowEmptyCollection()]
        [object[]]$Rows
    )

    if ($Rows.Count -eq 0) {
        return
    }

    $sorted = $Rows | Sort-Object -Property @{ Expression = 'Lines'; Descending = $true }, @{ Expression = 'Path'; Descending = $false }
    $sorted | Format-Table -Property @(
        @{ Label = 'Status'; Expression = { $_.Status }; Width = 14 },
        @{ Label = 'Lines'; Expression = { $_.Lines }; Alignment = 'Right'; Width = 6 },
        @{ Label = 'Limit/Base'; Expression = { $_.Reference }; Alignment = 'Right'; Width = 10 },
        @{ Label = 'Delta'; Expression = { $_.Delta }; Alignment = 'Right'; Width = 7 },
        @{ Label = 'Path'; Expression = { $_.Path } },
        @{ Label = 'Note'; Expression = { $_.Note } }
    ) -AutoSize | Out-String -Width 240 | Write-Host
}

$baseline = Get-BaselineData -Path $BaselinePath
$legacyFrozen = $baseline.LegacyFrozen
$exemptions = $baseline.Exemptions
$layoutConflicts = Get-ModuleLayoutConflicts -RootPath $projectRoot -SrcPath $srcRoot

if ($Mode -eq 'WorkingTree') {
    $allFiles = Get-ChildItem -LiteralPath $srcRoot -Recurse -Filter '*.rs' -File
    $results = @()
    $counts = @{
        Total        = 0
        OK           = 0
        WARN         = 0
        EXEMPT       = 0
        LEGACY_FROZEN = 0
        VIOLATION    = 0
    }
    $notes = @()

    foreach ($file in $allFiles) {
        $relPath = ConvertTo-RelativeUnixPath -FullPath $file.FullName -RootPath $projectRoot
        $lines = Get-FileLineCount -FullPath $file.FullName
        $counts.Total++

        $status = 'OK'
        $reference = "$HardLimit"
        $deltaText = '-'
        $note = ''

        if ($exemptions.ContainsKey($relPath)) {
            $ex = $exemptions[$relPath]
            $reference = "$($ex.MaxLines)"
            $delta = $lines - $ex.MaxLines
            $deltaText = if ($delta -gt 0) { "+$delta" } else { "$delta" }
            if ($lines -gt $ex.MaxLines) {
                $status = 'VIOLATION'
                $note = "Excedeu teto da excecao nominal ($($ex.MaxLines))"
            }
            else {
                $status = 'EXEMPT'
                $note = "Excecao nominal declarativa (ate $($ex.MaxLines))"
            }
        }
        elseif ($legacyFrozen.ContainsKey($relPath)) {
            $frozenLines = $legacyFrozen[$relPath]
            $reference = "$frozenLines"
            $delta = $lines - $frozenLines
            $deltaText = if ($delta -gt 0) { "+$delta" } else { "$delta" }
            if ($lines -gt $frozenLines) {
                $status = 'VIOLATION'
                $note = "Monolito legado cresceu acima do baseline ($frozenLines)"
            }
            elseif ($lines -le $TargetMax) {
                $status = 'OK'
                $note = 'Caiu para <= TargetMax; remover do baseline'
            }
            elseif ($lines -le $HardLimit) {
                $status = 'WARN'
                $note = 'Caiu para <= HardLimit; remover do baseline'
            }
            else {
                $status = 'LEGACY_FROZEN'
                if ($lines -lt $frozenLines) {
                    $note = 'Encolheu; atualizar baseline para baixo'
                }
                else {
                    $note = 'Congelado no baseline'
                }
            }
        }
        else {
            $reference = "$HardLimit"
            $delta = $lines - $HardLimit
            $deltaText = if ($delta -gt 0) { "+$delta" } else { "$delta" }
            if ($lines -gt $HardLimit) {
                $status = 'VIOLATION'
                $note = "Acima do teto rigido ($HardLimit)"
            }
            elseif ($lines -gt $TargetMax) {
                $status = 'WARN'
                $note = "Zona de atencao ($($TargetMax + 1)..$HardLimit)"
            }
            else {
                $status = 'OK'
            }
        }

        $counts[$status]++
        $results += [PSCustomObject]@{
            Status    = $status
            Lines     = $lines
            Reference = $reference
            Delta     = $deltaText
            Path      = $relPath
            Note      = $note
        }
    }

    foreach ($frozenKey in ($legacyFrozen.Keys | Sort-Object)) {
        $fullFrozenPath = Join-Path $projectRoot ($frozenKey.Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $fullFrozenPath)) {
            $notes += "INFO: '$frozenKey' no baseline nao existe mais (fatiado/removido); atualizar scripts/modularity-baseline.json."
        }
    }

    $toDisplay = if ($ShowAll) {
        $results
    }
    else {
        @($results | Where-Object { $_.Status -ne 'OK' })
    }

    Write-Host "=== Modularity Check (Mode: WorkingTree | TargetMax: $TargetMax | HardLimit: $HardLimit) ==="
    if ($toDisplay.Count -gt 0) {
        Format-ReportTable -Rows $toDisplay
    }
    else {
        Write-Host 'Todos os arquivos .rs estao dentro da faixa alvo.'
    }

    foreach ($conflict in $layoutConflicts) {
        Write-Host "VIOLATION [layout]: '$($conflict.File)' coexiste com diretorio '$($conflict.Directory)/' (nunca misturar <modulo>.rs + <modulo>/)."
    }

    foreach ($n in $notes) {
        Write-Host $n
    }

    $totalViolations = $counts.VIOLATION + $layoutConflicts.Count
    Write-Host ("Resumo: Total={0} | OK={1} | WARN={2} | EXEMPT={3} | LEGACY_FROZEN={4} | VIOLATION={5}" -f `
        $counts.Total, $counts.OK, $counts.WARN, $counts.EXEMPT, $counts.LEGACY_FROZEN, $totalViolations)

    if ($totalViolations -gt 0) {
        exit 1
    }
    if ($StrictWarnings -and $counts.WARN -gt 0) {
        Write-Host 'Falha ativada por -StrictWarnings devido a arquivos em WARN.'
        exit 1
    }
    exit 0
}
else {
    $mergeBaseRes = Invoke-GitCapture -GitArgs @('merge-base', $BaseRef, 'HEAD') -WorkingDirectory $projectRoot
    if ($mergeBaseRes.ExitCode -ne 0) {
        Write-Error ("Falha ao executar 'git merge-base {0} HEAD': {1}" -f $BaseRef, $mergeBaseRes.StdErr.Trim())
        exit 1
    }
    $mergeBase = $mergeBaseRes.StdOut.Trim()

    $diffRes = Invoke-GitCapture -GitArgs @('-c', 'core.quotepath=false', 'diff', '--name-status', '--no-renames', $mergeBase, 'HEAD', '--', 'src') -WorkingDirectory $projectRoot
    if ($diffRes.ExitCode -ne 0) {
        Write-Error ("Falha ao executar 'git diff --name-status': {0}" -f $diffRes.StdErr.Trim())
        exit 1
    }

    $statusRes = Invoke-GitCapture -GitArgs @('-c', 'core.quotepath=false', 'status', '--porcelain', '--untracked-files=all', '--', 'src') -WorkingDirectory $projectRoot
    if ($statusRes.ExitCode -ne 0) {
        Write-Error ("Falha ao executar 'git status --porcelain': {0}" -f $statusRes.StdErr.Trim())
        exit 1
    }

    $candidateMap = @{}

    foreach ($line in ($diffRes.StdOut -split "`r?`n")) {
        if ([string]::IsNullOrWhiteSpace($line)) {
            continue
        }
        $parts = $line -split "`t", 2
        if ($parts.Count -lt 2) {
            continue
        }
        $changeType = $parts[0].Trim()
        $relPath = $parts[1].Trim().Replace('\', '/')
        if ($relPath -like '*.rs' -and $changeType -ne 'D') {
            $candidateMap[$relPath] = $true
        }
    }

    foreach ($line in ($statusRes.StdOut -split "`r?`n")) {
        if ([string]::IsNullOrWhiteSpace($line) -or $line.Length -lt 4) {
            continue
        }
        $xy = $line.Substring(0, 2)
        $pathPart = $line.Substring(3).Trim()
        if ($pathPart -match ' -> (.+)$') {
            $pathPart = $Matches[1]
        }
        $relPath = $pathPart.Replace('\', '/')
        if ($relPath -like '*.rs' -and $xy -notmatch 'D') {
            $candidateMap[$relPath] = $true
        }
    }

    $candidatePaths = @($candidateMap.Keys | Sort-Object)

    Write-Host "=== Modularity Check (Mode: Diff | BaseRef: $BaseRef | MergeBase: $($mergeBase.Substring(0, [Math]::Min(8, $mergeBase.Length)))) ==="

    if ($candidatePaths.Count -eq 0 -and $layoutConflicts.Count -eq 0) {
        Write-Host "Nenhum arquivo .rs modificado ou adicionado em src/ relativo a $BaseRef."
        Write-Host 'Resumo Diff: Analisados=0 | OK=0 | WARN=0 | EXEMPT=0 | LEGACY_FROZEN=0 | VIOLATION=0'
        exit 0
    }

    $results = @()
    $counts = @{
        Total         = 0
        OK            = 0
        WARN          = 0
        EXEMPT        = 0
        LEGACY_FROZEN = 0
        VIOLATION     = 0
    }
    $notes = @()

    foreach ($relPath in $candidatePaths) {
        $fullPath = Join-Path $projectRoot ($relPath.Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $fullPath -PathType Leaf)) {
            continue
        }

        $currentLines = Get-FileLineCount -FullPath $fullPath
        $counts.Total++

        $existsInBaseRes = Invoke-GitCapture -GitArgs @('cat-file', '-e', "$mergeBase`:$relPath") -WorkingDirectory $projectRoot
        $baseLines = $null
        if ($existsInBaseRes.ExitCode -eq 0) {
            $showRes = Invoke-GitCapture -GitArgs @('show', "$mergeBase`:$relPath") -WorkingDirectory $projectRoot
            if ($showRes.ExitCode -ne 0) {
                Write-Error ("Falha ao ler '$relPath' em ${mergeBase}: {0}" -f $showRes.StdErr.Trim())
                exit 1
            }
            $baseLines = Get-StringLineCount -Text $showRes.StdOut
        }

        $status = 'OK'
        $reference = "$HardLimit"
        $deltaText = '-'
        $note = ''

        if ($exemptions.ContainsKey($relPath)) {
            $ex = $exemptions[$relPath]
            $reference = "$($ex.MaxLines)"
            $delta = $currentLines - $ex.MaxLines
            $deltaText = if ($delta -gt 0) { "+$delta" } else { "$delta" }
            if ($currentLines -gt $ex.MaxLines) {
                $status = 'VIOLATION'
                $note = "Excedeu teto da excecao nominal ($($ex.MaxLines))"
            }
            else {
                $status = 'EXEMPT'
                $note = "Excecao nominal declarativa (ate $($ex.MaxLines))"
            }
        }
        elseif ($null -eq $baseLines) {
            $reference = "$HardLimit"
            $delta = $currentLines - $HardLimit
            $deltaText = if ($delta -gt 0) { "+$delta" } else { "$delta" }
            if ($currentLines -gt $HardLimit) {
                $status = 'VIOLATION'
                $note = "Novo arquivo acima do teto rigido ($HardLimit)"
            }
            elseif ($currentLines -gt $TargetMax) {
                $status = 'WARN'
                $note = "Novo arquivo em zona de atencao ($($TargetMax + 1)..$HardLimit)"
            }
            else {
                $status = 'OK'
                $note = 'Novo arquivo dentro da faixa alvo'
            }
        }
        else {
            $frozenLimit = $null
            if ($legacyFrozen.ContainsKey($relPath)) {
                $frozenLimit = $legacyFrozen[$relPath]
            }

            $deltaFromBase = $currentLines - $baseLines
            $deltaText = if ($deltaFromBase -gt 0) { "+$deltaFromBase" } else { "$deltaFromBase" }

            if ($baseLines -le $HardLimit) {
                $reference = "$HardLimit"
                if ($currentLines -gt $HardLimit) {
                    $status = 'VIOLATION'
                    $note = "Ultrapassou teto rigido ($baseLines -> $currentLines > $HardLimit)"
                }
                elseif ($currentLines -gt $TargetMax) {
                    $status = 'WARN'
                    $note = "Zona de atencao ($baseLines -> $currentLines)"
                }
                else {
                    $status = 'OK'
                    $note = "Base $baseLines -> $currentLines"
                }
            }
            else {
                $effectiveCeiling = $baseLines
                if ($null -ne $frozenLimit -and $frozenLimit -lt $effectiveCeiling) {
                    $effectiveCeiling = $frozenLimit
                }
                $reference = "$effectiveCeiling"

                if ($currentLines -gt $baseLines -or ($null -ne $frozenLimit -and $currentLines -gt $frozenLimit)) {
                    $status = 'VIOLATION'
                    $note = "Crescimento liquido em monolito > $HardLimit (base=$baseLines, baseline=$frozenLimit, atual=$currentLines)"
                }
                elseif ($currentLines -le $TargetMax) {
                    $status = 'OK'
                    if ($null -ne $frozenLimit) {
                        $note = "Caiu <= $TargetMax ($baseLines -> $currentLines); remover do baseline"
                        $notes += "INFO: '$relPath' caiu para $currentLines linhas; remova de scripts/modularity-baseline.json."
                    }
                    else {
                        $note = "Caiu <= $TargetMax ($baseLines -> $currentLines)"
                    }
                }
                elseif ($currentLines -le $HardLimit) {
                    $status = 'WARN'
                    if ($null -ne $frozenLimit) {
                        $note = "Caiu <= $HardLimit ($baseLines -> $currentLines); remover do baseline"
                        $notes += "INFO: '$relPath' caiu para $currentLines linhas; remova de scripts/modularity-baseline.json."
                    }
                    else {
                        $note = "Caiu <= $HardLimit ($baseLines -> $currentLines)"
                    }
                }
                else {
                    $status = 'LEGACY_FROZEN'
                    if ($null -ne $frozenLimit -and $currentLines -lt $frozenLimit) {
                        $note = "Encolheu ($baseLines -> $currentLines); sugerido atualizar baseline"
                        $notes += "INFO: '$relPath' encolheu de $frozenLimit para $currentLines linhas; atualize scripts/modularity-baseline.json (catraca descendente)."
                    }
                    elseif ($currentLines -lt $baseLines) {
                        $note = "Encolheu ($baseLines -> $currentLines)"
                    }
                    else {
                        $note = 'Sem crescimento liquido vs. base/baseline'
                    }
                }
            }
        }

        $counts[$status]++
        $results += [PSCustomObject]@{
            Status    = $status
            Lines     = $currentLines
            Reference = $reference
            Delta     = $deltaText
            Path      = $relPath
            Note      = $note
        }
    }

    $toDisplay = if ($ShowAll) {
        $results
    }
    else {
        @($results | Where-Object { $_.Status -ne 'OK' -or $_.Note -like '*Novo arquivo*' -or $_.Note -like '*remover do baseline*' })
    }

    if ($toDisplay.Count -gt 0) {
        Format-ReportTable -Rows $toDisplay
    }
    elseif ($results.Count -gt 0) {
        Write-Host 'Todos os arquivos .rs alterados no diff estao OK e dentro da faixa alvo.'
    }

    foreach ($conflict in $layoutConflicts) {
        Write-Host "VIOLATION [layout]: '$($conflict.File)' coexiste com diretorio '$($conflict.Directory)/' (nunca misturar <modulo>.rs + <modulo>/)."
    }

    foreach ($n in $notes) {
        Write-Host $n
    }

    $totalViolations = $counts.VIOLATION + $layoutConflicts.Count
    Write-Host ("Resumo Diff: Analisados={0} | OK={1} | WARN={2} | EXEMPT={3} | LEGACY_FROZEN={4} | VIOLATION={5}" -f `
        $counts.Total, $counts.OK, $counts.WARN, $counts.EXEMPT, $counts.LEGACY_FROZEN, $totalViolations)

    if ($totalViolations -gt 0) {
        exit 1
    }
    if ($StrictWarnings -and $counts.WARN -gt 0) {
        Write-Host 'Falha ativada por -StrictWarnings devido a arquivos em WARN.'
        exit 1
    }
    exit 0
}
