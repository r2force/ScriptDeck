namespace ScriptDeck.Core.Storage;

/// <summary>Well-known locations used by the app, the service and the admin tool.</summary>
public static class DataPaths
{
    /// <summary>%LOCALAPPDATA%\ScriptDeck — per-user panel data (never shared with the service).</summary>
    public static string LocalRoot =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ScriptDeck");

    public static string DeckFile => Path.Combine(LocalRoot, "deck.json");

    public static string ImagesDir => Path.Combine(LocalRoot, "images");

    /// <summary>Journal of runs started by this user from the GUI.</summary>
    public static string HistoryDb => Path.Combine(LocalRoot, "history.db");

    /// <summary>Staging file the GUI writes before asking the elevated Admin to publish.</summary>
    public static string PendingPublishFile => Path.Combine(LocalRoot, "pending-publish.json");

    /// <summary>%ProgramData%\ScriptDeck — protected store read by the service.</summary>
    public static string ProgramRoot =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "ScriptDeck");

    /// <summary>Approved background definitions (written only by the elevated Admin tool).</summary>
    public static string DefinitionsFile => Path.Combine(ProgramRoot, "definitions.json");

    /// <summary>SID of the user who last published definitions — used to authorize pipe clients.</summary>
    public static string PublisherFile => Path.Combine(ProgramRoot, "publisher.json");

    /// <summary>
    /// Protected subdirectory writable only by the service account (and admins). Definitions and
    /// publisher info stay in <see cref="ProgramRoot"/> itself, which the service can only read —
    /// so a compromised or buggy service run cannot rewrite approved tasks (plan §6).
    /// </summary>
    public static string ProgramStateDir => Path.Combine(ProgramRoot, "state");

    /// <summary>Service-side state database (schedule state + background run history).</summary>
    public static string ServiceStateDb => Path.Combine(ProgramStateDir, "state.db");

    /// <summary>Boot marker used to detect a Windows restart (not a service restart).</summary>
    public static string BootMarkerFile => Path.Combine(ProgramStateDir, "boot-marker.json");

    public static string ServiceLogFile => Path.Combine(ProgramStateDir, "service.log");

    /// <summary>Where the service gets installed.</summary>
    public static string ProgramFilesRoot =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "ScriptDeck");

    public static string InstalledServiceDir => Path.Combine(ProgramFilesRoot, "Service");

    public static string InstalledAdminDir => Path.Combine(ProgramFilesRoot, "Admin");

    public static string EnsureLocal()
    {
        Directory.CreateDirectory(LocalRoot);
        Directory.CreateDirectory(ImagesDir);
        return LocalRoot;
    }

    public static void EnsureProgram()
    {
        Directory.CreateDirectory(ProgramRoot);
    }
}
