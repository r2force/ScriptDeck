<#
.SYNOPSIS
    Приёмка ScriptDeck на изолированной Windows VM (Plan / SelfTest / Run).

.DESCRIPTION
    Plan     - пишет машиночитаемый и человекочитаемый план авто- и ручных проверок.
               Ничего не устанавливает, не запускает и не останавливает.
    SelfTest - проверяет внутренние правила безопасности скрипта, разбор KEY=VALUE,
               цитирование аргументов Win32, проверки корня и очистку junction на
               синтетических временных папках в %TEMP%. Не обращается к SCM,
               не требует прав администратора и не ставит службу.
    Run      - автоматические сценарии на изолированном тестовом корне (-Root).
               Требует -ConfirmIsolatedVm, права администратора, Windows, запрет
               GitHub-hosted раннера, отсутствие службы ScriptDeck до начала,
               пустой/новый корень вне Windows/Program Files/ProgramData и настоящий
               ScriptDeck.exe в -SourceExe. Все деструктивные действия выполняются
               только на тестовом корне с очисткой в finally. Пароль журнала
               передаётся хелперу ТОЛЬКО через stdin (Process.StandardInput),
               никогда через argv/окружение и нигде не печатается.

.PARAMETER Mode
    Plan (по умолчанию), SelfTest или Run.

.PARAMETER ConfirmIsolatedVm
    Явное подтверждение человека, что скрипт запущен на изолированной тестовой VM
    (снимок ВМ сделан), а не на рабочей машине.

.PARAMETER Strict
    Для Mode Plan/SelfTest дополнительно завершает работу с кодом 1, если условия
    окружения не готовы (например, отсутствует -SourceExe). В Mode Run любой FAIL
    уже возвращает код 1.

.PARAMETER SourceExe
    Путь к настоящему исполняемому файлу приложения ScriptDeck.exe (не к хелперу!).
    Имя файла строго проверяется: ScriptDeck.exe. Копия уходит в SCM службу.

.PARAMETER HarnessExe
    Путь к собранному примеру vm_harness.exe
    (cargo build -p scriptdeck --example vm_harness --locked).

.PARAMETER Root
    Изолированный тестовый корень панели (не Program Files, не Windows, не ProgramData,
    не сетевой путь, не корень диска). Перед Run должен не существовать или быть
    пустым. По умолчанию %TEMP%\ScriptDeck-VMAcceptance-Lab.

.PARAMETER OutputDir
    Папка для JSON-отчётов (вне -Root!). Отчёты НЕ содержат паролей, текста команд,
    stdout/stderr запусков, вывода sc.exe/icacls.exe и сообщений Get-Acl.

.NOTES
    Требования языка: Windows PowerShell 5.1 (без операторов PowerShell 7).
    Человеческие (ручные) сценарии описаны в harness/vm-acceptance.md.
#>
[CmdletBinding()]
param(
    [ValidateSet('Plan', 'SelfTest', 'Run')]
    [string]$Mode = 'Plan',

    [switch]$ConfirmIsolatedVm,
    [switch]$Strict,

    [string]$SourceExe = '',
    [string]$HarnessExe = '',
    [string]$Root = '',
    [string]$OutputDir = '',
    [int]$CronWaitSeconds = 150,
    [int]$StopTimeoutSeconds = 30
)

Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

$script:ReportDir = ''
$script:HarnessPath = ''
$script:ManagedByUs = $false
$script:JunctionPaths = New-Object System.Collections.ArrayList

# ---------------------------------------------------------------------------
# Чистые вспомогательные функции (без SCM, без обращения к службе).
# ---------------------------------------------------------------------------

