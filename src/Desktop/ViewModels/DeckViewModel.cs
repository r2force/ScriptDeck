using System.Text.Json;
using System.Collections.ObjectModel;
using System.IO;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.Services;
using ScriptDeck.Runner;

namespace ScriptDeck.Desktop.ViewModels;

/// <summary>The panel grid: layout, editing, manual runs and persistence (deck.json).</summary>
public sealed class DeckViewModel : ObservableObject
{
    private readonly DeckStore _store = new();
    private readonly IDialogService _dialogs;
    private readonly JournalViewModel _journal;
    private readonly Action<string> _toast;
    private DeckDocument _doc;
    private bool _isEditMode;
    private int _columns;
    private int _rows;

    public DeckViewModel(IDialogService dialogs, JournalViewModel journal, Action<string> toast)
    {
        _dialogs = dialogs;
        _journal = journal;
        _toast = toast;

        var loaded = _store.Load();
        _doc = loaded.Document;
        if (loaded.Status == DeckLoadStatus.Corrupted)
        {
            toast(
                "Файл настроек повреждён и не был перезаписан. " +
                "Открыта пустая панель; исходный файл пока не изменён.");
        }

        if (_store.IsReadOnly)
            toast("Файл панели недоступен или создан более новой версией. Изменения отключены.");

        _columns = _doc.Columns;
        _rows = _doc.Rows;

        ToggleEditCommand = new RelayCommand(() =>
        {
            IsEditMode = !IsEditMode;
            _toast(IsEditMode
                ? "Режим настройки: запуск отключён, можно переставлять и редактировать кнопки"
                : "Режим запуска включён");
        });
        RebuildCells();
    }

    public DeckDocument Document => _doc;

    public ObservableCollection<KeyCellViewModel> Cells { get; } = new();

    public ICommand ToggleEditCommand { get; }

    public int Columns
    {
        get => _columns;
        private set => SetProperty(ref _columns, value);
    }

    public int Rows
    {
        get => _rows;
        private set => SetProperty(ref _rows, value);
    }

    public bool IsEditMode
    {
        get => _isEditMode;
        set
        {
            if (SetProperty(ref _isEditMode, value))
                RebuildCells();
        }
    }

    public bool ConfirmManualRuns
    {
        get => _doc.Settings.ConfirmManualRuns;
        set
        {
            if (_store.IsReadOnly || _doc.Settings.ConfirmManualRuns == value)
                return;
            var candidate = CloneDocument();
            candidate.Settings.ConfirmManualRuns = value;
            if (Commit(candidate))
                OnPropertyChanged();
        }
    }

    public string GridSizeText => $"{Columns} × {Rows}";

    /// <summary>Cells exactly Rows×Columns; buttons outside the grid stay stored (never deleted).</summary>
    public void RebuildCells()
    {
        Columns = _doc.Columns;
        Rows = _doc.Rows;
        OnPropertyChanged(nameof(GridSizeText));

        var cells = DeckOps.BuildCells(_doc);
        Cells.Clear();
        for (var i = 0; i < cells.Length; i++)
        {
            Cells.Add(new KeyCellViewModel(
                this, cells[i], i / _doc.Columns, i % _doc.Columns, i, IsEditMode));
        }
    }

    /// <summary>Click on a cell: add / edit (in edit mode) / run.</summary>
    public async Task ActivateAsync(KeyCellViewModel cell)
    {
        if (cell.IsEmpty)
        {
            EditNew(cell.Row, cell.Column, TriggerKind.Manual);
            return;
        }

        if (IsEditMode)
        {
            EditExisting(cell);
            return;
        }

        await RunAsync(cell.Button!);
    }

    /// <summary>Right-click always opens the editor (as in the mockup).</summary>
    public void EditViaContextMenu(KeyCellViewModel cell)
    {
        if (cell.IsEmpty)
            EditNew(cell.Row, cell.Column, TriggerKind.Manual);
        else
            EditExisting(cell);
    }

    private void EditNew(int row, int column, TriggerKind presetTrigger)
    {
        if (_store.IsReadOnly)
            return;
        var button = DeckOps.CreateDefault(row, column);
        if (presetTrigger != TriggerKind.Manual)
        {
            button.Trigger = presetTrigger;
            if (presetTrigger == TriggerKind.Cron)
                button.Cron = "0 9 * * *";
        }

        var result = _dialogs.EditKey(button, isNew: true);
        if (result is null || result.Deleted)
            return;

        if (result.Saved is not null)
        {
            var candidate = CloneDocument();
            candidate.Buttons.Add(result.Saved);
            if (Commit(candidate))
                _toast("Кнопка сохранена");
            else
                RemoveFailedImage(result.Saved.ImageFile, null);
        }
    }

    private void EditExisting(KeyCellViewModel cell)
    {
        if (cell.Button is not null)
            EditButton(cell.Button);
    }

