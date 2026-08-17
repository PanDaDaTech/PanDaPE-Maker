param(
    [Parameter(Mandatory = $true)]
    [string]$Executable,

    [Parameter(Mandatory = $true)]
    [ValidateSet('5.01', '5.02')]
    [string]$ExpectedSubsystem
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Executable)) {
    throw "Executable not found: $Executable"
}

$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
if ($null -eq $dumpbin) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere)) {
        throw 'Neither dumpbin.exe nor vswhere.exe was found.'
    }

    $installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    $dumpbin = Get-ChildItem -LiteralPath (Join-Path $installation 'VC\Tools\MSVC') -Recurse -Filter dumpbin.exe |
        Where-Object { $_.FullName -match 'Hostx64\\x64\\dumpbin\.exe$' } |
        Select-Object -First 1
    if ($null -eq $dumpbin) {
        throw 'dumpbin.exe was not found in the Visual Studio installation.'
    }
}

$dumpbinPath = if ($dumpbin.PSObject.Properties.Name -contains 'Source') { $dumpbin.Source } else { $dumpbin.FullName }
$output = & $dumpbinPath /headers /dependents $Executable 2>&1
if ($LASTEXITCODE -ne 0) {
    throw "dumpbin failed for $Executable"
}

$text = $output -join "`n"
if ($text -notmatch "(?m)^\s*$([regex]::Escape($ExpectedSubsystem))\s+subsystem version\s*$") {
    throw "Expected PE subsystem $ExpectedSubsystem was not found.`n$text"
}

$forbiddenImports = @(
    'api-ms-win-crt-',
    'ucrtbase.dll',
    'vcruntime140',
    'msvcp140',
    'concrt140'
)

foreach ($dependency in $forbiddenImports) {
    if ($text -match [regex]::Escape($dependency)) {
        throw "XP-incompatible runtime dependency detected: $dependency"
    }
}

Write-Host "Verified $Executable"
Write-Host "PE subsystem: $ExpectedSubsystem"
Write-Host 'No forbidden Universal CRT or VC runtime imports were found.'
