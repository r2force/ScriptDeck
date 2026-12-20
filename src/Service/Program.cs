using System.ServiceProcess;
using ScriptDeck.Core;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;

namespace ScriptDeck.Service;

public static class Program
{
    /// <summary>
    /// Entry point. Three modes (plan §2: "отдельным тестируемым процессом службы"):
    ///   (no args)      — normal SCM service host;
    ///   --console      — run the scheduler interactively until Ctrl+C (manual testing);
    ///   --smoke        — quick self-check used by CI; exit code 0 = OK.
    /// </summary>
    public static int Main(string[] args)
    {
        if (args.Any(a => string.Equals(a, "--smoke", StringComparison.OrdinalIgnoreCase)))
            return Smoke();

        if (args.Any(a => string.Equals(a, "--console", StringComparison.OrdinalIgnoreCase)))
            return RunConsole();

        ServiceBase.Run(new ScriptDeckService());
        return 0;
    }

    private static int RunConsole()
    {
        using var host = new SchedulerHost();
        host.Start();
        Console.WriteLine("ScriptDeck service running in console mode. Press Ctrl+C to stop...");

        var stopped = new TaskCompletionSource();
        Console.CancelKeyPress += (_, e) =>
        {
            e.Cancel = true;
            stopped.TrySetResult();
        };
        stopped.Task.Wait();
        host.Stop();
        return 0;
    }

    private static int Smoke()
    {
        var temp = Directory.CreateTempSubdirectory("ScriptDeck-service-smoke-");
        try
        {
            var db = Path.Combine(temp.FullName, "service.db");
            using var state = new ServiceStateStore(db);
            var firstPublisher = "smoke-one";
            var secondPublisher = "smoke-two";
            Parallel.For(0, 20, i =>
            {
                var key = $"smoke-{i}";
                if (!state.TryReserve(key) || state.TryReserve(key))
                    throw new InvalidOperationException("Reservation was not unique.");
                var button = new ScriptButton { Id = Guid.NewGuid(), Label = key };
                var run = state.BeginRun(button, RunSource.Startup, i % 2 == 0 ? firstPublisher : secondPublisher);
                var now = DateTime.UtcNow;
                state.FinishRun(run, new RunOutcome
                {
                    Source = RunSource.Startup, Status = RunStatus.Failed, StartedUtc = now,
                    FinishedUtc = now, ExitCode = i, Error = "smoke-private-output",
                });
                state.MarkReservation(key, "failed");
            });
            var rows = state.GetRecent(20, firstPublisher);
            if (rows.Count != 10 || rows.Any(run => run.ExitCode is not { } code || code % 2 != 0 ||
                run.ButtonLabel != $"smoke-{code}" || run.Error != nameof(RunStatus.Failed)))
                throw new InvalidOperationException("Background history did not preserve metadata isolation.");
            var now = DateTime.UtcNow;
            if (state.ReserveBoot(now, null, ["boot-1"]).Count != 0 ||
                state.ReserveBoot(now.AddHours(1), null, ["boot-2"]).Count != 1 ||
                state.ReserveBoot(now.AddHours(1), null, ["boot-2"]).Count != 0)
                throw new InvalidOperationException("Boot reservation did not distinguish restart from boot.");
            state.PurgeOld(now.AddDays(31));
            if (state.GetRecent().Count != 0)
                throw new InvalidOperationException("History retention did not expire records.");
            Console.WriteLine("ScriptDeck.Service smoke OK: concurrent reservations, isolated history, boot and retention.");
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"smoke FAILED: {ex}");
            return 1;
        }
        finally
        {
            Microsoft.Data.Sqlite.SqliteConnection.ClearAllPools();
            temp.Delete(recursive: true);
        }
    }
}
