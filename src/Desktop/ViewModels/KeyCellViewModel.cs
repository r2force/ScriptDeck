using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ScriptDeck.Core.Model;
using ScriptDeck.Desktop.Controls;

namespace ScriptDeck.Desktop.ViewModels;

/// <summary>One cell of the panel grid (a button or an empty "add" slot).</summary>
public sealed class KeyCellViewModel
{
    private static readonly Brush[] PaletteBrushes = SampleDeck.PaletteColors
        .Select(hex =>
        {
            var brush = new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex));
            brush.Freeze();
            return brush;
        })
        .ToArray();

    private readonly string? _imagePath;
    private BitmapImage? _image;

    public KeyCellViewModel(DeckViewModel deck, ScriptButton? button, int row, int column, int index, bool isEditMode)
    {
        Deck = deck;
        Button = button;
        Row = row;
        Column = column;
        Index = index;
        IsEditMode = isEditMode;

        if (button?.ImageFile is not null)
            _imagePath = Path.Combine(Core.Storage.DataPaths.ImagesDir, button.ImageFile);
    }

    public DeckViewModel Deck { get; }

    public ScriptButton? Button { get; }

    public int Row { get; }

    public int Column { get; }

    public int Index { get; }

    public bool IsEditMode { get; }

    public bool IsEmpty => Button is null;

    public bool IsEdit => IsEditMode && !IsEmpty;

    public string IndexText => (Index + 1).ToString("00");

    public string Label => Button?.Label ?? string.Empty;

    public LucideIcon IconKind =>
        Button is not null && Enum.TryParse(Button.Icon, out LucideIcon kind) ? kind : LucideIcon.Terminal;

    public Brush ColorBrush =>
        PaletteBrushes[Button is null ? 0 : Math.Abs(Button.ColorIndex) % PaletteBrushes.Length];

    public bool HasImage => _imagePath is not null && File.Exists(_imagePath);

    public ImageSource? ImageSource
    {
        get
        {
            if (_image is not null || _imagePath is null || !File.Exists(_imagePath))
                return _image;

            try
            {
                var image = new BitmapImage();
                image.BeginInit();
                image.CacheOption = BitmapCacheOption.OnLoad;
                image.UriSource = new Uri(_imagePath, UriKind.Absolute);
                image.EndInit();
                image.Freeze();
                _image = image;
            }
            catch (Exception ex) when (ex is IOException or NotSupportedException or UriFormatException)
            {
                _image = null;
            }

            return _image;
        }
    }

    public bool ShowEditMark => IsEditMode && !IsEmpty;

    public bool ShowScheduleMark => !IsEditMode && Button is { Trigger: not TriggerKind.Manual };

    public string AutomationName => IsEmpty
        ? $"Добавить кнопку, строка {Row + 1}, столбец {Column + 1}"
        : $"{Label}, кнопка {Index + 1}";
}
