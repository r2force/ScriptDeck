using System.Diagnostics;
using System.Text;
using System.Text.RegularExpressions;
using ScriptDeck.Core.Interop;
using ScriptDeck.Core.Model;

namespace ScriptDeck.Runner;

/// <summary>
/// Executes one button script as the current user, without elevation (plan §4):
/// absolute system interpreter paths, UseShellExecute=false, file-based scripts
/// (UTF-8 BOM .ps1 / OEM .cmd), async output pumping with a size cap, hard timeout,
/// per-task single-instance mutex and job-object cancellation.
/// </summary>
public static partial class ScriptRunner
{
    /// <summary>Cap for the in-memory output shown in the run window (never persisted).</summary>
    public const int MaxOutputChars = 120_000;

    private const int MaxLineChars = 64 * 1024;
    private const int ErrorRecordChars = 1000;

    // Re-classifies a failed run as a policy block. Both en and ru PowerShell wordings are
    // matched because the real message is localized; it is scanned against captured output.
    [GeneratedRegex(
        @"execution of scripts is disabled|running scripts is disabled|выполнение скриптов отключено|отключено выполнение скриптов|заблокирован[оа][^.]*администратор|blocked by[^.]*administrator",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant)]
    private static partial Regex PolicyBlockRegex();

    public static async Task<RunOutcome> RunAsync(
        ScriptButton button,
        RunSource source,
        string defaultWorkingDirectory,
        IProgress<string>? output = null,
        CancellationToken cancellationToken = default)
    {
        var startedUtc = DateTime.UtcNow;
        var stopwatch = Stopwatch.StartNew();

        RunOutcome Finish(RunStatus status, int? exitCode, string? error, string text, bool truncated) => new()
        {
            Status = status,
            ExitCode = exitCode,
            Error = error,
            Output = text,
            OutputTruncated = truncated,
            StartedUtc = startedUtc,
            FinishedUtc = DateTime.UtcNow,
            Duration = stopwatch.Elapsed,
            Source = source,
        };

        if (cancellationToken.IsCancellationRequested)
            return Finish(RunStatus.Cancelled, null, null, string.Empty, false);

        if (string.IsNullOrWhiteSpace(button.Script))
            return Finish(RunStatus.Error, null, "Пустой скрипт.", string.Empty, false);

        byte[]? cmdBytes = null;
        if (button.Interpreter == InterpreterKind.Cmd)
        {
            cmdBytes = OemCodec.TryEncode(button.Script);
            if (cmdBytes is null)
            {
                return Finish(
                    RunStatus.Error,
                    null,
                    $"Скрипт нельзя записать в OEM-кодировке {OemCodec.OemCodePage} (кодировка cmd.exe).",
                    string.Empty,
                    false);
            }
        }

        var workDir = string.IsNullOrWhiteSpace(button.WorkingDirectory)
            ? defaultWorkingDirectory
            : button.WorkingDirectory!;
        if (!Directory.Exists(workDir))
            return Finish(RunStatus.Error, null, $"Рабочая папка не найдена: {workDir}", string.Empty, false);

        // One instance per task (plan §4). Local\ = per logon session; scheduled runs are also
        // reserved in SQLite by the service before starting.
        //
        // A named *semaphore* (not a mutex): kernel semaphores have no thread ownership, so
        // the guard holds no matter which thread the run starts on. Windows mutexes are
        // recursive per-thread, which silently defeated the check when a second run started
        // on the same thread as the first. A crashed owner destroys the object when its
        // handle closes, so the next opener recreates it with a free slot.
        Semaphore? gate = null;
        var acquired = false;
        try
        {
            gate = new Semaphore(1, 1, $"Local\\ScriptDeck.Run.{button.Id}");
            acquired = gate.WaitOne(TimeSpan.Zero);
        }
        catch (Exception ex) when (ex is UnauthorizedAccessException or IOException or WaitHandleCannotBeOpenedException)
        {
            gate?.Dispose();
            return Finish(RunStatus.Error, null, "Не удалось получить блокировку запуска.", string.Empty, false);
        }

        if (!acquired)
        {
            gate?.Dispose();
            return Finish(RunStatus.Rejected, null, "Эта задача уже выполняется.", string.Empty, false);
        }

        try
        {
            return await RunCoreAsync(button, source, workDir, cmdBytes, output, cancellationToken, Finish);
        }
        finally
        {
            try
            {
                gate!.Release();
            }
            catch (SemaphoreFullException)
            {
                // already free (defensive: double-release must not mask the run result)
            }
            gate!.Dispose();
        }
    }

