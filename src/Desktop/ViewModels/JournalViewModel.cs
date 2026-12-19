using System.Collections.ObjectModel;
using System.Windows.Media;
using CommunityToolkit.Mvvm.ComponentModel;
using ScriptDeck.Core.Ipc;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.Controls;

namespace ScriptDeck.Desktop.ViewModels;

public sealed class JournalItemViewModel
{
    public JournalItemViewModel(RunRecord record)
    {
        TimeText = record.StartedUtc.ToLocalTime().ToString("HH:mm:ss");
        Label = record.ButtonLabel;
        SourceText = record.Source switch
        {
            RunSource.Manual => "Вручную",
            RunSource.Cron => "Расписание",
            RunSource.Logon => "Вход",
            RunSource.Startup => "Загрузка",
            _ => record.Source.ToString(),
        };
        DurationText = record.DurationMs is null
            ? "—"
            : $"{record.DurationMs.Value / 1000.0:0.0} с".Replace('.', ',');
        (StatusText, StatusIcon, StatusBrush) = MapStatus(record.Status, record.ExitCode);
        Error = record.Error;
    }

    public string TimeText { get; }

    public string Label { get; }

    public string SourceText { get; }

    public string DurationText { get; }

    public string StatusText { get; }

    public LucideIcon StatusIcon { get; }

    public Brush StatusBrush { get; }

    public string? Error { get; }

    private static (string, LucideIcon, Brush) MapStatus(RunStatus status, int? exitCode)
    {
        var ok = Frozen(0x62e5bd);
        var bad = Frozen(0xff747c);
        var warn = Frozen(0xffbf60);

        return status switch
        {
            RunStatus.Success => ("Успешно", LucideIcon.CircleCheck, ok),
            RunStatus.Failed => ($"Ошибка · код {exitCode?.ToString() ?? "—"}", LucideIcon.CircleX, bad),
            RunStatus.Cancelled => ("Отменено", LucideIcon.X, warn),
            RunStatus.Timeout => ("Тайм-аут", LucideIcon.Timer, warn),
            RunStatus.PolicyBlocked => ("Запрещено политикой", LucideIcon.ShieldCheck, warn),
            RunStatus.Rejected => ("Уже выполняется", LucideIcon.Ban, warn),
            RunStatus.Error => ("Ошибка запуска", LucideIcon.CircleX, bad),
            _ => ("Выполняется", LucideIcon.Clock, ok),
        };
    }

    private static Brush Frozen(int rgb)
    {
        var brush = new SolidColorBrush(Color.FromRgb((byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb));
        brush.Freeze();
        return brush;
    }
}

/// <summary>Journal page + dashboard "последние запуски" (local runs, plus service runs read
/// over the status pipe when the service is available).</summary>
public sealed class JournalViewModel : ObservableObject
{
    private readonly HistoryStore _store = new();

    public JournalViewModel()
    {
        try
        {
            _store.PurgeExpired();
        }
        catch
        {
            // retention purge must not block startup
        }

        Reload();
    }

    public ObservableCollection<JournalItemViewModel> Items { get; } = new();

    public ObservableCollection<JournalItemViewModel> RecentItems { get; } = new();

    public ObservableCollection<JournalItemViewModel> ServiceItems { get; } = new();

    public bool HasLocalItems => Items.Count > 0;

    public bool HasServiceItems => ServiceItems.Count > 0;

    public void Reload()
    {
        Replace(Items, _store.GetRecent(200).Select(r => new JournalItemViewModel(r)));
        Replace(RecentItems, Items.Take(3));
        OnPropertyChanged(nameof(HasLocalItems));
    }

    public void Record(ScriptButton button, RunOutcome outcome)
    {
        try
        {
            _store.InsertOutcome(button, outcome);
            Reload();
        }
        catch
        {
            // never break the run flow because of the journal
        }
    }

    public void Clear()
    {
        _store.Clear();
        Reload();
    }

    /// <summary>Best-effort fetch of background runs from the service pipe (plan §6).</summary>
    public void LoadServiceRuns()
    {
        var response = StatusPipeClient.Query(PipeProtocol.CmdHistory, limit: 50);
        if (response?.Runs is null || response.Error is not null)
        {
            ServiceItems.Clear();
            OnPropertyChanged(nameof(HasServiceItems));
            return;
        }

        Replace(ServiceItems, response.Runs.Select(r => new JournalItemViewModel(r)));
        OnPropertyChanged(nameof(HasServiceItems));
    }

    private static void Replace<T>(ObservableCollection<T> target, IEnumerable<T> items)
    {
        target.Clear();
        foreach (var item in items)
            target.Add(item);
    }
}
