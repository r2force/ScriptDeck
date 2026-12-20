using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Text.Json;
using ScriptDeck.Core.Ipc;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Publishing;

namespace ScriptDeck.Service;

/// <summary>
/// Local named-pipe endpoint for status/history queries (plan §6):
/// explicit ACL (SYSTEM + Administrators + Interactive users only — remote/network clients are
/// not Interactive, which rejects remote clients), no inbound commands other than
/// status/history, message size and protocol version checked, and the caller's SID must match
/// the publisher SID recorded at publish time — otherwise the connection is dropped.
/// </summary>
public sealed class StatusPipeServer : IDisposable
{
    private readonly Func<StatusResponse> _statusFactory;
    private readonly Action<string> _log;
    private readonly CancellationTokenSource _cts = new();
    private Task? _loop;

    public StatusPipeServer(Func<StatusResponse> statusFactory, Action<string>? log = null)
    {
        _statusFactory = statusFactory;
        _log = log ?? (_ => { });
    }

    public void Start() => _loop = Task.Run(() => LoopAsync(_cts.Token));

    private async Task LoopAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            NamedPipeServerStream? pipe = null;
            try
            {
                pipe = CreatePipe();
                await pipe.WaitForConnectionAsync(ct);
                using var requestTimeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
                requestTimeout.CancelAfter(TimeSpan.FromSeconds(2));
                await HandleAsync(pipe, requestTimeout.Token);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested) { break; }
            catch (OperationCanceledException) { /* Abandoned client request. */ }
            catch (IOException ex)
            {
                _log($"pipe: клиент отключился ({ex.GetType().Name})");
            }
            catch (Exception ex)
            {
                _log($"pipe: {ex.Message}");
            }
            finally
            {
                try
                {
                    pipe?.Dispose();
                }
                catch
                {
                    // ignore
                }
            }
        }
    }

    private static NamedPipeServerStream CreatePipe()
    {
        var security = new PipeSecurity();
        security.SetAccessRuleProtection(isProtected: true, preserveInheritance: false);

        var system = new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null);
        var admins = new SecurityIdentifier(WellKnownSidType.BuiltinAdministratorsSid, null);
        // S-1-5-4 = Interactive: locally logged-on users only (includes RDP sessions, excludes
        // network logons and therefore remote pipe clients).
        var interactive = new SecurityIdentifier("S-1-5-4");

        security.AddAccessRule(new PipeAccessRule(system, PipeAccessRights.FullControl, AccessControlType.Allow));
        security.AddAccessRule(new PipeAccessRule(admins, PipeAccessRights.FullControl, AccessControlType.Allow));
        security.AddAccessRule(new PipeAccessRule(interactive, PipeAccessRights.ReadWrite, AccessControlType.Allow));

        return NamedPipeServerStreamAcl.Create(
            PipeProtocol.Name,
            PipeDirection.InOut,
            maxNumberOfServerInstances: 1,
            transmissionMode: PipeTransmissionMode.Byte,
            options: PipeOptions.Asynchronous,
            inBufferSize: PipeProtocol.MaxMessageBytes,
            outBufferSize: PipeProtocol.MaxMessageBytes,
            pipeSecurity: security);
    }

    private async Task HandleAsync(NamedPipeServerStream pipe, CancellationToken ct)
    {
        var request = await ReadRequestAsync(pipe, ct);
        if (request is null || request.V != PipeProtocol.Version)
        {
            await WriteAsync(pipe, new StatusResponse { Error = "bad-request" }, ct);
            return;
        }

        if (request.Cmd == PipeProtocol.CmdReady)
        {
            // A health probe discloses no definitions, schedule information or history.
            await WriteAsync(pipe, new StatusResponse { ServiceState = _statusFactory().ServiceState }, ct);
            return;
        }

        // Fail closed: without a recorded publisher nobody gets data.
        var publisher = PublisherInfo.Load();
        if (publisher is null || string.IsNullOrEmpty(publisher.Sid))
        {
            await WriteAsync(pipe, new StatusResponse { Error = "not-published" }, ct);
            return;
        }

        string? clientSid;
        try
        {
            clientSid = ResolveClientSid(pipe);
        }
        catch
        {
            clientSid = null;
        }

        if (clientSid is null || !string.Equals(clientSid, publisher.Sid, StringComparison.OrdinalIgnoreCase))
        {
            _log("pipe: отклонён клиент с чужим SID");
            await WriteAsync(pipe, new StatusResponse { Error = "denied" }, ct);
            return;
        }

        var response = _statusFactory();
        response.V = PipeProtocol.Version;
        if (string.Equals(request.Cmd, PipeProtocol.CmdHistory, StringComparison.Ordinal))
        {
            response.Runs = ServiceHostAccess.StateStore?.GetRecent(Math.Clamp(request.Limit, 1, 500), clientSid).ToList();
        }

        await WriteAsync(pipe, response, ct);
    }

    /// <summary>Get the connected client's account name from the pipe state and map it to a SID.</summary>
    private static string? ResolveClientSid(NamedPipeServerStream pipe)
    {
        var user = pipe.GetImpersonationUserName(); // DOMAIN\user
        if (string.IsNullOrWhiteSpace(user))
            return null;

        var sid = (SecurityIdentifier)new NTAccount(user).Translate(typeof(SecurityIdentifier));
        return sid.Value;
    }

    private static async Task<StatusRequest?> ReadRequestAsync(Stream pipe, CancellationToken ct)
    {
        var buffer = new byte[4096];
        using var ms = new MemoryStream();
        while (ms.Length < PipeProtocol.MaxMessageBytes)
        {
            var read = await pipe.ReadAsync(buffer.AsMemory(), ct);
            if (read <= 0)
                break;
            ms.Write(buffer, 0, read);
            // Requests are small single JSON documents; clients flush and wait for a response,
            // so we stop at the first read that yields a complete document.
            if (ms.Length > 0 && LooksComplete(ms))
                break;
        }

        if (ms.Length == 0 || ms.Length >= PipeProtocol.MaxMessageBytes)
            return null;

        try
        {
            return JsonSerializer.Deserialize<StatusRequest>(ms.ToArray(), PipeProtocol.Json);
        }
        catch (JsonException)
        {
            return null;
        }
    }

    private static bool LooksComplete(MemoryStream ms)
    {
        var text = Encoding.UTF8.GetString(ms.GetBuffer(), 0, (int)ms.Length).TrimEnd();
        return text.EndsWith('}');
    }

    private static async Task WriteAsync(Stream pipe, StatusResponse response, CancellationToken ct)
    {
        var bytes = Encoding.UTF8.GetBytes(
            JsonSerializer.Serialize(response, PipeProtocol.Json));
        if (bytes.Length > PipeProtocol.MaxMessageBytes)
        {
            bytes = Encoding.UTF8.GetBytes(
                JsonSerializer.Serialize(new StatusResponse { Error = "too-large" }, PipeProtocol.Json));
        }

        await pipe.WriteAsync(bytes, ct);
        await pipe.FlushAsync(ct);
    }

    public void Dispose()
    {
        _cts.Cancel();
        try
        {
            _loop?.Wait(TimeSpan.FromSeconds(3));
        }
        catch
        {
            // ignore
        }

        _cts.Dispose();
    }
}

/// <summary>Small bridge so the pipe server can reach the state store without circular wiring.</summary>
internal static class ServiceHostAccess
{
    public static ServiceStateStore? StateStore;
}
