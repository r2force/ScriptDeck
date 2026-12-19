using System.Collections.Concurrent;
using System.Globalization;
using System.Windows;
using System.Windows.Data;
using System.Windows.Media;

namespace ScriptDeck.Desktop.Controls;

/// <summary>Stroke icon rendered from <see cref="IconGeometries"/> path data (Lucide, ISC).
/// Uses an implicit style from Styles.xaml — no Themes/Generic.xaml needed.</summary>
public sealed class Icon : System.Windows.Controls.Control
{
    public static readonly DependencyProperty KindProperty = DependencyProperty.Register(
        nameof(Kind),
        typeof(LucideIcon),
        typeof(Icon),
        new PropertyMetadata(LucideIcon.Terminal));

    public LucideIcon Kind
    {
        get => (LucideIcon)GetValue(KindProperty);
        set => SetValue(KindProperty, value);
    }

    static Icon()
    {
        FocusableProperty.OverrideMetadata(typeof(Icon), new FrameworkPropertyMetadata(false));
        IsTabStopProperty.OverrideMetadata(typeof(Icon), new FrameworkPropertyMetadata(false));
        ForegroundProperty.OverrideMetadata(
            typeof(Icon),
            new FrameworkPropertyMetadata(Brushes.White));
    }
}

/// <summary>LucideIcon → Geometry with a parse cache; malformed data yields empty geometry
/// instead of an exception so a bad icon can never crash the panel.</summary>
[ValueConversion(typeof(LucideIcon), typeof(Geometry))]
public sealed class IconGeometryConverter : IValueConverter
{
    private static readonly ConcurrentDictionary<LucideIcon, Geometry> Cache = new();

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
    {
        if (value is not LucideIcon kind)
            return Geometry.Empty;

        return Cache.GetOrAdd(kind, static k =>
        {
            if (!IconGeometries.PathData.TryGetValue(k, out var data))
                return Geometry.Empty;

            try
            {
                var geometry = Geometry.Parse(data);
                geometry.Freeze();
                return geometry;
            }
            catch (FormatException)
            {
                return Geometry.Empty;
            }
        });
    }

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture) =>
        throw new NotSupportedException();
}
