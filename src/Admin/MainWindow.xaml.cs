using System.IO;
using System.Windows;
using ScriptDeck.Core;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Publishing;
using ScriptDeck.Core.Scheduling;
using ScriptDeck.Core.Storage;
using ScriptDeck.Core.Validation;

namespace ScriptDeck.Admin;

public partial class MainWindow : Window
{
    private PublishEnvelope? _envelope;
    private readonly bool _argMode;
    private bool _opCompleted;
    private bool _busy;

    public MainWindow()
    {
        InitializeComponent();
        RefreshStatus();

        var args = App.ParsedArgs;
        _argMode = args.Length > 0;

        // Exit-code protocol for the launching Desktop tool:
        //   0 = success, 1 = failure, 2 = cancelled by the user, 1 (implicit) = closed early.
        Closing += (_, e) =>
        {
            if (_busy)
            {
                e.Cancel = true;
                return;
            }
            if (_argMode && !_opCompleted && Environment.ExitCode == 0)
                Environment.ExitCode = 1;
        };

        Loaded += async (_, _) =>
        {
            if (args.Length > 0 && string.Equals(args[0], "publish", StringComparison.OrdinalIgnoreCase) &&
                args.Length > 1)
            {
                BeginPublish(args[1]);
                return;
            }

            if (args.Length > 0)
                await RunOpAsync(args[0]);
        };
    }

    private void Log(string message)
    {
        if (!Dispatcher.CheckAccess())
        {
            _ = Dispatcher.BeginInvoke(new Action(() => Log(message)));
            return;
        }

        LogBox.AppendText($"[{DateTime.Now:HH:mm:ss}] {message}\r\n");
        LogBox.ScrollToEnd();
    }

    private void FinishOk()
    {
        _busy = false;
        _opCompleted = true;
        if (_argMode)
            Application.Current.Shutdown(0);
    }

    private void FinishFail()
    {
        _busy = false;
        if (_argMode)
            Application.Current.Shutdown(1);
    }

    private void RefreshStatus()
    {
        StatusText.Text = $"Служба: {Installer.QueryServiceStateText()}";
        LocationText.Text = Installer.IsInstalledLocation
            ? $"Запущено из: {AppContext.BaseDirectory}"
            : $"Пакет: {Installer.FindPackageRoot() ?? "не найден (запуск не из пакета)"} · ProgramData: {DataPaths.ProgramRoot}";
    }

    private async Task RunOpAsync(string op)
    {
        if (_busy)
            return;
        _busy = true;
        var packageRoot = Installer.FindPackageRoot();
        try
        {
            switch (op.ToLowerInvariant())
            {
                case "install":
                    RequirePackage(packageRoot);
                    await Task.Run(() => Installer.Install(packageRoot!, Log));
                    break;
                case "update":
                    RequirePackage(packageRoot);
                    await Task.Run(() => Installer.Update(packageRoot!, Log));
                    break;
                case "start":
                    await Task.Run(() => Installer.StartService(Log));
                    break;
                case "stop":
                    await Task.Run(() => Installer.StopService(Log));
                    break;
                case "uninstall":
                    // Needs the data question first — show the inline confirmation.
                    UninstallConfirmPanel.Visibility = Visibility.Visible;
                    return;
                default:
                    Log($"Неизвестная операция: {op}");
                    FinishFail();
                    return;
            }

            FinishOk();
        }
        catch (InstallException ex)
        {
            Log($"ОШИБКА: {ex.Message}");
            MessageBox.Show(this, ex.Message, "ScriptDeck", MessageBoxButton.OK, MessageBoxImage.Error);
            FinishFail();
        }
        catch (Exception ex)
        {
            Log($"ОШИБКА: {ex.Message}");
            MessageBox.Show(this, ex.Message, "ScriptDeck", MessageBoxButton.OK, MessageBoxImage.Error);
            FinishFail();
        }
        finally
        {
            _busy = false;
            RefreshStatus();
        }
    }

    private static void RequirePackage(string? packageRoot)
    {
        if (packageRoot is null)
        {
            throw new InstallException(
                "Установка и обновление доступны только из распакованного пакета " +
                "(рядом должны лежать Service\\ и SHA256SUMS.txt).");
        }
    }

