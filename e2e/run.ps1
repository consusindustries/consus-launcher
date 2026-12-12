# End-to-end check of one Launcher tool against a fake gateway (README.md).
#   e2e\run.ps1 opencode|cline [--net-sample] [--capture] [--keep] [--timeout N]
# The same harness as run.sh. --capture works only where CI=true.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$py = Get-Command python -ErrorAction SilentlyContinue
if (-not $py) { $py = Get-Command py -ErrorAction Stop }
& $py.Source -I e2e/harness.py @args
exit $LASTEXITCODE
