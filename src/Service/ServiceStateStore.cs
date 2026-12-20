using Microsoft.Data.Sqlite;
using ScriptDeck.Core.Model;

namespace ScriptDeck.Service;

/// <summary>
/// SQLite state of the service: atomic run reservations (dedup), background run history and
/// schedule state. Lives in ProgramData\ScriptDeck\state — writable only by the service (plan §6/§7).
/// </summary>
public sealed class ServiceStateStore : IDisposable
{
    private readonly string _connectionString;

    private SqliteConnection Open()
    {
        var connection = new SqliteConnection(_connectionString);
        try { connection.Open(); return connection; }
        catch { connection.Dispose(); throw; }
    }

    public ServiceStateStore(string? dbPath = null)
    {
        var path = dbPath ?? Core.Storage.DataPaths.ServiceStateDb;
        var dir = Path.GetDirectoryName(path);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);

        _connectionString = new SqliteConnectionStringBuilder { DataSource = path, DefaultTimeout = 5 }.ToString();
        using var connection = Open();
        using (var pragma = connection.CreateCommand())
        {
            pragma.CommandText = "PRAGMA journal_mode=WAL;";
            pragma.ExecuteNonQuery();
        }

        using var cmd = connection.CreateCommand();
        cmd.CommandText =
            """
            CREATE TABLE IF NOT EXISTS runs (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                button_id    TEXT    NOT NULL,
                button_label TEXT    NOT NULL,
                source       TEXT    NOT NULL,
                status       TEXT    NOT NULL,
                started_utc  TEXT    NOT NULL,
                finished_utc TEXT,
                duration_ms  INTEGER,
                exit_code    INTEGER,
                error        TEXT,
                publisher_sid TEXT
            );
            UPDATE runs SET error = status WHERE error IS NOT NULL AND error <> status;
            CREATE INDEX IF NOT EXISTS ix_runs_started ON runs(started_utc);

            CREATE TABLE IF NOT EXISTS dedup (
                key          TEXT PRIMARY KEY,
                reserved_utc TEXT NOT NULL,
                outcome      TEXT
            );

            CREATE TABLE IF NOT EXISTS boot_state (id INTEGER PRIMARY KEY CHECK(id = 1), utc TEXT NOT NULL);

            CREATE TABLE IF NOT EXISTS schedule_state (
                task_id            TEXT PRIMARY KEY,
                last_fire_utc      TEXT,
                next_fire_utc      TEXT,
                definition_version INTEGER NOT NULL DEFAULT 1,
                zone               TEXT,
                active             INTEGER NOT NULL DEFAULT 1
            );
            """;
        cmd.ExecuteNonQuery();
        EnsureColumn("runs", "publisher_sid", "TEXT");
        EnsureColumn("schedule_state", "zone", "TEXT");
        EnsureColumn("schedule_state", "active", "INTEGER NOT NULL DEFAULT 1");

