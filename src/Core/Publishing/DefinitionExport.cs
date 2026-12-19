using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;

namespace ScriptDeck.Core.Publishing;

/// <summary>The file the GUI hands to the elevated Admin tool for review before publishing.</summary>
public sealed class PublishEnvelope
{
    public int Version { get; set; } = 1;

    public DateTime CreatedUtc { get; set; } = DateTime.UtcNow;

    public string PublisherSid { get; set; } = string.Empty;

    public string PublisherName { get; set; } = string.Empty;

    /// <summary>Full local deck; the Admin publishes only non-manual buttons.</summary>
    public DeckDocument Deck { get; set; } = new();
}

/// <summary>
/// Builds the service-side view of the panel and compares it with the published copy, so the
/// GUI can show "есть несинхронизированные изменения" instead of silently changing an approved
/// background task (plan §3/§6).
/// </summary>
public static class DefinitionExport
{
    public static DeckDocument Build(DeckDocument local)
    {
        var doc = new DeckDocument
        {
            Version = local.Version,
            Columns = local.Columns,
            Rows = local.Rows,
            Settings = new DeckSettings(),
            Buttons = local.Buttons
                .Where(b => b.Trigger != TriggerKind.Manual)
                .Select(Clone)
                .ToList(),
        };
        return doc;
    }

    public static string Serialize(DeckDocument doc) =>
        JsonSerializer.Serialize(doc, DeckStore.JsonOptions);

    /// <summary>Canonical bytes actually written to ProgramData — used for hashing both sides.</summary>
    public static byte[] CanonicalBytes(DeckDocument doc) =>
        Encoding.UTF8.GetBytes(Serialize(doc));

    public static string Sha256Hex(byte[] data) =>
        Convert.ToHexString(SHA256.HashData(data)).ToLowerInvariant();

    /// <summary>True when the published definitions match what the local panel would publish.</summary>
    public static bool IsInSync(DeckDocument local, string? publishedJson)
    {
        if (publishedJson is null)
            return false;

        try
        {
            var published = JsonSerializer.Deserialize<DeckDocument>(publishedJson, DeckStore.JsonOptions);
            if (published is null)
                return false;

            var a = Sha256Hex(CanonicalBytes(Build(local)));
            var b = Sha256Hex(CanonicalBytes(published));
            return string.Equals(a, b, StringComparison.Ordinal);
        }
        catch (JsonException)
        {
            return false;
        }
    }

    private static ScriptButton Clone(ScriptButton b) => new()
    {
        Id = b.Id,
        Row = b.Row,
        Column = b.Column,
        Label = b.Label,
        Icon = b.Icon,
        ColorIndex = b.ColorIndex,
        ImageFile = b.ImageFile,
        Interpreter = b.Interpreter,
        Script = b.Script,
        WorkingDirectory = b.WorkingDirectory,
        TimeoutSeconds = b.TimeoutSeconds,
        ConfirmRun = b.ConfirmRun,
        Trigger = b.Trigger,
        Cron = b.Cron,
        DefinitionVersion = b.DefinitionVersion,
        LastRunUtc = null,
    };
}
