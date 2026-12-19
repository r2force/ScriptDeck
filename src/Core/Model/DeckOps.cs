namespace ScriptDeck.Core.Model;

/// <summary>Grid/layout operations. All of them preserve buttons that fall outside the visible
/// grid — shrinking the panel must never delete buttons (plan §3).</summary>
public static class DeckOps
{
    public const int MinColumns = 1;
    public const int MaxColumns = 8;
    public const int MinRows = 1;
    public const int MaxRows = 8;

    public static void SetGridSize(DeckDocument doc, int columns, int rows)
    {
        doc.Columns = Math.Clamp(columns, MinColumns, MaxColumns);
        doc.Rows = Math.Clamp(rows, MinRows, MaxRows);
        // No button filtering: out-of-grid buttons stay stored and keep their positions.
    }

    public static ScriptButton? FindAt(DeckDocument doc, int row, int column) =>
        doc.Buttons.FirstOrDefault(b => b.Row == row && b.Column == column);

    /// <summary>Cells rendered by the panel: exactly rows*columns entries, null = empty slot.</summary>
    public static ScriptButton?[] BuildCells(DeckDocument doc)
    {
        var cells = new ScriptButton?[doc.Rows * doc.Columns];
        foreach (var b in doc.Buttons)
        {
            if (b.Row >= 0 && b.Row < doc.Rows && b.Column >= 0 && b.Column < doc.Columns)
                cells[b.Row * doc.Columns + b.Column] = b;
        }
        return cells;
    }

    public static ScriptButton CreateDefault(int row, int column) => new()
    {
        Row = row,
        Column = column,
        Label = "Новая кнопка",
        Icon = "Terminal",
        ColorIndex = 2,
    };

    /// <summary>Move/swap logic for drag&amp;drop reordering in edit mode.</summary>
    public static void MoveCell(DeckDocument doc, int fromRow, int fromColumn, int toRow, int toColumn)
    {
        if (fromRow == toRow && fromColumn == toColumn)
            return;

        var source = FindAt(doc, fromRow, fromColumn);
        var target = FindAt(doc, toRow, toColumn);
        if (source is null)
            return;

        if (target is null)
        {
            source.Row = toRow;
            source.Column = toColumn;
            return;
        }

        // Swap positions.
        (source.Row, target.Row) = (toRow, fromRow);
        (source.Column, target.Column) = (toColumn, fromColumn);
    }

    public static void RemoveAt(DeckDocument doc, int row, int column)
    {
        var b = FindAt(doc, row, column);
        if (b is not null)
            doc.Buttons.Remove(b);
    }

    /// <summary>True when the button is currently visible on the panel.</summary>
    public static bool IsVisible(DeckDocument doc, ScriptButton b) =>
        b.Row >= 0 && b.Row < doc.Rows && b.Column >= 0 && b.Column < doc.Columns;

    /// <summary>Count of buttons whose definition differs from the last published copy.</summary>
    public static int CountScheduled(DeckDocument doc) =>
        doc.Buttons.Count(b => b.Trigger != TriggerKind.Manual);
}
