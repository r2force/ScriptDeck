using System.Collections.ObjectModel;
using System.Windows.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using ScriptDeck.Desktop.Controls;
using ScriptDeck.Desktop.Services;

namespace ScriptDeck.Desktop.ViewModels;

public enum AppPage
{
    Dashboard,
    Schedule,
    Journal,
    Service,
    Plan,
    Settings,
}

public sealed class NavItemViewModel : ObservableObject
{
    private bool _isSelected;

    public NavItemViewModel(string title, LucideIcon icon, AppPage page)
    {
        Title = title;
        Icon = icon;
        Page = page;
    }

    public string Title { get; }

    public LucideIcon Icon { get; }

    public AppPage Page { get; }

    public bool IsSelected
    {
        get => _isSelected;
        set => SetProperty(ref _isSelected, value);
    }
}

/// <summary>Shell state: current page, navigation, toast notifications and sub-view-models.</summary>
public sealed class MainViewModel : ObservableObject
{
    private static readonly IReadOnlyDictionary<AppPage, string> Titles =
        new Dictionary<AppPage, string>
        {
            [AppPage.Dashboard] = "Панель управления",
            [AppPage.Schedule] = "Расписание",
            [AppPage.Journal] = "Журнал запусков",
            [AppPage.Service] = "Служба",
            [AppPage.Plan] = "План разработки",
            [AppPage.Settings] = "Настройки",
        };

    private readonly DispatcherTimer _toastTimer;
    private AppPage _currentPage = AppPage.Dashboard;
    private string? _toast;

    public MainViewModel(IDialogService dialogs)
    {
        _toastTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2.8) };
        _toastTimer.Tick += (_, _) =>
        {
            _toastTimer.Stop();
            Toast = null;
        };

        Journal = new JournalViewModel();
        Deck = new DeckViewModel(dialogs, Journal, ShowToast);
        Service = new ServiceViewModel(ShowToast);
        Schedule = new ScheduleViewModel(Deck, dialogs, ShowToast);
        Service.PropertyChanged += (_, evt) =>
        {
            if (evt.PropertyName == nameof(ServiceViewModel.State))
                Schedule.Refresh();
        };
        Settings = new SettingsViewModel(Deck, dialogs, ShowToast);
        Plan = new PlanViewModel();

        ServiceNavItem = new("Служба", LucideIcon.Server, AppPage.Service);
        NavItems = new List<NavItemViewModel>
        {
            new("Панель управления", LucideIcon.LayoutGrid, AppPage.Dashboard),
            new("Расписание", LucideIcon.Clock3, AppPage.Schedule),
            new("Журнал запусков", LucideIcon.ScrollText, AppPage.Journal),
            ServiceNavItem,
            new("План разработки", LucideIcon.BookOpen, AppPage.Plan),
            new("Настройки", LucideIcon.Settings, AppPage.Settings),
        };

        foreach (var item in NavItems)
            item.IsSelected = item.Page == _currentPage;

        NavigateCommand = new RelayCommand<NavItemViewModel>(item =>
        {
            if (item is not null)
                CurrentPage = item.Page;
        });
    }

    public DeckViewModel Deck { get; }

    public JournalViewModel Journal { get; }

    public ScheduleViewModel Schedule { get; }

    public ServiceViewModel Service { get; }

    public SettingsViewModel Settings { get; }

    public PlanViewModel Plan { get; }

    public IReadOnlyList<NavItemViewModel> NavItems { get; }

    public NavItemViewModel ServiceNavItem { get; }

    public IRelayCommand<NavItemViewModel> NavigateCommand { get; }

    public string VersionText => $"ScriptDeck v{typeof(MainViewModel).Assembly.GetName().Version?.ToString(3)}";

    public AppPage CurrentPage
    {
        get => _currentPage;
        set
        {
            if (SetProperty(ref _currentPage, value))
            {
                OnPropertyChanged(nameof(PageTitle));
                if (value == AppPage.Schedule)
                    Schedule.Refresh();
                foreach (var item in NavItems)
                    item.IsSelected = item.Page == value;
            }
        }
    }

    public string PageTitle => Titles[_currentPage];

    public string? Toast
    {
        get => _toast;
        private set => SetProperty(ref _toast, value);
    }

    public void ShowToast(string message)
    {
        Toast = message;
        _toastTimer.Stop();
        _toastTimer.Start();
    }
}
