using System.Windows;

namespace ScriptDeck.Admin;

public partial class App : Application
{
    /// <summary>Command line parsed before the main window is created.</summary>
    public static string[] ParsedArgs { get; private set; } = Array.Empty<string>();

    protected override void OnStartup(StartupEventArgs e)
    {
        ParsedArgs = e.Args;
        base.OnStartup(e);

        // No StartupUri (same approach as Desktop): without an explicit window the app has no
        // MainWindow, shuts down at once with exit code 0, and the Desktop reports a fake
        // "Операция завершена" while nothing was installed, started or stopped.
        var window = new MainWindow();
        MainWindow = window;
        window.Show();
    }
}
