namespace ScriptDeck.Core;

/// <summary>Names shared by Desktop, Admin and Service.</summary>
public static class ServiceNames
{
    /// <summary>SCM service name (also used for the virtual account "NT SERVICE\ScriptDeck").</summary>
    public const string ServiceName = "ScriptDeck";

    public const string DisplayName = "ScriptDeck Scheduler";

    public const string Description =
        "ScriptDeck: планировщик фоновых заданий панели ScriptDeck (cron, загрузка Windows, вход пользователя).";

    /// <summary>Default account: the service's own low-privileged virtual account, never LocalSystem.</summary>
    public const string VirtualAccount = "NT SERVICE\\ScriptDeck";
}