    private static async Task<RunOutcome> RunCoreAsync(
        ScriptButton button,
        RunSource source,
        string workDir,
        byte[]? cmdBytes,
        IProgress<string>? output,
        CancellationToken cancellationToken,
        Func<RunStatus, int?, string?, string, bool, RunOutcome> finish)
    {
        var runDir = Path.Combine(Path.GetTempPath(), "ScriptDeck", "runs", Guid.NewGuid().ToString("N"));
        try
        {

            ProcessStartInfo psi;
            bool tryUtf8;
            try
            {
                Directory.CreateDirectory(runDir);
                if (button.Interpreter == InterpreterKind.PowerShell)
                {
                    // Plan §4: the user's script is a separate UTF-8 BOM .ps1 executed via -File.
                    var scriptPath = Path.Combine(runDir, "script.ps1");
                    File.WriteAllText(scriptPath, button.Script, new UTF8Encoding(encoderShouldEmitUTF8Identifier: true));

                    // A bootstrap file (also -File, also UTF-8 BOM) forces UTF-8 output so Cyrillic
                    // survives on both RU and EN Windows, and propagates the script exit code.
                    // Keeping it separate preserves param() semantics of the user's script.
                    var bootstrapPath = Path.Combine(runDir, "bootstrap.ps1");
                    File.WriteAllText(
                        bootstrapPath,
                        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;\r\n" +
                        "$OutputEncoding = [System.Text.Encoding]::UTF8;\r\n" +
                        "$global:LASTEXITCODE = 0;\r\n" +
                        "& '" + scriptPath.Replace("'", "''") + "';\r\n" +
                        "exit ([int]$LASTEXITCODE);\r\n",
                        new UTF8Encoding(encoderShouldEmitUTF8Identifier: true));

                    var powershell = Path.Combine(
                        Environment.GetFolderPath(Environment.SpecialFolder.System),
                        "WindowsPowerShell", "v1.0", "powershell.exe");
                    if (!File.Exists(powershell))
                        return finish(RunStatus.Error, null, "Не найден Windows PowerShell (powershell.exe).",
                            string.Empty, false);

                    psi = new ProcessStartInfo
                    {
                        FileName = powershell,
                        // -ExecutionPolicy Bypass applies to this powershell.exe process only: no system
                        // or user policy is changed. A policy enforced by Group Policy still wins over
                        // the flag; such a block is then reported to the GUI with an explanation.
                        Arguments = $"-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{bootstrapPath}\"",
                    };
                    tryUtf8 = true;
                }
                else
                {
                    var scriptPath = Path.Combine(runDir, "script.cmd");
                    File.WriteAllBytes(scriptPath, cmdBytes!);

                    var cmd = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "cmd.exe");
                    if (!File.Exists(cmd))
                        return finish(RunStatus.Error, null, "Не найден cmd.exe.", string.Empty, false);

                    psi = new ProcessStartInfo
                    {
                        FileName = cmd,
                        // /d = ignore AutoRun, /s = deterministic quote handling for paths with spaces.
                        Arguments = $"/d /s /c \"\"{scriptPath}\"\"",
                    };
                    tryUtf8 = false; // cmd.exe writes in the OEM code page
                }
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                return finish(RunStatus.Error, null, $"Не удалось подготовить скрипт: {ex.Message}",
                    string.Empty, false);
            }

            psi.UseShellExecute = false;
            psi.CreateNoWindow = true;
            psi.WorkingDirectory = workDir;
            psi.RedirectStandardOutput = true;
            psi.RedirectStandardError = true;

            // If the parent process was started from PowerShell 7 (dev terminal, CI step),
            // its PSModulePath lists PS7 module folders first and Windows PowerShell 5.1
            // then fails to load Microsoft.PowerShell.Security (CouldNotAutoloadMatchingModule).
            // Removing the variable makes 5.1 rebuild its default module path from the registry.
            psi.Environment.Remove("PSModulePath");

            var timeoutSeconds = button.TimeoutSeconds >= 1 ? button.TimeoutSeconds : 300;

            if (cancellationToken.IsCancellationRequested)
                return finish(RunStatus.Cancelled, null, null, string.Empty, false);

            using var process = new Process { StartInfo = psi, EnableRaisingEvents = true };
            using var job = JobObject.TryCreate();

            try
            {
                if (!process.Start())
                    return finish(RunStatus.Error, null, "Не удалось запустить процесс интерпретатора.",
                        string.Empty, false);
            }
            catch (Exception ex)
            {
                return finish(RunStatus.Error, null, $"Не удалось запустить интерпретатор: {ex.Message}",
                    string.Empty, false);
            }

            job?.Assign(process);

            var sink = new StringBuilder();
            var stderrSink = new StringBuilder();
            var sinkLock = new object();
            var pumpState = new PumpState();
            var lineCount = 0;
            var lastReport = Stopwatch.StartNew();

            void Report(bool force)
            {
                if (output is null)
                    return;
                lineCount++;
                if (!force && lineCount % 32 != 0 && lastReport.ElapsedMilliseconds < 150)
                    return;
                lastReport.Restart();
                string snapshot;
                lock (sinkLock)
                    snapshot = sink.ToString();
                output.Report(snapshot);
            }

            var stdoutTask = ReadLinesAsync(process.StandardOutput.BaseStream, tryUtf8, sink, stderrSink: null,
                sinkLock, pumpState, Report, CancellationToken.None);
            var stderrTask = ReadLinesAsync(process.StandardError.BaseStream, tryUtf8, sink, stderrSink,
                sinkLock, pumpState, Report, CancellationToken.None);

            using var timeoutCts = new CancellationTokenSource(TimeSpan.FromSeconds(timeoutSeconds));
            using var linkedCts = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, timeoutCts.Token);

