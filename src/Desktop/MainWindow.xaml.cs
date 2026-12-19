using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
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
                app.NotifyReady();
        };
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
