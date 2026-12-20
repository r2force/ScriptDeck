using System.Diagnostics;
using System.Reflection;
using System.Security.Cryptography;

namespace ScriptDeck.Core.Storage;

public static class PackageValidator
{
    private const string Catalog = "ScriptDeck.cat";
    public static string? PublisherThumbprint { get; } = typeof(PackageValidator).Assembly
        .GetCustomAttributes<AssemblyMetadataAttribute>()
        .FirstOrDefault(a => a.Key == "ScriptDeckPublisherThumbprint")?.Value;
    public static int Verify(string root)
    {
        if (!string.IsNullOrWhiteSpace(PublisherThumbprint))
            VerifyPublisher(root, PublisherThumbprint);
        string[] required = ["Desktop/ScriptDeck.exe", "Admin/ScriptDeck.Admin.exe", "Service/ScriptDeck.Service.exe"];
        var files = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var relative in required)
            if (!File.Exists(Path.Combine(root, relative)))
                throw new InvalidDataException($"В пакете отсутствует файл: {relative}");

        void Collect(string directory)
        {
            foreach (var path in Directory.EnumerateFileSystemEntries(directory))
            {
                var attributes = File.GetAttributes(path);
                if ((attributes & FileAttributes.ReparsePoint) != 0)
                    throw new InvalidDataException($"Ссылки в пакете не допускаются: {path}");
                if ((attributes & FileAttributes.Directory) != 0)
                    Collect(path);
                else
                {
                    var relative = Path.GetRelativePath(root, path).Replace(Path.DirectorySeparatorChar, '/');
                    if (!relative.Equals("SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase) &&
                        !relative.Equals(Catalog, StringComparison.OrdinalIgnoreCase))
                        files.Add(relative, path);
                }
            }
        }

        Collect(root);
        var count = 0;
        foreach (var line in File.ReadLines(Path.Combine(root, "SHA256SUMS.txt")))
        {
            if (line.Length < 67 || line[64] != ' ' || line[65] != ' ' ||
                !files.Remove(line[66..], out var path))
                throw new InvalidDataException($"Недопустимая или повторная запись манифеста: {line}");
            using var stream = File.OpenRead(path);
            if (!Convert.ToHexString(SHA256.HashData(stream)).Equals(line[..64], StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException($"Контрольная сумма не совпала: {line[66..]}");
            count++;
        }
        if (files.Count > 0)
            throw new InvalidDataException($"В манифесте отсутствует файл: {files.Keys.First()}");
        return count;
    }
    private static void VerifyPublisher(string root, string thumbprint)
    {
        var catalog = Path.Combine(root, Catalog);
        if (!File.Exists(catalog) || (File.GetAttributes(catalog) & FileAttributes.ReparsePoint) != 0)
            throw new InvalidDataException("Отсутствует подписанный каталог издателя.");
        var psi = new ProcessStartInfo
        {
            FileName = Path.Combine(Environment.SystemDirectory, "WindowsPowerShell", "v1.0", "powershell.exe"),
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        psi.ArgumentList.Add("-NoProfile");
        psi.ArgumentList.Add("-NonInteractive");
        psi.ArgumentList.Add("-Command");
        psi.ArgumentList.Add("""
            $ErrorActionPreference = 'Stop'
            $catalog = Join-Path $env:SCRIPTDECK_PACKAGE_ROOT 'ScriptDeck.cat'
            $signature = Get-AuthenticodeSignature -LiteralPath $catalog
            if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $env:SCRIPTDECK_EXPECTED_SIGNER) { exit 1 }
            $paths = Get-ChildItem -LiteralPath $env:SCRIPTDECK_PACKAGE_ROOT -Force | Where-Object Name -ne 'ScriptDeck.cat' | Select-Object -ExpandProperty FullName
            if ((Test-FileCatalog -Path $paths -CatalogFilePath $catalog) -ne 'Valid') { exit 1 }
            exit 0
            """);
        psi.Environment["SCRIPTDECK_PACKAGE_ROOT"] = Path.GetFullPath(root);
        psi.Environment["SCRIPTDECK_EXPECTED_SIGNER"] = thumbprint;
        using var process = Process.Start(psi) ?? throw new InvalidOperationException("Не запустилась проверка издателя.");
        if (!process.WaitForExit(30_000))
        {
            process.Kill();
            throw new TimeoutException("Истекло время проверки издателя.");
        }
        if (process.ExitCode != 0)
            throw new InvalidDataException("Подпись издателя или подписанный состав пакета не прошли проверку.");
    }
}
