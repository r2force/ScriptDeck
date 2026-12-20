using System.Security.Cryptography;

namespace ScriptDeck.Core.Storage;

public static class PackageValidator
{
    public static int Verify(string root)
    {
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
                    if (!relative.Equals("SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase))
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
}