            var cancelledByUser = false;
            var timedOut = false;
            try
            {
                await process.WaitForExitAsync(linkedCts.Token);
            }
            catch (OperationCanceledException)
            {
                cancelledByUser = cancellationToken.IsCancellationRequested;
                timedOut = !cancelledByUser;

                // Kill the whole tree: job object first (KILL_ON_JOB_CLOSE on dispose also covers
                // late children), full-tree kill as a fallback.
                job?.Terminate(1);
                try
                {
                    if (!process.HasExited)
                        process.Kill(entireProcessTree: true);
                }
                catch
                {
                    // already gone
                }

                try
                {
                    await process.WaitForExitAsync(CancellationToken.None);
                }
                catch
                {
                    // ignore
                }
            }

            // Drain both pipes; guard against a stray descendant holding the pipe handle open.
            await Task.WhenAny(
                Task.WhenAll(stdoutTask, stderrTask),
                Task.Delay(TimeSpan.FromSeconds(15)));

            string text;
            string stderrText;
            int exitCode;
            try
            {
                exitCode = process.ExitCode;
            }
            catch (InvalidOperationException)
            {
                exitCode = -1;
            }

            lock (sinkLock)
            {
                text = sink.ToString();
                stderrText = stderrSink.ToString();
            }

            var truncated = pumpState.Truncated;
            if (text.Length > MaxOutputChars)
            {
                text = text[^MaxOutputChars..];
                truncated = true;
            }

            output?.Report(text);

            RunStatus status;
            string? error = null;

