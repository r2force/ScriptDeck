using System.Windows;
using ScriptDeck.Core.Model;
using ScriptDeck.Desktop.Dialogs;

namespace ScriptDeck.Desktop.Services;

/// <summary>Default dialog service: owns the main window as dialog owner.</summary>
public sealed class DialogService : IDialogService
{
    private readonly Window _owner;

    public DialogService(Window owner) => _owner = owner;

    public EditKeyResult? EditKey(ScriptButton? button, bool isNew, TriggerKind presetTrigger = TriggerKind.Manual)
    {
        if (button is null)
            return null;

        var window = new KeyEditorWindow(button, isNew, presetTrigger) { Owner = _owner };
        var ok = window.ShowDialog() == true;
        if (!ok)
            return null;

        return new EditKeyResult(window.Deleted ? null : button, window.Deleted);
    }

    public (int Columns, int Rows)? PickSize(int columns, int rows)
    {
        var window = new SizeWindow(columns, rows) { Owner = _owner };
        return window.ShowDialog() == true ? (window.Columns, window.Rows) : null;
    }

    public bool Confirm(string title, string message, string okText = "Подтвердить")
    {
        var window = new ConfirmWindow(title, message, okText) { Owner = _owner };
        return window.ShowDialog() == true;
    }

    public ScriptButton? PickButton(IReadOnlyList<ScriptButton> candidates, string title)
    {
        var window = new PickButtonWindow(candidates, title) { Owner = _owner };
        return window.ShowDialog() == true ? window.Picked : null;
    }

    public void ShowRun(ScriptButton button, RunSource source, string defaultWorkDir, Action<RunOutcome> onFinished)
    {
        var window = new RunWindow(button, source, defaultWorkDir, onFinished) { Owner = _owner };
        window.ShowDialog();
    }
}
