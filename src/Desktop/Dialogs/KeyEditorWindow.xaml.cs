using System.IO;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using ScriptDeck.Core.Validation;
using ScriptDeck.Desktop.Controls;

namespace ScriptDeck.Desktop.Dialogs;

public partial class KeyEditorWindow : Window
{
    public sealed record TriggerChoice(TriggerKind Value, string Title);

    private readonly ScriptButton _original;
    private readonly ScriptButton _draft;
    private readonly bool _isNew;
    private readonly string _imagesDir;
    private string? _originalImageFile;
    private string? _selectedIcon;
    private int _selectedColor;
    private bool _suppressTriggerEvent;

    public KeyEditorWindow(ScriptButton button, bool isNew, TriggerKind presetTrigger)
    {
        InitializeComponent();

        _original = button;
        _isNew = isNew;
        _draft = Clone(button);
        _imagesDir = DataPaths.ImagesDir;
        Directory.CreateDirectory(_imagesDir);
        _originalImageFile = button.ImageFile;

        HeaderText.Text = isNew ? "Новая кнопка" : "Настройка кнопки";
        Title = HeaderText.Text;
        if (!isNew)
            DeleteButton.Visibility = Visibility.Visible;

        // controls
        LabelBox.Text = button.Label;
        ScriptBox.Text = button.Script;
        TimeoutBox.Text = button.TimeoutSeconds.ToString();
        ConfirmBox.IsChecked = button.ConfirmRun;
        WorkDirBox.Text = button.WorkingDirectory ?? string.Empty;
        InterpreterBox.SelectedIndex = button.Interpreter == InterpreterKind.Cmd ? 1 : 0;

        // icons
        IconList.ItemsSource = SampleDeck.PaletteIcons
            .Select(n => Enum.TryParse(n, out LucideIcon k) ? k : LucideIcon.Terminal)
            .ToList();
        _selectedIcon = button.Icon;
        _selectedColor = button.ColorIndex;

        // colors
        ColorList.ItemsSource = SampleDeck.PaletteColors.ToList();

        // triggers
        _suppressTriggerEvent = true;
        TriggerBox.ItemsSource = ButtonValidator.TriggerChoices
            .Select(c => new TriggerChoice(c.Value, c.Title))
            .ToList();
        TriggerBox.DisplayMemberPath = nameof(TriggerChoice.Title);
        TriggerBox.SelectedValuePath = nameof(TriggerChoice.Value);
        if (!string.IsNullOrWhiteSpace(_draft.Cron))
            CronBox.Text = _draft.Cron;
        TriggerBox.SelectedValue = presetTrigger != TriggerKind.Manual ? presetTrigger : button.Trigger;
        _suppressTriggerEvent = false;

        RefreshSelectionVisuals();
        RefreshImagePreview();
        RefreshCronPanel();

        Loaded += (_, _) =>
        {
            // item containers do not exist until the first layout pass
            RefreshSelectionVisuals();
            LabelBox.Focus();
        };
    }

    public bool Deleted { get; private set; }

    private static ScriptButton Clone(ScriptButton b) =>
        JsonSerializer.Deserialize<ScriptButton>(
            JsonSerializer.Serialize(b, DeckStore.JsonOptions), DeckStore.JsonOptions)!;

    // ---- icon / color selection ------------------------------------------

