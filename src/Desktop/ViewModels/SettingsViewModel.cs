using System.IO;
using System.Diagnostics;
using System.Windows.Input;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.Services;

namespace ScriptDeck.Desktop.ViewModels;

/// <summary>Settings page (grid size, run confirmation, samples, data folder).</summary>
public sealed class SettingsViewModel : ObservableObject
{
    private readonly DeckViewModel _deck;
    private readonly IDialogService _dialogs;
    private readonly Action<string> _toast;

    public SettingsViewModel(DeckViewModel deck, IDialogService dialogs, Action<string> toast)
    {
        _deck = deck;
        _dialogs = dialogs;
        _toast = toast;

        OpenSizeCommand = new RelayCommand(() => _ = _deck.OpenSizeDialogAsync());
        ResetCommand = new RelayCommand(() =>
        {
            _deck.ResetSamples();
            NotifyDeck();
        });
        OpenFolderCommand = new RelayCommand(OpenFolder);
    }

    public ICommand OpenSizeCommand { get; }

    public ICommand ResetCommand { get; }

    public ICommand OpenFolderCommand { get; }

    public bool ConfirmManualRuns
    {
        get => _deck.ConfirmManualRuns;
        set
        {
            if (_deck.ConfirmManualRuns == value)
                return;
            _deck.ConfirmManualRuns = value;
            OnPropertyChanged();
            _toast(value ? "Подтверждение запуска включено" : "Подтверждение запуска выключено");
        }
    }

    public string GridSizeText => _deck.GridSizeText;

    public string DataFolderText => DataPaths.LocalRoot;

    public string VersionText => "ScriptDeck v1.0.0 · сборка portable (win-x64)";

    public string NotesText =>
        "Данные хранятся в JSON с атомарной заменой и резервной копией. " +
        "Скрипты выполняются от текущего пользователя без повышения прав и не изолированы — " +
        "проверяйте содержимое перед запуском.";

    private void OpenFolder()
    {
        try
        {
            Directory.CreateDirectory(DataPaths.LocalRoot);
            Process.Start(new ProcessStartInfo
            {
                FileName = DataPaths.LocalRoot,
                UseShellExecute = true,
            });
        }
        catch (Exception ex)
        {
            _toast($"Не удалось открыть папку: {ex.Message}");
        }
    }

    private void NotifyDeck()
    {
        OnPropertyChanged(nameof(GridSizeText));
        OnPropertyChanged(nameof(ConfirmManualRuns));
    }
}
