namespace ScriptDeck.Core.Model;

/// <summary>Terminal state of one script run.</summary>
public enum RunStatus
{
    Running,
    Success,
    Failed,
    Cancelled,
    Timeout,
    /// <summary>Windows ExecutionPolicy forbade the script; the GUI explains how to unblock.</summary>
    PolicyBlocked,
    /// <summary>Another instance of the same task is already running.</summary>
    Rejected,
    /// <summary>The run could not even start (bad working directory, missing interpreter, ...).</summary>
    Error,
}

/// <summary>Who started the run — shown in the journal.</summary>
public enum RunSource
{
    Manual,
    Cron,
    Logon,
    Startup,
}

/// <summary>One journal row.</summary>
public sealed class RunRecord
{
    public long Id { get; set; }

    public string ButtonId { get; set; } = string.Empty;

    public string ButtonLabel { get; set; } = string.Empty;

    public RunSource Source { get; set; }

    public RunStatus Status { get; set; }

    /// <summary>UTC start time (ISO 8601 round-trip in SQLite).</summary>
    public DateTime StartedUtc { get; set; }

    public DateTime? FinishedUtc { get; set; }

    public long? DurationMs { get; set; }

    public int? ExitCode { get; set; }

    /// <summary>Short error text (stderr tail). Script bodies and full output are never persisted.</summary>
    public string? Error { get; set; }
}

/// <summary>Result of a single execution, returned by the Runner.</summary>
public sealed class RunOutcome
{
    public required RunStatus Status { get; init; }

    public int? ExitCode { get; init; }

    public TimeSpan Duration { get; init; }

    /// <summary>Combined stderr (truncated to a sane length) — used for classification and UI.</summary>
    public string? Error { get; init; }

    /// <summary>Combined stdout+stderr captured for the live run window (in memory only).</summary>
    public string Output { get; init; } = string.Empty;

    public bool OutputTruncated { get; init; }

    public DateTime StartedUtc { get; init; }

    public DateTime FinishedUtc { get; init; }

    public RunSource Source { get; init; }
}