    private void Icon_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.Tag is not LucideIcon icon)
            return;

        _selectedIcon = icon.ToString();
        // Choosing a built-in icon replaces an imported picture (as in the mockup).
        _draft.ImageFile = null;
        RefreshSelectionVisuals();
        RefreshImagePreview();
    }

    private void Color_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.Tag is not string hex)
            return;

        var index = Array.IndexOf(SampleDeck.PaletteColors, hex);
        if (index >= 0)
        {
            _selectedColor = index;
            RefreshSelectionVisuals();
        }
    }

    private void RefreshSelectionVisuals()
    {
        foreach (var item in IconList.Items)
        {
            if (IconList.ItemContainerGenerator.ContainerFromItem(item) is not Button button)
                continue;

            var isChosen = string.IsNullOrEmpty(_draft.ImageFile) &&
                           item is LucideIcon icon && icon.ToString() == _selectedIcon;
            button.BorderBrush = isChosen
                ? (Brush)FindResource("MintBrush")
                : (Brush)FindResource("InputBorderBrush");
            button.Foreground = isChosen
                ? (Brush)FindResource("MintBrush")
                : (Brush)FindResource("TextBrush");
        }

        foreach (var item in ColorList.Items)
        {
            if (ColorList.ItemContainerGenerator.ContainerFromItem(item) is not Button button)
                continue;

            var chosen = item is string hex && Array.IndexOf(SampleDeck.PaletteColors, hex) == _selectedColor;
            button.BorderThickness = new Thickness(chosen ? 2 : 0);
            button.BorderBrush = chosen ? Brushes.White : Brushes.Transparent;
        }
    }

    // ---- image import -----------------------------------------------------

    private void Upload_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFileDialog
        {
            Filter = "Изображения (*.png;*.jpg;*.jpeg)|*.png;*.jpg;*.jpeg",
            Title = "Выберите картинку для кнопки",
        };
        if (dialog.ShowDialog(this) != true)
            return;

        byte[] bytes;
        try
        {
            using var fs = File.OpenRead(dialog.FileName);
            if (fs.Length > ImageValidator.MaxBytes + 1)
            {
                ShowError($"Файл больше {ImageValidator.MaxBytes / 1_000_000} МБ.");
                return;
            }

            bytes = new byte[fs.Length];
            _ = fs.Read(bytes, 0, bytes.Length);
        }
        catch (IOException ex)
        {
            ShowError($"Не удалось прочитать файл: {ex.Message}");
            return;
        }

        var validation = ImageValidator.Validate(bytes);
        if (!validation.IsOk)
        {
            ShowError(validation.Message ?? "Недопустимое изображение.");
            return;
        }

        try
        {
            var decoded = new BitmapImage();
            decoded.BeginInit();
            decoded.CacheOption = BitmapCacheOption.OnLoad;
            decoded.StreamSource = new MemoryStream(bytes);
            decoded.DecodePixelWidth = 96; // bounded decode — dimension check + downscale
            decoded.EndInit();

            if (decoded.PixelWidth < 1 || decoded.PixelHeight < 1)
            {
                ShowError("Не удалось декодировать изображение.");
                return;
            }

            var side = Math.Min(decoded.PixelWidth, decoded.PixelHeight);
            var cropped = new CroppedBitmap(
                decoded,
                new Int32Rect(
                    (decoded.PixelWidth - side) / 2,
                    (decoded.PixelHeight - side) / 2,
                    side,
                    side));

            var fileName = $"{_draft.Id:N}.png";
            var target = Path.Combine(_imagesDir, fileName);
            var encoder = new PngBitmapEncoder(); // re-encoded, fixed square, no EXIF
            encoder.Frames.Add(BitmapFrame.Create(cropped));
            using (var output = File.Create(target))
                encoder.Save(output);

            _draft.ImageFile = fileName;
            ShowError(null);
            RefreshSelectionVisuals();
            RefreshImagePreview();
        }
        catch (Exception ex)
        {
            ShowError($"Изображение не поддерживается: {ex.Message}");
        }
    }

    private void RefreshImagePreview()
    {
        if (_draft.ImageFile is null)
        {
            ImagePreview.Visibility = Visibility.Collapsed;
            ImagePreview.Source = null;
            return;
        }

        var path = Path.Combine(_imagesDir, _draft.ImageFile);
        if (!File.Exists(path))
        {
            ImagePreview.Visibility = Visibility.Collapsed;
            ImagePreview.Source = null;
            return;
        }

        try
        {
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.UriSource = new Uri(path, UriKind.Absolute);
            image.EndInit();
            ImagePreview.Source = image;
            ImagePreview.Visibility = Visibility.Visible;
        }
        catch (Exception ex) when (ex is IOException or NotSupportedException)
        {
            ImagePreview.Visibility = Visibility.Collapsed;
        }
    }

    // ---- trigger / cron ---------------------------------------------------

    private void Trigger_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressTriggerEvent)
            return;
        RefreshCronPanel();
    }

    private void RefreshCronPanel()
    {
        var isCron = TriggerBox.SelectedValue is TriggerKind.Cron;
        CronPanel.Visibility = isCron ? Visibility.Visible : Visibility.Collapsed;
        if (isCron)
            RefreshCronPreview();
    }

    private void Cron_Changed(object sender, TextChangedEventArgs e)
    {
        // Fires while XAML is still being parsed (CronDescription not created yet).
        if (!IsLoaded)
            return;

        if (CronPanel.IsVisible)
            RefreshCronPreview();
    }

    private void RefreshCronPreview()
    {
        if (!Core.Scheduling.CronHelper.TryValidate(CronBox.Text, out var error, out _))
        {
            CronDescription.Text = error;
            CronDescription.Foreground = (Brush)FindResource("DangerBrush");
            CronNextList.ItemsSource = null;
            return;
        }

        CronDescription.Text = "Часовой пояс Windows: " +
                               TimeZoneInfo.Local.DisplayName + " · " +
                               Core.Scheduling.CronHelper.Describe(CronBox.Text);
        CronDescription.Foreground = (Brush)FindResource("MintBrush");

        var next = Core.Scheduling.CronHelper.GetNextOccurrences(CronBox.Text, 5);
        CronNextList.ItemsSource = next
            .Select(d => "• " + d.ToLocalTime().ToString("ddd dd.MM.yyyy HH:mm"))
            .ToList();
    }

    // ---- workdir browse ---------------------------------------------------

    private void BrowseWorkDir_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFolderDialog
        {
            Title = "Выберите рабочую папку",
            InitialDirectory = string.IsNullOrWhiteSpace(WorkDirBox.Text)
                ? Environment.GetFolderPath(Environment.SpecialFolder.UserProfile)
                : WorkDirBox.Text,
        };
        if (dialog.ShowDialog(this) == true)
            WorkDirBox.Text = dialog.FolderName;
    }

    // ---- footer -----------------------------------------------------------

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        var confirm = new ConfirmWindow("Удалить кнопку?", _original.Label, "Удалить") { Owner = this };
        if (confirm.ShowDialog() == true)
        {
            Deleted = true;
            DialogResult = true;
            Close();
        }
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        DialogResult = false;
        Close();
    }

    private void Save_Click(object sender, RoutedEventArgs e)
    {
        // read controls into the draft
        _draft.Label = LabelBox.Text.Trim();
        _draft.Script = ScriptBox.Text;
        _draft.Interpreter = InterpreterBox.SelectedIndex == 1 ? InterpreterKind.Cmd : InterpreterKind.PowerShell;
        _draft.Icon = _selectedIcon ?? "Terminal";
        _draft.ColorIndex = _selectedColor;
        _draft.ConfirmRun = ConfirmBox.IsChecked == true;
        _draft.WorkingDirectory = string.IsNullOrWhiteSpace(WorkDirBox.Text) ? null : WorkDirBox.Text.Trim();
        _draft.Trigger = TriggerBox.SelectedValue is TriggerKind t ? t : TriggerKind.Manual;
        _draft.Cron = _draft.Trigger == TriggerKind.Cron ? CronBox.Text.Trim() : null;

        if (!int.TryParse(TimeoutBox.Text.Trim(), out var timeout))
            timeout = -1;
        _draft.TimeoutSeconds = timeout;

        var validation = ButtonValidator.Validate(_draft);
        if (!validation.Ok)
        {
            ShowError(validation.Error);
            return;
        }

        ShowError(null);

        if (_isNew)
        {
            // caller adds the draft to the deck
            CopyFields(_draft, _original);
            DialogResult = true;
            Close();
            return;
        }

        var changed = FieldsChanged(_original, _draft) || _originalImageFile != _draft.ImageFile;
        CopyFields(_draft, _original);
        if (changed)
            _original.DefinitionVersion++;

        // drop a replaced/removed picture file
        if (_originalImageFile is not null && _originalImageFile != _draft.ImageFile)
        {
            try
            {
                var oldPath = Path.Combine(_imagesDir, _originalImageFile);
                if (File.Exists(oldPath))
                    File.Delete(oldPath);
            }
            catch (IOException)
            {
            }
            catch (UnauthorizedAccessException)
            {
            }
        }

        DialogResult = true;
        Close();
    }

    private static bool FieldsChanged(ScriptButton a, ScriptButton b) =>
        a.Label != b.Label ||
        a.Script != b.Script ||
        a.Interpreter != b.Interpreter ||
        a.Icon != b.Icon ||
        a.ColorIndex != b.ColorIndex ||
        a.ImageFile != b.ImageFile ||
        a.WorkingDirectory != b.WorkingDirectory ||
        a.TimeoutSeconds != b.TimeoutSeconds ||
        a.ConfirmRun != b.ConfirmRun ||
        a.Trigger != b.Trigger ||
        a.Cron != b.Cron;

    private static void CopyFields(ScriptButton from, ScriptButton to)
    {
        to.Label = from.Label;
        to.Script = from.Script;
        to.Interpreter = from.Interpreter;
        to.Icon = from.Icon;
        to.ColorIndex = from.ColorIndex;
        to.ImageFile = from.ImageFile;
        to.WorkingDirectory = from.WorkingDirectory;
        to.TimeoutSeconds = from.TimeoutSeconds;
        to.ConfirmRun = from.ConfirmRun;
        to.Trigger = from.Trigger;
        to.Cron = from.Cron;
        // Position is intentionally not copied: the editor never moves buttons, hidden
        // (out-of-grid) buttons keep their stored row/column.
    }

    private void ShowError(string? message)
    {
        if (message is null)
        {
            ErrorText.Visibility = Visibility.Collapsed;
            ErrorText.Text = string.Empty;
            return;
        }

        ErrorText.Text = message;
        ErrorText.Visibility = Visibility.Visible;
    }

    protected override void OnKeyDown(System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key == System.Windows.Input.Key.Escape)
        {
            DialogResult = false;
            Close();
            e.Handled = true;
        }

        base.OnKeyDown(e);
    }
}
