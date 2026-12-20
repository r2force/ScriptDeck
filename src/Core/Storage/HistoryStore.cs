using Microsoft.Data.Sqlite;
using ScriptDeck.Core.Model;

namespace ScriptDeck.Core.Storage;

/// <summary>
/// SQLite journal of script runs (30-day retention). Only metadata is stored — never script
/// bodies and never full output (plan §4).
/// </summary>
public sealed class HistoryStore : IDisposable
{
    public static readonly TimeSpan Retention = TimeSpan.FromDays(30);

    private readonly SqliteConnection _conn;

    public HistoryStore(string? dbPath = null)
    {
        var path = dbPath ?? DataPaths.HistoryDb;
        var dir = Path.GetDirectoryName(path);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);

        _conn = new SqliteConnection(new SqliteConnectionStringBuilder { DataSource = path }.ToString());
        _conn.Open();
        using (var pragma = _conn.CreateCommand())
        {
            pragma.CommandText = "PRAGMA journal_mode=WAL;";
            pragma.ExecuteNonQuery();
        }

        using var cmd = _conn.CreateCommand();
        cmd.CommandText =
            """
            CREATE TABLE IF NOT EXISTS runs (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                button_id   TEXT    NOT NULL,
                button_label TEXT   NOT NULL,
                source      TEXT    NOT NULL,
                status      TEXT    NOT NULL,
                started_utc TEXT    NOT NULL,
                finished_utc TEXT,
                duration_ms INTEGER,
                exit_code   INTEGER,
                error       TEXT
            );
            UPDATE runs SET error = status WHERE error IS NOT NULL AND error <> status;
            CREATE INDEX IF NOT EXISTS ix_runs_started ON runs(started_utc);
            """;
        cmd.ExecuteNonQuery();
    }

    public long Insert(RunRecord record)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText =
            """
            INSERT INTO runs (button_id, button_label, source, status, started_utc, finished_utc, duration_ms, exit_code, error)
            VALUES ($id, $label, $source, $status, $started, $finished, $duration, $exit, $error);
            SELECT last_insert_rowid();
            """;
        cmd.Parameters.AddWithValue("$id", record.ButtonId);
        cmd.Parameters.AddWithValue("$label", record.ButtonLabel);
        cmd.Parameters.AddWithValue("$source", record.Source.ToString());
        cmd.Parameters.AddWithValue("$status", record.Status.ToString());
        cmd.Parameters.AddWithValue("$started", record.StartedUtc.ToString("O"));
        cmd.Parameters.AddWithValue("$finished", record.FinishedUtc?.ToString("O") ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$duration", record.DurationMs ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$exit", record.ExitCode ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$error", record.Error ?? (object)DBNull.Value);
        var id = cmd.ExecuteScalar();
        return Convert.ToInt64(id);
    }

    /// <summary>Insert an outcome in one call (GUI flow: run finished, then record).</summary>
    public long InsertOutcome(ScriptButton button, RunOutcome outcome)
    {
        return Insert(new RunRecord
        {
            ButtonId = button.Id.ToString(),
            ButtonLabel = button.Label,
            Source = outcome.Source,
            Status = outcome.Status,
            StartedUtc = outcome.StartedUtc,
            FinishedUtc = outcome.FinishedUtc,
            DurationMs = (long)outcome.Duration.TotalMilliseconds,
            ExitCode = outcome.ExitCode,
            Error = outcome.Error is null ? null : outcome.Status.ToString(),
        });
    }

    public IReadOnlyList<RunRecord> GetRecent(int limit = 100)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText =
            """
            SELECT id, button_id, button_label, source, status, started_utc, finished_utc, duration_ms, exit_code, error
            FROM runs ORDER BY id DESC LIMIT $limit;
            """;
        cmd.Parameters.AddWithValue("$limit", limit);
        var list = new List<RunRecord>();
        using var reader = cmd.ExecuteReader();
        while (reader.Read())
            list.Add(ReadRecord(reader));
        return list;
    }

    public int Count()
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT COUNT(*) FROM runs;";
        return Convert.ToInt32(cmd.ExecuteScalar());
    }

    /// <summary>Delete rows older than the retention window (plan §4: history kept 30 days).</summary>
    public int PurgeExpired(DateTime? nowUtc = null)
    {
        var cutoff = (nowUtc ?? DateTime.UtcNow).Add(-Retention).ToString("O");
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM runs WHERE started_utc < $cutoff;";
        cmd.Parameters.AddWithValue("$cutoff", cutoff);
        return cmd.ExecuteNonQuery();
    }

    public void Clear()
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM runs;";
        cmd.ExecuteNonQuery();
    }

    private static RunRecord ReadRecord(SqliteDataReader r) => new()
    {
        Id = r.GetInt64(0),
        ButtonId = r.GetString(1),
        ButtonLabel = r.GetString(2),
        Source = Enum.Parse<RunSource>(r.GetString(3)),
        Status = Enum.Parse<RunStatus>(r.GetString(4)),
        StartedUtc = DateTime.Parse(r.GetString(5), null, System.Globalization.DateTimeStyles.RoundtripKind),
        FinishedUtc = r.IsDBNull(6) ? null : DateTime.Parse(r.GetString(6), null, System.Globalization.DateTimeStyles.RoundtripKind),
        DurationMs = r.IsDBNull(7) ? null : r.GetInt64(7),
        ExitCode = r.IsDBNull(8) ? null : r.GetInt32(8),
        Error = r.IsDBNull(9) ? null : r.GetString(9),
    };

    private static string? Truncate(string? s, int max) =>
        string.IsNullOrEmpty(s) ? s : s.Length <= max ? s : s[..max];

    public void Dispose() => _conn.Dispose();
}
