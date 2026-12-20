using System.Diagnostics;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Validation;
using ScriptDeck.Runner;
using Xunit;

namespace ScriptDeck.WindowsIntegration;

/// <summary>
/// Executes real scripts on the CI machine (plan §9 «Интеграционные тесты»).
/// These tests intentionally touch the Windows PowerShell host, the execution
/// policy, the process/job subsystem and the filesystem.
/// </summary>
public class WindowsIntegrationTests : IDisposable
{
    private readonly string _workDir =
        Path.Combine(Path.GetTempPath(), "sd-it", Guid.NewGuid().ToString("N"));

    private const int LongSleepSeconds = 30;

    public WindowsIntegrationTests()
    {
        Directory.CreateDirectory(_workDir);
        // Tests run scripts with an executable CurrentUser policy (RemoteSigned); the panel
        // itself passes -ExecutionPolicy Bypass to its own powershell.exe process.
        PowerShellPolicy.EnsureScriptsExecutable();
    }

    // ------------------------------------------------------------- helpers

    private static ScriptButton Button(
        string script,
        InterpreterKind interpreter = InterpreterKind.PowerShell,
        int timeoutSeconds = 60) => new()
    {
        Label = "Интеграционный тест",
        Script = script,
        Interpreter = interpreter,
        TimeoutSeconds = timeoutSeconds,
        WorkingDirectory = Path.GetTempPath(),
    };

    private Task<RunOutcome> RunAsync(ScriptButton button, CancellationToken ct = default) =>
        ScriptRunner.RunAsync(button, RunSource.Manual, _workDir, output: null, cancellationToken: ct);

    // ------------------------------------------------------------- success

    [Fact]
    public async Task PowerShell_Script_Succeeds_And_Captures_Output()
    {
        var outcome = await RunAsync(Button("Write-Output \"hello-123\""));

        Assert.Equal(RunStatus.Success, outcome.Status);
        Assert.Equal(0, outcome.ExitCode);
        Assert.Contains("hello-123", outcome.Output);
        Assert.Null(outcome.Error);
    }

    [Fact]
    public async Task PowerShell_NonZero_Exit_Is_Failed()
    {
        var outcome = await RunAsync(Button("Write-Output 'before'; exit 5"));

        Assert.Equal(RunStatus.Failed, outcome.Status);
        Assert.Equal(5, outcome.ExitCode);
        Assert.Contains("before", outcome.Output);
    }

    [Fact]
    public async Task Cyrillic_Output_Survives_UTF8_Bootstrap()
    {
        var outcome = await RunAsync(Button("Write-Output \"Привет мир\""));

        Assert.Equal(RunStatus.Success, outcome.Status);
        // The bootstrap wrapper forces UTF-8 console output, so Cyrillic must
        // arrive intact even on an English (OEM CP437) CI image.
        Assert.Contains("Привет мир", outcome.Output);
    }

    [Fact]
    public async Task Cmd_Script_Succeeds()
    {
        var outcome = await RunAsync(Button(
            "echo hello-cmd", InterpreterKind.Cmd));

        Assert.Equal(RunStatus.Success, outcome.Status);
        Assert.Equal(0, outcome.ExitCode);
        Assert.Contains("hello-cmd", outcome.Output);
    }

    [Fact]
    public async Task Cmd_Cyrillic_Latin1Safe_Content()
    {
        // "Привет" may be unrepresentable in the OEM code page — the validator
        // rejects that case for cmd, so here we only assert the ASCII subset
        // runs; the full Cyrillic cmd case is covered by ButtonValidatorTests.
        var outcome = await RunAsync(Button("echo hello", InterpreterKind.Cmd));
        Assert.Equal(RunStatus.Success, outcome.Status);
    }

    [Fact]
    public async Task Large_Output_Is_Truncated_Not_Dropped()
    {
        var script = "for ($i = 1; $i -le 30000; $i++) { Write-Output (\"line \" + $i) }";
        var outcome = await RunAsync(Button(script, timeoutSeconds: 120));

        Assert.Equal(RunStatus.Success, outcome.Status);
        Assert.True(outcome.OutputTruncated, "output above the cap must be truncated");
        Assert.True(outcome.Output.Length > 100_000, "a large chunk of output must be captured");
        Assert.True(outcome.Output.Length <= ScriptRunner.MaxOutputChars + 4096);
        Assert.Contains("line 1", outcome.Output);
    }

    [Fact]
    public async Task Working_Directory_With_Spaces_Is_Used()
    {
        var dir = Path.Combine(_workDir, "dir with spaces");
        Directory.CreateDirectory(dir);
        var button = Button("Get-Location | ForEach-Object { $_.Path }");
        button.WorkingDirectory = dir;

        var outcome = await RunAsync(button);

        Assert.Equal(RunStatus.Success, outcome.Status);
        Assert.Contains("dir with spaces", outcome.Output);
    }

    [Fact]
    public async Task Missing_Working_Directory_Is_An_Error()
    {
        var button = Button("Write-Output 'never'");
        button.WorkingDirectory = Path.Combine(_workDir, "does-not-exist");

        var outcome = await RunAsync(button);

        Assert.Equal(RunStatus.Error, outcome.Status);
    }