    private void BeginPublish(string pendingPath)
    {
        try
        {
            if (!File.Exists(pendingPath))
                throw new InstallException($"Файл не найден: {pendingPath}");

            _envelope = System.Text.Json.JsonSerializer.Deserialize<PublishEnvelope>(
                File.ReadAllText(pendingPath), DeckStore.JsonOptions)
                ?? throw new InstallException("Пустой файл публикации.");

            var incoming = _envelope.Deck.Buttons.Where(b => b.Trigger != TriggerKind.Manual).ToList();
            var current = new DeckStore(DataPaths.DefinitionsFile).Load();
            var removed = current.Document.Buttons.Count(old => incoming.All(task => task.Id != old.Id));
            var items = new List<string>();
            if (removed > 0)
                items.Add($"Будет удалено опубликованных заданий: {removed}.");
            foreach (var b in incoming)
            {
                var trigger = ButtonValidator.TriggerChoices.First(c => c.Value == b.Trigger).Title;
                var schedule = b.Trigger == TriggerKind.Cron
                    ? $"\r\ncron: {b.Cron}  —  {CronHelper.Describe(b.Cron)}"
                    : string.Empty;
                items.Add(
                    $"{b.Label}\r\n" +
                    $"  запуск: {trigger}{schedule}\r\n" +
                    $"  интерпретатор: {b.Interpreter} · тайм-аут: {b.TimeoutSeconds} с\r\n" +
                    $"  каталог: {(string.IsNullOrWhiteSpace(b.WorkingDirectory) ? "(по умолчанию)" : b.WorkingDirectory)}\r\n" +
                    $"  права: служба {ServiceNames.VirtualAccount} (без ввода пользователя, Session 0)\r\n" +
                    $"  скрипт: {b.Script}");
            }

            if (items.Count == 0)
                items.Add("Подтверждение пустого списка удалит все ранее опубликованные задания.");

            PublishList.ItemsSource = items;
            PublishPanel.Visibility = Visibility.Visible;
            Log($"Публикация: получено заданий — {incoming.Count}.");
        }
        catch (Exception ex)
        {
            Log($"ОШИБКА: {ex.Message}");
            MessageBox.Show(this, ex.Message, "ScriptDeck", MessageBoxButton.OK, MessageBoxImage.Error);
            Environment.ExitCode = 1;
            Close();
        }
    }

    private async void PublishConfirmButton_Click(object sender, RoutedEventArgs e)
    {
        if (_busy || _envelope is null)
            return;

        _busy = true;
        PublishConfirmButton.IsEnabled = false;
        PublishCancelButton.IsEnabled = false;
        try
        {
            await Task.Run(() => Installer.Publish(_envelope, Log));
            PublishPanel.Visibility = Visibility.Collapsed;
            FinishOk();
            Close();
        }
        catch (Exception ex)
        {
            Log($"ОШИБКА: {ex.Message}");
            MessageBox.Show(this, ex.Message, "ScriptDeck", MessageBoxButton.OK, MessageBoxImage.Error);
            PublishConfirmButton.IsEnabled = true;
            PublishCancelButton.IsEnabled = true;
            FinishFail();
        }
        finally
        {
            _busy = false;
            RefreshStatus();
        }
    }

    private void PublishCancelButton_Click(object sender, RoutedEventArgs e)
    {
        Environment.ExitCode = 2; // cancelled
        _opCompleted = true;
        Close();
    }

    private async void InstallButton_Click(object sender, RoutedEventArgs e) => await RunOpAsync("install");

    private async void UpdateButton_Click(object sender, RoutedEventArgs e) => await RunOpAsync("update");

    private async void StartButton_Click(object sender, RoutedEventArgs e) => await RunOpAsync("start");

    private async void StopButton_Click(object sender, RoutedEventArgs e) => await RunOpAsync("stop");

    private void UninstallButton_Click(object sender, RoutedEventArgs e)
    {
        if (!_busy)
            UninstallConfirmPanel.Visibility = Visibility.Visible;
    }

    private void UninstallCancel_Click(object sender, RoutedEventArgs e)
    {
        UninstallConfirmPanel.Visibility = Visibility.Collapsed;
        if (_argMode && !_opCompleted)
        {
            Environment.ExitCode = 2;
            _opCompleted = true;
            Close();
        }
    }

    private async void UninstallConfirm_Click(object sender, RoutedEventArgs e)
    {
        if (_busy)
            return;
        _busy = true;
        UninstallConfirmPanel.Visibility = Visibility.Collapsed;
        var deleteData = DeleteDataCheck.IsChecked == true;
        try
        {
            await Task.Run(() => Installer.Uninstall(deleteData, Log));
            FinishOk();
            if (!_argMode)
            {
                MessageBox.Show(this, "Служба удалена.", "ScriptDeck",
                    MessageBoxButton.OK, MessageBoxImage.Information);
            }
            else
            {
                Close();
            }
        }
        catch (Exception ex)
        {
            Log($"ОШИБКА: {ex.Message}");
            MessageBox.Show(this, ex.Message, "ScriptDeck", MessageBoxButton.OK, MessageBoxImage.Error);
            FinishFail();
        }
        finally
        {
            _busy = false;
            RefreshStatus();
        }
    }
}