    public void EditButton(ScriptButton button, TriggerKind presetTrigger = TriggerKind.Manual)
    {
        if (_store.IsReadOnly)
            return;
        var candidate = CloneDocument();
        var copy = candidate.Buttons.SingleOrDefault(b => b.Id == button.Id);
        if (copy is null)
            return;
        var originalImage = copy.ImageFile;
        var result = _dialogs.EditKey(copy, isNew: false, presetTrigger: presetTrigger);
        if (result is null || (!result.Deleted && result.Saved is null))
            return;
        if (result.Deleted)
            candidate.Buttons.Remove(copy);
        if (Commit(candidate))
            _toast(result.Deleted ? "Кнопка удалена" : "Кнопка сохранена");
        else if (!result.Deleted)
            RemoveFailedImage(copy.ImageFile, originalImage);
    }

    private static void RemoveFailedImage(string? image, string? original)
    {
        if (image is null || image == original || !Guid.TryParseExact(Path.GetFileNameWithoutExtension(image), "N", out _))
            return;
        try { File.Delete(Path.Combine(DataPaths.ImagesDir, Path.GetFileName(image))); }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }

    private DeckDocument CloneDocument() => JsonSerializer.Deserialize<DeckDocument>(
        JsonSerializer.Serialize(_doc, DeckStore.JsonOptions), DeckStore.JsonOptions)!;

    public event Action? DeckChanged;

    private bool Commit(DeckDocument candidate)
    {
        try { _store.Save(candidate); }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or InvalidOperationException)
        {
            _toast($"Не удалось сохранить панель: {ex.Message}");
            return false;
        }
        _doc = candidate;
        RebuildCells();
        DeckChanged?.Invoke();
        return true;
    }

    /// <summary>Per-button run logs of this session (command, output, exit code).</summary>
    public RunLog Logs { get; } = new();

    /// <summary>Click on a button: the script starts at once (only the optional confirmation
    /// from settings comes first). Progress, output and the result go to <see cref="Logs"/>.</summary>
    public async Task RunAsync(ScriptButton button)
    {
        if (ConfirmManualRuns || button.ConfirmRun)
        {
            if (!_dialogs.Confirm("Запустить?", button.Label, "Запустить"))
                return;
        }

        var workDir = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        var cts = new CancellationTokenSource();
        var entry = Logs.Begin(button, workDir, RunSource.Manual, cts);
        _toast($"{button.Label}: выполняется…");

        RunOutcome outcome;
        try
        {
            outcome = await ScriptRunner.RunAsync(
                button, RunSource.Manual, workDir,
                new Progress<string>(text => entry.SetLiveOutput(text)),
                cts.Token);
        }
        catch (Exception ex)
        {
            outcome = new RunOutcome
            {
                Status = RunStatus.Error,
                Error = ex.Message,
                StartedUtc = entry.StartedLocal.ToUniversalTime(),
                FinishedUtc = DateTime.UtcNow,
                Duration = DateTime.UtcNow - entry.StartedLocal.ToUniversalTime(),
                Source = RunSource.Manual,
            };
        }

        // Not disposed on purpose: the log entry may still be asked to Cancel() from the logs window.
        entry.Complete(outcome);
        _journal.Record(button, outcome);
        _toast(outcome.Status switch
        {
            RunStatus.Success => $"{button.Label}: выполнено за {outcome.Duration.TotalSeconds:F1} с",
            RunStatus.Cancelled => $"{button.Label}: отменено",
            RunStatus.Timeout => $"{button.Label}: превышен тайм-аут",
            RunStatus.PolicyBlocked => $"{button.Label}: запрещено политикой ExecutionPolicy",
            RunStatus.Rejected => $"{button.Label}: уже выполняется",
            _ => $"{button.Label}: ошибка (код {outcome.ExitCode?.ToString() ?? \"—\"})",
        });
    }

    /// <summary>Opens the «Логи» window for one button.</summary>
    public void ShowLogs(ScriptButton button) => _dialogs.ShowLogs(button, Logs);

    public void MoveCell(int fromRow, int fromColumn, int toRow, int toColumn)
    {
        if (_store.IsReadOnly)
            return;
        var candidate = CloneDocument();
        DeckOps.MoveCell(candidate, fromRow, fromColumn, toRow, toColumn);
        Commit(candidate);
    }

    public async Task OpenSizeDialogAsync()
    {
        if (_store.IsReadOnly)
            return;
        var picked = _dialogs.PickSize(Columns, Rows);
        if (picked is null)
            return;

        var candidate = CloneDocument();
        DeckOps.SetGridSize(candidate, picked.Value.Columns, picked.Value.Rows);
        if (Commit(candidate))
            _toast($"Размер сетки: {GridSizeText} · скрытые кнопки сохранены");
        await Task.CompletedTask;
    }

    public void ResetSamples()
    {
        if (_store.IsReadOnly || !_dialogs.Confirm("Сбросить панель?", "Все изменения кнопок будут потеряны.", "Сбросить"))
            return;

        if (Commit(SampleDeck.Create()))
        {
            IsEditMode = false;
            OnPropertyChanged(nameof(ConfirmManualRuns));
            _toast("Панель сброшена к примерам");
        }
    }

    /// <summary>Re-read the deck from disk (used after external changes; currently a no-op hook).</summary>
    public void Reload()
    {
        var loaded = _store.Load();
        _doc = loaded.Document;
        RebuildCells();
    }
}
