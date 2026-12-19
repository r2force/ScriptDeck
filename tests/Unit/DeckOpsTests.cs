using ScriptDeck.Core.Model;
using Xunit;

namespace ScriptDeck.UnitTests;

public class DeckOpsTests
{
    [Fact]
    public void Shrinking_The_Grid_Never_Deletes_Buttons()
    {
        var doc = new DeckDocument { Columns = 4, Rows = 3 };
        for (var i = 0; i < 12; i++)
            doc.Buttons.Add(new ScriptButton { Row = i / 4, Column = i % 4, Label = $"b{i}" });

        DeckOps.SetGridSize(doc, 2, 2);

        Assert.Equal(2, doc.Columns);
        Assert.Equal(2, doc.Rows);
        Assert.Equal(12, doc.Buttons.Count); // hidden ones stay stored
        Assert.Equal(4, DeckOps.BuildCells(doc).Count(c => c is not null)); // only 4 visible
    }

    [Fact]
    public void MoveCell_Moves_Into_Empty_Slot()
    {
        var doc = new DeckDocument { Columns = 4, Rows = 3 };
        var button = new ScriptButton { Row = 0, Column = 0, Label = "a" };
        doc.Buttons.Add(button);

        DeckOps.MoveCell(doc, 0, 0, 1, 2);

        Assert.Equal(1, button.Row);
        Assert.Equal(2, button.Column);
    }

    [Fact]
    public void MoveCell_Swaps_Two_Buttons()
    {
        var doc = new DeckDocument { Columns = 4, Rows = 3 };
        var a = new ScriptButton { Row = 0, Column = 0, Label = "a" };
        var b = new ScriptButton { Row = 0, Column = 1, Label = "b" };
        doc.Buttons.AddRange(new[] { a, b });

        DeckOps.MoveCell(doc, 0, 0, 0, 1);

        Assert.Equal(0, b.Row);
        Assert.Equal(0, b.Column);
        Assert.Equal(0, a.Row);
        Assert.Equal(1, a.Column);
    }

    [Fact]
    public void RemoveAt_Removes_Only_The_Target()
    {
        var doc = new DeckDocument { Columns = 4, Rows = 3 };
        doc.Buttons.Add(new ScriptButton { Row = 0, Column = 0, Label = "a" });
        doc.Buttons.Add(new ScriptButton { Row = 0, Column = 1, Label = "b" });

        DeckOps.RemoveAt(doc, 0, 0);

        Assert.Single(doc.Buttons);
        Assert.Equal("b", doc.Buttons[0].Label);
    }

    [Fact]
    public void CountScheduled_Ignores_Manual_Buttons()
    {
        var doc = new DeckDocument();
        doc.Buttons.Add(new ScriptButton { Trigger = TriggerKind.Manual });
        doc.Buttons.Add(new ScriptButton { Trigger = TriggerKind.Cron, Cron = "0 9 * * *" });
        doc.Buttons.Add(new ScriptButton { Trigger = TriggerKind.Startup });

        Assert.Equal(2, DeckOps.CountScheduled(doc));
    }
}
