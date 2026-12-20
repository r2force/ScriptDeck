using System.Collections.Specialized;
using System.Windows;
using System.Windows.Controls;
using ScriptDeck.Core.Model;
using ScriptDeck.Desktop.Services;

namespace ScriptDeck.Desktop.Dialogs;

/// <summary>
/// «Логи» for one button: every run of this session with the executed command, its output,
/// the exit code and the status. Live while a run is in progress; cancellable from here.
/// </summary>
public partial class LogWindow : Window
{
    private readonly System.Collections.ObjectModel.ObservableCollection<RunLogEntry> _entries;

    public LogWindow(ScriptButton button, RunLog log)
    {
        InitializeComponent();

        Title = $"Логи — {button.Label}";
        HeaderText.Text = button.Label;

        _entries = log.For(button.Id);
        RunList.ItemsSource = _entries;
        RunList.SelectionChanged += (_, _) => ShowSelected();
        _entries.CollectionChanged += OnEntriesChanged;

        Loaded += (_, _) => SelectFirstIfNone();
        ShowSelected();
    }

    private void OnEntriesChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        SelectFirstIfNone();
        ShowSelected();
    }

    private void SelectFirstIfNone()
    {
        if (RunList.SelectedItem is null && _entries.Count > 0)
            RunList.SelectedIndex = 0;
    }

    private void ShowSelected()
    {
        var entry = RunList.SelectedItem as RunLogEntry;
        Details.DataContext = entry;
        Details.Visibility = entry is null ? Visibility.Collapsed : Visibility.Visible;
        EmptyText.Visibility = _entries.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private void CancelButton_Click(object sender, RoutedEventArgs e)
    {
        // The button lives inside the details grid, so its DataContext is the selected entry.
        ((sender as FrameworkElement)?.DataContext as RunLogEntry)?.Cancel();
    }

    private void CloseButton_Click(object sender, RoutedEventArgs e) => Close();
}
