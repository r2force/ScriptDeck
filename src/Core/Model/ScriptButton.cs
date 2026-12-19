namespace ScriptDeck.Core.Model;

/// <summary>How a button's script is executed.</summary>
public enum InterpreterKind
{
    PowerShell,
    Cmd,
}

/// <summary>What starts a button. Logoff/shutdown triggers are intentionally not part of v1
/// (the product requirement to run at logoff and system shutdown was explicitly waived).</summary>
public enum TriggerKind
{
    Manual,
    Cron,
    Logon,
    Startup,
}

/// <summary>A single panel button. Persistence is JSON (see <see cref="Storage.DeckStore"/>).</summary>
public sealed class ScriptButton
{
    public Guid Id { get; set; } = Guid.NewGuid();

    /// <summary>0-based row of the button inside the grid.</summary>
    public int Row { get; set; }

    /// <summary>0-based column of the button inside the grid.</summary>
    public int Column { get; set; }

    public string Label { get; set; } = string.Empty;

    /// <summary>Name of a built-in <c>LucideIcon</c>; empty when <see cref="ImageFile"/> is set.</summary>
    public string Icon { get; set; } = "Terminal";

    /// <summary>Index into the built-in color palette.</summary>
    public int ColorIndex { get; set; }

    /// <summary>File name (not full path) of the imported picture inside the images folder.</summary>
    public string? ImageFile { get; set; }

    public InterpreterKind Interpreter { get; set; } = InterpreterKind.PowerShell;

    public string Script { get; set; } = string.Empty;

    public string? WorkingDirectory { get; set; }

    /// <summary>Hard timeout in seconds (default 5 minutes per the plan).</summary>
    public int TimeoutSeconds { get; set; } = 300;

    /// <summary>Ask for an extra confirmation before a manual run of this button.</summary>
    public bool ConfirmRun { get; set; }

    public TriggerKind Trigger { get; set; } = TriggerKind.Manual;

    /// <summary>Five-field cron expression when <see cref="Trigger"/> is <see cref="TriggerKind.Cron"/>.</summary>
    public string? Cron { get; set; }

    /// <summary>
    /// Bumped on every definition change. The published (service-side) copy carries its own
    /// version, so the GUI can show a divergence and offer an explicit re-publish instead of
    /// silently changing an approved background task.
    /// </summary>
    public int DefinitionVersion { get; set; } = 1;

    public DateTime? LastRunUtc { get; set; }
}

public sealed class DeckSettings
{
    /// <summary>Ask "запустить?" before every manual run.</summary>
    public bool ConfirmManualRuns { get; set; }
}

/// <summary>Root of the versioned JSON document stored in LocalAppData\ScriptDeck\deck.json.</summary>
public sealed class DeckDocument
{
    public const int CurrentVersion = 1;

    public int Version { get; set; } = CurrentVersion;

    public int Columns { get; set; } = 4;

    public int Rows { get; set; } = 3;

    public List<ScriptButton> Buttons { get; set; } = new();

    public DeckSettings Settings { get; set; } = new();
}
