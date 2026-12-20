using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.ServiceProcess;
using ScriptDeck.Core;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.ViewModels;

namespace ScriptDeck.Desktop.Services;

/// <summary>
/// Bridge to SCM state and to the elevated Admin tool. Every state-changing operation
/// (install/update/start/stop/uninstall/publish) is delegated to ScriptDeck.Admin.exe with
/// UAC — the main window never elevates itself (plan §5).
/// </summary>
public static class ServiceAdminController
{
    public static ServiceDisplayState QueryState()
    {
        try
        {
            using var sc = new ServiceController(ServiceNames.ServiceName);
            return sc.Status switch
            {
                ServiceControllerStatus.Running => ServiceDisplayState.Running,
                ServiceControllerStatus.Stopped => ServiceDisplayState.Stopped,
                ServiceControllerStatus.StartPending => ServiceDisplayState.Starting,
                ServiceControllerStatus.StopPending => ServiceDisplayState.Stopping,
                _ => ServiceDisplayState.Unknown,
            };
        }
        catch (InvalidOperationException ex) when (ex.InnerException is Win32Exception { NativeErrorCode: 1060 })
        {
            return ServiceDisplayState.NotInstalled;
        }
        catch
        {
            return ServiceDisplayState.Unknown;
        }
    }

    public static string? QueryConfiguredAccount()
    {
        try
        {
            using var key = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(
                $@"SYSTEM\CurrentControlSet\Services\{ServiceNames.ServiceName}");
            return key?.GetValue("ObjectName") as string;
        }
        catch (Exception ex) when (ex is UnauthorizedAccessException or System.Security.SecurityException or IOException)
        {
            return null;
        }
    }

    public static bool IsInstalled() => QueryState() is ServiceDisplayState.Running or ServiceDisplayState.Stopped;

    public static bool IsInstalledLocation() =>
        AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar)
            .StartsWith(DataPaths.ProgramFilesRoot, StringComparison.OrdinalIgnoreCase);

    /// <summary>Prefer the Admin next to this Desktop (matching package version), then the
    /// installed copy in Program Files.</summary>
    public static string PackageRoot => Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, ".."));

    public static string? FindAdminExe(bool fromPackage = false)
    {
        var installed = Path.Combine(DataPaths.InstalledAdminDir, "ScriptDeck.Admin.exe");
        if (!fromPackage && File.Exists(installed))
            return installed;
        var sibling = Path.Combine(PackageRoot, "Admin", "ScriptDeck.Admin.exe");
        return File.Exists(sibling) ? sibling : null;
    }

    /// <summary>Launch elevated Admin with the given arguments; returns its exit code
    /// (-1 when the user cancelled the UAC prompt).</summary>
    public static int RunAdmin(string arguments) => RunAdminAsync(arguments).GetAwaiter().GetResult();

    public static async Task<int> RunAdminAsync(string arguments)
    {
        var fromPackage = arguments is "install" or "update";
        if (fromPackage)
            PackageValidator.Verify(PackageRoot);
        var exe = FindAdminExe(fromPackage)
            ?? throw new InvalidOperationException(
                "ScriptDeck.Admin.exe не найден. Распакуйте пакет целиком (Desktop, Service, Admin рядом).");

        var psi = new ProcessStartInfo
        {
            FileName = exe,
            Arguments = arguments,
            UseShellExecute = true,
            Verb = "runas",
        };

        try
        {
            using var process = Process.Start(psi)
                ?? throw new InvalidOperationException("Не удалось запустить Admin.");
            await process.WaitForExitAsync().ConfigureAwait(false);
            return process.ExitCode;
        }
        catch (Win32Exception ex) when (ex.NativeErrorCode == 1223)
        {
            return -1; // ERROR_CANCELLED — UAC declined
        }
    }
}
