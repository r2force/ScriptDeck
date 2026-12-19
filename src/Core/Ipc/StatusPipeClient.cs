using System.IO.Pipes;
using System.Text;
using System.Text.Json;

namespace ScriptDeck.Core.Ipc;

/// <summary>Small synchronous-ish client for the service status pipe. Fails soft: any problem
/// returns null so the GUI keeps working while the service is absent (plan §6).</summary>
public static class StatusPipeClient
{
    public static StatusResponse? Query(string cmd, int limit = 50, int timeoutMs = 1500)
    {
        try
        {
            return QueryAsync(cmd, limit, timeoutMs).GetAwaiter().GetResult();
        }
        catch
        {
            return null;
        }
    }

    public static async Task<StatusResponse?> QueryAsync(
        string cmd, int limit = 50, int timeoutMs = 1500, CancellationToken ct = default)
    {
        using var pipe = new NamedPipeClientStream(
            ".", PipeProtocol.Name, PipeDirection.InOut, PipeOptions.Asynchronous);

        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(ct);
        timeout.CancelAfter(timeoutMs);

        try
        {
            await pipe.ConnectAsync(timeout.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException)
        {
            return null;
        }
        catch (IOException)
        {
            return null;
        }

        var request = Encoding.UTF8.GetBytes(
            JsonSerializer.Serialize(new StatusRequest { Cmd = cmd, Limit = limit }, PipeProtocol.Json));
        if (request.Length > PipeProtocol.MaxMessageBytes)
            return null;

        await pipe.WriteAsync(request, timeout.Token).ConfigureAwait(false);
        await pipe.FlushAsync(timeout.Token).ConfigureAwait(false);

        using var ms = new MemoryStream();
        var buffer = new byte[4096];
        while (ms.Length < PipeProtocol.MaxMessageBytes)
        {
            var read = await pipe.ReadAsync(buffer, timeout.Token).ConfigureAwait(false);
            if (read <= 0)
                break;
            ms.Write(buffer, 0, read);
        }

        if (ms.Length == 0 || ms.Length >= PipeProtocol.MaxMessageBytes)
            return null;

        var response = JsonSerializer.Deserialize<StatusResponse>(ms.ToArray(), PipeProtocol.Json);
        if (response is null || response.V != PipeProtocol.Version)
            return null;
        return response;
    }
}
