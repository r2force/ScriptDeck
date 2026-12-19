using System.Collections.ObjectModel;
using System.IO;
using System.Reflection;

namespace ScriptDeck.Desktop.ViewModels;

public enum PlanLineKind
{
    Heading,
    SubHeading,
    Link,
    Text,
    Empty,
}

public sealed record PlanLineViewModel(string Text, PlanLineKind Kind);

/// <summary>Renders the embedded plan/PLAN.md on the "План разработки" page.</summary>
public sealed class PlanViewModel
{
    public PlanViewModel()
    {
        var text = LoadPlan();
        foreach (var raw in text.Split('\n'))
        {
            var line = raw.TrimEnd('\r');
            if (string.IsNullOrWhiteSpace(line))
            {
                Lines.Add(new PlanLineViewModel(string.Empty, PlanLineKind.Empty));
                continue;
            }

            if (line.StartsWith("### ", StringComparison.Ordinal))
                Lines.Add(new PlanLineViewModel(line[4..], PlanLineKind.SubHeading));
            else if (line.StartsWith("## ", StringComparison.Ordinal))
                Lines.Add(new PlanLineViewModel(line[3..], PlanLineKind.SubHeading));
            else if (line.StartsWith("# ", StringComparison.Ordinal))
                Lines.Add(new PlanLineViewModel(line[2..], PlanLineKind.Heading));
            else if (line.StartsWith("http", StringComparison.Ordinal))
                Lines.Add(new PlanLineViewModel(line, PlanLineKind.Link));
            else
                Lines.Add(new PlanLineViewModel(line, PlanLineKind.Text));
        }
    }

    public ObservableCollection<PlanLineViewModel> Lines { get; } = new();

    private static string LoadPlan()
    {
        try
        {
            using var stream = Assembly.GetExecutingAssembly()
                .GetManifestResourceStream("ScriptDeck.PLAN.md");
            if (stream is not null)
            {
                using var reader = new StreamReader(stream);
                return reader.ReadToEnd();
            }
        }
        catch (IOException)
        {
        }

        return "План разработки не найден в сборке.";
    }
}
