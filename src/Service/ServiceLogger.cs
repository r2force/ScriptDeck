using ScriptDeck.Core.Storage;

namespace ScriptDeck.Service;

/// <summary>Append-only event log for the service. Never contains script bodies or output —
/// only scheduling/lifecycle events (plan §4/§7).</summary>
public static class ServiceLogger
{
    private static readonly object Gate = new();

    public static void Info(string message) => Write("INFO", message);

    public static void Error(string message, Exception? ex = null) =>
        Write("ERROR", ex is null ? message : $"{message}: {ex.GetType().Name}: {ex.Message}");

    private static void Write(string level, string message)
    {
        var line = $"{DateTime.UtcNow:O} [{level}] {message}";
        lock (Gate)
        {
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(DataPaths.ServiceLogFile)!);
                if (File.Exists(DataPaths.ServiceLogFile) &&
                    new FileInfo(DataPaths.ServiceLogFile).Length > 512 * 1024)
                {
                    File.Move(DataPaths.ServiceLogFile, DataPaths.ServiceLogFile + ".old", overwrite: true);
                }

                File.AppendAllText(DataPaths.ServiceLogFile, line + Environment.NewLine);
            }
            catch
            {
                // logging must never break the service
            }
        }

        Console.WriteLine(line);
    }
}