            if (cancelledByUser)
            {
                status = RunStatus.Cancelled;
                error = "Отменено пользователем.";
            }
            else if (timedOut)
            {
                status = RunStatus.Timeout;
                error = $"Превышен тайм-аут {timeoutSeconds} с; дерево процессов завершено.";
            }
            else if (exitCode == 0)
            {
                status = RunStatus.Success;
            }
            else if (PolicyBlockRegex().IsMatch(text))
            {
                status = RunStatus.PolicyBlocked;
                error =
                    "Windows ExecutionPolicy запрещает выполнение скриптов. " +
                    "Разрешите локальные скрипты для текущего пользователя командой:\r\n" +
                    "Set-ExecutionPolicy -Scope CurrentUser RemoteSigned";
            }
            else
            {
                status = RunStatus.Failed;
                error = Truncate(stderrText, ErrorRecordChars);
                if (string.IsNullOrWhiteSpace(error))
                    error = Truncate(Tail(text, 400), ErrorRecordChars);
            }

            return finish(status, exitCode, error, text, truncated);
        }
        finally
        {
            try
            {
                if (Directory.Exists(runDir))
                    Directory.Delete(runDir, recursive: true);
            }
            catch
            {
                // temp cleanup is best-effort
            }
        }
    }

    /// <summary>Shared mutable pump state (local functions cannot capture ref parameters).</summary>
    private sealed class PumpState
    {
        public bool Truncated;
    }

    /// <summary>
    /// Read a redirected stream as raw bytes line by line. Lines are split on 0x0A, which never
    /// occurs inside a multi-byte UTF-8 sequence, so each line decodes independently: strict
    /// UTF-8 first (bootstrap forces powershell to write UTF-8), OEM code page fallback
    /// (cmd.exe output and host-level errors emitted before the bootstrap ran).
    /// </summary>
    private static async Task ReadLinesAsync(
        Stream stream,
        bool tryUtf8,
        StringBuilder sink,
        StringBuilder? stderrSink,
        object sinkLock,
        PumpState state,
        Action<bool> report,
        CancellationToken ct)
    {
        var buffer = new byte[8192];
        var line = new List<byte>(256);

        void Emit(bool final)
        {
            if (line.Count == 0 && final)
                return;

            var bytes = line.ToArray();
            line.Clear();
            var value = DecodeLine(bytes, tryUtf8);
            var write = true;
            lock (sinkLock)
            {
                if (sink.Length < MaxOutputChars)
                {
                    sink.AppendLine(value);
                    stderrSink?.AppendLine(value);
                }
                else
                {
                    state.Truncated = true;
                    write = false;
                }
            }

            if (write)
                report(final);
        }

        try
        {
            int read;
            while ((read = await stream.ReadAsync(buffer.AsMemory(), ct)) > 0)
            {
                for (var i = 0; i < read; i++)
                {
                    if (buffer[i] == (byte)'\n')
                    {
                        if (line.Count > 0 && line[^1] == (byte)'\r')
                            line.RemoveAt(line.Count - 1);
                        Emit(final: false);
                    }
                    else
                    {
                        if (line.Count >= MaxLineChars)
                        {
                            state.Truncated = true;
                            Emit(final: false); // pathological line without a newline
                        }
                        line.Add(buffer[i]);
                    }
                }
            }

            if (line.Count > 0)
            {
                if (line[^1] == (byte)'\r')
                    line.RemoveAt(line.Count - 1);
                Emit(final: true);
            }
        }
        catch (OperationCanceledException)
        {
            // shutting down — whatever was read stays in the sink
        }
        catch (ObjectDisposedException)
        {
        }
        catch (IOException)
        {
        }
    }

    private static string DecodeLine(byte[] bytes, bool tryUtf8)
    {
        if (bytes.Length == 0)
            return string.Empty;

        if (tryUtf8)
        {
            try
            {
                return new UTF8Encoding(false, true).GetString(bytes);
            }
            catch (ArgumentException)
            {
                // not valid UTF-8 → fall through to OEM (cmd.exe / host-level errors)
            }
        }

        return OemCodec.Decode(bytes);
    }

    private static string? Truncate(string? s, int max) =>
        string.IsNullOrEmpty(s) ? s : s.Length <= max ? s : s[..max];

    private static string Tail(string s, int max) =>
        s.Length <= max ? s : s[^max..];
}
