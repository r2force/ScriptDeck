# Единая обёртка для шагов CI с чтением журнала в .log и разбором причины падения.
# Запускается с PowerShell 7 (`shell: pwsh` на windows-2025); работает в текущем
# каталоге шага (включая `working-directory: frontend` в workflow).
# Код выхода скрипта — код выхода выполненной команды.
param(
  [Parameter(Mandatory = $true)][string]$Command,
  [Parameter(Mandatory = $true)][string]$LogFile,
  [string]$Pattern = '(?i)(error|warning):',
  [int]$TailLines = 25,
  [string]$Title = 'CI step'
)

$ErrorActionPreference = 'Continue'
# Ненулевой код внешней программы не должен превращаться в terminating error:
# мы сами читаем $LASTEXITCODE, дописываем разбор в лог и делаем `exit $code`.
$PSNativeCommandUseErrorActionPreference = $false
$logPath = Join-Path (Get-Location).Path $LogFile

& ([scriptblock]::Create($Command)) *> $logPath
$code = $LASTEXITCODE

if ($code -ne 0) {
  $tailLinesList = @(Get-Content -LiteralPath $logPath -Tail $TailLines -ErrorAction SilentlyContinue)
  if ($null -ne $env:GITHUB_STEP_SUMMARY -and $env:GITHUB_STEP_SUMMARY -ne '') {
    $tailLinesList | Out-File -LiteralPath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
  }

  $tail = ($tailLinesList -join ' | ') -replace '%', '%25' -replace "`r?`n", '%0A'
  if ($tail.Length -gt 5000) { $tail = $tail.Substring($tail.Length - 5000) }
  Write-Host "::error title=$Title log tail::$tail"

  $focused = @(Select-String -LiteralPath $logPath -Pattern $Pattern -ErrorAction SilentlyContinue | Select-Object -Last 30)
  $focusedText = (($focused | ForEach-Object { $_.Line }) -join ' | ') -replace '%', '%25' -replace "`r?`n", '%0A'
  if ($focusedText.Length -gt 5000) { $focusedText = $focusedText.Substring($focusedText.Length - 5000) }
  if ($focusedText -ne '') {
    Write-Host "::error title=$Title findings::$focusedText"
  }
}

Get-Content -LiteralPath $logPath -Tail $TailLines -ErrorAction SilentlyContinue
exit $code
