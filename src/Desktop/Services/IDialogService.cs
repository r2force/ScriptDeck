using ScriptDeck.Core.Model;

namespace ScriptDeck.Desktop.Services;

public sealed record EditKeyResult(ScriptButton? Saved, bool Deleted);

/// <summary>Abstraction over modal dialogs so view-models stay testable and dumb about windows.</summary>
public interface IDialogService
{
    /// <summary>Open the button editor. Null = cancelled; Saved = the edited button (mutated in
    /// place for existing buttons, populated for new ones); Deleted = user confirmed removal.</summary>
    EditKeyResult? EditKey(ScriptButton? button, bool isNew, TriggerKind presetTrigger = TriggerKind.Manual);

    (int Columns, int Rows)? PickSize(int columns, int rows);

    bool Confirm(string title, string message, string okText = "Подтвердить");

    ScriptButton? PickButton(IReadOnlyList<ScriptButton> candidates, string title);

    /// <summary>Open the «Логи» window: the runs of one button (command, output, exit code).</summary>
    void ShowLogs(ScriptButton button, RunLog log);
}
