using System.ComponentModel;
using System.IO;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.ServiceProcess;
using ScriptDeck.Core;
using ScriptDeck.Core.Ipc;
using ScriptDeck.Core.Publishing;
using ScriptDeck.Core.Storage;

namespace ScriptDeck.Admin;

public sealed class InstallException : Exception
{
    public InstallException(string message)
        : base(message)
    {
    }
}

/// <summary>
/// Service installation operations (plan §5): package integrity check against SHA256SUMS,
/// copy into Program Files, SCM registration through CreateServiceW with the full quoted path,
/// the low-privileged virtual service account, explicit ACLs, start verification with rollback.
/// </summary>
public static class Installer
{
    private const uint ScManagerAllAccess = 0x00F003F;
    private const uint ServiceAllAccess = 0x00F01FF;
    private const uint ServiceWin32OwnProcess = 0x00000010;
    private const uint ServiceAutoStart = 0x00000002;
    private const uint ServiceErrorNormal = 0x00000001;
    private const uint ServiceConfigDescription = 1;
    private const uint ServiceConfigServiceSidInfo = 5;
    private const uint ServiceSidTypeUnrestricted = 1;

    public static bool IsInstalledLocation =>
        AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar)
            .StartsWith(DataPaths.ProgramFilesRoot, StringComparison.OrdinalIgnoreCase);

    /// <summary>Package root when running from an extracted release (parent of the Admin folder
    /// containing Service\ and SHA256SUMS.txt); null when running from Program Files.</summary>
    public static string? FindPackageRoot()
    {
        var baseDir = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);
        var parent = Path.GetDirectoryName(baseDir);
        if (parent is null)
            return null;

        return File.Exists(Path.Combine(parent, "SHA256SUMS.txt")) &&
               File.Exists(Path.Combine(parent, "Service", "ScriptDeck.Service.exe"))
            ? parent
            : null;
    }

    public static bool ServiceExists()
    {
        try
        {
            using var sc = new ServiceController(ServiceNames.ServiceName);
            _ = sc.Status;
            return true;
        }
        catch (InvalidOperationException ex) when (ex.InnerException is Win32Exception { NativeErrorCode: 1060 })
        {
            return false;
        }
    }

    public static string QueryServiceStateText()
    {
        try
        {
            using var sc = new ServiceController(ServiceNames.ServiceName);
            return sc.Status switch
            {
                ServiceControllerStatus.Running => "активна",
                ServiceControllerStatus.Stopped => "остановлена",
                ServiceControllerStatus.StartPending => "запускается…",
                ServiceControllerStatus.StopPending => "останавливается…",
                ServiceControllerStatus.Paused => "приостановлена",
                _ => sc.Status.ToString(),
            };
        }
        catch (InvalidOperationException ex) when (ex.InnerException is Win32Exception { NativeErrorCode: 1060 })
        {
            return "не установлена";
        }
        catch
        {
            return "недоступна";
        }
    }

    public static void VerifyPackage(string packageRoot, Action<string> log)
    {
        var count = PackageValidator.Verify(packageRoot);
        log($"Целостность пакета подтверждена: проверено файлов — {count}.");
    }

    private static FileStream AcquireOperation()
    {
        var lockPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "ScriptDeck.Admin.lock");
        try { return new FileStream(lockPath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None); }
        catch (IOException ex) { throw new InstallException($"Не удалось получить блокировку Admin: {ex.Message}"); }
    }

    public static void Install(string packageRoot, Action<string> log)
    {
        using var operation = AcquireOperation();
        if (ServiceExists())
            throw new InstallException("Служба уже установлена. Используйте «Обновить».");

        VerifyPackage(packageRoot, log);

        var serviceSrc = Path.Combine(packageRoot, "Service");
        var adminSrc = Path.Combine(packageRoot, "Admin");
        var programDataExisted = Directory.Exists(DataPaths.ProgramRoot);
        var programFilesExisted = Directory.Exists(DataPaths.ProgramFilesRoot);
        var suffix = $".previous-{Guid.NewGuid():N}";
        var backups = new List<(string Original, string Backup)>();
        var touched = new List<string>();

        var created = false;
        try
        {
            log($"Копирование в {DataPaths.ProgramFilesRoot} …");
            foreach (var (source, target) in new[] { (serviceSrc, DataPaths.InstalledServiceDir), (adminSrc, DataPaths.InstalledAdminDir) })
            {
                if (Directory.Exists(target))
                {
                    Directory.Move(target, target + suffix);
                    backups.Add((target, target + suffix));
                }
                touched.Add(target);
                CopyDir(source, target);
            }
            log("Регистрация службы …");
            CreateService(() => created = true);
            log("Настройка прав доступа (icacls) …");
            RunIcacls($"\"{DataPaths.ProgramFilesRoot}\" /grant:r \"{ServiceNames.VirtualAccount}:(OI)(CI)RX\"");

            Directory.CreateDirectory(DataPaths.ProgramRoot);
            RunIcacls(
                $"\"{DataPaths.ProgramRoot}\" /inheritance:r " +
                "/grant:r \"*S-1-5-18:(OI)(CI)F\" \"*S-1-5-32-544:(OI)(CI)F\" " +
                $"\"{ServiceNames.VirtualAccount}:(OI)(CI)RX\"");

            Directory.CreateDirectory(DataPaths.ProgramStateDir);
            RunIcacls(
                $"\"{DataPaths.ProgramStateDir}\" /inheritance:r " +
                "/grant:r \"*S-1-5-18:(OI)(CI)F\" \"*S-1-5-32-544:(OI)(CI)F\" " +
                $"\"{ServiceNames.VirtualAccount}:(OI)(CI)M\"");

            log("Запуск службы …");
            StartAndWait();
        }
        catch (Exception ex)
        {
            log($"Откат установки: {ex.Message}");
            try
            {
                if (created)
                {
                    StopAndWait();
                    DeleteServiceWithWait();
                }
                foreach (var target in touched)
                    if (Directory.Exists(target))
                        Directory.Delete(target, recursive: true);
                foreach (var (target, backup) in backups)
                    Directory.Move(backup, target);
                if (!programFilesExisted)
                    TryRemoveEmpty(DataPaths.ProgramFilesRoot);
                if (!programDataExisted && Directory.Exists(DataPaths.ProgramRoot))
                    Directory.Delete(DataPaths.ProgramRoot, recursive: true);
            }
            catch (Exception rollback)
            {
                throw new InstallException($"Установка не удалась: {ex.Message}. Откат не завершён: {rollback.Message}");
            }
            throw new InstallException($"Установка не удалась, файлы восстановлены: {ex.Message}");
        }

        foreach (var (_, backup) in backups)
        {
            try { Directory.Delete(backup, recursive: true); }
            catch (Exception ex) { log($"Не удалось очистить резервный каталог: {ex.Message}"); }
        }
        log("Служба установлена и запущена.");
    }

    public static void Update(string packageRoot, Action<string> log)
    {
        using var operation = AcquireOperation();
        if (!ServiceExists())
            throw new InstallException("Служба не установлена. Сначала выполните установку.");

        VerifyPackage(packageRoot, log);

        using var controller = new ServiceController(ServiceNames.ServiceName);
        var wasRunning = controller.Status == ServiceControllerStatus.Running;
        var id = Guid.NewGuid().ToString("N");
        var swaps = new[]
        {
            (Name: "Service", Target: DataPaths.InstalledServiceDir),
            (Name: "Admin", Target: DataPaths.InstalledAdminDir),
        }.Select(x => (x.Name, x.Target, Staging: x.Target + ".new-" + id, Backup: x.Target + ".bak-" + id)).ToArray();
        var moved = new HashSet<string>();
        var deployed = new HashSet<string>();
        var stopped = false;
        var starting = false;
        try
        {
            foreach (var item in swaps)
                CopyDir(Path.Combine(packageRoot, item.Name), item.Staging);
            if (wasRunning)
                StopAndWait();
            stopped = true;
            foreach (var item in swaps)
            {
                if (Directory.Exists(item.Target))
                {
                    Directory.Move(item.Target, item.Backup);
                    moved.Add(item.Target);
                }
                Directory.Move(item.Staging, item.Target);
                deployed.Add(item.Target);
            }
            if (wasRunning)
            {
                starting = true;
                StartAndWait();
            }
        }
        catch (Exception ex)
        {
            try
            {
                if (starting)
                    StopAndWait();
                foreach (var item in swaps.Reverse())
                {
                    if (deployed.Contains(item.Target))
                        Directory.Delete(item.Target, recursive: true);
                    if (moved.Contains(item.Target))
                        Directory.Move(item.Backup, item.Target);
                }
                if (wasRunning && stopped)
                    StartAndWait();
            }
            catch (Exception rollbackEx)
            {
                throw new InstallException($"Обновление не удалось: {ex.Message}. Откат не завершён: {rollbackEx.Message}");
            }
            throw new InstallException($"Обновление не удалось: {ex.Message}");
        }
        finally
        {
            foreach (var item in swaps)
                Cleanup(item.Staging);
        }
        foreach (var item in swaps)
            Cleanup(item.Backup);
        log("Служба обновлена.");

        void Cleanup(string path)
        {
            try { if (Directory.Exists(path)) Directory.Delete(path, recursive: true); }
            catch (Exception ex) { log($"Не удалось очистить {path}: {ex.Message}"); }
        }
    }

    public static void StartService(Action<string> log)
    {
        using var operation = AcquireOperation();
        if (!ServiceExists())
            throw new InstallException("Служба не установлена.");
        log("Запуск службы …");
        StartAndWait();
        log("Служба запущена.");
    }

    public static void StopService(Action<string> log)
    {
        using var operation = AcquireOperation();
        if (!ServiceExists())
            throw new InstallException("Служба не установлена.");
        log("Остановка службы …");
        StopAndWait();
        log("Служба остановлена.");
    }

    public static void Uninstall(bool deleteData, Action<string> log)
    {
        using var operation = AcquireOperation();
        if (!ServiceExists())
            throw new InstallException("Служба не установлена.");

        try
        {
            StopAndWait(TimeSpan.FromSeconds(15));
        }
        catch (Exception ex)
        {
            log($"Предупреждение: не удалось остановить службу ({ex.Message}) — продолжаю.");
        }

        log("Удаление регистрации службы …");
        DeleteServiceWithWait();

        var runningFromInstalledAdmin = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar)
            .Equals(DataPaths.InstalledAdminDir, StringComparison.OrdinalIgnoreCase);

        log("Удаление файлов из Program Files …");
        RemoveDirWithRetry(DataPaths.InstalledServiceDir);
        if (!runningFromInstalledAdmin)
            RemoveDirWithRetry(DataPaths.InstalledAdminDir);
        else
            log("Каталог Admin остаётся: он используется запущенной программой. Удалите его вручную после закрытия.");

        TryRemoveEmpty(DataPaths.ProgramFilesRoot);

        if (deleteData)
        {
            log("Удаление данных (ProgramData) …");
            RemoveDirWithRetry(DataPaths.ProgramRoot);
        }
        else
        {
            log("Данные в ProgramData сохранены.");
        }

        log("Служба удалена.");
    }

    public static void Publish(PublishEnvelope envelope, Action<string> log)
    {
        using var operation = AcquireOperation();
        if (!ServiceExists())
            throw new InstallException("Служба не установлена — публиковать расписания рано.");

        using var identity = System.Security.Principal.WindowsIdentity.GetCurrent();
        var sid = new System.Security.Principal.SecurityIdentifier(
            string.IsNullOrWhiteSpace(envelope.PublisherSid)
                ? identity.User?.Value ?? throw new InstallException("Не удалось определить SID публикатора.")
                : envelope.PublisherSid).Value;
        var doc = DefinitionExport.Build(envelope.Deck);
        var publisher = new PublisherInfo
        {
            Sid = sid,
            Name = string.IsNullOrWhiteSpace(envelope.PublisherName) ? identity.Name : envelope.PublisherName,
            PublishedUtc = DateTime.UtcNow,
        };
        Directory.CreateDirectory(DataPaths.ProgramRoot);
        var suffix = Guid.NewGuid().ToString("N");
        var files = new[]
        {
            (Target: DataPaths.PublisherFile, Text: System.Text.Json.JsonSerializer.Serialize(publisher, DeckStore.JsonOptions)),
            (Target: DataPaths.DefinitionsFile, Text: DefinitionExport.Serialize(doc)),
        }.Select(f => (f.Target, f.Text, Stage: f.Target + ".new-" + suffix, Backup: f.Target + ".bak-" + suffix)).ToArray();
        var committed = new List<(string Target, string Backup)>();
        try
        {
            foreach (var f in files)
            {
                File.WriteAllText(f.Stage, f.Text, new UTF8Encoding(false));
                RunIcacls($"\"{f.Stage}\" /inheritance:r /grant:r " +
                    $"\"*S-1-5-18:F\" \"*S-1-5-32-544:F\" \"*{sid}:R\" \"{ServiceNames.VirtualAccount}:R\"");
            }
            foreach (var f in files)
            {
                // Move, rather than Replace, so a previous publisher's explicit ACL is not inherited.
                if (File.Exists(f.Target))
                    File.Move(f.Target, f.Backup);
                committed.Add((f.Target, f.Backup));
                File.Move(f.Stage, f.Target);
            }
        }
        catch
        {
            foreach (var f in committed.AsEnumerable().Reverse())
            {
                File.Delete(f.Target);
                if (File.Exists(f.Backup))
                    File.Move(f.Backup, f.Target);
            }
            throw;
        }
        finally
        {
            foreach (var f in files)
            {
                try { File.Delete(f.Stage); }
                catch (IOException ex) { log(ex.Message); }
                catch (UnauthorizedAccessException ex) { log(ex.Message); }
            }
        }
        foreach (var f in files)
        {
            try { File.Delete(f.Backup); }
            catch (IOException ex) { log(ex.Message); }
            catch (UnauthorizedAccessException ex) { log(ex.Message); }
        }

        log($"Опубликовано фоновых заданий: {doc.Buttons.Count}.");
        if (doc.Buttons.Count == 0)
            log("Внимание: на панели нет кнопок с расписанием — служба не будет запускать ничего.");
    }

    // ---- helpers -----------------------------------------------------------

    private static void CreateService(Action onRegistered)
    {
        var scm = OpenSCManagerW(null, null, ScManagerAllAccess);
        if (scm == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "OpenSCManager failed");

        try
        {
            // Full quoted path as required by the plan (SCM stores it verbatim).
            var binPath = $"\"{Path.Combine(DataPaths.InstalledServiceDir, "ScriptDeck.Service.exe")}\"";

            var service = CreateServiceW(
                scm,
                ServiceNames.ServiceName,
                ServiceNames.DisplayName,
                ServiceAllAccess,
                ServiceWin32OwnProcess,
                ServiceAutoStart,
                ServiceErrorNormal,
                binPath,
                null,
                IntPtr.Zero,
                null,
                ServiceNames.VirtualAccount,
                null);

            if (service == IntPtr.Zero)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "CreateService failed");

            try
            {
                var description = new ServiceDescriptionW { lpDescription = ServiceNames.Description };
                onRegistered();
                if (!ChangeServiceConfig2W(service, ServiceConfigDescription, ref description))
                    throw new Win32Exception(Marshal.GetLastWin32Error());

                var sidInfo = new ServiceSidInfo { dwSidType = ServiceSidTypeUnrestricted };
                if (!ChangeServiceConfig2W(service, ServiceConfigServiceSidInfo, ref sidInfo))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
            }
            finally
            {
                CloseServiceHandle(service);
            }
        }
        finally
        {
            CloseServiceHandle(scm);
        }
    }

    private static void StartAndWait()
    {
        using var sc = new ServiceController(ServiceNames.ServiceName);
        if (sc.Status != ServiceControllerStatus.Running)
        {
            sc.Start();
            sc.WaitForStatus(ServiceControllerStatus.Running, TimeSpan.FromSeconds(20));
        }
        var wait = Stopwatch.StartNew();
        while (wait.Elapsed < TimeSpan.FromSeconds(20))
        {
            if (StatusPipeClient.Query(PipeProtocol.CmdReady, timeoutMs: 1000)?.ServiceState == "running")
                return;
            Thread.Sleep(250);
        }
        throw new InstallException("SCM запустил службу, но планировщик не подтвердил готовность.");
    }

    private static void StopAndWait(TimeSpan? timeout = null)
    {
        using var sc = new ServiceController(ServiceNames.ServiceName);
        if (sc.Status == ServiceControllerStatus.Stopped)
            return;
        sc.Stop();
        sc.WaitForStatus(ServiceControllerStatus.Stopped, timeout ?? TimeSpan.FromSeconds(20));
    }

    private static void DeleteServiceWithWait()
    {
        var scm = OpenSCManagerW(null, null, ScManagerAllAccess);
        if (scm == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "OpenSCManager failed");

        try
        {
            var service = OpenServiceW(scm, ServiceNames.ServiceName, ServiceAllAccess);
            if (service == IntPtr.Zero)
            {
                var error = Marshal.GetLastWin32Error();
                if (error == 1060)
                    return;
                throw new Win32Exception(error, "OpenService failed");
            }

            try
            {
                if (!DeleteService(service))
                {
                    var error = Marshal.GetLastWin32Error();
                    if (error != 1072) // ERROR_SERVICE_MARKED_FOR_DELETE
                        throw new Win32Exception(error, "DeleteService failed");
                }
            }
            finally
            {
                CloseServiceHandle(service);
            }
        }
        finally
        {
            CloseServiceHandle(scm);
        }

        // Wait until the SCM drops the marked-for-delete record (all handles closed).
        for (var i = 0; i < 20; i++)
        {
            try { if (!ServiceExists()) return; }
            catch (InvalidOperationException ex) when (ex.InnerException is Win32Exception { NativeErrorCode: 1072 }) { }
            Thread.Sleep(250);
        }
        throw new InstallException("SCM не завершил удаление службы за отведённое время.");
    }

    private static void CopyDir(string source, string target)
    {
        Directory.CreateDirectory(target);
        foreach (var dir in Directory.GetDirectories(source, "*", SearchOption.AllDirectories))
        {
            var rel = Path.GetRelativePath(source, dir);
            Directory.CreateDirectory(Path.Combine(target, rel));
        }

        foreach (var file in Directory.GetFiles(source, "*", SearchOption.AllDirectories))
        {
            var rel = Path.GetRelativePath(source, file);
            var dest = Path.Combine(target, rel);
            File.Copy(file, dest, overwrite: true);
        }
    }

    private static void CopyOptional(string source, string target)
    {
        if (File.Exists(source))
            File.Copy(source, target, overwrite: true);
    }

    private static void RemoveDirWithRetry(string path, int attempts = 5)
    {
        for (var i = 0; i < attempts; i++)
        {
            try
            {
                if (Directory.Exists(path))
                    Directory.Delete(path, recursive: true);
                return;
            }
            catch (IOException)
            {
                Thread.Sleep(500);
            }
            catch (UnauthorizedAccessException)
            {
                Thread.Sleep(500);
            }
        }

        if (Directory.Exists(path))
            throw new InstallException($"Не удалось удалить каталог: {path}");
    }

    private static void TryRemoveEmpty(string path)
    {
        try
        {
            if (Directory.Exists(path) && !Directory.EnumerateFileSystemEntries(path).Any())
                Directory.Delete(path);
        }
        catch
        {
            // best effort
        }
    }

    private static void RunIcacls(string arguments)
    {
        var psi = new ProcessStartInfo
        {
            FileName = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System), "icacls.exe"),
            Arguments = arguments,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };

        using var p = Process.Start(psi) ?? throw new InstallException("icacls.exe не запустился.");
        var stdout = p.StandardOutput.ReadToEnd();
        var stderr = p.StandardError.ReadToEnd();
        p.WaitForExit();
        if (p.ExitCode != 0)
            throw new InstallException($"icacls завершился с кодом {p.ExitCode}: {stderr}{stdout}".Trim());
    }

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr OpenSCManagerW(string? machineName, string? databaseName, uint desiredAccess);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr OpenServiceW(IntPtr scm, string serviceName, uint desiredAccess);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr CreateServiceW(
        IntPtr scm,
        string serviceName,
        string displayName,
        uint desiredAccess,
        uint serviceType,
        uint startType,
        uint errorControl,
        string binaryPathName,
        string? loadOrderGroup,
        IntPtr tagId,
        string? dependencies,
        string? serviceStartName,
        string? password);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool ChangeServiceConfig2W(
        IntPtr service, uint infoLevel, ref ServiceDescriptionW info);

    [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool ChangeServiceConfig2W(
        IntPtr service, uint infoLevel, ref ServiceSidInfo info);

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool DeleteService(IntPtr service);

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool CloseServiceHandle(IntPtr handle);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct ServiceDescriptionW
    {
        [MarshalAs(UnmanagedType.LPWStr)]
        public string? lpDescription;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ServiceSidInfo
    {
        public uint dwSidType;
    }
}