    // ------------------------------------------------------------- policy

    [Fact]
    public async Task Restricted_User_Policy_Does_Not_Block_Bypass_Run()
    {
        // The runner starts powershell.exe with -ExecutionPolicy Bypass (process scope), so a
        // Restricted CurrentUser policy must not stop the script. A Group Policy-enforced policy
        // would still block it; CI has none, so this run is expected to succeed.
        var original = PowerShellPolicy.GetEffective();
        PowerShellPolicy.SetCurrentUser("Restricted");
        try
        {
            var outcome = await RunAsync(Button("Write-Output 'bypass-ok'"));
            Assert.Equal(RunStatus.Success, outcome.Status);
            Assert.Contains("bypass-ok", outcome.Output);
        }
        finally
        {
            PowerShellPolicy.SetCurrentUser(
                original is "Restricted" or "Undefined" or "AllSigned" or "Default"
                    ? "RemoteSigned"
                    : original);
        }
    }

    // ------------------------------------------------------------- timeout/cancel

    [Fact]
    public async Task Cancel_Terminates_The_Process_Tree()
    {
        using var cts = new CancellationTokenSource();
        var pidFile = Path.Combine(_workDir, "child.pid");
        var script =
            $"""
            $child = Start-Process -FilePath powershell.exe `
                -ArgumentList '-NoProfile','-Command','Start-Sleep {LongSleepSeconds}' `
                -PassThru -WindowStyle Hidden
            $child.Id | Set-Content -LiteralPath '{pidFile}'
            Start-Sleep {LongSleepSeconds}
            """;

        var run = RunAsync(Button(script, timeoutSeconds: 120), cts.Token);

        // wait until the child process exists (proof the tree is running)
        var sw = Stopwatch.StartNew();
        while (!File.Exists(pidFile) && sw.Elapsed < TimeSpan.FromSeconds(30))
            await Task.Delay(200);
        Assert.True(File.Exists(pidFile), "child process did not start in time");
        var childPid = int.Parse((await File.ReadAllTextAsync(pidFile)).Trim());

        cts.Cancel();
        var outcome = await run;

        Assert.Equal(RunStatus.Cancelled, outcome.Status);

        // the grandchild must die with the tree (Job Object / process-tree kill)
        sw.Restart();
        while (sw.Elapsed < TimeSpan.FromSeconds(15))
        {
            if (!IsProcessAlive(childPid))
                break;
            await Task.Delay(300);
        }
        Assert.False(IsProcessAlive(childPid), "grandchild process survived cancellation");
    }

    [Fact]
    public async Task Timeout_Terminates_And_Reports_Timeout()
    {
        var outcome = await RunAsync(Button(
            $"Start-Sleep {LongSleepSeconds}", timeoutSeconds: 5));

        Assert.Equal(RunStatus.Timeout, outcome.Status);
        Assert.True(outcome.Duration < TimeSpan.FromSeconds(30),
            $"timeout must fire near the limit, took {outcome.Duration}");
    }

    [Fact]
    public async Task Second_Instance_Of_Same_Task_Is_Rejected()
    {
        var button = Button($"Start-Sleep {LongSleepSeconds}", timeoutSeconds: 120);

        using var cts = new CancellationTokenSource();
        var first = RunAsync(button, cts.Token);
        await Task.Delay(1500);

        var second = await RunAsync(button);
        Assert.Equal(RunStatus.Rejected, second.Status);

        cts.Cancel();
        var outcome = await first;
        Assert.Equal(RunStatus.Cancelled, outcome.Status);
    }

    [Fact]
    public async Task Concurrent_Different_Tasks_Are_Allowed()
    {
        var a = Button("Start-Sleep 3; Write-Output 'a-done'", timeoutSeconds: 60);
        var b = Button("Start-Sleep 3; Write-Output 'b-done'", timeoutSeconds: 60);
        a.Id = Guid.NewGuid();
        b.Id = Guid.NewGuid();

        var results = await Task.WhenAll(RunAsync(a), RunAsync(b));

        Assert.All(results, r => Assert.Equal(RunStatus.Success, r.Status));
    }

    [Fact]
    public async Task Output_Cap_Protects_Memory()
    {
        var script = "$sb = [Text.StringBuilder]::new(); " +
                     "1..200000 | ForEach-Object { [void]$sb.Append('x') }; " +
                     "Write-Output $sb.ToString()";
        var outcome = await RunAsync(Button(script, timeoutSeconds: 120));

        Assert.True(outcome.Output.Length <= ScriptRunner.MaxOutputChars + 4096,
            $"output must stay capped, was {outcome.Output.Length}");
    }

    private static bool IsProcessAlive(int pid)
    {
        try
        {
            using var p = Process.GetProcessById(pid);
            return !p.HasExited;
        }
        catch (ArgumentException)
        {
            return false; // no such process
        }
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_workDir))
                Directory.Delete(_workDir, recursive: true);
        }
        catch (IOException)
        {
        }
    }
}
