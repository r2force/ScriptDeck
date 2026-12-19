using System.Text.Json;
using ScriptDeck.Core.Storage;

namespace ScriptDeck.Core.Publishing;

/// <summary>Who last published definitions to the service. The SID authorizes status-pipe
/// clients, so one non-privileged account cannot read another account's history (plan §6).</summary>
public sealed class PublisherInfo
{
    public int Version { get; set; } = 1;

    public string Sid { get; set; } = string.Empty;

    public string Name { get; set; } = string.Empty;

    public DateTime PublishedUtc { get; set; } = DateTime.UtcNow;

    public static PublisherInfo? Load(string? path = null)
    {
        path ??= DataPaths.PublisherFile;
        try
        {
            if (!File.Exists(path))
                return null;
            return JsonSerializer.Deserialize<PublisherInfo>(File.ReadAllText(path), DeckStore.JsonOptions);
        }
        catch (Exception ex) when (ex is JsonException or IOException)
        {
            return null;
        }
    }

    public void Save(string? path = null)
    {
        path ??= DataPaths.PublisherFile;
        var dir = Path.GetDirectoryName(path);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);

        var tmp = path + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(this, DeckStore.JsonOptions));
        if (File.Exists(path))
            File.Replace(tmp, path, null, ignoreMetadataErrors: true);
        else
            File.Move(tmp, path);
    }
}
