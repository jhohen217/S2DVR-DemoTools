[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$Package,
    [string]$Stage = (Join-Path $PSScriptRoot 'dist\windows-x64')
)
$ErrorActionPreference = 'Stop'
$Stage = [IO.Path]::GetFullPath($Stage)
function Invoke-ToolCargo([string[]]$Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE) { throw "cargo $Arguments failed" }
}

Push-Location -LiteralPath $PSScriptRoot
try {
    $metadata = Invoke-ToolCargo @('metadata','--locked','--no-deps','--format-version','1') | ConvertFrom-Json
    $tools = @('s2dvr-parser', 's2dvr-writer', 's2dvr-upgrade')
    $buildArgs = @('build','--locked','--release')
    $files = foreach ($tool in $tools) {
        $buildArgs += @('--bin', $tool)
        Join-Path $metadata.target_directory "release\$tool.exe"
    }
    Invoke-ToolCargo $buildArgs

    # Local settings belong to the build output only. Watching a missing
    # config.ini from build.rs invalidated every incremental parser build.
    $localConfig = Join-Path $PSScriptRoot 'demoparser/config.ini'
    if (Test-Path -LiteralPath $localConfig -PathType Leaf) {
        $configDest = Join-Path $metadata.target_directory 'release/config.ini'
        Copy-Item -LiteralPath $localConfig -Destination $configDest -Force
    }
    if ($Test) {
        # Only these three suites require the unpublished test_demo.dem.
        Invoke-ToolCargo @('test','--locked','--lib','-p','parser','--',
            '--skip','e2e_test::','--skip','parse_demo::cut_recording_tests::',
            '--skip','parse_demo::needed_observer_parity_tests::')
        Invoke-ToolCargo @('test','--locked','--lib','-p','demo-writer','-p','demo-scheduling','--features','research')
        Invoke-ToolCargo @('test','--locked','-p','cs2-demo-upgrade','-p','cs2-demo-upgrade-core','-p','extract-ref','-p','cs2-demo-upgrade-wasm')
        # Keep the same host build dependencies as the shipped tools. Otherwise
        # Cargo builds the bundled DuckDB C++ sources a second time.
        Invoke-ToolCargo @('test','--release','--locked','--lib',
            '-p','config','-p','demofetch','-p','demoparser','-p','interface',
            '-p','kill_collection_master','-p','cs2-demo-upgrade','-p','cs2-demo-upgrade-core')
    }
} finally {
    Pop-Location
}
New-Item -ItemType Directory -Path $Stage -Force | Out-Null
foreach ($file in $files) {
    Copy-Item -LiteralPath $file -Destination $Stage -Force
}
$docs = [ordered]@{
    'LICENSE-MIT.txt' = 'LICENSE-MIT.txt'
    'LICENSE-GPL-3.0.txt' = 'cs2-demo-upgrade\LICENSE'
    'README.md' = 'README.md'
    'UPSTREAM.toml' = 'UPSTREAM.toml'
    'config.ini.example' = 'demoparser\config.ini.example'
    'faceit.ini.example' = 'demoparser\faceit.ini.example'
    'FACEIT_DOWNLOADS.md' = 'demoparser\docs\FACEIT_DOWNLOADS.md'
    'Compact-Archive.py' = 'scripts\Compact-Archive.py'
    'Run-Trimmer.ps1' = 'scripts\Run-Trimmer.ps1'
}
foreach ($name in $docs.Keys) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $docs[$name]) -Destination (Join-Path $Stage $name) -Force
}
if ($Package) {
    # Only package the release manifest, even if Stage also contains local data.
    $payload = @($files | ForEach-Object { Join-Path $Stage (Split-Path $_ -Leaf) })
    $payload += @($docs.Keys | ForEach-Object { Join-Path $Stage $_ })
    $zip = Join-Path (Split-Path $Stage -Parent) 'S2DVR-DemoTools-windows-x64.zip'
    Compress-Archive -LiteralPath $payload -DestinationPath $zip -Force
    Get-FileHash -LiteralPath $zip -Algorithm SHA256
}
Write-Host "Staged DemoTools in $Stage"
