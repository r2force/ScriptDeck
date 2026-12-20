using System.Collections.ObjectModel;
using System.IO;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.Services;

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
            if (_doc.Settings.ConfirmManualRuns == value)
                return;
            _doc.Settings.ConfirmManualRuns = value;
            Save();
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

    private void Save()
    {
        _store.Save(_doc);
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
            _doc.Buttons.Add(result.Saved);
            Save();
            RebuildCells();
            _toast("Кнопка сохранена");
        }
    }

    private void EditExisting(KeyCellViewModel cell)
    {
        var result = _dialogs.EditKey(cell.Button, isNew: false);
        if (result is null)
            return;

        if (result.Deleted)
        {
            DeleteButton(cell.Button!);
            return;
        }

        if (result.Saved is not null)
        {
            Save();
            RebuildCells();
            _toast("Кнопка сохранена");
        }
    }

    /// <summary>Used by the schedule page when a button must be edited (any position).</summary>
    public void EditButton(ScriptButton button) =>
        EditExisting(new KeyCellViewModel(this, button, button.Row, button.Column, 0, true));

    private void DeleteButton(ScriptButton button)
    {
        if (!_dialogs.Confirm("Удалить кнопку?", button.Label, "Удалить"))
            return;

        _doc.Buttons.Remove(button);
        if (button.ImageFile is not null)
        {
            try
            {
                var path = Path.Combine(DataPaths.ImagesDir, button.ImageFile);
                if (File.Exists(path))
                    File.Delete(path);
            }
            catch (IOException)
            {
                // orphan image is harmless
            }
            catch (UnauthorizedAccessException)
            {
            }
        }

        Save();
        RebuildCells();
        _toast("Кнопка удалена");
    }

    public async Task RunAsync(ScriptButton button)
    {
        if (ConfirmManualRuns || button.ConfirmRun)
        {
            if (!_dialogs.Confirm("Запустить?", button.Label, "Запустить"))
                return;
        }

        _dialogs.ShowRun(
            button,
            RunSource.Manual,
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
            outcome =>
            {
                _journal.Record(button, outcome);
                _toast(outcome.Status switch
                {
                    RunStatus.Success => $"{button.Label}: выполнено за {outcome.Duration.TotalSeconds:F1} с",
                    RunStatus.Cancelled => $"{button.Label}: отменено",
                    RunStatus.Timeout => $"{button.Label}: превышен тайм-аут",
                    RunStatus.PolicyBlocked => $"{button.Label}: запрещено политикой ExecutionPolicy",
                    RunStatus.Rejected => $"{button.Label}: уже выполняется",
                    _ => $"{button.Label}: ошибка (код {outcome.ExitCode?.ToString() ?? "—"})",
                });
            });
    }

    public void MoveCell(int fromRow, int fromColumn, int toRow, int toColumn)
    {
        DeckOps.MoveCell(_doc, fromRow, fromColumn, toRow, toColumn);
        Save();
        RebuildCells();
    }

    public async Task OpenSizeDialogAsync()
    {
        var picked = _dialogs.PickSize(Columns, Rows);
        if (picked is null)
            return;

        DeckOps.SetGridSize(_doc, picked.Value.Columns, picked.Value.Rows);
        Save();
        RebuildCells();
        _toast($"Размер сетки: {GridSizeText} · скрытые кнопки сохранены");
        await Task.CompletedTask;
    }

    public void ResetSamples()
    {
        if (!_dialogs.Confirm("Сбросить панель?", "Все изменения кнопок будут потеряны.", "Сбросить"))
            return;

        _doc = SampleDeck.Create();
        Save();
        IsEditMode = false;
        RebuildCells();
        _toast("Панель сброшена к примерам");
    }

    /// <summary>Re-read the deck from disk (used after external changes; currently a no-op hook).</summary>
    public void Reload()
    {
        var loaded = _store.Load();
        _doc = loaded.Document;
        RebuildCells();
    }
}
