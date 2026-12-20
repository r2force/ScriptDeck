using System.Security.Principal;
using System.Windows;
using System.Windows.Media;
using ScriptDeck.Core.Model;
using ScriptDeck.Desktop.Controls;
using ScriptDeck.Runner;

namespace ScriptDeck.Desktop.Dialogs;

/// <summary>
/// Manual run window. Discloses script contents, interpreter, working directory and account
/// BEFORE the run starts (plan §4), then shows live output with cancellation.
/// </summary>
public partial class RunWindow : Window
{
    private readonly ScriptButton _button;
    private readonly RunSource _source;
    private readonly string _workDir;
    private readonly Action<RunOutcome> _onFinished;

    private CancellationTokenSource? _cts;
    private RunOutcome? _outcome;
    private bool _running;
    private bool _closeAfterRun;

    public RunWindow(ScriptButton button, RunSource source, string workDir, Action<RunOutcome> onFinished)
    {
        InitializeComponent();

        _button = button;
        _source = source;
        _workDir = workDir;
        _onFinished = onFinished;

        Title = $"Запуск — {button.Label}";
        HeaderText.Text = button.Label;
        HeaderIcon.Kind = button.Icon is not null && Enum.TryParse(button.Icon, out LucideIcon kind)
            ? kind
            : LucideIcon.Terminal;
        HeaderIcon.Foreground = BrushFor(button.ColorIndex);
        SourceBadge.Text = source switch
        {
            RunSource.Manual => "Вручную",
            RunSource.Cron => "Расписание",
            RunSource.Logon => "Вход",
            RunSource.Startup => "Загрузка",
            _ => source.ToString(),
        };

        InterpreterText.Text = button.Interpreter == InterpreterKind.PowerShell
            ? "Windows PowerShell 5.1 (powershell.exe, -NoProfile -NonInteractive -ExecutionPolicy Bypass)"
            : "Командная строка (cmd.exe, /d /s /c)";
        WorkDirText.Text = string.IsNullOrWhiteSpace(button.WorkingDirectory) ? workDir : button.WorkingDirectory;
        try
        {
            AccountText.Text = WindowsIdentity.GetCurrent().Name;
        }
        catch
        {
            AccountText.Text = Environment.UserName;
        }

        ScriptPreview.Text = button.Script;
        StatusText.Text = "Готов к запуску";
        HintText.Text = $"Тайм-аут: {button.TimeoutSeconds} с · скрипт выполняется без повышения прав";

        Loaded += (_, _) => RunButton.Focus();
    }

    private static Brush BrushFor(int colorIndex)
    {
        var hex = SampleDeck.PaletteColors[Math.Abs(colorIndex) % SampleDeck.PaletteColors.Length];
        var brush = new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex));
        brush.Freeze();
        return brush;
    }

    private async void RunButton_Click(object sender, RoutedEventArgs e)
    {
        if (_running)
            return;

        _running = true;
        RunButton.IsEnabled = false;
        RunButton.Visibility = Visibility.Collapsed;
        CancelButton.IsEnabled = true;
        CancelButton.Visibility = Visibility.Visible;
        StatusText.Text = "Выполняется…";
        StatusText.Foreground = FindResource("MutedBrush") as Brush ?? Brushes.Gray;
        OutputBox.Clear();

        _cts = new CancellationTokenSource();
        var progress = new Progress<string>(text => OutputBox.Text = text);

        try
        {
            _outcome = await ScriptRunner.RunAsync(
                _button, _source, _workDir, progress, _cts.Token);
        }
        catch (Exception ex)
        {
            _outcome = new RunOutcome
            {
                Status = RunStatus.Error,
                Error = ex.Message,
                StartedUtc = DateTime.UtcNow,
                FinishedUtc = DateTime.UtcNow,
                Duration = TimeSpan.Zero,
                Source = _source,
            };
        }

        finally
        {
            _cts?.Dispose();
            _cts = null;
            _running = false;
        }

        ShowResult(_outcome);
        try { _onFinished(_outcome); }
        catch (Exception) { HintText.Text += " · Не удалось записать историю"; }

        if (_closeAfterRun)
            Close();
    }

    private void ShowResult(RunOutcome outcome)
    {
        CancelButton.Visibility = Visibility.Collapsed;
        RunButton.Visibility = Visibility.Visible;
        RunButton.IsEnabled = true;
        RunButton.Content = "Повторить";

        if (string.IsNullOrEmpty(OutputBox.Text) && !string.IsNullOrEmpty(outcome.Output))
            OutputBox.Text = outcome.Output;
        OutputBox.CaretIndex = OutputBox.Text.Length;
        OutputBox.ScrollToEnd();

        var (text, brush) = outcome.Status switch
        {
            RunStatus.Success => ($"Успешно · {outcome.Duration.TotalSeconds:0.0} с · код {outcome.ExitCode}",
                FindResource("MintBrush") as Brush ?? Brushes.LightGreen),
            RunStatus.Cancelled => ("Отменено пользователем",
                FindResource("AmberBrush") as Brush ?? Brushes.Orange),
            RunStatus.Timeout => ("Превышен тайм-аут",
                FindResource("AmberBrush") as Brush ?? Brushes.Orange),
            RunStatus.PolicyBlocked => ("Запрещено политикой ExecutionPolicy",
                FindResource("AmberBrush") as Brush ?? Brushes.Orange),
            RunStatus.Rejected => ("Уже выполняется — второй запуск отклонён",
                FindResource("AmberBrush") as Brush ?? Brushes.Orange),
            _ => ($"Ошибка · код {outcome.ExitCode?.ToString() ?? "—"}",
                FindResource("DangerBrush") as Brush ?? Brushes.OrangeRed),
        };

        StatusText.Text = text;
        StatusText.Foreground = brush;
        HintText.Text = !string.IsNullOrEmpty(outcome.Error)
            ? outcome.Error
            : $"Выполнено за {outcome.Duration.TotalSeconds:0.0} с";
    }

    private void CancelButton_Click(object sender, RoutedEventArgs e)
    {
        CancelButton.IsEnabled = false;
        StatusText.Text = "Отмена…";
        _cts?.Cancel();
    }

    private void CloseButton_Click(object sender, RoutedEventArgs e) => TryClose();

    protected override void OnClosing(System.ComponentModel.CancelEventArgs e)
    {
        if (_running)
        {
            // Cancel the run and close as soon as it finishes.
            _closeAfterRun = true;
            e.Cancel = true;
            CancelButton_Click(this, new RoutedEventArgs());
            return;
        }

        base.OnClosing(e);
    }

    protected override void OnKeyDown(System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key == System.Windows.Input.Key.Escape && !_running)
        {
            TryClose();
            e.Handled = true;
        }

        base.OnKeyDown(e);
    }

    private void TryClose()
    {
        if (_running)
        {
            _closeAfterRun = true;
            CancelButton_Click(this, new RoutedEventArgs());
            return;
        }

        Close();
    }
}
