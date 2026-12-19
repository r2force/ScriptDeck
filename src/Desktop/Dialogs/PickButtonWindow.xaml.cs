using System.Windows;
using ScriptDeck.Core.Model;
using ScriptDeck.Desktop.ViewModels;

namespace ScriptDeck.Desktop.Dialogs;

public partial class PickButtonWindow : Window
{
    private readonly IReadOnlyList<ScriptButton> _candidates;

    public PickButtonWindow(IReadOnlyList<ScriptButton> candidates, string title)
    {
        InitializeComponent();
        _candidates = candidates;
        TitleText.Text = title;

        var items = candidates.Select(b =>
        {
            var icon = Enum.TryParse(b.Icon, out Controls.LucideIcon kind) ? kind : Controls.LucideIcon.Terminal;
            var colorIndex = Math.Abs(b.ColorIndex) % SampleDeck.PaletteColors.Length;
            var brush = new System.Windows.Media.SolidColorBrush(
                (System.Windows.Media.Color)System.Windows.Media.ColorConverter.ConvertFromString(
                    SampleDeck.PaletteColors[colorIndex]));
            brush.Freeze();
            return new { Button = b, Label = b.Label, IconKind = icon, ColorBrush = brush };
        }).ToList();

        List.ItemsSource = items;
    }

    public ScriptButton? Picked { get; private set; }

    private void Item_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.DataContext is { } item)
        {
            var button = item.GetType().GetProperty("Button")?.GetValue(item) as ScriptButton;
            if (button is not null)
            {
                Picked = button;
                DialogResult = true;
                Close();
            }
        }
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        DialogResult = false;
        Close();
    }
}
