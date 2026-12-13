[CmdletBinding()]
param(
    # Diagnostic runs always observe only, even when close paths are configured.
    [ValidateRange(0, 100)] [int] $SampleCount = 0
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

function Get-IntegerSetting([string] $Name, [int] $Default, [int] $Minimum, [int] $Maximum) {
    $raw = [Environment]::GetEnvironmentVariable($Name)
    if ([string]::IsNullOrWhiteSpace($raw)) { return $Default }
    $value = 0
    if (-not [int]::TryParse($raw, [ref] $value) -or $value -lt $Minimum -or $value -gt $Maximum) {
        throw "$Name must be an integer from $Minimum to $Maximum."
    }
    return $value
}

function Get-PathSetting([string] $Name) {
    $paths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in [Environment]::GetEnvironmentVariable($Name) -split ';') {
        $path = $entry.Trim()
        if ($path.Length -eq 0) { continue }
        if ($path -notmatch '^[A-Za-z]:[\\/]' -or [IO.Path]::GetExtension($path) -ine '.exe') {
            throw "$Name requires full local .exe paths separated by semicolons."
        }
        $null = $paths.Add([IO.Path]::GetFullPath($path))
    }
    return ,$paths
}

function Write-MonitorLog([string] $Message) {
    [Console]::WriteLine($Message)
}

function Write-MonitorHeartbeat($Sample, [long] $Sequence) {
    if (-not $heartbeatPath) { return }

    $status = if ($Sample.CpuTotal -gt 0 -or $Sample.MemoryPercent -ge 0) { 'ok' } else { 'degraded' }
    $heartbeat = @{
        instance = $heartbeatInstance
        seq = $Sequence
        ts = [DateTime]::UtcNow.ToString('o')
        status = $status
    } | ConvertTo-Json -Compress
    $temporaryPath = "$heartbeatPath.$PID.tmp"
    try {
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($heartbeatPath))
        [IO.File]::WriteAllText($temporaryPath, $heartbeat, [Text.UTF8Encoding]::new($false))
        if ([IO.File]::Exists($heartbeatPath)) {
            [IO.File]::Replace($temporaryPath, $heartbeatPath, [NullString]::Value)
        } else {
            [IO.File]::Move($temporaryPath, $heartbeatPath)
        }
    } catch {
        Write-MonitorLog ('heartbeat_write_failed error={0}' -f $_.Exception.Message)
        Remove-Item -LiteralPath $temporaryPath -ErrorAction SilentlyContinue
    }
}

function Get-CpuPercent([long] $IdleDelta, [long] $TotalDelta) {
    if ($TotalDelta -le 0 -or $IdleDelta -lt 0 -or $IdleDelta -gt $TotalDelta) { return $null }
    return 100.0 * ($TotalDelta - $IdleDelta) / $TotalDelta
}

function Get-PressureEvidence($Current, $Previous, [double] $SystemCpu, [bool] $CpuHigh, [bool] $MemoryHigh) {
    $cpuTotalDelta = $Current.CpuTotal - $Previous.CpuTotal
    $candidateCpuMinimum = [Math]::Max(1.0, $SystemCpu * 0.20)
    $candidateMemoryMinimum = [Math]::Max(512MB, $Current.TotalMemory * 0.04)
    foreach ($process in $Current.Processes.Values) {
        $processCpu = 0.0
        $before = $null
        if ($CpuHigh -and $Previous.Processes.TryGetValue($process.Id, [ref] $before) -and
            $before.Created -eq $process.Created -and $process.CpuTime -ge $before.CpuTime) {
            $processCpu = 100.0 * ($process.CpuTime - $before.CpuTime) / $cpuTotalDelta
        }
        [pscustomobject]@{
            Process = $process
            Key = '{0}/{1}' -f $process.Id, $process.Created
            Cpu = $processCpu
            Memory = $process.WorkingSet
            ContributesCpu = $CpuHigh -and $processCpu -ge $candidateCpuMinimum
            ContributesMemory = $MemoryHigh -and $process.WorkingSet -ge $candidateMemoryMinimum
        }
    }
}

