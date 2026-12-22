# Общий прогон перед сдачей (Windows).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
function Step([string]$exe, [string[]]$arguments) {
  Write-Host "> $exe $arguments"
  & $exe @arguments
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
Step python @('scripts/harness_check.py')
Step cargo @('fmt', '--all', '--', '--check')
Step npm @('--prefix', 'frontend', 'ci')
Step npm @('--prefix', 'frontend', 'test')
Step npm @('--prefix', 'frontend', 'run', 'build')
Step cargo @('test', '--workspace', '--locked')
Step cargo @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