        void EnsureColumn(string table, string column, string type)
        {
            cmd.CommandText = $"SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = '{column}';";
            if (Convert.ToInt32(cmd.ExecuteScalar()) == 0)
            {
                cmd.CommandText = $"ALTER TABLE {table} ADD COLUMN {column} {type};";
                cmd.ExecuteNonQuery();
            }
        }
    }

    public IReadOnlyList<string> ReserveBoot(DateTime boot, DateTime? legacy, IReadOnlyList<string> keys)
    {
        using var connection = Open();
        using var tx = connection.BeginTransaction();
        using var cmd = connection.CreateCommand();
        cmd.Transaction = tx;
        cmd.CommandText = "SELECT utc FROM boot_state WHERE id = 1;";
        var marker = cmd.ExecuteScalar();
        var previous = marker is string stored
            ? DateTime.Parse(stored, null, System.Globalization.DateTimeStyles.RoundtripKind) : legacy;
        if (previous is { } value && Math.Abs((boot - value).TotalSeconds) < 10 && marker is not null)
            return [];
        cmd.CommandText = "INSERT INTO boot_state(id, utc) VALUES (1, $utc) ON CONFLICT(id) DO UPDATE SET utc = excluded.utc;";
        cmd.Parameters.AddWithValue("$utc", boot.ToString("O"));
        cmd.ExecuteNonQuery();
        var reserved = new List<string>();
        if (previous is { } last && Math.Abs((boot - last).TotalSeconds) >= 10)
        {
            cmd.CommandText = "INSERT OR IGNORE INTO dedup(key, reserved_utc) VALUES ($key, $utc);";
            var keyParameter = cmd.Parameters.Add("$key", SqliteType.Text);
            foreach (var key in keys)
            {
                keyParameter.Value = key;
                if (cmd.ExecuteNonQuery() == 1)
                    reserved.Add(key);
            }
        }
        tx.Commit();
        return reserved;
    }

    public void MarkInterruptedReservations()
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "UPDATE dedup SET outcome = 'interrupted' WHERE outcome IS NULL;";
        cmd.ExecuteNonQuery();
    }

    /// <summary>Atomically reserves a run before it starts (plan §7). False = duplicate.</summary>
    public bool TryReserve(string key)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "INSERT OR IGNORE INTO dedup (key, reserved_utc, outcome) VALUES ($k, $t, NULL);";
        cmd.Parameters.AddWithValue("$k", key);
        cmd.Parameters.AddWithValue("$t", DateTime.UtcNow.ToString("O"));
        return cmd.ExecuteNonQuery() == 1;
    }

    public void MarkReservation(string key, string outcome)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "UPDATE dedup SET outcome = $o WHERE key = $k;";
        cmd.Parameters.AddWithValue("$o", outcome);
        cmd.Parameters.AddWithValue("$k", key);
        cmd.ExecuteNonQuery();
    }

    public long BeginRun(ScriptButton button, RunSource source, string? publisherSid = null)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText =
            """
            INSERT INTO runs (button_id, button_label, source, status, started_utc, publisher_sid)
            VALUES ($id, $label, $source, 'Running', $started, $publisher)
            RETURNING id;
            """;
        cmd.Parameters.AddWithValue("$id", button.Id.ToString());
        cmd.Parameters.AddWithValue("$label", button.Label);
        cmd.Parameters.AddWithValue("$source", source.ToString());
        cmd.Parameters.AddWithValue("$started", DateTime.UtcNow.ToString("O"));
        cmd.Parameters.AddWithValue("$publisher", publisherSid ?? (object)DBNull.Value);
        var id = Convert.ToInt64(cmd.ExecuteScalar());
        if (source == RunSource.Cron)
        {
            cmd.CommandText = "UPDATE schedule_state SET last_fire_utc = $started WHERE task_id = $id;";
            cmd.ExecuteNonQuery();
        }
        return id;
    }

    public void FinishRun(long id, RunOutcome outcome, string? reservationKey = null)
    {
        using var connection = Open();
        using var transaction = connection.BeginTransaction();
        using var cmd = connection.CreateCommand();
        cmd.Transaction = transaction;
        cmd.CommandText =
            """
            UPDATE runs SET
                status       = $status,
                finished_utc = $finished,
                duration_ms  = $duration,
                exit_code    = $exit,
                error        = $error
            WHERE id = $id;
            """;
        cmd.Parameters.AddWithValue("$status", outcome.Status.ToString());
        cmd.Parameters.AddWithValue("$finished", outcome.FinishedUtc.ToString("O"));
        cmd.Parameters.AddWithValue("$duration", (long)outcome.Duration.TotalMilliseconds);
        cmd.Parameters.AddWithValue("$exit", outcome.ExitCode ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$error", outcome.Error is null ? (object)DBNull.Value : outcome.Status.ToString());
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
        if (reservationKey is not null)
        {
            cmd.CommandText = "UPDATE dedup SET outcome = $status WHERE key = $key;";
            cmd.Parameters.AddWithValue("$key", reservationKey);
            cmd.ExecuteNonQuery();
        }
        transaction.Commit();
    }

    /// <summary>Called when the service stops with a run still marked Running — mark interrupted.</summary>
    public int MarkInterruptedRuns()
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText =
            """
            UPDATE runs SET status = 'Cancelled', error = 'Cancelled'
            WHERE status = 'Running';
            """;
        return cmd.ExecuteNonQuery();
    }

    public IReadOnlyList<RunRecord> GetRecent(int limit = 50, string? publisherSid = null)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText =
            """
            SELECT id, button_id, button_label, source, status, started_utc, finished_utc, duration_ms, exit_code, error
            FROM runs WHERE ($publisher IS NULL OR publisher_sid = $publisher) ORDER BY id DESC LIMIT $limit;
            """;
        cmd.Parameters.AddWithValue("$limit", limit);
        cmd.Parameters.AddWithValue("$publisher", publisherSid ?? (object)DBNull.Value);
        var list = new List<RunRecord>();
        using var reader = cmd.ExecuteReader();
        while (reader.Read())
        {
            list.Add(new RunRecord
            {
                Id = reader.GetInt64(0),
                ButtonId = reader.GetString(1),
                ButtonLabel = reader.GetString(2),
                Source = Enum.Parse<RunSource>(reader.GetString(3)),
                Status = Enum.Parse<RunStatus>(reader.GetString(4)),
                StartedUtc = DateTime.Parse(reader.GetString(5), null, System.Globalization.DateTimeStyles.RoundtripKind),
                FinishedUtc = reader.IsDBNull(6)
                    ? null
                    : DateTime.Parse(reader.GetString(6), null, System.Globalization.DateTimeStyles.RoundtripKind),
                DurationMs = reader.IsDBNull(7) ? null : reader.GetInt64(7),
                ExitCode = reader.IsDBNull(8) ? null : reader.GetInt32(8),
                Error = reader.IsDBNull(9) ? null : reader.GetString(9),
            });
        }

        return list;
    }

    public void SetScheduleState(Guid taskId, DateTime? lastFireUtc, DateTime? nextFireUtc, int definitionVersion, string? zone = null)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText =
            """
            INSERT INTO schedule_state (task_id, last_fire_utc, next_fire_utc, definition_version, zone, active)
            VALUES ($id, $last, $next, $ver, $zone, 1)
            ON CONFLICT(task_id) DO UPDATE SET
                last_fire_utc = COALESCE(excluded.last_fire_utc, schedule_state.last_fire_utc),
                next_fire_utc = excluded.next_fire_utc,
                definition_version = excluded.definition_version,
                zone = excluded.zone,
                active = 1;
            """;
        cmd.Parameters.AddWithValue("$id", taskId.ToString());
        cmd.Parameters.AddWithValue("$last", lastFireUtc?.ToUniversalTime().ToString("O") ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$next", nextFireUtc?.ToUniversalTime().ToString("O") ?? (object)DBNull.Value);
        cmd.Parameters.AddWithValue("$ver", definitionVersion);
        cmd.Parameters.AddWithValue("$zone", zone ?? (object)DBNull.Value);
        cmd.ExecuteNonQuery();
    }

    public void DeactivateSchedule(Guid taskId)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "UPDATE schedule_state SET active = 0, next_fire_utc = NULL WHERE task_id = $id;";
        cmd.Parameters.AddWithValue("$id", taskId.ToString());
        cmd.ExecuteNonQuery();
    }

    public DateTime? GetNextFireUtc(Guid taskId)
    {
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "SELECT next_fire_utc FROM schedule_state WHERE task_id = $id AND active = 1;";
        cmd.Parameters.AddWithValue("$id", taskId.ToString());
        var value = cmd.ExecuteScalar();
        if (value is null or DBNull)
            return null;
        return DateTime.Parse((string)value, null, System.Globalization.DateTimeStyles.RoundtripKind);
    }

    public void PurgeOld(DateTime? nowUtc = null)
    {
        var cutoff = (nowUtc ?? DateTime.UtcNow).Add(-TimeSpan.FromDays(30)).ToString("O");
        using var connection = Open();
        using var cmd = connection.CreateCommand();
        cmd.CommandText = "DELETE FROM runs WHERE started_utc < $c;";
        cmd.Parameters.AddWithValue("$c", cutoff);
        cmd.ExecuteNonQuery();
        cmd.CommandText = "DELETE FROM dedup WHERE reserved_utc < $c;";
        cmd.ExecuteNonQuery();
    }

    public void Dispose() { } // Each operation owns its connection.
}