$sampleSeconds = Get-IntegerSetting ROOK_MONITOR_SAMPLE_SECONDS 30 5 120
$sustainedSeconds = Get-IntegerSetting ROOK_MONITOR_SUSTAINED_SECONDS 120 30 3600
$cpuThreshold = Get-IntegerSetting ROOK_MONITOR_CPU_PERCENT 30 1 100
$memoryThreshold = Get-IntegerSetting ROOK_MONITOR_MEMORY_PERCENT 90 50 100
$idleMinimumMs = 60000 * (Get-IntegerSetting ROOK_MONITOR_IDLE_MINUTES 10 5 120)
$closePaths = Get-PathSetting ROOK_MONITOR_CLOSE_APPS
$protectedPaths = Get-PathSetting ROOK_MONITOR_PROTECT_APPS
$heartbeatPath = [Environment]::GetEnvironmentVariable('CAMPUS_SENTRY_HEARTBEAT')
$heartbeatInstance = [Environment]::GetEnvironmentVariable('CAMPUS_SENTRY_INSTANCE_ID')

Add-Type -Path (Join-Path $PSScriptRoot 'WindowsResources.cs')
$closePaths.ExceptWith($protectedPaths)
$allowedNames = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
if ($SampleCount -gt 0) { $closePaths.Clear() }
foreach ($path in @($closePaths)) {
    if ([Rook.NightMonitor.WindowsResources]::IsProtectedPath($path)) {
        Write-MonitorLog ('protected_app_ignored app={0}' -f [IO.Path]::GetFileName($path))
        $null = $closePaths.Remove($path)
        continue
    }
    $null = $allowedNames.Add([IO.Path]::GetFileNameWithoutExtension($path))
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
try {
    $mutexName = 'Local\Rook.NightResourceMonitor.' + $identity.User.Value
} finally {
    $identity.Dispose()
}
$mutex = [Threading.Mutex]::new($false, $mutexName)
$ownsMutex = $false

try {
    if ($SampleCount -eq 0) {
        try { $ownsMutex = $mutex.WaitOne(0) }
        catch [Threading.AbandonedMutexException] { $ownsMutex = $true }
        if (-not $ownsMutex) {
            Write-MonitorLog 'already_running'
            return
        }
    }

    $mode = if ($closePaths.Count -gt 0) { 'graceful_close' } else { 'observe' }
    Write-MonitorLog ('monitor_started mode={0} sample_s={1} sustained_s={2} cpu_threshold={3}% memory_threshold={4}% idle_min={5} authorized_apps={6}' -f
        $mode, $sampleSeconds, $sustainedSeconds, $cpuThreshold, $memoryThreshold, ($idleMinimumMs / 60000), $closePaths.Count)
    if (-not [Rook.NightMonitor.WindowsResources]::CanMeasureSystemCpu) {
        Write-MonitorLog 'system_cpu_unavailable reason=multiple_processor_groups memory_monitoring=enabled'
    }

    $sample = [Rook.NightMonitor.WindowsResources]::Read($allowedNames)
    Write-MonitorHeartbeat $sample 0
    $maximumIntervalMs = [Math]::Max(2 * $sampleSeconds, $sampleSeconds + 10) * 1000
    $pressureSince = @{}
    $attempted = [Collections.Generic.HashSet[string]]::new()
    $requestedPaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $nextCloseAt = 0L
    $nextLogAt = 0L
    $lastPressure = ''
    $samples = 0

    while ($SampleCount -eq 0 -or $samples -lt $SampleCount) {
        Start-Sleep -Seconds $sampleSeconds
        $previous = $sample
        $sample = [Rook.NightMonitor.WindowsResources]::Read($allowedNames)
        $samples++
        if (-not $sample.IsContinuousFrom($previous, $maximumIntervalMs)) {
            $pressureSince.Clear()
            $nextLogAt = 0L
            Write-MonitorLog 'sample_gap pressure_timer_reset'
            Write-MonitorHeartbeat $sample $samples
            continue
        }

        $systemCpu = $null
        if ($sample.CpuTotal -gt 0 -and $previous.CpuTotal -gt 0) {
            $systemCpu = Get-CpuPercent ($sample.CpuIdle - $previous.CpuIdle) ($sample.CpuTotal - $previous.CpuTotal)
        }
        $cpuHigh = $null -ne $systemCpu -and $systemCpu -ge $cpuThreshold
        $memoryHigh = $sample.MemoryPercent -ge $memoryThreshold
        $pressure = if ($cpuHigh -and $memoryHigh) { 'cpu,memory' }
            elseif ($cpuHigh) { 'cpu' } elseif ($memoryHigh) { 'memory' } else { 'none' }
        $idleMs = [Rook.NightMonitor.WindowsResources]::InputIdleMilliseconds()
        $shouldLog = $SampleCount -gt 0 -or $pressure -ne $lastPressure -or $sample.TimestampMs -ge $nextLogAt
        $nextPressureSince = @{}

        if ($cpuHigh -or $memoryHigh) {
            $evidence = @(Get-PressureEvidence $sample $previous $systemCpu $cpuHigh $memoryHigh)
            $eligible = foreach ($item in $evidence) {
                $path = $item.Process.ClosePath
                if ($null -eq $path -or -not $closePaths.Contains($path) -or
                    $requestedPaths.Contains($path) -or $attempted.Contains($item.Key)) { continue }

                $ready = $false
                foreach ($metric in @('Cpu', 'Memory')) {
                    if (-not $item.("Contributes" + $metric)) { continue }
                    $key = $item.Key + '/' + $metric
                    $since = if ($pressureSince.ContainsKey($key)) { $pressureSince[$key] } else { $sample.TimestampMs }
                    $nextPressureSince[$key] = $since
                    $ready = $ready -or ($sample.TimestampMs - $since -ge $sustainedSeconds * 1000)
                }
                if ($ready) { $item }
            }

            if ($idleMs -ge $idleMinimumMs -and $sample.TimestampMs -ge $nextCloseAt) {
                foreach ($item in @($eligible | Sort-Object -Property Cpu, Memory -Descending)) {
                    # Rechecks identity, current input idle, owner, session, and main window before sending.
                    $null = $attempted.Add($item.Key)
                    if ([Rook.NightMonitor.WindowsResources]::RequestClose($item.Process, $idleMinimumMs)) {
                        $null = $requestedPaths.Add($item.Process.ClosePath)
                        $nextCloseAt = $sample.TimestampMs + 900000
                        Write-MonitorLog ('close_requested app={0} pid={1} pressure={2}' -f $item.Process.Name, $item.Process.Id, $pressure)
                        break
                    }
                    Write-MonitorLog ('close_skipped app={0} pid={1} reason=identity_idle_or_window_check' -f $item.Process.Name, $item.Process.Id)
                    if ([Rook.NightMonitor.WindowsResources]::InputIdleMilliseconds() -lt $idleMinimumMs) { break }
                }
            }

            if ($shouldLog) {
                if ($cpuHigh) {
                    $topCpu = @($evidence | Sort-Object -Property Cpu -Descending | Select-Object -First 3 |
                        ForEach-Object { '{0}({1:F1}%)' -f $_.Process.Name, $_.Cpu })
                    Write-MonitorLog ('cpu_contributors {0}' -f ($topCpu -join ', '))
                }
                if ($memoryHigh) {
                    $topMemory = @($evidence | Sort-Object -Property Memory -Descending | Select-Object -First 3 |
                        ForEach-Object { '{0}({1:F0} MB)' -f $_.Process.Name, ($_.Memory / 1MB) })
                    Write-MonitorLog ('memory_working_sets {0}' -f ($topMemory -join ', '))
                }
            }
        }

        if ($shouldLog) {
            $cpuText = if ($null -eq $systemCpu) { 'unavailable' } else { '{0:F1}%' -f $systemCpu }
            $memoryText = if ($sample.MemoryPercent -lt 0) { 'unavailable' } else { '{0}%' -f $sample.MemoryPercent }
            $idleText = if ($idleMs -lt 0) { 'unavailable' } else { '{0:F1}' -f ($idleMs / 60000) }
            Write-MonitorLog ('sample cpu={0} memory={1} idle_min={2} pressure={3}' -f $cpuText, $memoryText, $idleText, $pressure)
            $nextLogAt = $sample.TimestampMs + $(if ($pressure -eq 'none') { 300000 } else { 120000 })
        }
        $lastPressure = $pressure
        $pressureSince = $nextPressureSince
        Write-MonitorHeartbeat $sample $samples
    }
} finally {
    if ($ownsMutex) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
