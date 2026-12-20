using ScriptDeck.Core.Ipc;
using System.Windows.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Core;
using ScriptDeck.Core.Storage;
using ScriptDeck.Desktop.Services;

namespace ScriptDeck.Desktop.ViewModels;

public enum ServiceDisplayState
{
    NotInstalled,
    Running,
    Starting,
    Stopping,
    Stopped,
    Unknown,
}

/// <summary>Service page: SCM state, elevated operations (all via Admin.exe) and package info.</summary>
public sealed class ServiceViewModel : ObservableObject
{
    private readonly DispatcherTimer _timer;
    private readonly Action<string> _toast;
    private ServiceDisplayState _state = ServiceDisplayState.Unknown;
    private bool _busy;
    private bool _schedulerReady;
    private string? _configuredAccount;
    private bool _refreshing;
    private bool _packageReady;
    private bool _packageChecked;
    private string _packageLocationText = "Проверка распакованного комплекта…";

    public ServiceViewModel(Action<string> toast)
    {
        _toast = toast;

        RefreshCommand = new RelayCommand(() => { Refresh(); _ = VerifyPackageAsync(); });
        InstallCommand = new RelayCommand(() => RunOp("install"), () => !_busy && _packageReady && State == ServiceDisplayState.NotInstalled);
        UpdateCommand = new RelayCommand(() => RunOp("update"), () => !_busy && _packageReady && State is (ServiceDisplayState.Running or ServiceDisplayState.Stopped));
        StartCommand = new RelayCommand(() => RunOp("start"), () => !_busy && State == ServiceDisplayState.Stopped);
        StopCommand = new RelayCommand(() => RunOp("stop"), () => !_busy && State == ServiceDisplayState.Running);
        UninstallCommand = new RelayCommand(() => RunOp("uninstall"), () => !_busy && State is (ServiceDisplayState.Running or ServiceDisplayState.Stopped));

        _timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(5) };
        _timer.Tick += (_, _) => Refresh();
        _timer.Start();

        Refresh();
        _ = VerifyPackageAsync();
    }

    public IRelayCommand RefreshCommand { get; }

    public IRelayCommand InstallCommand { get; }

    public IRelayCommand UpdateCommand { get; }

    public IRelayCommand StartCommand { get; }

    public IRelayCommand StopCommand { get; }

    public IRelayCommand UninstallCommand { get; }

    public ServiceDisplayState State
    {
        get => _state;
        private set
        {
            if (SetProperty(ref _state, value))
            {
                OnPropertyChanged(nameof(StateText));
                OnPropertyChanged(nameof(IsRunning));
                OnPropertyChanged(nameof(PillText));
                RaiseAll();
            }
        }
    }

    public bool IsRunning => State == ServiceDisplayState.Running;

    public string StateText => State switch
    {
        ServiceDisplayState.NotInstalled => "Служба не установлена",
        ServiceDisplayState.Running => _schedulerReady ? "Планировщик готов" : "SCM: запущена · планировщик недоступен",
        ServiceDisplayState.Stopped => "Служба остановлена",
        ServiceDisplayState.Starting => "Служба запускается",
        ServiceDisplayState.Stopping => "Служба останавливается",
        _ => "Состояние недоступно",
    };

    public string PillText => State switch
    {
        ServiceDisplayState.Running => _schedulerReady ? "Планировщик готов" : "SCM: запущена · планировщик недоступен",
        ServiceDisplayState.Stopped => "Служба остановлена",
        ServiceDisplayState.NotInstalled => "Служба не установлена",
        _ => "Служба: ?",
    };

    public string AccountText => _configuredAccount ?? (State == ServiceDisplayState.NotInstalled
        ? $"После установки: {ServiceNames.VirtualAccount}" : "Не удалось определить");

    public string AccountHint =>
        "Малопривилегированная виртуальная учётная запись службы (не LocalSystem). " +
        "Фоновые задания выполняются в Session 0: без окон, ввода и обращений к подключённым дискам.";

    public string DataPathText => DataPaths.ProgramRoot;

    public string PackageLocationText
    {
        get => _packageLocationText;
        private set => SetProperty(ref _packageLocationText, value);
    }

    /// <summary>True only after a verification attempt that failed (shown as a warning).</summary>
    public bool PackageProblem => _packageChecked && !_packageReady;

    private async Task VerifyPackageAsync()
    {
        var result = await Task.Run(() =>
        {
            try
            {
                var count = PackageValidator.Verify(ServiceAdminController.PackageRoot);
                return (Ready: true, Message: $"Комплект проверен: {count} файлов. Контрольные суммы не удостоверяют издателя.");
            }
            catch (Exception ex)
            {
                return (Ready: false, Message: $"Установка и обновление недоступны: {ex.Message}");
            }
        });
        _packageReady = result.Ready;
        _packageChecked = true;
        OnPropertyChanged(nameof(PackageProblem));
        PackageLocationText = result.Message;
        RaiseAll();
    }

    public bool Busy
    {
        get => _busy;
        private set
        {
            if (SetProperty(ref _busy, value))
                RaiseAll();
        }
    }

    public async void Refresh()
    {
        if (_refreshing)
            return;
        _refreshing = true;
        try
        {
            var result = await Task.Run(() =>
            {
                var state = ServiceAdminController.QueryState();
                var ready = state == ServiceDisplayState.Running &&
                    StatusPipeClient.Query(PipeProtocol.CmdReady)?.ServiceState == "running";
                return (state, ready, account: ServiceAdminController.QueryConfiguredAccount());
            });
            _schedulerReady = result.ready;
            _configuredAccount = result.account;
            OnPropertyChanged(nameof(AccountText));
            State = result.state;
            OnPropertyChanged(nameof(StateText));
            OnPropertyChanged(nameof(PillText));
        }
        finally { _refreshing = false; }
    }

    private void RunOp(string op)
    {
        Busy = true;
        _toast("Ожидание подтверждения UAC…");
        System.Threading.Tasks.Task.Run(() =>
        {
            string message;
            try
            {
                var exit = ServiceAdminController.RunAdmin(op);
                message = exit switch
                {
                    0 => $"Операция завершена: {OpTitle(op)}",
                    -1 => "Операция отменена (UAC)",
                    _ => $"Операция не выполнена (код {exit})",
                };
            }
            catch (Exception ex)
            {
                message = ex.Message;
            }

            System.Windows.Application.Current.Dispatcher.Invoke(() =>
            {
                Busy = false;
                Refresh();
                _toast(message);
            });
        });
    }

    private static string OpTitle(string op) => op switch
    {
        "install" => "служба установлена",
        "update" => "служба обновлена",
        "start" => "служба запущена",
        "stop" => "служба остановлена",
        "uninstall" => "служба удалена",
        _ => op,
    };

    private void RaiseAll()
    {
        OnPropertyChanged(nameof(InstallCommand));
        OnPropertyChanged(nameof(UpdateCommand));
        OnPropertyChanged(nameof(StartCommand));
        OnPropertyChanged(nameof(StopCommand));
        OnPropertyChanged(nameof(UninstallCommand));
        // RelayCommand CanExecute refresh:
        (InstallCommand as RelayCommand)?.NotifyCanExecuteChanged();
        (UpdateCommand as RelayCommand)?.NotifyCanExecuteChanged();
        (StartCommand as RelayCommand)?.NotifyCanExecuteChanged();
        (StopCommand as RelayCommand)?.NotifyCanExecuteChanged();
        (UninstallCommand as RelayCommand)?.NotifyCanExecuteChanged();
    }
}
