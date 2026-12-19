using System.IO;
using System.Text;
using System.Windows;
using System.Windows.Threading;

namespace ScriptDeck.Desktop;

public partial class App : Application
{
    private bool _smokeMode;

    protected override void OnStartup(StartupEventArgs e)
    {
        _smokeMode = e.Args.Any(a => string.Equals(a, "--smoke", StringComparison.OrdinalIgnoreCase));

        DispatcherUnhandledException += OnDispatcherUnhandledException;
        AppDomain.CurrentDomain.UnhandledException += OnUnhandledException;
        TaskScheduler.UnobservedTaskException += (_, args) => args.SetObserved();

        base.OnStartup(e);

        // No StartupUri: the window is created explicitly so --smoke follows the
        // exact same initialization path as a normal launch.
        var window = new MainWindow();
        MainWindow = window;
        window.Show();

        if (_smokeMode)
        {
            // Watchdog: if the window never becomes ready (Loaded/NotifyReady not
            // reached), fail instead of hanging the CI job forever.
            var watchdog = new DispatcherTimer { Interval = TimeSpan.FromSeconds(60) };
            watchdog.Tick += (_, _) =>
            {
                watchdog.Stop();
                Console.Error.WriteLine("smoke watchdog: window never became ready within 60s");
                Environment.Exit(1);
            };
            watchdog.Start();
        }
    }

    private void OnDispatcherUnhandledException(object sender, DispatcherUnhandledExceptionEventArgs e)
    {
        LogCrash(e.Exception);
        if (_smokeMode)
        {
            Shutdown(1);
            return;
        }

        e.Handled = true;
        MessageBox.Show(
            $"Произошла непредвиденная ошибка:\n\n{e.Exception.Message}\n\n" +
            "Панель продолжит работу. Подробности записаны в crash.log.",
            "ScriptDeck",
            MessageBoxButton.OK,
            MessageBoxImage.Warning);
    }

    private void OnUnhandledException(object sender, UnhandledExceptionEventArgs e)
    {
        if (e.ExceptionObject is Exception ex)
            LogCrash(ex);

        if (_smokeMode)
            Environment.Exit(1);
    }

    private static void LogCrash(Exception ex)
    {
        try
        {
            Directory.CreateDirectory(Core.Storage.DataPaths.LocalRoot);
            File.AppendAllText(
                Path.Combine(Core.Storage.DataPaths.LocalRoot, "crash.log"),
                $"{DateTime.UtcNow:O} {ex}\n\n",
                Encoding.UTF8);
        }
        catch
        {
            // logging must not throw
        }

        try
        {
            // Visible to CI (the smoke step redirects stdout/stderr); invisible otherwise.
            Console.Error.WriteLine($"ScriptDeck crash: {ex}");
        }
        catch
        {
            // console may be detached
        }
    }

    /// <summary>Called by the main window after full initialization: in --smoke mode the app
    /// verifies it can load the panel and exits 0 — used by the CI smoke test.</summary>
    public void NotifyReady()
    {
        if (!_smokeMode)
            return;

        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            Shutdown(0);
        };
        timer.Start();
    }
}
