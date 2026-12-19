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

    /// <summary>Show the run window (contents, interpreter, folder and account are disclosed
    /// before the run starts — plan §4) and report the outcome when it finishes.</summary>
    void ShowRun(ScriptButton button, RunSource source, string defaultWorkDir, Action<RunOutcome> onFinished);
}
