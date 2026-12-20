using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using ScriptDeck.Desktop.ViewModels;

namespace ScriptDeck.Desktop.Views;

public partial class DashboardView : UserControl
{
    private const double DragThreshold = 4.0;

    private KeyCellViewModel? _pressCell;
    private Point _pressPoint;
    private bool _dragArmed;

    public DashboardView()
    {
        InitializeComponent();
    }

    private MainViewModel? ViewModel => DataContext as MainViewModel;

    private DeckViewModel? Deck => ViewModel?.Deck;

    private static KeyCellViewModel? CellOf(object sender) =>
        (sender as FrameworkElement)?.DataContext as KeyCellViewModel;

    private async void Cell_Click(object sender, RoutedEventArgs e)
    {
        var cell = CellOf(sender);
        if (cell is null || Deck is null)
            return;

        // A pending drag must not trigger a click.
        if (_dragArmed)
        {
            _dragArmed = false;
            return;
        }

        await Deck.ActivateAsync(cell);
    }

    /// <summary>Right-click on a button opens its menu (settings, logs). On an empty slot there is
    /// nothing to show, so the right-click opens the editor for a new button instead.</summary>
    private void Cell_ContextMenuOpening(object sender, ContextMenuEventArgs e)
    {
        var cell = CellOf(sender);
        if (cell is null || !cell.IsEmpty)
            return;

        e.Handled = true; // no menu for an empty slot
        Deck?.EditViaContextMenu(cell);
    }

    private void CellSettings_Click(object sender, RoutedEventArgs e)
    {
        if (CellOf(sender) is { IsEmpty: false } cell)
            Deck?.EditViaContextMenu(cell);
    }

    private void CellLogs_Click(object sender, RoutedEventArgs e)
    {
        if (CellOf(sender)?.Button is { } button)
            Deck?.ShowLogs(button);
    }

    // ---- drag & drop reordering (edit mode only) --------------------------

    private void Cell_PreviewMouseDown(object sender, MouseButtonEventArgs e)
    {
        if (e.LeftButton != MouseButtonState.Pressed)
            return;

        _pressCell = CellOf(sender);
        _pressPoint = e.GetPosition(this);
        _dragArmed = false;
    }

    private void Cell_PreviewMouseMove(object sender, MouseEventArgs e)
    {
        if (e.LeftButton != MouseButtonState.Pressed || _pressCell is null || Deck is null)
            return;

        if (!_dragArmed)
        {
            var current = e.GetPosition(this);
            if (Math.Abs(current.X - _pressPoint.X) < DragThreshold &&
                Math.Abs(current.Y - _pressPoint.Y) < DragThreshold)
                return;

            if (!Deck.IsEditMode || _pressCell.IsEmpty)
            {
                _pressCell = null;
                return;
            }

            _dragArmed = true;
        }

        try
        {
            DragDrop.DoDragDrop(
                (DependencyObject)sender,
                _pressCell,
                DragDropEffects.Move);
        }
        catch (InvalidOperationException)
        {
            // drag already in progress
        }
    }

    private void Cell_PreviewMouseUp(object sender, MouseButtonEventArgs e)
    {
        // keep _dragArmed for the Click handler to swallow a post-drag click
        if (!_dragArmed)
            _pressCell = null;
    }

    private void Cell_DragOver(object sender, DragEventArgs e)
    {
        e.Effects = e.Data.GetDataPresent(typeof(KeyCellViewModel)) ? DragDropEffects.Move : DragDropEffects.None;
        e.Handled = true;
    }

    private void Cell_Drop(object sender, DragEventArgs e)
    {
        if (Deck is null)
            return;

        if (e.Data.GetData(typeof(KeyCellViewModel)) is not KeyCellViewModel source)
            return;

        var target = CellOf(sender);
        if (target is null || ReferenceEquals(source, target))
            return;

        Deck.MoveCell(source.Row, source.Column, target.Row, target.Column);
        _pressCell = null;
        _dragArmed = false;
    }

    // ---- keyboard navigation ---------------------------------------------

    private void Cell_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (Deck is null)
            return;

        var cell = CellOf(sender);
        if (cell is null)
            return;

        var (dr, dc) = e.Key switch
        {
            Key.Left => (0, -1),
            Key.Right => (0, 1),
            Key.Up => (-1, 0),
            Key.Down => (1, 0),
            _ => (0, 0),
        };

        if (dr == 0 && dc == 0)
            return;

        var row = cell.Row + dr;
        var col = cell.Column + dc;
        if (row < 0 || row >= Deck.Rows || col < 0 || col >= Deck.Columns)
            return;

        var index = row * Deck.Columns + col;
        if (DeckItems.ItemContainerGenerator.ContainerFromIndex(index) is Button button)
        {
            button.Focus();
            e.Handled = true;
        }
    }

    // ---- header -----------------------------------------------------------

    private async void SizeButton_Click(object sender, RoutedEventArgs e)
    {
        if (Deck is not null)
            await Deck.OpenSizeDialogAsync();
    }

    private void OpenJournal_Click(object sender, RoutedEventArgs e)
    {
        if (ViewModel is not null)
            ViewModel.CurrentPage = AppPage.Journal;
    }
}
