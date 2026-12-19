using System.Collections.ObjectModel;
using System.Windows;

namespace ScriptDeck.Desktop.Dialogs;

public partial class SizeWindow : Window
{
    private sealed class CellViewModel
    {
        public CellViewModel(int columns, int rows)
        {
            Columns = columns;
            Rows = rows;
            Title = $"{columns} × {rows}";
        }

        public int Columns { get; }

        public int Rows { get; }

        public string Title { get; }

        public bool IsSelected { get; set; }
    }

    private readonly ObservableCollection<CellViewModel> _cells = new();

    public SizeWindow(int columns, int rows)
    {
        InitializeComponent();
        Columns = columns;
        Rows = rows;

        for (var r = 1; r <= 8; r++)
        for (var c = 1; c <= 8; c++)
            _cells.Add(new CellViewModel(c, r) { IsSelected = c <= columns && r <= rows });

        Grid.ItemsSource = _cells;
        UpdateDoneText();
    }

    public int Columns { get; private set; }

    public int Rows { get; private set; }

    private void Cell_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is not CellViewModel cell)
            return;

        Columns = cell.Columns;
        Rows = cell.Rows;
        foreach (var c in _cells)
            c.IsSelected = c.Columns <= Columns && c.Rows <= Rows;

        // ObservableCollection of plain objects: refresh item containers.
        Grid.Items.Refresh();
        UpdateDoneText();
    }

    private void UpdateDoneText() => DoneButton.Content = $"Готово · {Columns} × {Rows}";

    private void DoneButton_Click(object sender, RoutedEventArgs e)
    {
        DialogResult = true;
        Close();
    }
}
