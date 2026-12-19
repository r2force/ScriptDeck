using System.Windows;

namespace ScriptDeck.Desktop.Dialogs;

public partial class ConfirmWindow : Window
{
    public ConfirmWindow(string title, string message, string okText)
    {
        InitializeComponent();
        TitleText.Text = title;
        MessageText.Text = message;
        OkButton.Content = okText;
        OkButton.Click += (_, _) =>
        {
            DialogResult = true;
            Close();
        };
        CancelButton.Click += (_, _) =>
        {
            DialogResult = false;
            Close();
        };
        Loaded += (_, _) => OkButton.Focus();
    }
}
