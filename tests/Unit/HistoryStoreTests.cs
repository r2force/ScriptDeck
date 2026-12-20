using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using Xunit;

namespace ScriptDeck.UnitTests;

public class HistoryStoreTests : IDisposable
{
    private readonly string _dir = Path.Combine(Path.GetTempPath(), "sd-tests", Guid.NewGuid().ToString("N"));

    private string DbPath => Path.Combine(_dir, "history.db");

    private static RunRecord Record(Guid id, string label, RunStatus status, int? exit, RunSource source)
    {
        var now = DateTime.UtcNow;
        return new RunRecord
        {
            ButtonId = id.ToString(),
            ButtonLabel = label,
            Source = source,
            Status = status,
            StartedUtc = now,
            FinishedUtc = now,
            DurationMs = 1234,
            ExitCode = exit,
        };
    }

    [Fact]
    public void Insert_And_GetRecent_RoundTrip_All_Fields()
    {
        Directory.CreateDirectory(_dir);
        using var store = new HistoryStore(DbPath);
        var id = Guid.NewGuid();

        store.Insert(Record(id, "Кнопка", RunStatus.Success, 0, RunSource.Manual));
        var rows = store.GetRecent();

        Assert.Single(rows);
        Assert.Equal(id.ToString(), rows[0].ButtonId);
        Assert.Equal("Кнопка", rows[0].ButtonLabel);
        Assert.Equal(RunStatus.Success, rows[0].Status);
        Assert.Equal(RunSource.Manual, rows[0].Source);
        Assert.Equal(0, rows[0].ExitCode);
        Assert.Equal(1234, rows[0].DurationMs);
        Assert.Equal(1, store.Count());
    }

    [Fact]
    public void GetRecent_Returns_Newest_First_And_Respects_Limit()
    {
        Directory.CreateDirectory(_dir);
        using var store = new HistoryStore(DbPath);
        for (var i = 0; i < 50; i++)
            store.Insert(Record(Guid.NewGuid(), $"b{i}", RunStatus.Success, 0, RunSource.Manual));

        var rows = store.GetRecent(limit: 5);
        Assert.Equal(5, rows.Count);
        Assert.Equal("b49", rows[0].ButtonLabel);
        Assert.Equal("b45", rows[4].ButtonLabel);
    }

    [Fact]
    public void Clear_Removes_All_Rows()
    {
        Directory.CreateDirectory(_dir);
        using var store = new HistoryStore(DbPath);
        store.Insert(Record(Guid.NewGuid(), "x", RunStatus.Failed, 1, RunSource.Manual));
        store.Clear();
        Assert.Equal(0, store.Count());
        Assert.Empty(store.GetRecent());
    }

    [Fact]
    public void PurgeExpired_Deletes_Only_Old_Rows()
    {
        Directory.CreateDirectory(_dir);
        using var store = new HistoryStore(DbPath);

        var old = Record(Guid.NewGuid(), "old", RunStatus.Success, 0, RunSource.Manual);
        old.StartedUtc = DateTime.UtcNow.AddDays(-40);
        old.FinishedUtc = old.StartedUtc;
        store.Insert(old);
        store.Insert(Record(Guid.NewGuid(), "fresh", RunStatus.Success, 0, RunSource.Manual));

        var purged = store.PurgeExpired();
        Assert.Equal(1, purged);
        Assert.Equal(1, store.Count());
        Assert.Equal("fresh", store.GetRecent()[0].ButtonLabel);
    }

    [Fact]
    public void InsertOutcome_From_RunOutcome_Fills_Record()
    {
        Directory.CreateDirectory(_dir);
        using var store = new HistoryStore(DbPath);
        var button = new ScriptButton { Id = Guid.NewGuid(), Label = "Из результата" };
        var outcome = new RunOutcome
        {
            Status = RunStatus.Timeout,
            ExitCode = null,
            Duration = TimeSpan.FromSeconds(12),
            Error = "Тайм-аут",
            Output = "",
            StartedUtc = DateTime.UtcNow,
            FinishedUtc = DateTime.UtcNow,
            Source = RunSource.Cron,
        };

        store.InsertOutcome(button, outcome);

        var row = Assert.Single(store.GetRecent());
        Assert.Equal(RunStatus.Timeout, row.Status);
        Assert.Equal(RunSource.Cron, row.Source);
        Assert.Equal(12000, row.DurationMs);
        Assert.Equal(nameof(RunStatus.Timeout), row.Error);
        Assert.Null(row.ExitCode);
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_dir))
                Directory.Delete(_dir, recursive: true);
        }
        catch (IOException)
        {
        }
    }
}
