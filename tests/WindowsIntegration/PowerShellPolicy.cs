using System.Diagnostics;

namespace ScriptDeck.WindowsIntegration;

/// <summary>
/// Helpers around the Windows PowerShell execution policy (plan §4: the panel uses
/// the machine default; the tests need a policy that actually executes scripts and
/// a Restricted case to verify that the Bypass flag of the runner overrides it).
/// </summary>
internal static class PowerShellPolicy
{
    /// <summary>Effective policy for a fresh `powershell -NoProfile -Command Get-ExecutionPolicy`.</summary>
    public static string GetEffective()
    {
        var (output, _) = Run("(Get-ExecutionPolicy).ToString()");
        return output.Trim();
    }

    /// <summary>Make scripts executable for the current user (no scope elevation).</summary>
    public static void EnsureScriptsExecutable()
    {
        var effective = GetEffective();
        if (effective is "RemoteSigned" or "Bypass" or "Unrestricted")
            return;

        // Restricted / Undefined / AllSigned / Default → RemoteSigned for CurrentUser.
        SetCurrentUser("RemoteSigned");
    }

    public static void SetCurrentUser(string policy)
    {
        var (output, code) = Run($"Set-ExecutionPolicy -Scope CurrentUser -ExecutionPolicy {policy} -Force");
        if (code != 0)
        {
            var scopes = Run("Get-ExecutionPolicy -List | Out-String").Output;
            throw new InvalidOperationException(
                $"Set-ExecutionPolicy {policy} failed with exit code {code}.\n" +
                $"output: {output}\nscopes:\n{scopes}");
        }
    }

    private static (string Output, int ExitCode) Run(string command)
    {
        var psi = new ProcessStartInfo
        {
            FileName = "powershell.exe",
            Arguments = "-NoProfile -NonInteractive -Command " + Quote(command),
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };

        // See ScriptRunner: a PS7-inherited PSModulePath breaks 5.1 module autoload.
        psi.Environment.Remove("PSModulePath");

        using var process = Process.Start(psi)
            ?? throw new InvalidOperationException("failed to start powershell");
        var output = process.StandardOutput.ReadToEnd();
        var error = process.StandardError.ReadToEnd();
        process.WaitForExit(30_000);
        if (process.ExitCode != 0 && string.IsNullOrWhiteSpace(output))
            output = error;
        return (output, process.ExitCode);
    }

    private static string Quote(string s) => "\"" + s.Replace("\"", "\\\"") + "\"";
}
