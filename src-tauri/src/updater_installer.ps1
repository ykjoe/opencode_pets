param(
  [Parameter(Mandatory = $true)][int]$ProcessId,
  [Parameter(Mandatory = $true)][string]$Installer,
  [Parameter(Mandatory = $true)][string]$RestartExe,
  [Parameter(Mandatory = $true)][string]$LogPath,
  [string]$InstallerType = 'nsis'
)

# OpenCode Pets update helper: wait for the app to exit, run the installer silently, restart.
# Keep this file ASCII-only: Windows PowerShell 5.1 reads BOM-less scripts as ANSI.

function Write-Log([string]$Message) {
  try { Add-Content -Path $LogPath -Value ("[" + (Get-Date -Format s) + "] " + $Message) } catch { }
}

Write-Log ("installer update started (pid=" + $ProcessId + ", type=" + $InstallerType + ")")

# Wait until the running app has exited so the installer can replace its files (up to 60s).
for ($i = 0; $i -lt 120; $i++) {
  if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
  Start-Sleep -Milliseconds 500
}

$exitCode = -1
try {
  if ($InstallerType -eq 'msi') {
    # MSI needs elevation for per-machine installs; RunAs shows the UAC prompt when required.
    $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList @('/i', ('"' + $Installer + '"'), '/qn', '/norestart') -Verb RunAs -Wait -PassThru
  } else {
    $p = Start-Process -FilePath $Installer -ArgumentList '/S' -Verb RunAs -Wait -PassThru
  }
  $exitCode = $p.ExitCode
} catch {
  Write-Log ("installer failed: " + $_.Exception.Message)
}
Write-Log ("installer exit code: " + $exitCode)
Start-Sleep -Milliseconds 1000
if (Test-Path -LiteralPath $RestartExe) {
  try { Start-Process -FilePath $RestartExe | Out-Null; Write-Log "restarted" }
  catch { Write-Log ("restart failed: " + $_.Exception.Message) }
} else {
  Write-Log ("restart target not found: " + $RestartExe)
}
