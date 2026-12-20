using System.Collections.ObjectModel;
using System.IO;
using System.Security.Principal;
using System.Text;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Publishing;
using ScriptDeck.Core.Scheduling;
using ScriptDeck.Core.Storage;
using ScriptDeck.Core.Validation;
using ScriptDeck.Desktop.Controls;
using ScriptDeck.Desktop.Services;

namespace ScriptDeck.Desktop.ViewModels;

public sealed class ScheduleRowViewModel
{
    public ScheduleRowViewModel(ScriptButton button, DeckDocument deck)
    {
        Button = button;
        Label = button.Label;
        IconKind = Enum.TryParse(button.Icon, out LucideIcon kind) ? kind : LucideIcon.Terminal;
        var colorIndex = Math.Abs(button.ColorIndex) % SampleDeck.PaletteColors.Length;
        var brush = new System.Windows.Media.SolidColorBrush(
            (System.Windows.Media.Color)System.Windows.Media.ColorConverter.ConvertFromString(
                SampleDeck.PaletteColors[colorIndex]));
        brush.Freeze();
        ColorBrush = brush;

        IsVisible = DeckOps.IsVisible(deck, button);

        if (button.Trigger == TriggerKind.Cron && CronHelper.TryValidate(button.Cron, out _, out _))
        {
            TriggerText = button.Cron!;
            var next = CronHelper.GetNextOccurrence(button.Cron!);
            NextText = next is null
                ? "следующий запуск невозможен"
                : $"следующий: {next.Value.ToLocalTime():dd.MM.yyyy HH:mm}";
            Description = CronHelper.Describe(button.Cron);
        }
        else
        {
            TriggerText = ButtonValidator.TriggerChoices.First(c => c.Value == button.Trigger).Title;
            NextText = button.Trigger switch
            {
                TriggerKind.Logon => "при входе пользователя в систему",
                TriggerKind.Startup => "при загрузке Windows",
                _ => "вручную",
            };
            Description = string.Empty;
        }
    }

    public ScriptButton Button { get; }

    public string Label { get; }

    public LucideIcon IconKind { get; }

    public System.Windows.Media.Brush ColorBrush { get; }

    public string TriggerText { get; }

    public string NextText { get; }

    public string Description { get; }

    /// <summary>False when the button currently falls outside the visible grid (still preserved).</summary>
    public bool IsVisible { get; }
}

/// <summary>Schedule page: rows for every non-manual button, divergence with the published
/// copy and the explicit "синхронизировать" action (plan §3/§6).</summary>
public sealed class ScheduleViewModel : ObservableObject
{
    private readonly DeckViewModel _deck;
    private readonly IDialogService _dialogs;
    private readonly Action<string> _toast;
    private bool _isInSync;
    private bool _syncUnavailable;
    private bool _serviceInstalled;
    private int _scheduledCount;

    public ScheduleViewModel(DeckViewModel deck, IDialogService dialogs, Action<string> toast)
    {
        _deck = deck;
        _dialogs = dialogs;
        _toast = toast;

        _deck.DeckChanged += Refresh;
        RefreshCommand = new RelayCommand(Refresh);
        PublishCommand = new AsyncRelayCommand(PublishAsync, () => ServiceInstalled);
        AddCommand = new RelayCommand(AddSchedule);
        EditRowCommand = new RelayCommand<ScheduleRowViewModel>(row =>
        {
            if (row is not null)
            {
                _deck.EditButton(row.Button);
                Refresh();
            }
        });
    }

    public ObservableCollection<ScheduleRowViewModel> Rows { get; } = new();

    public IRelayCommand RefreshCommand { get; }

    public IRelayCommand PublishCommand { get; }

    public IRelayCommand AddCommand { get; }

    public IRelayCommand<ScheduleRowViewModel> EditRowCommand { get; }

    public bool IsInSync
    {
        get => _isInSync;
        private set => SetProperty(ref _isInSync, value);
    }

    public int ScheduledCount
    {
        get => _scheduledCount;
        private set => SetProperty(ref _scheduledCount, value);
    }

    public string SyncText => !ServiceInstalled
        ? "Служба не установлена или недоступна"
        : _syncUnavailable
            ? "Не удалось проверить опубликованную копию"
            : IsInSync ? "Расписания опубликованы и совпадают с панелью" : "Есть несинхронизированные изменения";

    public bool ServiceInstalled => _serviceInstalled;

    public void Refresh()
    {
        Rows.Clear();
        foreach (var b in _deck.Document.Buttons.Where(b => b.Trigger != TriggerKind.Manual))
            Rows.Add(new ScheduleRowViewModel(b, _deck.Document));

        ScheduledCount = Rows.Count;
        _serviceInstalled = ServiceAdminController.IsInstalled();
        IsInSync = ComputeInSync();
        OnPropertyChanged(nameof(SyncText));
        OnPropertyChanged(nameof(ServiceInstalled));
        PublishCommand.NotifyCanExecuteChanged();
    }

    private bool ComputeInSync()
    {
        _syncUnavailable = false;
        try
        {
            var published = File.ReadAllText(DataPaths.DefinitionsFile);
            return DefinitionExport.IsInSync(_deck.Document, published);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            _syncUnavailable = true;
            return false;
        }
    }

    private async Task PublishAsync()
    {
        string? pending = null;
        try
        {
            using var identity = WindowsIdentity.GetCurrent();
            var envelope = new PublishEnvelope
            {
                Deck = _deck.Document,
                PublisherSid = identity.User?.Value ?? string.Empty,
                PublisherName = identity.Name,
            };

            Directory.CreateDirectory(DataPaths.LocalRoot);
            pending = Path.Combine(DataPaths.LocalRoot, $"publish-{Guid.NewGuid():N}.json");
            File.WriteAllText(
                pending,
                System.Text.Json.JsonSerializer.Serialize(envelope, DeckStore.JsonOptions),
                new UTF8Encoding(false));

            var exit = await Task.Run(() => ServiceAdminController.RunAdminAsync($"publish \"{pending}\""));
            Refresh();
            _toast(exit switch { 0 => "Расписания опубликованы", -1 => "Отменено в UAC", 2 => "Публикация отменена", _ => $"Публикация не выполнена (код {exit})" });
        }
        catch (Exception ex)
        {
            _toast($"Публикация: {ex.Message}");
        }
        finally
        {
            if (pending is not null)
            {
                try { File.Delete(pending); }
                catch (Exception ex) when (ex is IOException or UnauthorizedAccessException) { }
            }
        }
    }

    private void AddSchedule()
    {
        var candidates = _deck.Document.Buttons.Where(b => b.Trigger == TriggerKind.Manual).ToList();
        if (candidates.Count == 0)
        {
            _toast("Сначала добавьте кнопку на панели");
            return;
        }

        var picked = _dialogs.PickButton(candidates, "Выберите кнопку для расписания");
        if (picked is null)
            return;

        _deck.EditButton(picked, TriggerKind.Cron);
    }
}
