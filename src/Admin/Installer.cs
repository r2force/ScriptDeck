using System.ComponentModel;
using System.IO;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.ServiceProcess;
using ScriptDeck.Core;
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
        catch (InvalidOperationException)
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
        catch (InvalidOperationException)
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
        var manifestPath = Path.Combine(packageRoot, "SHA256SUMS.txt");
        if (!File.Exists(manifestPath))
            throw new InstallException("В пакете нет SHA256SUMS.txt — установка отклонена.");

        var manifest = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var raw in File.ReadAllLines(manifestPath))
        {
            var line = raw.Trim();
            if (line.Length == 0)
                continue;
            var parts = line.Split(new[] { ' ', '\t' }, 2, StringSplitOptions.RemoveEmptyEntries);
            if (parts.Length != 2)
                continue;
            var hash = parts[0].Trim().ToLowerInvariant();
            var rel = parts[1].Trim().TrimStart('.', '/', '\\');
            manifest[rel.Replace('\\', '/')] = hash;
        }

        var checkedCount = 0;
        foreach (var (rel, expected) in manifest)
        {
            if (!rel.StartsWith("Service/", StringComparison.OrdinalIgnoreCase) &&
                !rel.StartsWith("Admin/", StringComparison.OrdinalIgnoreCase))
                continue;

            var full = Path.Combine(packageRoot, rel.Replace('/', Path.DirectorySeparatorChar));
            if (!File.Exists(full))
                throw new InstallException($"В пакете отсутствует файл: {rel}");

            var actual = Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(full))).ToLowerInvariant();
            if (!string.Equals(actual, expected, StringComparison.Ordinal))
                throw new InstallException($"Файл повреждён (SHA256 не совпал): {rel}");

            checkedCount++;
        }

        if (checkedCount == 0)
            throw new InstallException("SHA256SUMS.txt не содержит файлов службы или Admin.");

        log($"Целостность пакета подтверждена: проверено файлов — {checkedCount}.");
    }

    public static void Install(string packageRoot, Action<string> log)
    {
        if (ServiceExists())
            throw new InstallException("Служба уже установлена. Используйте «Обновить».");

        VerifyPackage(packageRoot, log);

        var serviceSrc = Path.Combine(packageRoot, "Service");
        var adminSrc = Path.Combine(packageRoot, "Admin");
        var programDataExisted = Directory.Exists(DataPaths.ProgramRoot);

        log($"Копирование в {DataPaths.ProgramFilesRoot} …");
        CopyDir(serviceSrc, DataPaths.InstalledServiceDir);
        CopyDir(adminSrc, DataPaths.InstalledAdminDir);
        CopyOptional(Path.Combine(packageRoot, "SHA256SUMS.txt"),
            Path.Combine(DataPaths.ProgramFilesRoot, "SHA256SUMS.txt"));

        log("Регистрация службы (CreateServiceW) …");
        try
        {
            CreateService();
        }
        catch (Exception ex)
        {
            TryRollbackInstall(programDataExisted);
            throw new InstallException($"Не удалось зарегистрировать службу: {ex.Message}");
        }

        try
        {
            log("Настройка прав доступа (icacls) …");
            RunIcacls($"\"{DataPaths.ProgramFilesRoot}\" /grant:r \"{ServiceNames.VirtualAccount}:(OI)(CI)RX\"");

            Directory.CreateDirectory(DataPaths.ProgramRoot);
            RunIcacls(
                $"\"{DataPaths.ProgramRoot}\" /inheritance:r " +
                "/grant:r \"SYSTEM:(OI)(CI)F\" \"Administrators:(OI)(CI)F\" " +
                $"\"{ServiceNames.VirtualAccount}:(OI)(CI)RX\"");

            Directory.CreateDirectory(DataPaths.ProgramStateDir);
            RunIcacls(
                $"\"{DataPaths.ProgramStateDir}\" /inheritance:r " +
                "/grant:r \"SYSTEM:(OI)(CI)F\" \"Administrators:(OI)(CI)F\" " +
                $"\"{ServiceNames.VirtualAccount}:(OI)(CI)M\"");

            log("Запуск службы …");
            StartAndWait();
        }
        catch (Exception ex)
        {
            log($"Откат установки: {ex.Message}");
            TryRollbackInstall(programDataExisted);
            throw new InstallException($"Установка не удалась и была откачена: {ex.Message}");
        }

        log("Служба установлена и запущена.");
    }

    public static void Update(string packageRoot, Action<string> log)
    {
        if (!ServiceExists())
            throw new InstallException("Служба не установлена. Сначала выполните установку.");

        VerifyPackage(packageRoot, log);

        log("Остановка службы …");
        StopAndWait();

        var serviceDir = DataPaths.InstalledServiceDir;
        var backupDir = serviceDir + ".bak";
        if (Directory.Exists(backupDir))
            Directory.Delete(backupDir, recursive: true);

        if (Directory.Exists(serviceDir))
        {
            log("Резервная копия текущей версии …");
            Directory.Move(serviceDir, backupDir);
        }

        log("Копирование новой версии …");
        CopyDir(Path.Combine(packageRoot, "Service"), serviceDir);

        var adminDir = DataPaths.InstalledAdminDir;
        var runningFromInstalledAdmin = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar)
            .Equals(adminDir, StringComparison.OrdinalIgnoreCase);
        if (!runningFromInstalledAdmin)
            CopyDir(Path.Combine(packageRoot, "Admin"), adminDir);

        try
        {
            log("Запуск службы …");
            StartAndWait();
        }
        catch (Exception ex)
        {
            log("Откат обновления …");
            try
            {
                if (Directory.Exists(serviceDir))
                    Directory.Delete(serviceDir, recursive: true);
                if (Directory.Exists(backupDir))
                    Directory.Move(backupDir, serviceDir);
                StartAndWait();
                log("Предыдущая версия восстановлена.");
            }
            catch (Exception rollbackEx)
            {
                log($"Откат не удался: {rollbackEx.Message}");
            }

            throw new InstallException($"Обновление не удалось: {ex.Message}");
        }

        if (Directory.Exists(backupDir))
            Directory.Delete(backupDir, recursive: true);

        log("Служба обновлена.");
    }

    public static void StartService(Action<string> log)
    {
        if (!ServiceExists())
            throw new InstallException("Служба не установлена.");
        log("Запуск службы …");
        StartAndWait();
        log("Служба запущена.");
    }

    public static void StopService(Action<string> log)
    {
        if (!ServiceExists())
            throw new InstallException("Служба не установлена.");
        log("Остановка службы …");
        StopAndWait();
        log("Служба остановлена.");
    }

    public static void Uninstall(bool deleteData, Action<string> log)
    {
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
        if (!ServiceExists())
            throw new InstallException("Служба не установлена — публиковать расписания рано.");

        var sid = envelope.PublisherSid;
        if (string.IsNullOrWhiteSpace(sid))
        {
            sid = System.Security.Principal.WindowsIdentity.GetCurrent().User?.Value ?? string.Empty;
        }

        if (string.IsNullOrWhiteSpace(sid))
            throw new InstallException("Не удалось определить SID публикатора.");

        var doc = DefinitionExport.Build(envelope.Deck);
        var json = DefinitionExport.Serialize(doc);

        Directory.CreateDirectory(DataPaths.ProgramRoot);
        var tmp = DataPaths.DefinitionsFile + ".tmp";
        File.WriteAllText(tmp, json, new UTF8Encoding(false));
        if (File.Exists(DataPaths.DefinitionsFile))
            File.Replace(tmp, DataPaths.DefinitionsFile, null, ignoreMetadataErrors: true);
        else
            File.Move(tmp, DataPaths.DefinitionsFile);

        new PublisherInfo
        {
            Sid = sid,
            Name = string.IsNullOrWhiteSpace(envelope.PublisherName)
                ? System.Security.Principal.WindowsIdentity.GetCurrent().Name
                : envelope.PublisherName,
            PublishedUtc = DateTime.UtcNow,
        }.Save();

        // definitions.json / publisher.json: admins+SYSTEM full, publisher read-only,
        // service read-only — nobody in Users can rewrite approved tasks (plan §6).
        foreach (var file in new[] { DataPaths.DefinitionsFile, DataPaths.PublisherFile })
        {
            RunIcacls(
                $"\"{file}\" /inheritance:r " +
                "/grant:r \"SYSTEM:F\" \"Administrators:F\" " +
                $"\"{sid}:R\" \"{ServiceNames.VirtualAccount}:R\"");
        }

        log($"Опубликовано фоновых заданий: {doc.Buttons.Count}.");
        if (doc.Buttons.Count == 0)
            log("Внимание: на панели нет кнопок с расписанием — служба не будет запускать ничего.");
    }

    // ---- helpers -----------------------------------------------------------

    private static void CreateService()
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
                ChangeServiceConfig2W(service, ServiceConfigDescription, ref description);

                var sidInfo = new ServiceSidInfo { dwSidType = ServiceSidTypeUnrestricted };
                ChangeServiceConfig2W(service, ServiceConfigServiceSidInfo, ref sidInfo);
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
        if (sc.Status == ServiceControllerStatus.Running)
            return;
        sc.Start();
        sc.WaitForStatus(ServiceControllerStatus.Running, TimeSpan.FromSeconds(20));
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
                return; // already gone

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
            if (!ServiceExists())
                return;
            Thread.Sleep(250);
        }
    }

    private static void TryRollbackInstall(bool programDataExisted)
    {
        try
        {
            DeleteServiceWithWait();
        }
        catch
        {
            // best effort
        }

        try
        {
            if (Directory.Exists(DataPaths.ProgramFilesRoot))
                Directory.Delete(DataPaths.ProgramFilesRoot, recursive: true);
        }
        catch
        {
            // best effort
        }

        if (!programDataExisted)
        {
            try
            {
                if (Directory.Exists(DataPaths.ProgramRoot))
                    Directory.Delete(DataPaths.ProgramRoot, recursive: true);
            }
            catch
            {
                // best effort
            }
        }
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
