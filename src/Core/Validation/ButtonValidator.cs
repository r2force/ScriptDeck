using ScriptDeck.Core.Interop;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Scheduling;

namespace ScriptDeck.Core.Validation;

public sealed record ButtonValidation(bool Ok, string? Error = null)
{
    public static readonly ButtonValidation Valid = new(true);
}

/// <summary>Save-time rules for a button (plan §3/§4).</summary>
public static class ButtonValidator
{
    public const int MaxLabelLength = 40;
    public const int MinTimeoutSeconds = 10;
    public const int MaxTimeoutSeconds = 3600;

    public static ButtonValidation Validate(ScriptButton b)
    {
        if (string.IsNullOrWhiteSpace(b.Label))
            return new ButtonValidation(false, "Укажите подпись кнопки.");

        var label = b.Label.Trim();
        if (label.Length > MaxLabelLength)
            return new ButtonValidation(false, $"Подпись длиннее {MaxLabelLength} символов.");

        if (string.IsNullOrWhiteSpace(b.Script))
            return new ButtonValidation(false, "Введите текст скрипта.");

        if (b.TimeoutSeconds < MinTimeoutSeconds || b.TimeoutSeconds > MaxTimeoutSeconds)
            return new ButtonValidation(
                false,
                $"Тайм-аут должен быть от {MinTimeoutSeconds} до {MaxTimeoutSeconds} секунд.");

        if (b.Trigger == TriggerKind.Cron)
        {
            if (!CronHelper.TryValidate(b.Cron, out var cronError, out _))
                return new ButtonValidation(false, cronError);
        }

        if (!string.IsNullOrWhiteSpace(b.WorkingDirectory) && !Directory.Exists(b.WorkingDirectory))
            return new ButtonValidation(false, "Рабочая папка не существует.");

        if (b.Interpreter == InterpreterKind.Cmd && !OemCodec.CanEncode(b.Script))
        {
            return new ButtonValidation(
                false,
                $"Кодировка CMD (OEM {OemCodec.OemCodePage}) не поддерживает некоторые символы скрипта. " +
                "Уберите их или используйте PowerShell — он пишет файл в UTF-8.");
        }

        return ButtonValidation.Valid;
    }

    /// <summary>Trigger list for the UI (logoff/shutdown deliberately absent — waived requirement).</summary>
    public static readonly IReadOnlyList<(TriggerKind Value, string Title)> TriggerChoices = new List<(TriggerKind, string)>
    {
        (TriggerKind.Manual, "Только вручную"),
        (TriggerKind.Cron, "По расписанию (cron)"),
        (TriggerKind.Logon, "При входе"),
        (TriggerKind.Startup, "При загрузке Windows"),
    };
}
