using System.Security.Cryptography;
using ScriptDeck.Core.Storage;
using Xunit;

namespace ScriptDeck.UnitTests;

public sealed class PackageValidatorTests : IDisposable
{
    private readonly string _root = Directory.CreateTempSubdirectory("scriptdeck-package-").FullName;

    [Fact]
    public void VerifyRequiresExactCoverageAndSupportsUnicodePaths()
    {
        string[] paths = ["Desktop/ScriptDeck.exe", "Admin/ScriptDeck.Admin.exe", "Service/ScriptDeck.Service.exe", "Service/тестовый файл.dll"];
        var contents = new byte[] { 1, 2, 3 };
        var hash = Convert.ToHexString(SHA256.HashData(contents));
        foreach (var path in paths)
        {
            var full = Path.Combine(_root, path);
            Directory.CreateDirectory(Path.GetDirectoryName(full)!);
            File.WriteAllBytes(full, contents);
        }
        var manifest = Path.Combine(_root, "SHA256SUMS.txt");
        var lines = paths.Select(path => $"{hash}  {path}").ToArray();
        File.WriteAllLines(manifest, lines);
        Assert.Equal(paths.Length, PackageValidator.Verify(_root));
        File.WriteAllLines(manifest, lines[..^1]);
        Assert.Throws<InvalidDataException>(() => PackageValidator.Verify(_root));
        File.WriteAllLines(manifest, lines.Append($"{hash}  ../outside.dll"));
        Assert.Throws<InvalidDataException>(() => PackageValidator.Verify(_root));
        File.WriteAllLines(manifest, lines);
        File.WriteAllBytes(Path.Combine(_root, paths[^1]), [42]);
        Assert.Throws<InvalidDataException>(() => PackageValidator.Verify(_root));
    }

    public void Dispose() => Directory.Delete(_root, recursive: true);
}
