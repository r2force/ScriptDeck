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
        try
        {
            DataPaths.EnsureProgram();
            Directory.CreateDirectory(DataPaths.ProgramStateDir);

            using var state = new ServiceStateStore();
            var defs = new DefinitionStore().Load();
            var scheduled = defs.Buttons.Count(b => b.Trigger != TriggerKind.Manual);

            Console.WriteLine(
                $"ScriptDeck.Service smoke OK: definitions={defs.Buttons.Count}, scheduled={scheduled}, " +
                $"state={DataPaths.ServiceStateDb}");
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"smoke FAILED: {ex}");
            return 1;
        }
    }
}
