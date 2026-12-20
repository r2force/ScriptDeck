using System.Collections.ObjectModel;
using System.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using ScriptDeck.Core.Model;

namespace ScriptDeck.Desktop.Services;

/// <summary>
/// One run of a panel button as shown in the «Логи» window: the command that was executed,
/// its live and final output, and the exit code. Kept in memory only (never written to disk),
/// so the journal privacy rule (metadata only) still holds.
/// </summary>
public sealed class RunLogEntry : ObservableObject
{
    private RunStatus? _status;
    private int? _exitCode;
    private TimeSpan _duration;
    private string _output = string.Empty;
    private string? _error;

    private readonly CancellationTokenSource _cts;

    internal RunLogEntry(ScriptButton button, string workDir, RunSource source, CancellationTokenSource cts)
    {
        ButtonId = button.Id;
        Label = button.Label;
        Interpreter = button.Interpreter == InterpreterKind.PowerShell
            ? "Windows PowerShell 5.1 (powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File bootstrap.ps1)"
            : "cmd.exe (/d /s /c)";
        Command = button.Script;
        WorkingDirectory = string.IsNullOrWhiteSpace(button.WorkingDirectory) ? workDir : button.WorkingDirectory!;
        Source = source;
        StartedLocal = DateTime.Now;
        _cts = cts;
    }

    public Guid ButtonId { get; }

    public string Label { get; }

    public string Interpreter { get; }

    /// <summary>Exact script text that was executed.</summary>
    public string Command { get; }

    public string WorkingDirectory { get; }

    public RunSource Source { get; }

    public DateTime StartedLocal { get; }

    /// <summary>Null while the run is still going.</summary>
    public RunStatus? Status
    {
        get => _status;
        private set
        {
            if (SetProperty(ref _status, value))
            {
                OnPropertyChanged(nameof(IsRunning));
                OnPropertyChanged(nameof(StatusText));
            }
        }
    }

    public bool IsRunning => _status is null;

    public int? ExitCode
    {
        get => _exitCode;
        private set => SetProperty(ref _exitCode, value);
    }

    public TimeSpan Duration
    {
        get => _duration;
        private set => SetProperty(ref _duration, value);
    }

    public string Output
    {
        get => _output;
        private set => SetProperty(ref _output, value);
    }

    public string? Error
    {
        get => _error;
        private set => SetProperty(ref _error, value);
    }

    public string TimeText => StartedLocal.ToString("dd.MM HH:mm:ss");

    public string StatusText => _status switch
    {
        null => "Выполняется…",
        RunStatus.Success => "Успешно",
        RunStatus.Failed => "Ошибка",
        RunStatus.Cancelled => "Отменено",
        RunStatus.Timeout => "Тайм-аут",
        RunStatus.PolicyBlocked => "Запрещено политикой ExecutionPolicy",
        RunStatus.Rejected => "Уже выполняется",
        RunStatus.Error => "Не удалось запустить",
        _ => _status.ToString(),
    };

    public string ExitCodeText => ExitCode?.ToString() ?? "—";

    public string DurationText => $"{Duration.TotalSeconds:0.0} с".Replace('.', ',');

    /// <summary>Stops the run (tree kill via the runner's job object). No-op when already finished.</summary>
    public void Cancel()
    {
        if (IsRunning)
            _cts.Cancel();
    }

    internal void SetLiveOutput(string text)
    {
        if (IsRunning)
            Output = text;
    }

    internal void Complete(RunOutcome outcome)
    {
        Output = outcome.Output;
        ExitCode = outcome.ExitCode;
        Duration = outcome.Duration;
        Error = outcome.Error;
        Status = outcome.Status;
        OnPropertyChanged(nameof(ExitCodeText));
        OnPropertyChanged(nameof(DurationText));
    }
}

/// <summary>Per-button run history for the current session (newest first).</summary>
public sealed class RunLog
{
    /// <summary>Bounded so that large outputs cannot accumulate without limit.</summary>
    public const int MaxEntriesPerButton = 10;

    private readonly Dictionary<Guid, ObservableCollection<RunLogEntry>> _byButton = new();

    public ObservableCollection<RunLogEntry> For(Guid buttonId)
    {
        if (!_byButton.TryGetValue(buttonId, out var list))
        {
            list = new ObservableCollection<RunLogEntry>();
            _byButton[buttonId] = list;
        }
        return list;
    }

    public RunLogEntry Begin(ScriptButton button, string workDir, RunSource source, CancellationTokenSource cts)
    {
        var entry = new RunLogEntry(button, workDir, source, cts);
        var list = For(button.Id);
        list.Insert(0, entry);
        while (list.Count > MaxEntriesPerButton)
            list.RemoveAt(list.Count - 1);
        return entry;
    }
}