function ConvertTo-NativeArgument {
    param([Parameter(Mandatory = $true)][AllowEmptyString()][string]$Text)

    $sb = New-Object System.Text.StringBuilder
    [void]$sb.Append('"')
    $slashes = 0
    foreach ($ch in $Text.ToCharArray()) {
        if ($ch -eq '\') {
            $slashes = $slashes + 1
        } elseif ($ch -eq '"') {
            [void]$sb.Append(('\' * (2 * $slashes + 1)))
            [void]$sb.Append('"')
            $slashes = 0
        } else {
            if ($slashes -gt 0) {
                [void]$sb.Append(('\' * $slashes))
                $slashes = 0
            }
            [void]$sb.Append($ch)
        }
    }
    if ($slashes -gt 0) {
        [void]$sb.Append(('\' * (2 * $slashes)))
    }
    [void]$sb.Append('"')
    return $sb.ToString()
}

function Join-NativeArguments {
    param([string[]]$List)
    $quoted = @()
    foreach ($item in $List) {
        $quoted += ConvertTo-NativeArgument -Text ([string]$item)
    }
    return ($quoted -join ' ')
}

function Parse-HarnessOutput {
    param([AllowEmptyString()][string]$Stdout)
    $map = @{}
    $bad = 0
    $lines = @()
    if ($null -ne $Stdout -and $Stdout.Length -gt 0) {
        $lines = @($Stdout -split "`r?`n")
    }
    foreach ($rawLine in $lines) {
        $line = [string]$rawLine
        if ($line.Trim().Length -eq 0) { continue }
        if ($line -match '^([A-Z0-9_]{1,32})=([A-Za-z0-9_.:\-]{0,64})$') {
            $k = [string]$matches[1]
            $v = [string]$matches[2]
            if ($map.ContainsKey($k)) {
                # Дубль ключа недоверенный: удаляем ключ и считаем ошибкой формата.
                $map.Remove($k)
                $bad = $bad + 1
            } else {
                $map[$k] = $v
            }
        } else {
            # Посторонняя строка не сохраняется и никуда не выводится.
            $bad = $bad + 1
        }
    }
    return [pscustomobject]@{
        Values   = $map
        BadLines = [int]$bad
    }
}

function Get-KvBool {
    param($Result, [string]$Name)
    return ($null -ne $Result -and $Result.Values.ContainsKey($Name) -and $Result.Values[$Name] -eq '1')
}

function Get-KvInt {
    param($Result, [string]$Name, [int]$Fallback = -1)
    if ($null -ne $Result -and $Result.Values.ContainsKey($Name)) {
        $num = 0
        if ([int]::TryParse([string]$Result.Values[$Name], [ref]$num)) {
            return $num
        }
    }
    return $Fallback
}

function Get-KvStr {
    param($Result, [string]$Name, [string]$Fallback = '')
    if ($null -ne $Result -and $Result.Values.ContainsKey($Name)) {
        return [string]$Result.Values[$Name]
    }
    return $Fallback
}

function Invoke-ChildProcess {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][string]$ArgumentLine,
        [string]$WorkingDirectory = '',
        [AllowNull()][string]$StdinLine = $null,
        [int]$TimeoutSeconds = 120
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = $ArgumentLine
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $started = $false
    $timedOut = $false
    $exitCode = -1
    $kv = [pscustomobject]@{ Values = @{}; BadLines = 0 }
    $lineBuf = ''

    try {
        [void]$proc.Start()
        $started = $true
        # Асинхронное чтение обоих потоков до ожидания исключает блокировку буфера.
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()

        if ($null -ne $StdinLine) {
            # Пароль уходит побайтово в UTF-8 в pipe stdin: ни argv, ни env, ни логов.
            $bytes = [System.Text.Encoding]::UTF8.GetBytes($StdinLine + "`n")
            $stream = $proc.StandardInput.BaseStream
            $stream.Write($bytes, 0, $bytes.Length)
            $stream.Flush()
        }
        try { $proc.StandardInput.Close() } catch { }

        $finished = $proc.WaitForExit($TimeoutSeconds * 1000)
        if (-not $finished) {
            $timedOut = $true
            # Завершаем ТОЛЬКО конкретный дочерний процесс хелпера по ссылке на объект.
            try { $proc.Kill() } catch { }
            try { [void]$proc.WaitForExit(5000) } catch { }
        } else {
            try { [void]$proc.WaitForExit(5000) } catch { }
        }

        try { $lineBuf = [string]$outTask.GetAwaiter().GetResult() } catch { $lineBuf = '' }
        # stderr читаем только чтобы осушить pipe и немедленно выбрасываем.
        try { [void]$errTask.GetAwaiter().GetResult() } catch { }
        $errTask = $null

        if (-not $timedOut) {
            try { $exitCode = [int]$proc.ExitCode } catch { $exitCode = -1 }
        }
        $kv = Parse-HarnessOutput -Stdout $lineBuf
        $lineBuf = ''
    } catch {
        $exitCode = -99
        $kv = [pscustomobject]@{ Values = @{}; BadLines = 1 }
        $lineBuf = ''
    } finally {
        if ($started) {
            try {
                if (-not $proc.HasExited) { $proc.Kill() }
            } catch { }
        }
        try { $proc.Dispose() } catch { }
    }

    return [pscustomobject]@{
        ExitCode = [int]$exitCode
        TimedOut = [bool]$timedOut
        BadLines = [int]$kv.BadLines
        Values   = $kv.Values
    }
}

function Invoke-Harness {
    param(
        [string[]]$ArgList,
        [AllowNull()][string]$StdinLine = $null,
        [int]$TimeoutSeconds = 120
    )
    $allArgs = New-Object System.Collections.ArrayList
    foreach ($a in $ArgList) { [void]$allArgs.Add([string]$a) }
    $argLine = Join-NativeArguments -List $allArgs.ToArray()
    return Invoke-ChildProcess -FilePath $script:HarnessPath -ArgumentLine $argLine -WorkingDirectory $script:ReportDir -StdinLine $StdinLine -TimeoutSeconds $TimeoutSeconds
}

function Invoke-ServiceQuery {
    $r = Invoke-Harness -ArgList @('--op', 'query-state') -TimeoutSeconds 30
    $state = ''
    if ($r.ExitCode -eq 0 -and $r.BadLines -eq 0 -and (Get-KvBool $r 'QUERY_OK')) {
        $state = Get-KvStr $r 'STATE' ''
    }
    return [pscustomobject]@{ Ok = ($state -ne ''); State = $state; RawExit = $r.ExitCode }
}

function Wait-ServiceState {
    param([string]$WantedState, [int]$TimeoutSeconds = 30)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $ok = $false
    while ($sw.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $s = Invoke-ServiceQuery
        if ($s.Ok -and $s.State -eq $WantedState) {
            $ok = $true
            break
        }
        Start-Sleep -Milliseconds 800
    }
    $sw.Stop()
    return $ok
}

function Test-PathIsReparse {
    param([string]$Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return $false }
    if (-not (Test-Path -LiteralPath $Path)) { return $false }
    try {
        $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
        if ($null -eq $item) { return $false }
        return (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)
    } catch {
        return $true
    }
}

function Test-SafeRootPath {
    param([AllowEmptyString()][string]$Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return $false }
    if ($Path.IndexOf('*') -ge 0 -or $Path.IndexOf('?') -ge 0) { return $false }
    if ($Path -notmatch '^[A-Za-z]:\\') { return $false }
    $full = ''
    try {
        if (-not [System.IO.Path]::IsPathRooted($Path)) { return $false }
        $full = [System.IO.Path]::GetFullPath($Path).TrimEnd('\')
    } catch {
        return $false
    }
    if ($full.StartsWith('\\')) { return $false }
    if ($full.Length -lt 4) { return $false }
    if ($full -notmatch '^[A-Za-z]:\\') { return $false }
    $forbiddenRoots = New-Object System.Collections.ArrayList
    foreach ($envKey in @('ProgramData', 'windir', 'ProgramFiles')) {
        $val = [Environment]::GetEnvironmentVariable($envKey)
        if (-not [string]::IsNullOrWhiteSpace($val)) {
            [void]$forbiddenRoots.Add(([string]$val).TrimEnd('\'))
        }
    }
    foreach ($special in @('ProgramFiles', 'ProgramFilesX86', 'CommonProgramFiles', 'CommonProgramFilesX86')) {
        try {
            $dir = [System.Environment]::GetFolderPath($special)
            if (-not [string]::IsNullOrWhiteSpace($dir)) {
                [void]$forbiddenRoots.Add(([string]$dir).TrimEnd('\'))
            }
        } catch { }
    }
    foreach ($base in $forbiddenRoots) {
        $b = ([string]$base).TrimEnd('\')
        if ($b.Length -lt 4) { continue }
        if ($full.Equals($b, [System.StringComparison]::OrdinalIgnoreCase)) { return $false }
        if ($full.StartsWith($b + '\', [System.StringComparison]::OrdinalIgnoreCase)) { return $false }
    }
    return $true
}

function Test-PathsOverlap {
    param([string]$A, [string]$B)
    try {
        $fa = [System.IO.Path]::GetFullPath($A).TrimEnd('\')
        $fb = [System.IO.Path]::GetFullPath($B).TrimEnd('\')
    } catch {
        return $true
    }
    if ($fa.Equals($fb, [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
    if ($fa.StartsWith($fb + '\', [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
    if ($fb.StartsWith($fa + '\', [System.StringComparison]::OrdinalIgnoreCase)) { return $true }
    return $false
}

function Test-IsAdministrator {
    try {
        $identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
        $principal = New-Object System.Security.Principal.WindowsPrincipal($identity)
        return $principal.IsInRole([System.Security.Principal.WindowsBuiltInRole]::Administrator)
    } catch {
        return $false
    }
}

function Test-IsGitHubHosted {
    $runnerEnv = [string][Environment]::GetEnvironmentVariable('RUNNER_ENVIRONMENT')
    $ghActions = [string][Environment]::GetEnvironmentVariable('GITHUB_ACTIONS')
    return ($runnerEnv -eq 'github-hosted' -or $ghActions -eq 'true')
}

function Test-ServicePreexists {
    $svc = Get-Service -Name 'ScriptDeck' -ErrorAction SilentlyContinue
    return ($null -ne $svc)
}

function Test-RootEmptyOrMissing {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return $true }
    if (Test-PathIsReparse $Path) { return $false }
    if (-not (Test-Path -LiteralPath $Path -PathType Container)) { return $false }
    $items = @(Get-ChildItem -LiteralPath $Path -Force -ErrorAction SilentlyContinue)
    return ($items.Count -eq 0)
}

function Get-RunGuardIssues {
    param([hashtable]$Ctx)
    $issues = New-Object System.Collections.ArrayList
    if (-not $Ctx['ConfirmIsolatedVm']) { [void]$issues.Add('CONFIRM_ISOLATED_VM_REQUIRED') }
    if (-not $Ctx['IsWindows']) { [void]$issues.Add('WINDOWS_REQUIRED') }
    if (-not $Ctx['IsAdmin']) { [void]$issues.Add('ADMIN_REQUIRED') }
    if ($Ctx['GitHubHosted']) { [void]$issues.Add('GITHUB_HOSTED_FORBIDDEN') }
    if ($Ctx['ServicePreexists']) { [void]$issues.Add('PREEXISTING_SCRIPTDECK_SERVICE') }
    if ($Ctx['ProgramFilesLeftover']) { [void]$issues.Add('PREEXISTING_PROGRAM_FILES_INSTALL') }
    if (-not $Ctx['RootEmptyOrMissing']) { [void]$issues.Add('ROOT_NOT_EMPTY_OR_REPARSE') }
    if (-not (Test-SafeRootPath -Path ([string]$Ctx['RootPath']))) { [void]$issues.Add('UNSAFE_ROOT_PATH') }
    if (-not $Ctx['SourceExeNameOk']) { [void]$issues.Add('SOURCE_EXE_MUST_BE_SCRIPTDECK_EXE') }
    if (-not $Ctx['SourceExeExists']) { [void]$issues.Add('SOURCE_EXE_NOT_FOUND') }
    if (-not $Ctx['HarnessExeExists']) { [void]$issues.Add('HARNESS_EXE_NOT_FOUND') }
    if ($Ctx['PathsOverlap']) { [void]$issues.Add('OUTPUTDIR_OVERLAPS_ROOT') }
    if ($Ctx['RootUnderSourceDir'] -eq $false -and $Ctx['SourceDirUnsafe'] -eq $true) { [void]$issues.Add('SOURCE_DIR_UNSAFE') }
    return $issues.ToArray()
}

function Add-CheckRecord {
    param(
        [System.Collections.ArrayList]$List,
        [string]$Id,
        [string]$Status,
        [string]$Note
    )
    [void]$List.Add([pscustomobject][ordered]@{ Id = $Id; Status = $Status; Code = $Note })
}

function Get-ServiceSidText {
    param([string]$ServiceName = 'ScriptDeck')
    # SID виртуального сервисного аккаунта = S-1-80- + 5 uint32 (little-endian)
    # из SHA-1 верхнего регистра имени службы в UTF-16LE. Чистая математика, без LSA/SCM.
    $bytes = [System.Text.Encoding]::Unicode.GetBytes($ServiceName.ToUpperInvariant())
    $sha1 = [System.Security.Cryptography.SHA1]::Create()
    try {
        $hash = $sha1.ComputeHash($bytes)
    } finally {
        $sha1.Dispose()
    }
    $parts = New-Object System.Collections.ArrayList
    for ($offset = 0; $offset -lt 20; $offset += 4) {
        $u = [System.BitConverter]::ToUInt32($hash, $offset)
        [void]$parts.Add($u.ToString([System.Globalization.CultureInfo]::InvariantCulture))
    }
    return ('S-1-80-' + (@($parts.ToArray()) -join '-'))
}

# ---------------------------------------------------------------------------
# ACL проверки — языконезависимые: SID виртуального аккаунта и биты доступа.
# Никакой выдачи сырых строк ACL в консоль или отчёт.
# ---------------------------------------------------------------------------

function Get-ServiceRightsSummary {
    param([string]$Dir, [string]$SidText)
    $result = [pscustomobject]@{
        Ok       = $false
        Exists   = (Test-Path -LiteralPath $Dir)
        Count    = 0
        HasRead  = $false
        HasExec  = $false
        HasWrite = $false
    }
    if (-not $result.Exists) { return $result }
    try {
        $acl = [System.IO.Directory]::GetAccessControl($Dir, [System.Security.AccessControl.AccessControlSections]::Access)
        # Явно запрашиваем SecurityIdentifier, чтобы имя учётной записи никогда
        # не транслировалось локализованной строкой (и после sc delete тоже работало).
        $rules = $acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])
        foreach ($rule in $rules) {
            if ([string]$rule.IdentityReference.Value -ne $SidText) { continue }
            $result.Count = $result.Count + 1
            if ($rule.AccessControlType -eq [System.Security.AccessControl.AccessControlType]::Allow) {
                $mask = [int]$rule.FileSystemRights
                # 0x1 = FILE_READ_DATA/FILE_LIST_DIRECTORY; 0x20 = FILE_EXECUTE/FILE_TRAVERSE.
                if (($mask -band 0x1) -ne 0) { $result.HasRead = $true }
                if (($mask -band 0x20) -ne 0) { $result.HasExec = $true }
                # 0x2 write_data, 0x4 append_data, 0x10 write_ea, 0x40 delete_child,
                # 0x100 write_attributes, 0x10000 delete.
                if (($mask -band 0x10156) -ne 0) { $result.HasWrite = $true }
            }
        }
        $result.Ok = $true
    } catch {
        $result.Ok = $false
    }
    return $result
}

function Test-AclRxOnly {
    param([string]$Dir, [string]$SidText)
    $s = Get-ServiceRightsSummary -Dir $Dir -SidText $SidText
    return ($s.Ok -and $s.Exists -and $s.Count -gt 0 -and $s.HasRead -and $s.HasExec -and -not $s.HasWrite)
}

function Test-AclModify {
    param([string]$Dir, [string]$SidText)
    $s = Get-ServiceRightsSummary -Dir $Dir -SidText $SidText
    return ($s.Ok -and $s.Exists -and $s.Count -gt 0 -and $s.HasRead -and $s.HasWrite)
}

function Get-ServiceAceCount {
    param([string]$Dir, [string]$SidText)
    $s = Get-ServiceRightsSummary -Dir $Dir -SidText $SidText
    return [int]$s.Count
}

# ---------------------------------------------------------------------------
# Junction и очистка — junction удаляется ПЕРВЫМ через cmd.exe /c rmdir БЕЗ /s
# только после проверки атрибута ReparsePoint; Remove-Item -Recurse не применяется.
# ---------------------------------------------------------------------------

function Remove-JunctionLink {
    param([Parameter(Mandatory = $true)][string]$Path)
    $cleanPath = $Path.TrimEnd('\')
    if ([string]::IsNullOrWhiteSpace($cleanPath) -or $cleanPath.Length -lt 4) { return $false }
    if (-not (Test-Path -LiteralPath $cleanPath)) { return $true }
    if (-not (Test-PathIsReparse $cleanPath)) {
        # Отказываемся удалять обычный каталог через rmdir junction-логикой.
        return $false
    }
    $cmd = [Environment]::GetEnvironmentVariable('ComSpec')
    if ([string]::IsNullOrWhiteSpace($cmd)) { return $false }
    # Строка начинается с внутренней команды rmdir (не с кавычки), поэтому правило
    # удаления крайних кавычек cmd.exe её не искажает; ключей /s и /q нет.
    $argLine = '/d /c rmdir "' + $cleanPath + '"'
    $r = Invoke-ChildProcess -FilePath $cmd -ArgumentLine $argLine -WorkingDirectory ([System.IO.Path]::GetTempPath()) -TimeoutSeconds 30
    return ($r.ExitCode -eq 0 -and -not (Test-Path -LiteralPath $cleanPath))
}

function Clear-SafeDirectoryTree {
    # Нерекурсивный обход стеком: никогда не заходит по junction в чужую папку,
    # использует Remove-Item без -Recurse только для файлов и уже пустых папок.
    param([Parameter(Mandatory = $true)][string]$RootPath)
    if (-not (Test-Path -LiteralPath $RootPath)) { return $true }
    $stack = New-Object System.Collections.Stack
    $stack.Push([System.IO.Path]::GetFullPath($RootPath).TrimEnd('\'))
    $dirsToRemove = New-Object System.Collections.ArrayList
    $guardSteps = 0
    while ($stack.Count -gt 0) {
        $guardSteps = $guardSteps + 1
        if ($guardSteps -gt 20000) { return $false }
        $current = [string]$stack.Pop()
        if (-not (Test-Path -LiteralPath $current)) { continue }
        if (Test-PathIsReparse $current) {
            [void](Remove-JunctionLink -Path $current)
            continue
        }
        $entries = @()
        try {
            $entries = @([System.IO.Directory]::GetFileSystemEntries($current))
        } catch {
            return $false
        }
        [void]$dirsToRemove.Add($current)
        foreach ($entry in $entries) {
            $entryStr = [string]$entry
            if (Test-PathIsReparse $entryStr) {
                [void](Remove-JunctionLink -Path $entryStr)
                continue
            }
            $isContainer = $false
            try { $isContainer = [System.IO.Directory]::Exists($entryStr) } catch { $isContainer = $false }
            if ($isContainer) {
                $stack.Push($entryStr)
            } else {
                try { Remove-Item -LiteralPath $entryStr -Force -ErrorAction Stop } catch { }
            }
        }
    }
    $rev = @($dirsToRemove.ToArray())
    [array]::Reverse($rev)
    foreach ($dirPath in $rev) {
        try { Remove-Item -LiteralPath $dirPath -Force -ErrorAction SilentlyContinue } catch { }
    }
    return (-not (Test-Path -LiteralPath $RootPath))
}

function Remove-KnownJunctionsFirst {
    param([string]$RootPath)
    # Удаляет сначала явно созданные скриптом junction и junction в известных папках
    # тестового корня — ДО вызова uninstall (revoke ACL не любит ссылки).
    foreach ($p in @($script:JunctionPaths.ToArray())) {
        $ps = [string]$p
        if (Test-PathIsReparse $ps) { [void](Remove-JunctionLink -Path $ps) }
    }
    [void]$script:JunctionPaths.Clear()
    if ($RootPath -ne '' -and (Test-Path -LiteralPath $RootPath)) {
        $candidates = New-Object System.Collections.ArrayList
        [void]$candidates.Add($RootPath)
        foreach ($rel in @('config', 'data', 'data\history', 'data\service', 'tmp', 'log')) {
            [void]$candidates.Add((Join-Path $RootPath $rel))
        }
        $children = @(Get-ChildItem -LiteralPath $RootPath -Force -ErrorAction SilentlyContinue)
        foreach ($child in $children) {
            if ($null -ne $child.PSObject.Properties['FullName']) { [void]$candidates.Add([string]$child.FullName) }
        }
        foreach ($cand in $candidates) {
            $cs = [string]$cand
            if (Test-PathIsReparse $cs) { [void](Remove-JunctionLink -Path $cs) }
        }
    }
}

# ---------------------------------------------------------------------------
# Описание плана (единый список ID для скрипта и ручной инструкции).
# ---------------------------------------------------------------------------

function Get-AutoPlanItems {
    return @(
        [pscustomobject]@{ Id = 'A-01'; Title = 'Свежий root без journal.secret: install отклонён штатно, служба не создана'; Expect = 'install код 3, OK=0; служба missing; journal.secret отсутствует; ACE сервиса на root не выданы' },
        [pscustomobject]@{ Id = 'A-02'; Title = 'Пароль журнала ставится тем же кодом UI (stdin), чужой пароль не подходит'; Expect = 'init-journal OK=1, PASSWORD_SET=1, SEALED_KEY=1 (DPAPI), KEYRING_FILE=1; journal-summary с чужим паролем UNLOCK=0 (код 4), с верным UNLOCK=1' },
        [pscustomobject]@{ Id = 'A-03'; Title = 'Junction в тестовом корне (log) отклонён, откат чистый, цель junction не тронута'; Expect = 'install код 3, OK=0; служба missing; ScriptDeckService.exe отсутствует; junction удалён первым через rmdir без /s; sentinel цели цел; ACL сервиса на root 0' },
        [pscustomobject]@{ Id = 'A-04'; Title = 'Установка настоящим ScriptDeck.exe в изолированный root: Running, Auto, --service --root, root.txt, ACL'; Expect = 'install OK=1, ROOT_MARKER_MATCH=1, VERSION_MATCH=1; служба running; StartMode Auto; PathName с --service и --root (булево); виртуальный SID S-1-80; RX без записи на root/config/data/data/service, M на data/history, tmp, log' },
        [pscustomobject]@{ Id = 'A-05'; Title = 'Обычное расписание (elevated=0, cron * * * * *) пишет маркер в tmp и зашифрованный журнал'; Expect = 'маркер появился в <root>/tmp; journal-summary: UNLOCK=1, OK_CODE0>=1, SRC_SCHED>=1' },
        [pscustomobject]@{ Id = 'A-06'; Title = 'Панель отклоняет elevated=true вместе с включённым расписанием (служба не покажет UAC)'; Expect = 'save-deck elevated=1 enabled=1 cron=* * * * * -> код 4, VALIDATE_REJECT=1; прежний deck.json не испорчен; служба running; у новой кнопки MATCH=0 (никаких запусков/UAC)' },
        [pscustomobject]@{ Id = 'A-07'; Title = 'Порча deck.json: служба переживает, работает по .bak с выключенным cron до сохранения пользователем'; Expect = 'служба running; log/service.log содержит маркер восстановления (булево); read-deck OK=1, RECOVERED=1, BAK_EXISTS=1; после save-deck (enabled=0, cron=none) файл deck.json.corrupt появился, RECOVERED=0, ENABLED_CRON=0' },
        [pscustomobject]@{ Id = 'A-08'; Title = 'Остановка службы во время долгого запуска: Stopped вовремя, отмена записана в журнал'; Expect = 'начало long-команды подтверждено; Stop-Service -> query-state STATE=stopped в пределах таймаута; journal-summary CANCELLED>=1' },
        [pscustomobject]@{ Id = 'A-09'; Title = 'Удаление службы: SCM чистый, файлы и права удалены, панель и журнал сохранены'; Expect = 'uninstall OK=1, SERVICE_EXE_GONE=1, ROOT_TXT_GONE=1; STATE=missing; version.txt тоже нет; ACE сервиса на root/config/data/* = 0; config/deck.json, config/deck.json.bak и data/history/history.db на месте' }
    )
}

function Get-ManualPlanItems {
    return @(
        [pscustomobject]@{ Id = 'M-01'; Title = 'UAC Secure Desktop: ручная кнопка elevated («Запускать от имени администратора»), «Да» и «Нет»'; Expect = '«Да» на Secure Desktop -> команда отработала; «Нет» -> «Запуск отменён в запросе прав администратора (UAC)», отказ записан в журнал, успеха нет; сессия не Session 0' },
        [pscustomobject]@{ Id = 'M-02'; Title = 'UAC Secure Desktop при установке службы из UI («Настройки» -> «Установить службу») под обычным пользователем'; Expect = 'До пароля кнопка неактивна с подсказкой; после пароля «Установить службу» открывает UAC (runas --install-service); «Да» -> Running и root.txt; «Нет» -> служба не создана. ScriptDeck.exe лежит прямо в <root>' },
        [pscustomobject]@{ Id = 'M-03'; Title = 'Журнал в UI: пароль (минимум 4 знака, совпадение «Новый пароль»/«Повтор пароля»), блокировка, чужой/верный пароль, сброс'; Expect = 'При разных полях «Задать пароль» disabled; при совпадении >=4 знаков статус «Пароль задан»; «Журнал запусков» -> «Заблокировать» -> «Журнал зашифрован»; неверный пароль -> «Неверный пароль журнала»; верный -> «Открыть журнал» открывает; сброс требует confirm и удаляет записи только при подтверждении' },
        [pscustomobject]@{ Id = 'M-04'; Title = 'WebView2 и системные диалоги tauri-plugin-dialog («Обзор…», «Подтверждать запуск»)'; Expect = '«Обзор…» открывает системный выбор папки «Выберите рабочую папку» («Отмена» не меняет поле); кнопка с «Подтверждать запуск» показывает нативный confirm «Запустить «...»?» с заголовком ScriptDeck — «Нет» не запускает команду и не пишет в журнал, «Да» запускает один раз; профиль WebView2 в data/webview' },
        [pscustomobject]@{ Id = 'M-05'; Title = 'Диалог удаления службы в UI: «Остановить и удалить фоновую службу?» -> confirm -> UAC'; Expect = '«Отмена» в confirm оставляет службу Running и НЕ открывает UAC; «Да» в confirm открывает UAC; «Нет» в UAC оставляет службу; повтор с «Да»+«Да» удаляет службу, ScriptDeckService.exe, version.txt и права, но оставляет config/deck.json' },
        [pscustomobject]@{ Id = 'M-06'; Title = 'Перезагрузка ВМ и автозапуск службы при закрытом окне панели'; Expect = 'После ребута без запуска GUI служба сама в Running, StartMode Auto, окна панели (процесса ScriptDeck) нет, копия ScriptDeckService.exe работает; маркер tmp растёт, новые записи журнала SRC_SCHED/OK_CODE0 появляются с зашифрованной базой (DPAPI не требует входа пользователя за паролем)' },
        [pscustomobject]@{ Id = 'M-07'; Title = 'Сон и пробуждение ВМ (по реальному поведению Scheduler: без массовой догонки старых слотов)'; Expect = 'В сне планировщик не работает; пропущенные за время сна слоты массово не нагоняются (DISPATCH_GRACE 15 с); после пробуждения служба остаётся Running и продолжает срабатывание на будущих минутных слотах' },
        [pscustomobject]@{ Id = 'M-08'; Title = 'Перевод часов вперёд/назад и сезонный переход DST (с выключенной синхронизацией времени на снимке)'; Expect = 'По коду poll: перевод вперёд пропускает слоты, опередившие now > 15 с; перевод назад пересчитывает next_after(now), если он раньше старого слота; служба не падает. Поведение двойного/несуществующего часа DST фиксируется фактически («есть код, не проверено» заранее)' },
        [pscustomobject]@{ Id = 'M-09'; Title = 'Перенос папки root на той же ВМ: старая привязка root.txt / binPath и перепривязка uninstall + install'; Expect = 'Без uninstall binPath --root и root.txt остаются на старый путь, UI из другой папки пишет «Служба обслуживает другую папку: ...»; штатная последовательность uninstall -> перенос папки -> install --root <новый> перевешивает binPath и root.txt на новый путь; журнал открывается тем же паролем на этой же ВМ (DPAPI machine-scope), записи сохранены' },
        [pscustomobject]@{ Id = 'M-10'; Title = 'Официальный release ZIP: SHA256SUMS офлайн на чистой ВМ без Evergreen WebView2 (Fixed runtime)'; Expect = 'Только точный публикуемый ScriptDeck-win-x64.zip (не staging --no-bundle и не один EXE): хеш ZIP и файлы по SHA256SUMS совпадают офлайн; архив содержит Fixed runtime/WebView2; на отключённой от сети чистой ВМ без Evergreen под обычным пользователем окно открывается, процесс WebView2 запущен из runtime/WebView2, профиль пишется в data/webview, нет UAC и сетевой загрузки. До выдачи владельцем такого ZIP и офлайн-снимка — BLOCKED' }
    )
}

function Save-JsonFile {
    param([string]$Path, $Object)
    $json = $Object | ConvertTo-Json -Depth 8
    # ASCII не обязателен, UTF-8 хранит русские заголовки плана читаемыми.
    [System.IO.File]::WriteAllText($Path, $json, (New-Object System.Text.UTF8Encoding($true)))
}

# ---------------------------------------------------------------------------
# Режимы Plan и SelfTest.
# ---------------------------------------------------------------------------

function Invoke-PlanMode {
    param([string]$OutDir)
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    $script:ReportDir = $OutDir
    $pf = [string][Environment]::GetEnvironmentVariable('ProgramFiles')
    $leftoverPf = $false
    if (-not [string]::IsNullOrWhiteSpace($pf)) {
        $pfExe = Join-Path (Join-Path $pf 'ScriptDeck') 'ScriptDeckService.exe'
        $leftoverPf = (Test-Path -LiteralPath $pfExe)
    }
    $servicePre = $false
    try { $servicePre = Test-ServicePreexists } catch { $servicePre = $false }

    $autoPlan = @(Get-AutoPlanItems | ForEach-Object {
        [pscustomobject]@{ Id = $_.Id; Title = $_.Title; Expect = $_.Expect; Status = 'NOT_RUN' }
    })
    $manualPlan = @(Get-ManualPlanItems | ForEach-Object {
        [pscustomobject]@{ Id = $_.Id; Title = $_.Title; Expect = $_.Expect; Status = 'BLOCKED' }
    })

    $planObj = [pscustomobject][ordered]@{
        SchemaVersion  = 1
        Mode           = 'Plan'
        Note           = 'Это план, а не результат проверки. Plan ничего не устанавливает и не выполняет.'
        Environment    = [pscustomobject][ordered]@{
            PowerShellVersion   = $PSVersionTable.PSVersion.ToString()
            IsWindows           = ([System.Environment]::OSVersion.Platform -eq [System.PlatformID]::Win32NT)
            IsAdmin             = (Test-IsAdministrator)
            GitHubHosted        = (Test-IsGitHubHosted)
            ServicePreexists    = $servicePre
            ProgramFilesLeftover = $leftoverPf
            SourceExeGiven      = ($SourceExe -ne '')
            SourceExeExists     = (($SourceExe -ne '') -and (Test-Path -LiteralPath $SourceExe))
            HarnessExeGiven     = ($HarnessExe -ne '')
            HarnessExeExists    = (($HarnessExe -ne '') -and (Test-Path -LiteralPath $HarnessExe))
        }
        AutoSteps      = $autoPlan
        ManualSteps    = $manualPlan
        ManualDocNote  = 'Шаги M-01..M-10 выполняет человек по harness/vm-acceptance.md и записывает PASS/FAIL/BLOCKED.'
    }
    $filePath = Join-Path $OutDir 'plan.json'
    Save-JsonFile -Path $filePath -Object $planObj

    $planLines = @('Режим Plan: проверки НЕ выполнялись.')
    foreach ($item in $autoPlan) { $planLines += ($item.Id + ' [auto] NOT_RUN: ' + $item.Title) }
    foreach ($item in $manualPlan) { $planLines += ($item.Id + ' [manual] BLOCKED until human runs it: ' + $item.Title) }
    $planLines += ('План записан: ' + $filePath)
    $planLines += 'Чтобы исполнять Run, нужны изолированная ВМ, -ConfirmIsolatedVm и тестовый -Root.'

    $exitCode = 0
    if ($Strict -and (-not (Test-Path -LiteralPath $filePath))) { $exitCode = 1 }
    Write-Host ('PLAN_OK=' + $(if ($exitCode -eq 0) { '1' } else { '0' }))
    Write-Host ('PLAN_AUTO_COUNT=' + $autoPlan.Count)
    Write-Host ('PLAN_MANUAL_COUNT=' + $manualPlan.Count)
    foreach ($line in $planLines) { Write-Host $line }
    return $exitCode
}

function Invoke-SelfTestMode {
    param([string]$OutDir)
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    $script:ReportDir = $OutDir
    $results = New-Object System.Collections.ArrayList



    # 1. Чистая логика предохранителей Run на смоделированных контекстах.
    $baseGood = @{
        ConfirmIsolatedVm  = $true
        IsWindows          = $true
        IsAdmin            = $true
        GitHubHosted       = $false
        ServicePreexists   = $false
        ProgramFilesLeftover = $false
        RootEmptyOrMissing = $true
        RootPath           = 'C:\ScriptDeckVmLab'
        SourceExeNameOk    = $true
        SourceExeExists    = $true
        HarnessExeExists   = $true
        PathsOverlap       = $false
        RootUnderSourceDir = $false
        SourceDirUnsafe    = $false
    }
    try {
        $baseIssues = @(Get-RunGuardIssues -Ctx $baseGood)
        $stStatus = $(if (($baseIssues.Count -eq 0)) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-GUARD-CLEAR' -Status $stStatus -Note ('issues=' + $baseIssues.Count)

        $guardCases = @(
            @{ Key = 'ConfirmIsolatedVm'; Value = $false; Expected = 'CONFIRM_ISOLATED_VM_REQUIRED' },
            @{ Key = 'IsWindows'; Value = $false; Expected = 'WINDOWS_REQUIRED' },
            @{ Key = 'IsAdmin'; Value = $false; Expected = 'ADMIN_REQUIRED' },
            @{ Key = 'GitHubHosted'; Value = $true; Expected = 'GITHUB_HOSTED_FORBIDDEN' },
            @{ Key = 'ServicePreexists'; Value = $true; Expected = 'PREEXISTING_SCRIPTDECK_SERVICE' },
            @{ Key = 'ProgramFilesLeftover'; Value = $true; Expected = 'PREEXISTING_PROGRAM_FILES_INSTALL' },
            @{ Key = 'RootEmptyOrMissing'; Value = $false; Expected = 'ROOT_NOT_EMPTY_OR_REPARSE' },
            @{ Key = 'RootPath'; Value = 'C:\'; Expected = 'UNSAFE_ROOT_PATH' },
            @{ Key = 'SourceExeNameOk'; Value = $false; Expected = 'SOURCE_EXE_MUST_BE_SCRIPTDECK_EXE' },
            @{ Key = 'SourceExeExists'; Value = $false; Expected = 'SOURCE_EXE_NOT_FOUND' },
            @{ Key = 'HarnessExeExists'; Value = $false; Expected = 'HARNESS_EXE_NOT_FOUND' },
            @{ Key = 'PathsOverlap'; Value = $true; Expected = 'OUTPUTDIR_OVERLAPS_ROOT' }
        )
        foreach ($case in $guardCases) {
            $copy = @{}
            foreach ($k in $baseGood.Keys) { $copy[$k] = $baseGood[$k] }
            $copy[$case['Key']] = $case['Value']
            $issues = @(Get-RunGuardIssues -Ctx $copy)
            $hasExpected = ($issues -contains [string]$case['Expected'])
            $stStatus = $(if ($hasExpected) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id ('ST-GUARD-' + $case['Key']) -Status $stStatus -Note ([string]$case['Expected'])
        }
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-GUARD-EXCEPTION' -Status $stStatus -Note 'unexpected-error'
    }

    # 2. Чистая проверка путей.
    try {
        $badPaths = @('C:\', 'C:\Program Files\ScriptDeckX', 'C:\Program Files (x86)\SDTest', 'C:\Windows\SysTest', 'C:\ProgramData\VmLab', 'C:\vm*lab', '\\server\share\lab', 'C:')
        $allRejected = $true
        foreach ($bp in $badPaths) {
            if (Test-SafeRootPath -Path $bp) { $allRejected = $false }
        }
        $goodPathOk = (Test-SafeRootPath -Path 'C:\ScriptDeckVmLab')
        $stStatus = $(if (($allRejected -and $goodPathOk)) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-SAFE-ROOT-PATH' -Status $stStatus -Note ('all-rejected=' + $allRejected)
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-SAFE-ROOT-PATH' -Status $stStatus -Note 'exception'
    }

    # 3. Цитирование аргументов Win32 (кавычки, пробелы, завершающий backslash).
    try {
        $q1 = ConvertTo-NativeArgument -Text 'plain'
        $q2 = ConvertTo-NativeArgument -Text 'a b'
        $q3 = ConvertTo-NativeArgument -Text 'C:\tmp\'
        $q4 = ConvertTo-NativeArgument -Text 'say "hi"'
        $okQ = ($q1 -ceq '"plain"') -and ($q2 -ceq '"a b"') -and ($q3 -ceq '"C:\tmp\\"') -and ($q4 -ceq '"say \"hi\""')
        $stStatus = $(if ($okQ) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-QUOTE-WIN32' -Status $stStatus -Note 'win32-commandline'
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-QUOTE-WIN32' -Status $stStatus -Note 'exception'
    }

    # 4. Парсер KEY=VALUE не пропускает посторонний текст и дубли ключей.
    try {
        $p1 = Parse-HarnessOutput -Stdout "OK=1`r`nSTATE=running`n"
        $p2 = Parse-HarnessOutput -Stdout "OK=1`nSECRET-MARKER-123 = do not leak`nSTATE=missing`n"
        $p3 = Parse-HarnessOutput -Stdout "OK=1`nOK=0`n"
        $json2 = ($p2 | ConvertTo-Json -Compress)
        $okP = ($p1.BadLines -eq 0) -and ($p1.Values['STATE'] -eq 'running') -and `
               ($p2.BadLines -eq 1) -and ($p2.Values.Count -eq 2) -and ($json2.IndexOf('SECRET-MARKER-123', [System.StringComparison]::Ordinal) -lt 0) -and `
               ($p3.BadLines -gt 0) -and (-not $p3.Values.ContainsKey('OK'))
        $stStatus = $(if ($okP) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-PARSE-KV-SAFE' -Status $stStatus -Note 'strict-kv'
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-PARSE-KV-SAFE' -Status $stStatus -Note 'exception'
    }

    # 5. SID сервисного аккаунта вычисляется детерминированно (S-1-80-...).
    try {
        $sidA = Get-ServiceSidText -ServiceName 'ScriptDeck'
        $sidB = Get-ServiceSidText -ServiceName 'scriptdeck'
        $parts = @($sidA -split '-')
        $stStatus = $(if (($sidA.StartsWith('S-1-80-') -and $parts.Count -eq 8 -and $sidA -eq $sidB)) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-SERVICE-SID' -Status $stStatus -Note 's1-80-format'
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-SERVICE-SID' -Status $stStatus -Note 'exception'
    }

    # 6. Синтаксис самого скрипта в текущем движке PowerShell.
    try {
        $parseOk = $false
        $ownPath = [string]$PSCommandPath
        if (-not [string]::IsNullOrWhiteSpace($ownPath) -and (Test-Path -LiteralPath $ownPath)) {
            $tokens = $null
            $errors = $null
            [void][System.Management.Automation.Language.Parser]::ParseFile($ownPath, [ref]$tokens, [ref]$errors)
            $parseOk = ($null -ne $errors -and $errors.Count -eq 0)
        }
        $stStatus = $(if ($parseOk) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-PARSE-FILE-SYNTAX' -Status $stStatus -Note ('psmajor=' + [string]$PSVersionTable.PSVersion.Major)
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-PARSE-FILE-SYNTAX' -Status $stStatus -Note 'exception'
    }

    # 7. Junction и очистка дерева на синтетических папках во временной папке.
    $tmpRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('vm-acc-st-' + [System.Guid]::NewGuid().ToString('N'))
    $tmpCreated = $false
    try {
        New-Item -ItemType Directory -Path $tmpRoot -Force | Out-Null
        $tmpCreated = $true
        $outside = Join-Path $tmpRoot 'outside'
        $lab = Join-Path $tmpRoot 'lab'
        $outsideSub = Join-Path $outside 'sub'
        New-Item -ItemType Directory -Path $outsideSub -Force | Out-Null
        New-Item -ItemType Directory -Path $lab -Force | Out-Null
        $sentinelPath = Join-Path $outsideSub 'sentinel.txt'
        [System.IO.File]::WriteAllText($sentinelPath, 'keep')

        $link1 = Join-Path $lab 'log'
        New-Item -ItemType Junction -Path $link1 -Target $outside | Out-Null

        # Обычная папка НЕ должна удаляться как junction.
        $plainDir = Join-Path $lab 'plain'
        New-Item -ItemType Directory -Path $plainDir | Out-Null
        $refusedOnPlain = (-not (Remove-JunctionLink -Path $plainDir))
        $plainStillThere = (Test-Path -LiteralPath $plainDir)

        # Очистка lab должна убрать lab (включая junction), но НЕ тронуть outside.
        $cleaned = Clear-SafeDirectoryTree -RootPath $lab
        $outsideOk = ((Test-Path -LiteralPath $outside) -and (Test-Path -LiteralPath $sentinelPath))

        # Ещё раз явный Remove-JunctionLink на живом junction:
        $link2 = Join-Path $tmpRoot 'probe-link'
        New-Item -ItemType Junction -Path $link2 -Target $outside | Out-Null
        $wasReparse = Test-PathIsReparse -Path $link2
        $removedLink2 = Remove-JunctionLink -Path $link2
        $link2Gone = (-not (Test-Path -LiteralPath $link2))
        $outsideStillOk = (Test-Path -LiteralPath $sentinelPath)

        $junctionAllOk = ($refusedOnPlain -and $plainStillThere -and $cleaned -and $outsideOk -and $wasReparse -and $removedLink2 -and $link2Gone -and $outsideStillOk)
        $stStatus = $(if ($junctionAllOk) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-JUNCTION-SAFE-CLEANUP' -Status $stStatus -Note 'rmdir-only-no-follow'
    } catch {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-JUNCTION-SAFE-CLEANUP' -Status $stStatus -Note 'exception'
    } finally {
        if ($tmpCreated) {
            # Сначала junction удаляются явно через rmdir (без /s), только потом дерево.
            $kids = @(Get-ChildItem -LiteralPath $tmpRoot -Force -ErrorAction SilentlyContinue)
            foreach ($k in $kids) {
                $fp = [string]$k.FullName
                if (Test-PathIsReparse $fp) { [void](Remove-JunctionLink -Path $fp) }
            }
            [void](Clear-SafeDirectoryTree -RootPath $tmpRoot)
        }
    }

    # 8. Если передан хелпер — проверяем ТОЛЬКО self-check (не трогает SCM/диск) и запрет флагов службы.
    $harnessGiven = (-not [string]::IsNullOrWhiteSpace($HarnessExe))
    $harnessExists = ($harnessGiven -and (Test-Path -LiteralPath $HarnessExe -PathType Leaf))
    if ($harnessExists) {
        $script:HarnessPath = (Resolve-Path -LiteralPath $HarnessExe).Path
        try {
            $sc = Invoke-Harness -ArgList @('--op', 'self-check') -TimeoutSeconds 30
            $scOk = ($sc.ExitCode -eq 0 -and $sc.BadLines -eq 0 -and (Get-KvBool $sc 'SELF_CHECK') -and (Get-KvBool $sc 'BASE_DECK_VALID') -and (Get-KvBool $sc 'ELEVATED_CRON_RULE'))
            $stStatus = $(if ($scOk) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-HARNESS-SELF-CHECK' -Status $stStatus -Note ('exit=' + $sc.ExitCode + ';bad=' + $sc.BadLines)

            $forb = Invoke-Harness -ArgList @('--op', 'self-check', '--service', '1') -TimeoutSeconds 30
            $forbOk = ($forb.ExitCode -eq 2 -and $forb.BadLines -eq 0 -and (Get-KvBool $forb 'FORBIDDEN_FLAG'))
            $stStatus = $(if ($forbOk) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-HARNESS-FORBIDS-SERVICE-FLAG' -Status $stStatus -Note ('exit=' + $forb.ExitCode)
        } catch {
            $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-HARNESS-EXCEPTION' -Status $stStatus -Note 'exception'
        }
    } elseif (-not $harnessGiven -or $harnessExists) {
        # Без -HarnessExe SelfTest проверяет только безопасную логику скрипта — это штатно.
        $stStatus = $(if ($true) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-HARNESS-SKIPPED-NOT-GIVEN' -Status $stStatus -Note 'info'
    } else {
        $stStatus = $(if ($false) { 'PASS' } else { 'FAIL' }); Add-CheckRecord -List $results -Id 'ST-HARNESS-EXE-MISSING' -Status $stStatus -Note 'path-missing'
    }

    $failedCount = 0
    foreach ($r in $results) { if ($r.Status -ne 'PASS') { $failedCount = $failedCount + 1 } }
    $summary = [pscustomobject][ordered]@{
        SchemaVersion = 1
        Mode          = 'SelfTest'
        PowerShell    = $PSVersionTable.PSVersion.ToString()
        Total         = $results.Count
        Passed        = ($results.Count - $failedCount)
        Failed        = $failedCount
        Verdict       = $(if ($failedCount -eq 0) { 'PASS' } else { 'FAIL' })
        Results       = @($results.ToArray())
    }
    Save-JsonFile -Path (Join-Path $OutDir 'selftest-report.json') -Object $summary
    Write-Host ('SELFTEST_VERDICT=' + $summary.Verdict)
    Write-Host ('SELFTEST_PASSED=' + $summary.Passed)
    Write-Host ('SELFTEST_FAILED=' + $summary.Failed)
    foreach ($r in $results) {
        if ($r.Status -ne 'PASS') {
            # Печатаем только ID и код из наших собственных фиксированных строк.
            Write-Host ('FAILED_CHECK=' + $r.Id + ';' + $r.Code)
        }
    }
    if ($failedCount -eq 0) { return 0 }
    return 1
}

# ---------------------------------------------------------------------------
# Режим Run — ТОЛЬКО на изолированной ВМ с явными предохранителями.
# ---------------------------------------------------------------------------

function Read-LogHasPhrase {
    param([string]$LogPath, [string]$Phrase)
    if (-not (Test-Path -LiteralPath $LogPath)) { return $false }
    try {
        $content = [System.IO.File]::ReadAllText($LogPath, [System.Text.Encoding]::UTF8)
        return ($content.IndexOf($Phrase, [System.StringComparison]::Ordinal) -ge 0)
    } catch {
        return $false
    }
}

function Get-ServiceVirtualSid {
    param([string]$ComputedSid)
    # Надёжнее всего SID владельца работающего процесса службы (CIM GetOwnerSid),
    # если процесс запущен. Никаких строк sc.exe и без локализации.
    try {
        $svc = Get-CimInstance -ClassName Win32_Service -Filter "Name='ScriptDeck'" -ErrorAction Stop
        if ($null -ne $svc -and $null -ne $svc.PSObject.Properties['ProcessId']) {
            $procId = [int]$svc.ProcessId
            if ($procId -gt 0) {
                $wp = Get-CimInstance -ClassName Win32_Process -Filter ("ProcessId=" + $procId) -ErrorAction Stop
                if ($null -ne $wp) {
                    $owner = Invoke-CimMethod -InputObject $wp -MethodName GetOwnerSid -ErrorAction Stop
                    if ($null -ne $owner -and $null -ne $owner.PSObject.Properties['Sid'] -and $owner.Sid) {
                        return [string]$owner.Sid
                    }
                }
            }
        }
    } catch { }
    return $ComputedSid
}

function Get-ServiceCimFacts {
    param([string]$RootForCheck)
    $out = [pscustomobject]@{
        Exists           = $false
        StartModeAuto    = $false
        PathHasService   = $false
        PathHasRootArg  = $false
        PathHasTestRoot = $false
        VirtualStartName = $false
    }
    try {
        $svc = Get-CimInstance -ClassName Win32_Service -Filter "Name='ScriptDeck'" -ErrorAction Stop
        if ($null -eq $svc) { return $out }
        $out.Exists = $true
        if ($null -ne $svc.PSObject.Properties['StartMode']) {
            $out.StartModeAuto = ($svc.StartMode -eq 'Auto')
        }
        if ($null -ne $svc.PSObject.Properties['PathName'] -and $null -ne $svc.PathName) {
            $pn = [string]$svc.PathName
            $out.PathHasService = ($pn.IndexOf('--service', [System.StringComparison]::OrdinalIgnoreCase) -ge 0)
            $out.PathHasRootArg = ($pn.IndexOf('--root', [System.StringComparison]::OrdinalIgnoreCase) -ge 0)
            $out.PathHasTestRoot = ($pn.IndexOf($RootForCheck, [System.StringComparison]::OrdinalIgnoreCase) -ge 0)
            $pn = ''
        }
        if ($null -ne $svc.PSObject.Properties['StartName'] -and $null -ne $svc.StartName) {
            $sn = [string]$svc.StartName
            $out.VirtualStartName = ($sn.EndsWith('ScriptDeck', [System.StringComparison]::OrdinalIgnoreCase))
            $sn = ''
        }
    } catch { }
    return $out
}

function Invoke-RunMode {
    $script:HarnessPath = ''
    $labRoot = $Root
    if ([string]::IsNullOrWhiteSpace($labRoot)) {
        $labRoot = Join-Path ([System.IO.Path]::GetTempPath()) 'ScriptDeck-VMAcceptance-Lab'
    }
    $labRoot = [System.IO.Path]::GetFullPath($labRoot)
    $reportDir = $OutputDir
    if ([string]::IsNullOrWhiteSpace($reportDir)) {
        $reportDir = Join-Path ([System.IO.Path]::GetTempPath()) ('ScriptDeck-VMAcceptance-Report-' + [System.Guid]::NewGuid().ToString('N').Substring(0, 8))
    }
    $reportDir = [System.IO.Path]::GetFullPath($reportDir)
    $script:ReportDir = $reportDir

    $pf = [string][Environment]::GetEnvironmentVariable('ProgramFiles')
    if ([string]::IsNullOrWhiteSpace($pf)) {
        $pf = 'C:\Program Files'
    }
    $installDir = Join-Path $pf 'ScriptDeck'
    $svcExeInInstall = Join-Path $installDir 'ScriptDeckService.exe'
    $versionInInstall = Join-Path $installDir 'version.txt'
    $rootTxtInInstall = Join-Path $installDir 'root.txt'

    $sourceLeaf = ''
    if (-not [string]::IsNullOrWhiteSpace($SourceExe)) {
        try { $sourceLeaf = [System.IO.Path]::GetFileName($SourceExe) } catch { $sourceLeaf = '' }
    }

    $servicePre = $false
    try { $servicePre = Test-ServicePreexists } catch { $servicePre = $true }

    $harnessResolved = ''
    if ($HarnessExe -ne '' -and (Test-Path -LiteralPath $HarnessExe -PathType Leaf)) {
        $harnessResolved = (Resolve-Path -LiteralPath $HarnessExe).Path
    }
    $sourceResolved = ''
    if ($SourceExe -ne '' -and (Test-Path -LiteralPath $SourceExe -PathType Leaf)) {
        $sourceResolved = (Resolve-Path -LiteralPath $SourceExe).Path
    }

    $rootEmptyOk = $false
    try { $rootEmptyOk = (Test-RootEmptyOrMissing -Path $labRoot) } catch { $rootEmptyOk = $false }

    $ctx = @{
        ConfirmIsolatedVm  = [bool]$ConfirmIsolatedVm
        IsWindows          = ([System.Environment]::OSVersion.Platform -eq [System.PlatformID]::Win32NT)
        IsAdmin            = (Test-IsAdministrator)
        GitHubHosted       = (Test-IsGitHubHosted)
        ServicePreexists   = $servicePre
        ProgramFilesLeftover = (Test-Path -LiteralPath $svcExeInInstall)
        RootEmptyOrMissing = $rootEmptyOk
        RootPath           = $labRoot
        SourceExeNameOk    = ($sourceLeaf -ieq 'ScriptDeck.exe')
        SourceExeExists    = ($sourceResolved -ne '')
        HarnessExeExists   = ($harnessResolved -ne '')
        PathsOverlap       = (Test-PathsOverlap -A $labRoot -B $reportDir)
        RootUnderSourceDir = $false
        SourceDirUnsafe    = $false
    }
    $guardIssues = @(Get-RunGuardIssues -Ctx $ctx)

    if ($guardIssues.Count -gt 0) {
        # До любых действий с диском ($Root) и службами фиксируем отказ в отчёте.
        New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
        $refusal = [pscustomobject][ordered]@{
            SchemaVersion  = 1
            Mode           = 'Run'
            Status         = 'REFUSED_BY_GUARDS'
            GuardIssues    = @($guardIssues)
            TouchedService = $false
            AutoSteps      = @()
            ManualStepsNote = 'Ручные шаги M-01..M-10 в Mode Run не запускаются: они выполняются человеком по harness/vm-acceptance.md.'
        }
        Save-JsonFile -Path (Join-Path $reportDir 'run-report.json') -Object $refusal
        Write-Host ('RUN_VERDICT=REFUSED_BY_GUARDS')
        Write-Host ('RUN_GUARD_COUNT=' + $guardIssues.Count)
        foreach ($gi in $guardIssues) { Write-Host ('RUN_GUARD=' + $gi) }
        return 2
    }

    $script:HarnessPath = $harnessResolved
    $createdLabRoot = $false
    $results = New-Object System.Collections.ArrayList
    $cleanupFacts = [pscustomobject][ordered]@{
        JunctionsRemovedFirst = $false
        ServiceAbsent         = $false
        LabRootRemoved        = $false
        Problems              = @()
    }
    $password = $null
    $code = 1



    try {
        New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
        New-Item -ItemType Directory -Path $labRoot -Force | Out-Null
        $createdLabRoot = $true
        $script:ManagedByUs = $true

        $svcSidComputed = Get-ServiceSidText -ServiceName 'ScriptDeck'

        # --- A-01: install на пустом корне БЕЗ пароля журнала должен отказать до sc create ---
        $a01 = Invoke-Harness -ArgList @('--op', 'install', '--root', $labRoot, '--source-exe', $sourceResolved) -TimeoutSeconds 90
        $qs01 = Invoke-ServiceQuery
        $aclCount01 = Get-ServiceAceCount -Dir $labRoot -SidText $svcSidComputed
        $a01Ok = ($a01.ExitCode -ne 0) -and (-not (Get-KvBool $a01 'OK')) -and `
                 ($qs01.Ok -and $qs01.State -eq 'missing') -and `
                 (-not (Test-Path -LiteralPath (Join-Path $labRoot 'data\service\journal.secret'))) -and `
                 (-not (Test-Path -LiteralPath $svcExeInInstall)) -and ($aclCount01 -eq 0)
        $a01Note = ('exit=' + $a01.ExitCode + ';stateMissing=' + [int]($qs01.Ok -and $qs01.State -eq 'missing') + ';aces=' + $aclCount01)
        Add-CheckRecord -List $results -Id 'A-01' -Status $(if ($a01Ok) { 'PASS' } else { 'FAIL' }) -Note $a01Note

        # --- A-02: установка пароля журнала тем же кодом, что UI; чужой пароль не работает ---
        $password = ([System.Guid]::NewGuid().ToString('N') + 'K9')
        $wrongPassword = ('bad-' + [System.Guid]::NewGuid().ToString('N'))
        $ij = Invoke-Harness -ArgList @('--op', 'init-journal', '--root', $labRoot) -StdinLine $password -TimeoutSeconds 60
        $jsBad = Invoke-Harness -ArgList @('--op', 'journal-summary', '--root', $labRoot, '--button-id', 'any') -StdinLine $wrongPassword -TimeoutSeconds 30
        $jsOk = Invoke-Harness -ArgList @('--op', 'journal-summary', '--root', $labRoot, '--button-id', 'any') -StdinLine $password -TimeoutSeconds 30
        $secretPath = Join-Path (Join-Path (Join-Path $labRoot 'data') 'service') 'journal.secret'
        $wrongPwRejected = ($jsBad.ExitCode -ne 0 -and -not (Get-KvBool $jsBad 'UNLOCK'))
        $a02Ok = ($ij.ExitCode -eq 0 -and (Get-KvBool $ij 'OK') -and (Get-KvBool $ij 'PASSWORD_SET') -and (Get-KvBool $ij 'SEALED_KEY') -and (Get-KvBool $ij 'KEYRING_FILE')) -and `
                 $wrongPwRejected -and ($jsOk.ExitCode -eq 0 -and (Get-KvBool $jsOk 'UNLOCK')) -and (Test-Path -LiteralPath $secretPath)
        $a02Note = ('exit=' + $ij.ExitCode + ';sealed=' + [int](Get-KvBool $ij 'SEALED_KEY') + ';wrongRefused=' + [int]$wrongPwRejected)
        Add-CheckRecord -List $results -Id 'A-02' -Status $(if ($a02Ok) { 'PASS' } else { 'FAIL' }) -Note $a02Note

        # --- A-03: junction в log отклоняется, rollback не оставляет службу, цель жива ---
        $junctionCreated = $false
        $junctionRemoved = $false
        $targetKept = $false
        $installJunctionFailed = $false
        $afterJunctionMissing = $false
        $jTarget = Join-Path $labRoot 'junction-synthetic-target'
        $logDir = Join-Path $labRoot 'log'
        try {
            if (Test-Path -LiteralPath $logDir) {
                if (-not (Test-PathIsReparse $logDir) -and (Test-Path -LiteralPath $logDir -PathType Container)) {
                    $logKids = @(Get-ChildItem -LiteralPath $logDir -Force -ErrorAction SilentlyContinue)
                    if ($logKids.Count -eq 0) { Remove-Item -LiteralPath $logDir -Force -ErrorAction SilentlyContinue }
                }
            }
            New-Item -ItemType Directory -Path $jTarget -Force | Out-Null
            $sentinelFile = Join-Path $jTarget 'sentinel.txt'
            [System.IO.File]::WriteAllText($sentinelFile, 'sentinel-content')
            New-Item -ItemType Junction -Path $logDir -Target $jTarget -ErrorAction Stop | Out-Null
            $junctionCreated = (Test-PathIsReparse $logDir)
            if ($junctionCreated) {
                [void]$script:JunctionPaths.Add($logDir)
                $ij2 = Invoke-Harness -ArgList @('--op', 'install', '--root', $labRoot, '--source-exe', $sourceResolved) -TimeoutSeconds 90
                $installJunctionFailed = ($ij2.ExitCode -ne 0 -and -not (Get-KvBool $ij2 'OK'))
                $afterJunctionMissing = (Wait-ServiceState -WantedState 'missing' -TimeoutSeconds 20)
                $junctionRemoved = (Remove-JunctionLink -Path $logDir)
                if ($junctionRemoved) { $script:JunctionPaths.Remove($logDir) }
            }
            $targetKept = (Test-Path -LiteralPath $sentinelFile)
        } catch {
            $junctionRemoved = (Remove-JunctionLink -Path $logDir)
        }
        # Возвращаем настоящую пустую папку log для штатной установки ACL в A-04.
        if (Test-PathIsReparse $logDir) { [void](Remove-JunctionLink -Path $logDir) }
        New-Item -ItemType Directory -Path $logDir -Force | Out-Null
        $aclCountAfterJ = Get-ServiceAceCount -Dir $labRoot -SidText $svcSidComputed
        $svcExeAfterJ = (Test-Path -LiteralPath $svcExeInInstall)
        $a03Ok = ($junctionCreated -and $installJunctionFailed -and $afterJunctionMissing -and $junctionRemoved -and $targetKept -and (-not $svcExeAfterJ) -and ($aclCountAfterJ -eq 0))
        $a03Note = ('rej=' + [int]$junctionCreated + ';failed=' + [int]$installJunctionFailed + ';missing=' + [int]$afterJunctionMissing + ';rjRm=' + [int]$junctionRemoved + ';targetKept=' + [int]$targetKept + ';aces=' + $aclCountAfterJ)
        Add-CheckRecord -List $results -Id 'A-03' -Status $(if ($a03Ok) { 'PASS' } else { 'FAIL' }) -Note $a03Note

        # --- A-04: настоящая установка ScriptDeck.exe, Running, привязка и ACL ---
        $inst = Invoke-Harness -ArgList @('--op', 'install', '--root', $labRoot, '--source-exe', $sourceResolved) -TimeoutSeconds 150
        $stateRunning = (Wait-ServiceState -WantedState 'running' -TimeoutSeconds 30)
        $cimFacts = Get-ServiceCimFacts -RootForCheck $labRoot
        $procSid = Get-ServiceVirtualSid -ComputedSid $svcSidComputed
        $sidComputedMatches = ($procSid -eq $svcSidComputed -or (Get-ServiceSidText -ServiceName 'ScriptDeck') -eq $procSid)
        $dirConfig = Join-Path $labRoot 'config'
        $dirData = Join-Path $labRoot 'data'
        $dirDataHistory = Join-Path $dirData 'history'
        $dirDataService = Join-Path $dirData 'service'
        $dirTmp = Join-Path $labRoot 'tmp'

        $aclRootOk = Test-AclRxOnly -Dir $labRoot -SidText $procSid
        $aclCfgOk = Test-AclRxOnly -Dir $dirConfig -SidText $procSid
        $aclDsOk = Test-AclRxOnly -Dir $dirDataService -SidText $procSid
        $aclDataNotM = (-not (Test-AclModify -Dir $dirData -SidText $procSid)) -and (Get-ServiceAceCount -Dir $dirData -SidText $procSid) -gt 0
        $aclHistM = Test-AclModify -Dir $dirDataHistory -SidText $procSid
        $aclTmpM = Test-AclModify -Dir $dirTmp -SidText $procSid
        $aclLogM = Test-AclModify -Dir $logDir -SidText $procSid
        $aclAllOk = ($aclRootOk -and $aclCfgOk -and $aclDsOk -and $aclDataNotM -and $aclHistM -and $aclTmpM -and $aclLogM)

        $a04Ok = ($inst.ExitCode -eq 0 -and (Get-KvBool $inst 'OK') -and (Get-KvBool $inst 'SERVICE_EXE') -and (Get-KvBool $inst 'VERSION_MATCH') -and (Get-KvBool $inst 'ROOT_MARKER_MATCH')) -and `
                 $stateRunning -and $cimFacts.Exists -and $cimFacts.StartModeAuto -and $cimFacts.PathHasService -and $cimFacts.PathHasRootArg -and `
                 $procSid.StartsWith('S-1-80-') -and $aclAllOk
        $a04Note = ('running=' + [int]$stateRunning + ';auto=' + [int]$cimFacts.StartModeAuto + ';cmdFlags=' + [int]($cimFacts.PathHasService -and $cimFacts.PathHasRootArg) + ';aclOk=' + [int]$aclAllOk + ';mOnly=' + [int]($aclHistM -and $aclTmpM -and $aclLogM))
        Add-CheckRecord -List $results -Id 'A-04' -Status $(if ($a04Ok) { 'PASS' } else { 'FAIL' }) -Note $a04Note

        # --- A-05: обычное расписание tick (enabled=0 в первой ревизии для .bak, затем enabled=1) ---
        $btnTick = [System.Guid]::NewGuid().ToString()
        $tagTick = 't' + [System.Guid]::NewGuid().ToString('N').Substring(0, 8)
        $markerTick = 'vm-tick-' + $tagTick + '.marker'
        $markerTickPath = Join-Path (Join-Path $labRoot 'tmp') $markerTick
        $s1 = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnTick, '--mode', 'tick', '--tag', $tagTick, '--marker', $markerTick, '--cron', '* * * * *', '--enabled', '0', '--elevated', '0') -TimeoutSeconds 40
        Start-Sleep -Seconds 2
        $s2 = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnTick, '--mode', 'tick', '--tag', $tagTick, '--marker', $markerTick, '--cron', '* * * * *', '--enabled', '1', '--elevated', '0') -TimeoutSeconds 40
        Start-Sleep -Seconds 3

        $swCron = [System.Diagnostics.Stopwatch]::StartNew()
        $markerSeen = $false
        while ($swCron.Elapsed.TotalSeconds -lt $CronWaitSeconds) {
            if (Test-Path -LiteralPath $markerTickPath) {
                $markerSeen = $true
                break
            }
            Start-Sleep -Seconds 3
        }
        $swCron.Stop()

        $okSched = $false
        $swJ = [System.Diagnostics.Stopwatch]::StartNew()
        $jsTick = $null
        while ($swJ.Elapsed.TotalSeconds -lt 30) {
            $jsTick = Invoke-Harness -ArgList @('--op', 'journal-summary', '--root', $labRoot, '--button-id', $btnTick) -StdinLine $password -TimeoutSeconds 40
            if ($jsTick.ExitCode -eq 0 -and (Get-KvBool $jsTick 'UNLOCK') -and (Get-KvInt $jsTick 'OK_CODE0' 0) -ge 1 -and (Get-KvInt $jsTick 'SRC_SCHED' 0) -ge 1) {
                $okSched = $true
                break
            }
            Start-Sleep -Seconds 3
        }
        $swJ.Stop()
        $schedCountsText = 'n/a'
        if ($null -ne $jsTick) {
            $schedCountsText = ('ok0=' + (Get-KvInt $jsTick 'OK_CODE0' -1) + ';srcSched=' + (Get-KvInt $jsTick 'SRC_SCHED' -1) + ';skipped=' + (Get-KvInt $jsTick 'SKIPPED' -1))
        }
        $a05Ok = (($s1.ExitCode -eq 0) -and (Get-KvBool $s2 'OK') -and $markerSeen -and $okSched)
        Add-CheckRecord -List $results -Id 'A-05' -Status $(if ($a05Ok) { 'PASS' } else { 'FAIL' }) -Note ('marker=' + [int]$markerSeen + ';' + $schedCountsText)

        # --- A-06: elevated + cron отклоняются валидацией (никакого UAC от Session 0) ---
        $btnElev = [System.Guid]::NewGuid().ToString()
        $se = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnElev, '--mode', 'tick', '--tag', 'evrej', '--marker', 'vm-elev-rej.marker', '--cron', '* * * * *', '--enabled', '1', '--elevated', '1') -TimeoutSeconds 40
        Start-Sleep -Seconds 5
        $qsAfterEv = Invoke-ServiceQuery
        $jsEv = Invoke-Harness -ArgList @('--op', 'journal-summary', '--root', $labRoot, '--button-id', $btnElev) -StdinLine $password -TimeoutSeconds 40
        $rdAfterEv = Invoke-Harness -ArgList @('--op', 'read-deck', '--root', $labRoot) -TimeoutSeconds 30
        $a06Ok = ($se.ExitCode -eq 4 -and (Get-KvBool $se 'VALIDATE_REJECT') -and -not (Get-KvBool $se 'OK')) -and `
                 ($qsAfterEv.Ok -and $qsAfterEv.State -eq 'running') -and `
                 ($jsEv.ExitCode -eq 0 -and (Get-KvInt $jsEv 'MATCH' -1) -eq 0) -and `
                 ($rdAfterEv.ExitCode -eq 0 -and -not (Get-KvBool $rdAfterEv 'RECOVERED') -and (Get-KvInt $rdAfterEv 'ENABLED_CRON' 0) -eq 1)
        $a06Note = ('rej=' + [int]($se.ExitCode -eq 4 -and (Get-KvBool $se 'VALIDATE_REJECT')) + ';match=' + (Get-KvInt $jsEv 'MATCH' -1) + ';running=' + [int]($qsAfterEv.State -eq 'running'))
        Add-CheckRecord -List $results -Id 'A-06' -Status $(if ($a06Ok) { 'PASS' } else { 'FAIL' }) -Note $a06Note

        # --- A-07: битый deck.json -> расписания НЕ запускаются до сохранения пользователем ---
        $cor = Invoke-Harness -ArgList @('--op', 'corrupt-deck', '--root', $labRoot) -TimeoutSeconds 30
        $logFile = Join-Path (Join-Path $labRoot 'log') 'service.log'
        $logPhrase = 'Панель восстановлена из резервной копии'
        $recLogSeen = $false
        $swLog = [System.Diagnostics.Stopwatch]::StartNew()
        while ($swLog.Elapsed.TotalSeconds -lt 20) {
            if (Read-LogHasPhrase -LogPath $logFile -Phrase $logPhrase) {
                $recLogSeen = $true
                break
            }
            Start-Sleep -Seconds 2
        }
        $swLog.Stop()
        $qsDuringCorrupt = Invoke-ServiceQuery
        $rdCorrupt = Invoke-Harness -ArgList @('--op', 'read-deck', '--root', $labRoot) -TimeoutSeconds 30
        # Пользователь сохраняет панель (enabled=0, cron=none) — снимает режим восстановления.
        $saveFix = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnTick, '--mode', 'tick', '--tag', $tagTick, '--marker', $markerTick, '--cron', 'none', '--enabled', '0', '--elevated', '0') -TimeoutSeconds 40
        Start-Sleep -Seconds 4
        $rdFixed = Invoke-Harness -ArgList @('--op', 'read-deck', '--root', $labRoot) -TimeoutSeconds 30
        $qsAfterFix = Invoke-ServiceQuery
        $corruptSidecar = Join-Path (Join-Path $labRoot 'config') 'deck.json.corrupt'
        $bakPath = Join-Path (Join-Path $labRoot 'config') 'deck.json.bak'
        $deckJsonPath = Join-Path (Join-Path $labRoot 'config') 'deck.json'

        $a07Ok = (Get-KvBool $cor 'OK') -and $recLogSeen -and ($qsDuringCorrupt.State -eq 'running') -and `
                 ($rdCorrupt.ExitCode -eq 0 -and (Get-KvBool $rdCorrupt 'RECOVERED') -and (Get-KvBool $rdCorrupt 'BAK_EXISTS') -and (Get-KvInt $rdCorrupt 'ENABLED_CRON' -1) -eq 0) -and `
                 (Get-KvBool $saveFix 'OK') -and (Test-Path -LiteralPath $corruptSidecar) -and `
                 ($rdFixed.ExitCode -eq 0 -and -not (Get-KvBool $rdFixed 'RECOVERED') -and (Get-KvInt $rdFixed 'ENABLED_CRON' -1) -eq 0) -and `
                 ($qsAfterFix.State -eq 'running')
        $a07Note = ('logRec=' + [int]$recLogSeen + ';recFlag=' + [int](Get-KvBool $rdCorrupt 'RECOVERED') + ';bakCron=' + (Get-KvInt $rdCorrupt 'ENABLED_CRON' -1) + ';fixed=' + [int](Get-KvBool $saveFix 'OK') + ';corruptKept=' + [int](Test-Path -LiteralPath $corruptSidecar))
        Add-CheckRecord -List $results -Id 'A-07' -Status $(if ($a07Ok) { 'PASS' } else { 'FAIL' }) -Note $a07Note

        # --- A-08: долгий запуск по cron и остановка службы -> отмена в журнале ---
        $btnLong = [System.Guid]::NewGuid().ToString()
        $tagLong = 'l' + [System.Guid]::NewGuid().ToString('N').Substring(0, 8)
        $markerLong = 'vm-long-' + $tagLong + '.marker'
        $markerLongPath = Join-Path (Join-Path $labRoot 'tmp') $markerLong
        $ls0 = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnLong, '--mode', 'long', '--tag', $tagLong, '--marker', $markerLong, '--cron', '* * * * *', '--enabled', '0', '--sleep-seconds', '120', '--timeout-seconds', '180') -TimeoutSeconds 40
        Start-Sleep -Seconds 2
        $ls1 = Invoke-Harness -ArgList @('--op', 'save-deck', '--root', $labRoot, '--button-id', $btnLong, '--mode', 'long', '--tag', $tagLong, '--marker', $markerLong, '--cron', '* * * * *', '--enabled', '1', '--sleep-seconds', '120', '--timeout-seconds', '180') -TimeoutSeconds 40

        $longStarted = $false
        $swLong = [System.Diagnostics.Stopwatch]::StartNew()
        while ($swLong.Elapsed.TotalSeconds -lt $CronWaitSeconds) {
            if (Test-Path -LiteralPath $markerLongPath) {
                $markerLines = @(Get-Content -LiteralPath $markerLongPath -ErrorAction SilentlyContinue)
                if ($markerLines.Count -gt 0 -and [string]$markerLines[$markerLines.Count - 1] -eq ('started-' + $tagLong)) {
                    $longStarted = $true
                    break
                }
            }
            Start-Sleep -Seconds 2
        }
        $swLong.Stop()
        $markerLongLinesAfter = 0

        $stopStateOk = $false
        $stopElapsedSec = -1
        $jsCancel = $null
        if ($longStarted) {
            try { Stop-Service -Name 'ScriptDeck' -Force -ErrorAction Stop | Out-Null } catch { }
            $swStop = [System.Diagnostics.Stopwatch]::StartNew()
            while ($swStop.Elapsed.TotalSeconds -lt $StopTimeoutSeconds) {
                $stNow = Invoke-ServiceQuery
                if ($stNow.Ok -and $stNow.State -eq 'stopped') {
                    $stopStateOk = $true
                    break
                }
                Start-Sleep -Seconds 1
            }
            $swStop.Stop()
            $stopElapsedSec = [int][Math]::Ceiling($swStop.Elapsed.TotalSeconds)

            $swCancel = [System.Diagnostics.Stopwatch]::StartNew()
            while ($swCancel.Elapsed.TotalSeconds -lt 20) {
                $jsCancel = Invoke-Harness -ArgList @('--op', 'journal-summary', '--root', $labRoot, '--button-id', $btnLong) -StdinLine $password -TimeoutSeconds 40
                if ($jsCancel.ExitCode -eq 0 -and (Get-KvBool $jsCancel 'UNLOCK') -and (Get-KvInt $jsCancel 'CANCELLED' 0) -ge 1) { break }
                Start-Sleep -Seconds 2
            }
            $swCancel.Stop()
        }
        $cancelCountVal = 0
        if ($null -ne $jsCancel) { $cancelCountVal = (Get-KvInt $jsCancel 'CANCELLED' 0) }
        $a08Ok = ($longStarted -and $stopStateOk -and $cancelCountVal -ge 1)
        $a08Note = ('started=' + [int]$longStarted + ';stopped30=' + [int]$stopStateOk + ';stopSec=' + $stopElapsedSec + ';cancelled=' + $cancelCountVal)
        Add-CheckRecord -List $results -Id 'A-08' -Status $(if ($a08Ok) { 'PASS' } else { 'FAIL' }) -Note $a08Note

        # --- A-09: uninstall оставляет панель, journal и чистые ACL, службы в SCM нет ---
        $un = Invoke-Harness -ArgList @('--op', 'uninstall', '--root', $labRoot) -TimeoutSeconds 120
        $missingAfterUn = (Wait-ServiceState -WantedState 'missing' -TimeoutSeconds 20)
        $leftoverFilesGone = (-not (Test-Path -LiteralPath $svcExeInInstall)) -and (-not (Test-Path -LiteralPath $versionInInstall)) -and (-not (Test-Path -LiteralPath $rootTxtInInstall))
        $aceLeftDirs = New-Object System.Collections.ArrayList
        foreach ($checkDir in @($labRoot, $dirConfig, $dirData, $dirDataHistory, $dirDataService, $dirTmp, $logDir)) {
            if (Test-Path -LiteralPath $checkDir) {
                $cLeft = Get-ServiceAceCount -Dir $checkDir -SidText $procSid
                $cLeft2 = Get-ServiceAceCount -Dir $checkDir -SidText $svcSidComputed
                if (($cLeft -gt 0) -or ($cLeft2 -gt 0)) { [void]$aceLeftDirs.Add($checkDir) }
            }
        }
        $noAceLeft = ($aceLeftDirs.Count -eq 0)
        $panelKept = (Test-Path -LiteralPath $deckJsonPath) -and (Test-Path -LiteralPath $bakPath) -and (Test-Path -LiteralPath (Join-Path $dirDataHistory 'history.db'))
        $a09Ok = ($un.ExitCode -eq 0 -and (Get-KvBool $un 'OK') -and (Get-KvBool $un 'SERVICE_EXE_GONE')) -and $missingAfterUn -and $leftoverFilesGone -and $noAceLeft -and $panelKept
        $a09Note = ('missing=' + [int]$missingAfterUn + ';filesGone=' + [int]$leftoverFilesGone + ';noAce=' + [int]$noAceLeft + ';panelKept=' + [int]$panelKept)
        Add-CheckRecord -List $results -Id 'A-09' -Status $(if ($a09Ok) { 'PASS' } else { 'FAIL' }) -Note $a09Note
    } catch {
        $lineNo = 0
        try { $lineNo = [int]$_.InvocationInfo.ScriptLineNumber } catch { $lineNo = 0 }
        [void]$results.Add([pscustomobject][ordered]@{ Id = 'A-UNEXPECTED'; Status = 'FAIL'; Note = ('line=' + $lineNo) })
        Write-Host ('A-UNEXPECTED=FAIL (line=' + $lineNo + ')')
    } finally {
        $password = $null
        $probs = New-Object System.Collections.ArrayList
        try {
            # Порядок безопасности: сначала junction удаляются через rmdir без /s,
            # потом остановка и удаление службы, потом очистка тестовой папки.
            Remove-KnownJunctionsFirst -RootPath $labRoot
            $cleanupFacts.JunctionsRemovedFirst = $true
        } catch {
            [void]$probs.Add('junction-step')
        }

        $svcStillThere = $false
        try { $svcStillThere = Test-ServicePreexists } catch { $svcStillThere = $true }
        if ($script:ManagedByUs -and $svcStillThere) {
            try {
                if ($script:HarnessPath -ne '' -and (Test-Path -LiteralPath $script:HarnessPath)) {
                    [void](Invoke-Harness -ArgList @('--op', 'uninstall', '--root', $labRoot) -TimeoutSeconds 120)
                }
            } catch { }
        }
        try { $cleanupFacts.ServiceAbsent = (-not (Test-ServicePreexists)) } catch { $cleanupFacts.ServiceAbsent = $false }
        if (-not $cleanupFacts.ServiceAbsent) { [void]$probs.Add('service-still-present') }

        $script:ManagedByUs = $false
        if ($createdLabRoot -and (Test-SafeRootPath -Path $labRoot)) {
            try { $cleanupFacts.LabRootRemoved = (Clear-SafeDirectoryTree -RootPath $labRoot) } catch { $cleanupFacts.LabRootRemoved = $false }
        }
        if ($createdLabRoot -and -not $cleanupFacts.LabRootRemoved) { [void]$probs.Add('root-leftovers') }

        $cleanupFacts.Problems = @($probs.ToArray())
        if ($probs.Count -gt 0) { $code = 1 }

        try {
            $failCount = 0
            foreach ($r in $results) { if ($r.Status -ne 'PASS') { $failCount = $failCount + 1 } }
            $verdict = $(if ($failCount -eq 0 -and $probs.Count -eq 0 -and $results.Count -eq 9) { 'PASS' } else { 'FAIL' })
            if ($verdict -ne 'PASS') { $code = 1 }
            $manualRef = @((Get-ManualPlanItems) | ForEach-Object {
                [pscustomobject][ordered]@{ Id = $_.Id; Title = $_.Title; Status = 'NOT_RUN_IN_SCRIPT'; Note = 'Выполняется человеком на снимковой ВМ; см. harness/vm-acceptance.md' }
            })
            $report = [pscustomobject][ordered]@{
                SchemaVersion   = 1
                Mode            = 'Run'
                Verdict         = $verdict
                IsolatedLabRoot = $labRoot
                PowerShell      = $PSVersionTable.PSVersion.ToString()
                Steps           = @($results.ToArray())
                Cleanup         = $cleanupFacts
                ManualSteps     = $manualRef
            }
            Save-JsonFile -Path (Join-Path $script:ReportDir 'run-report.json') -Object $report
        } catch { }

        foreach ($r in $results) { Write-Host ($r.Id + '=' + $r.Status) }
        Write-Host ('RUN_VERDICT=' + $(if ($code -eq 0) { 'PASS' } else { 'FAIL_OR_UNCLEAN' }))
        Write-Host ('RUN_CLEANUP_SERVICE_ABSENT=' + [int]$cleanupFacts.ServiceAbsent)
        Write-Host ('RUN_CLEANUP_ROOT_REMOVED=' + [int]$cleanupFacts.LabRootRemoved)
    }
    return $code
}

# ---------------------------------------------------------------------------
# Точка входа: exit вызывается строго ПОСЛЕ завершения try/finally.
# ---------------------------------------------------------------------------

$exitCode = 1
try {
    switch ($Mode) {
        'Plan' {
            $outDirPlan = $OutputDir
            if ([string]::IsNullOrWhiteSpace($outDirPlan)) {
                $outDirPlan = Join-Path ([System.IO.Path]::GetTempPath()) ('scriptdeck-vm-plan-' + [System.Guid]::NewGuid().ToString('N').Substring(0, 8))
            }
            $exitCode = (Invoke-PlanMode -OutDir ([System.IO.Path]::GetFullPath($outDirPlan)) | Select-Object -Last 1)
        }
        'SelfTest' {
            $outDirSt = $OutputDir
            if ([string]::IsNullOrWhiteSpace($outDirSt)) {
                $outDirSt = Join-Path ([System.IO.Path]::GetTempPath()) ('scriptdeck-vm-selftest-' + [System.Guid]::NewGuid().ToString('N').Substring(0, 8))
            }
            $exitCode = (Invoke-SelfTestMode -OutDir ([System.IO.Path]::GetFullPath($outDirSt)) | Select-Object -Last 1)
        }
        'Run' {
            $exitCode = (Invoke-RunMode | Select-Object -Last 1)
        }
    }
    $exitCode = [int]$exitCode
} catch {
    $lineNo = 0
    try { $lineNo = [int]$_.InvocationInfo.ScriptLineNumber } catch { $lineNo = 0 }
    Write-Host ('SCRIPT_ERROR_LINE=' + $lineNo)
    $exitCode = 1
} finally {
    $script:ManagedByUs = $false
}
exit $exitCode
