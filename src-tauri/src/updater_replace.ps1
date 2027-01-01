param(
  [Parameter(Mandatory = $true)][int]$ProcessId,
  [Parameter(Mandatory = $true)][string]$Source,
  [Parameter(Mandatory = $true)][string]$Target,
  [Parameter(Mandatory = $true)][string]$LogPath
)

# OpenCode Pets update helper: wait for the app to exit, replace its binary, restart it.
# Keep this file ASCII-only: Windows PowerShell 5.1 reads BOM-less scripts as ANSI.

function Write-Log([string]$Message) {
  try { Add-Content -Path $LogPath -Value ("[" + (Get-Date -Format s) + "] " + $Message) } catch { }
}

Write-Log ("replace update started (pid=" + $ProcessId + ")")

# Wait until the running app has exited so the exe file is unlocked (up to 60s).
for ($i = 0; $i -lt 120; $i++) {
  if ($null -eq (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
  Start-Sleep -Milliseconds 500
}

$copied = $false
for ($i = 0; $i -lt 120; $i++) {
  try {
    Copy-Item -LiteralPath $Source -Destination $Target -Force -ErrorAction Stop
    $copied = $true
    break
  } catch {
    Start-Sleep -Milliseconds 500
  }
}

if ($copied) { Write-Log "binary replaced" } else { Write-Log "binary replace failed" }
Start-Sleep -Milliseconds 500
if (Test-Path -LiteralPath $Target) {
  try { Start-Process -FilePath $Target | Out-Null; Write-Log "restarted" }
  catch { Write-Log ("restart failed: " + $_.Exception.Message) }
} else {
  Write-Log ("restart target not found: " + $Target)
}
