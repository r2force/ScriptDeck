using System.Windows;

namespace ScriptDeck.Admin;

public partial class App : Application
{
    /// <summary>Command line parsed before the main window is created by StartupUri.</summary>
    public static string[] ParsedArgs { get; private set; } = Array.Empty<string>();

    protected override void OnStartup(StartupEventArgs e)
    {
        ParsedArgs = e.Args;
        base.OnStartup(e);
    }
}
