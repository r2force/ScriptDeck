using System.ServiceProcess;
using ScriptDeck.Core;

namespace ScriptDeck.Service;

/// <summary>
/// SCM entry point (plan §5). Session change handling is enabled for logon events only —
/// session logoff and system shutdown handling were explicitly waived for v1.
/// </summary>
public sealed class ScriptDeckService : ServiceBase
{
    private SchedulerHost? _host;

    public ScriptDeckService()
    {
        ServiceName = ServiceNames.ServiceName;
        CanStop = true;
        CanPauseAndContinue = false; // pause/continue is out of scope for v1
        CanShutdown = false; // shutdown (выключение компьютера) is out of scope for v1
        CanHandleSessionChangeEvent = true;
    }

    protected override void OnStart(string[] args)
    {
        _host = new SchedulerHost();
        _host.Start();
    }

    protected override void OnStop()
    {
        _host?.Stop();
        _host?.Dispose();
        _host = null;
    }

    protected override void OnSessionChange(SessionChangeDescription changeReason)
    {
        if (changeReason.Reason == SessionChangeReason.SessionLogon)
        {
            _host?.OnSessionLogon(changeReason.SessionId);
            return;
        }

        if (changeReason.Reason == SessionChangeReason.SessionLogoff)
            _host?.OnSessionLogoff(changeReason.SessionId); // bookkeeping only; no script
        ServiceLogger.Info($"Событие сессии проигнорировано: {changeReason.Reason}");
    }
}
