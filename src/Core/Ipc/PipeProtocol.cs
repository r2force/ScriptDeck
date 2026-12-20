using System.Text.Json;
using System.Text.Json.Serialization;

namespace ScriptDeck.Core.Ipc;

/// <summary>Constants of the local status pipe protocol (plan §6).</summary>
public static class PipeProtocol
{
    /// <summary>Short name; full path becomes \\.\pipe\ScriptDeck.Status.</summary>
    public const string Name = "ScriptDeck.Status";

    /// <summary>Protocol version — bumped on breaking changes, rejected by peers.</summary>
    public const int Version = 1;

    /// <summary>Hard message size limit (plan §6: "ограничить размер сообщений").</summary>
    public const int MaxMessageBytes = 64 * 1024;

    public const string CmdReady = "ready";
    public const string CmdStatus = "status";
    public const string CmdHistory = "history";

    public static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.CamelCase) },
    };
}

public sealed class StatusRequest
{
    public int V { get; set; } = PipeProtocol.Version;

    public string Cmd { get; set; } = PipeProtocol.CmdStatus;

    /// <summary>Max rows for the history command.</summary>
    public int Limit { get; set; } = 50;
}

public sealed class StatusResponse
{
    public int V { get; set; } = PipeProtocol.Version;

    public DateTime NowUtc { get; set; } = DateTime.UtcNow;

    public string ServiceState { get; set; } = "unknown";

    public int ScheduledTasks { get; set; }

    public DateTime? LastTickUtc { get; set; }

    public DateTime? NextOccurrenceUtc { get; set; }

    /// <summary>Present for the history command; null for status.</summary>
    public List<Model.RunRecord>? Runs { get; set; }

    public string? Error { get; set; }
}
