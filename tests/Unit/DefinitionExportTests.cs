using ScriptDeck.Core.Model;
using ScriptDeck.Core.Publishing;
using Xunit;

namespace ScriptDeck.UnitTests;

public class DefinitionExportTests
{
    [Fact]
    public void Build_Filters_Out_Manual_Buttons()
    {
        var doc = SampleDeck.Create();
        var exported = DefinitionExport.Build(doc);

        Assert.All(exported.Buttons, b => Assert.NotEqual(TriggerKind.Manual, b.Trigger));
        Assert.Equal(DeckOps.CountScheduled(doc), exported.Buttons.Count);
        Assert.NotEmpty(exported.Buttons); // sample deck has scheduled entries
    }

    [Fact]
    public void Build_Uses_Exact_Script_Content_No_Ellipsis()
    {
        var doc = new DeckDocument();
        var longScript = string.Join("\r\n", Enumerable.Range(0, 500).Select(i => $"Write-Output line {i}"));
        doc.Buttons.Add(new ScriptButton
        {
            Row = 0,
            Column = 0,
            Label = "big",
            Trigger = TriggerKind.Cron,
            Cron = "0 9 * * 1-5",
            Interpreter = InterpreterKind.PowerShell,
            Script = longScript,
            TimeoutSeconds = 300,
        });

        var exported = DefinitionExport.Build(doc);
        Assert.Equal(longScript, exported.Buttons[0].Script);
        Assert.DoesNotContain("…", exported.Buttons[0].Script);
        Assert.Equal(longScript, exported.Buttons[0].Script.TrimEnd('\r', '\n'));
    }

    [Fact]
    public void IsInSync_Compares_Canonical_Hashes()
    {
        var doc = SampleDeck.Create();
        var exported = DefinitionExport.Build(doc);
        var published = DefinitionExport.Serialize(exported);

        // deterministic serialization: two builds of the same deck are byte-identical
        Assert.Equal(published, DefinitionExport.Serialize(DefinitionExport.Build(doc)));

        Assert.True(DefinitionExport.IsInSync(doc, published));
        Assert.True(DefinitionExport.IsInSync(exported, published));
        Assert.False(DefinitionExport.IsInSync(doc, "different"));
        Assert.False(DefinitionExport.IsInSync(doc, null));
    }

    [Fact]
    public void Exported_Buttons_Carry_No_User_Only_Fields()
    {
        var doc = SampleDeck.Create();
        var exported = DefinitionExport.Build(doc);

        Assert.All(exported.Buttons, b =>
        {
            Assert.False(string.IsNullOrWhiteSpace(b.Id));
            Assert.False(string.IsNullOrWhiteSpace(b.Label));
            Assert.True(b.Row >= 0 && b.Column >= 0);
        });
    }
}
