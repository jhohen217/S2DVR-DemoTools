[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$Package,
    [string]$Stage = (Join-Path $PSScriptRoot 'dist\windows-x64')
)
$ErrorActionPreference = 'Stop'
$Stage = [IO.Path]::GetFullPath($Stage)
if ($env:CARGO_TARGET_DIR) {
    throw 'Clear CARGO_TARGET_DIR so each workspace builds in its own target directory.'
}
function Invoke-ToolCargo([string]$Project, [string[]]$Arguments) {
    Push-Location -LiteralPath (Join-Path $PSScriptRoot $Project)
    try {
        & cargo @Arguments
        if ($LASTEXITCODE) { throw "cargo $Arguments failed in $Project" }
    } finally { Pop-Location }
}
$projects = [ordered]@{
    'demoparser' = @('s2dvr-parser')
    'cs2-demo-upgrade' = @('s2dvr-upgrade')
    'demo-writer' = @('s2dvr-writer')
}
$files = @()
foreach ($project in $projects.Keys) {
    $arguments = @('build','--locked','--release')
    foreach ($tool in $projects[$project]) {
        $arguments += @('--bin',$tool)
        $files += Join-Path $PSScriptRoot "$project\target\release\$tool.exe"
    }
    Invoke-ToolCargo $project $arguments
}
if ($Test) {
    Invoke-ToolCargo 'demo-writer' @('test','--locked','--lib')
    Invoke-ToolCargo 'cs2-demo-upgrade' @('test','--locked','--workspace')
    Invoke-ToolCargo 'demoparser' @('test','--release','--locked','--lib','-p','demofetch')
    Invoke-ToolCargo 'demoparser' @('test','--release','--locked','--lib','-p','demoparser','-p','interface','-p','kill_collection_master')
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
