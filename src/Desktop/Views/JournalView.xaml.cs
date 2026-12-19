using System.Windows;
using System.Windows.Controls;
using ScriptDeck.Desktop.ViewModels;

namespace ScriptDeck.Desktop.Views;

public partial class JournalView : UserControl
{
    public JournalView()
    {
        InitializeComponent();
        Loaded += (_, _) => (DataContext as MainViewModel)?.Journal.LoadServiceRuns();
    }

    private void Clear_Click(object sender, RoutedEventArgs e)
    {
        if (DataContext is not MainViewModel vm)
            return;

        var confirm = new Dialogs.ConfirmWindow("Очистить журнал?", "История будет удалена.", "Очистить")
        {
            Owner = Window.GetWindow(this),
        };
        if (confirm.ShowDialog() == true)
        {
            vm.Journal.Clear();
            vm.ShowToast("Журнал очищен");
        }
    }

    private void RefreshService_Click(object sender, RoutedEventArgs e) =>
        (DataContext as MainViewModel)?.Journal.LoadServiceRuns();
}
