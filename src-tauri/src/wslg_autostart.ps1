param(
  [Parameter(Mandatory = $true)]
  [ValidateSet('enable', 'disable')]
  [string]$Mode,
  [string]$Distro = '',
  [string]$Executable = ''
)

$ErrorActionPreference = 'Stop'
$taskName = 'OpenCodePets'

function Get-ExistingTask {
  try {
    return Get-ScheduledTask -TaskName $taskName -ErrorAction Stop
  } catch {
    return $null
  }
}

if ($Mode -eq 'disable') {
  $existing = Get-ExistingTask
  if ($null -ne $existing) {
    Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
  }
  exit 0
}

if ([string]::IsNullOrWhiteSpace($Distro)) {
  [Console]::Error.WriteLine('missing WSL distro name')
  exit 2
}
if ([string]::IsNullOrWhiteSpace($Executable)) {
  [Console]::Error.WriteLine('missing executable path')
  exit 2
}
if ($Distro -match '\s') {
  [Console]::Error.WriteLine('WSL distro name contains whitespace')
  exit 2
}

$wsl = Join-Path $env:SystemRoot 'System32\wsl.exe'
if (-not (Test-Path $wsl)) {
  $wsl = 'wsl.exe'
}
$argument = '-d ' + $Distro + ' --exec "' + $Executable + '"'
$existing = Get-ExistingTask
if ($null -ne $existing) {
  $action0 = $null
  if ($existing.Actions -and $existing.Actions.Count -gt 0) {
    $action0 = $existing.Actions[0]
  }
  if ($null -ne $action0 -and $action0.Execute -ieq $wsl -and $action0.Arguments -ceq $argument -and $existing.Settings.Enabled) {
    exit 0
  }
}

$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute $wsl -Argument $argument
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$trigger.Delay = 'PT5S'
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -Hidden
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Settings $settings -Principal $principal -Force | Out-Null
exit 0
