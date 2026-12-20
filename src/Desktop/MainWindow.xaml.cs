using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Controls;
using System.Windows.Automation;
using System.Windows.Media;
using ScriptDeck.Desktop.Services;
using ScriptDeck.Desktop.ViewModels;

namespace ScriptDeck.Desktop;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();

        var dialogs = new DialogService(this);
        var viewModel = new MainViewModel(dialogs);
        DataContext = viewModel;

        Loaded += (_, _) =>
        {
            viewModel.Schedule.Refresh();
            viewModel.Journal.Reload();
            if (Application.Current is App app)
                app.NotifyReady(() =>
                {
                    if (viewModel.Deck.Cells.Count != viewModel.Deck.Rows * viewModel.Deck.Columns)
                        throw new InvalidOperationException("Smoke: initial grid has the wrong number of cells.");
                    (AppPage Page, UserControl View)[] views =
                    [
                        (AppPage.Dashboard, DashboardPage), (AppPage.Schedule, SchedulePage),
                        (AppPage.Journal, JournalPage), (AppPage.Service, ServicePage),
                        (AppPage.Plan, PlanPage), (AppPage.Settings, SettingsPage),
                    ];
                    foreach (var (page, view) in views)
                    {
                        viewModel.CurrentPage = page;
                        UpdateLayout();
                        if (!view.IsVisible || view.Content is not FrameworkElement)
                            throw new InvalidOperationException($"Smoke: page {page} did not load.");
                    }
                    if (FindInstallButton(ServicePage)?.Command != viewModel.Service.InstallCommand)
                        throw new InvalidOperationException("Smoke: install command is not bound.");
                    Core.Storage.PackageValidator.Verify(System.IO.Path.GetFullPath(
                        System.IO.Path.Combine(AppContext.BaseDirectory, "..")));
                });
        };
    }

    private static Button? FindInstallButton(DependencyObject root)
    {
        if (root is Button button && AutomationProperties.GetAutomationId(button) == "InstallService")
            return button;
        for (var i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
            if (FindInstallButton(VisualTreeHelper.GetChild(root, i)) is { } found)
                return found;
        return null;
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        ApplyDarkTitleBar();
    }

    /// <summary>Dark title bar on Windows 10 2004+ / 11 (attribute is ignored on older builds).</summary>
    private void ApplyDarkTitleBar()
    {
        try
        {
            var handle = new WindowInteropHelper(this).Handle;
            if (handle == IntPtr.Zero)
                return;

            const int DwmwaUseImmersiveDarkMode = 20;
            const int DwmwaUseImmersiveDarkModeBefore20H1 = 19;
            var on = 1;
            if (DwmSetWindowAttribute(handle, DwmwaUseImmersiveDarkMode, ref on, sizeof(int)) != 0)
                _ = DwmSetWindowAttribute(handle, DwmwaUseImmersiveDarkModeBefore20H1, ref on, sizeof(int));
        }
        catch
        {
            // cosmetic only
        }
    }

    [DllImport("dwmapi.dll", PreserveSig = true)]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attribute, ref int value, int valueSize);
}
