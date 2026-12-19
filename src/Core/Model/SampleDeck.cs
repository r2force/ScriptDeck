namespace ScriptDeck.Core.Model;

/// <summary>First-run panel — mirrors the demo keys from the web mockup (plan/plan).
/// Scripts are deliberately harmless examples; users are expected to edit them.</summary>
public static class SampleDeck
{
    public static DeckDocument Create()
    {
        var doc = new DeckDocument { Columns = 4, Rows = 3 };

        var specs = new (string Label, int Icon, int Color, InterpreterKind Kind, string Script, TriggerKind Trigger, string? Cron)[]
        {
            ("Проводник", 0, 0, InterpreterKind.Cmd, "start explorer.exe", TriggerKind.Manual, null),
            ("Браузер", 1, 1, InterpreterKind.PowerShell, "Start-Process https://www.microsoft.com", TriggerKind.Manual, null),
            ("Терминал", 2, 2, InterpreterKind.Cmd, "start cmd.exe", TriggerKind.Manual, null),
            ("Очистка кэша", 3, 3, InterpreterKind.PowerShell, "Write-Output \"Очистка кэша — пример\"", TriggerKind.Manual, null),
            ("Резервная копия", 4, 4, InterpreterKind.PowerShell, "Write-Output \"Резервная копия — пример\"", TriggerKind.Cron, "0 22 * * *"),
            ("Проверка сети", 5, 2, InterpreterKind.PowerShell, "Test-Connection localhost -Count 1", TriggerKind.Cron, "*/30 * * * *"),
            ("Системный монитор", 6, 5, InterpreterKind.PowerShell, "Start-Process taskmgr", TriggerKind.Manual, null),
            ("Громкость", 7, 7, InterpreterKind.PowerShell, "Write-Output \"Громкость — пример\"", TriggerKind.Manual, null),
            ("Блокировка ПК", 8, 0, InterpreterKind.Cmd, "rundll32.exe user32.dll,LockWorkStation", TriggerKind.Manual, null),
            ("Перезагрузка", 9, 6, InterpreterKind.Cmd, "echo Restart example", TriggerKind.Manual, null),
            ("Выключение", 10, 8, InterpreterKind.Cmd, "echo Shutdown example", TriggerKind.Manual, null),
        };

        for (var i = 0; i < specs.Length; i++)
        {
            var s = specs[i];
            doc.Buttons.Add(new ScriptButton
            {
                Row = i / doc.Columns,
                Column = i % doc.Columns,
                Label = s.Label,
                ColorIndex = s.Color,
                Interpreter = s.Kind,
                Script = s.Script,
                Trigger = s.Trigger,
                Cron = s.Cron,
                Icon = IconNameAt(s.Icon),
                ConfirmRun = s.Label is "Перезагрузка" or "Выключение",
            });
        }

        return doc;
    }

    /// <summary>Palette of built-in icon names (matches the mockup's icon picker order).</summary>
    public static readonly string[] PaletteIcons =
    {
        "FolderOpen", "Globe", "Terminal", "BrushCleaning", "HardDriveDownload",
        "Wifi", "MonitorCog", "Volume2", "LockKeyhole", "RefreshCw", "Power",
        "Database", "CloudUpload", "Camera", "Code2", "Gamepad2", "Music", "Sun",
    };

    /// <summary>Palette of built-in colors (matches the mockup).</summary>
    public static readonly string[] PaletteColors =
    {
        "#ffbf60", "#60adff", "#54e1bb", "#bc93ff", "#59d6ef",
        "#7f9aff", "#ff9571", "#f28dc2", "#ff747c",
    };

    private static string IconNameAt(int index) =>
        index >= 0 && index < PaletteIcons.Length ? PaletteIcons[index] : "Terminal";
}
