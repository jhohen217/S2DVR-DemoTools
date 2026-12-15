[CmdletBinding()]
param([Parameter(Mandatory)][string]$InputDirectory, [switch]$NonInteractive)
$ErrorActionPreference = 'Stop'
$jobLock = [IO.File]::Open((Join-Path $PSScriptRoot 'run.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
$paused = $stopping = $finished = $false
$interactive = !$NonInteractive -and ![Console]::IsInputRedirected -and ![Console]::IsOutputRedirected

function Show-TrimmerProgress([string]$state) {
    $done = $processed + $skipped + $failed
    $left = [Math]::Max(0, $sources.Count - $done)
    $seconds = $clock.Elapsed.TotalSeconds
    $rate = if ($seconds -gt 0) { $processed / $seconds } else { 0 }
    $eta = if (!$left) { '0m' } elseif ($rate -gt 0) {
        $span = [TimeSpan]::FromSeconds($left / $rate)
        '{0}h {1}m {2}s' -f [int][Math]::Floor($span.TotalHours),$span.Minutes,$span.Seconds
    } else { 'pending' }
    $line = '{0} {1}/{2} | ETA {3} | {4:F2}/s | {5} failed | {6} skipped | {7} collections' -f
        $state,$done,$sources.Count,$eta,$rate,$failed,$skipped,$collections
    if (!$interactive) { Write-Host $line; return }
    $width = [Math]::Max(1, [Console]::WindowWidth - 1)
    $length = [Math]::Max(0, [Math]::Min(48, $width - 10))
    $fraction = [Math]::Min(1.0, $done / $sources.Count)
    $filled = [int][Math]::Floor($fraction * $length)
    $bar = '[{0}{1}] {2:P1}' -f ('#' * $filled),('-' * ($length - $filled)),$fraction
    [Console]::SetCursorPosition(0, [Math]::Max(0, [Console]::CursorTop - 1))
    [Console]::WriteLine($line.PadRight($width).Substring(0,$width))
    [Console]::Write($bar.PadRight($width).Substring(0,$width))
}

try {
    $sources = @(Get-ChildItem -LiteralPath $InputDirectory -File |
        Where-Object Name -Match '\.dem\.(gz|zst)$' | Sort-Object Name)
    if (!$sources.Count) { throw "No compressed demos found in $InputDirectory." }
    $logDir = Join-Path $PSScriptRoot ('run-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
    New-Item -ItemType Directory -Path $logDir | Out-Null
    $manifest = Join-Path $logDir 'sources.txt'
    [IO.File]::WriteAllLines($manifest, [string[]]$sources.FullName)
    $pauseFile = Join-Path $logDir 'pause'
    $stopFile = Join-Path $logDir 'stop'
    $processed = $skipped = $failed = $collections = 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Write-Host "Sources preserved. Logs in $logDir"
    if ($interactive) {
        Write-Host 'Enter pauses or resumes. Q stops at a batch boundary.'
        [Console]::WriteLine()
    }
    Show-TrimmerProgress 'Starting'
    $log = [IO.StreamWriter]::new((Join-Path $logDir 'parser.log'))
    $log.AutoFlush = $true
    $errors = [IO.File]::Create((Join-Path $logDir 'errors.log'))
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = Join-Path $PSScriptRoot 's2dvr-parser.exe'
    $info.WorkingDirectory = $PSScriptRoot
    $info.Arguments = '--trim-collections --keep-source --source-kind archives --ndjson --input-list "{0}" --control-dir "{1}"' -f $manifest,$logDir
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = [Text.Encoding]::UTF8
    $child = [Diagnostics.Process]::Start($info)
    $child.StandardInput.Close()
    $copy = $child.StandardError.BaseStream.CopyToAsync($errors)
    $read = $child.StandardOutput.ReadLineAsync()
    while ($true) {
        if ($interactive -and !$stopping -and [Console]::KeyAvailable) {
            switch ([Console]::ReadKey($true).Key) {
                Enter {
                    $paused = !$paused
                    if ($paused) {
                        [IO.File]::WriteAllText($pauseFile,'')
                        $clock.Stop()
                        Show-TrimmerProgress 'Pause requested'
                    } else {
                        [IO.File]::Delete($pauseFile)
                        $clock.Start()
                        Show-TrimmerProgress 'Running'
                    }
                }
                Q {
                    $stopping = $true
                    [IO.File]::WriteAllText($stopFile,'')
                    Show-TrimmerProgress 'Stopping'
                }
            }
        }
        if (!$read.Wait(100)) { continue }
        $line = $read.Result
        if ($null -eq $line) { break }
        $log.WriteLine($line)
        $read = $child.StandardOutput.ReadLineAsync()
        if (!$line.StartsWith('{"')) { continue }
        $eventRow = ConvertFrom-Json -InputObject $line
        switch ($eventRow.type) {
            batch_completed { $collections += $eventRow.collections }
            pipeline_metrics {
                $processed = $eventRow.completed_demos
                $skipped = $eventRow.skipped_demos
                $failed = $eventRow.failed_demos
                $state = if ($stopping) { 'Stopping' } elseif ($paused) { 'Paused' } else { 'Running' }
                Show-TrimmerProgress $state
            }
            finished { $finished = $true }
        }
    }
    $child.WaitForExit()
    $copy.GetAwaiter().GetResult() | Out-Null
    if ($child.ExitCode -ne 0 -or !$finished -or $failed -gt 0) {
        throw "Parser reported a failure or missing final report (exit $($child.ExitCode)). See $logDir."
    }
    if (!$stopping -and $processed + $skipped -ne $sources.Count) {
        throw "Parser did not account for every input. See $logDir."
    }
    if ($stopping) { Show-TrimmerProgress 'Stopped' } else { Show-TrimmerProgress 'Finished' }
} finally {
    if ($interactive) { [Console]::WriteLine() }
    if ($child) { $child.Dispose() }
    if ($log) { $log.Dispose() }
    if ($errors) { $errors.Dispose() }
    $jobLock.Dispose()
}
