using System.Threading.Channels;
using ScriptDeck.Core;
using ScriptDeck.Core.Ipc;
using ScriptDeck.Core.Model;
using ScriptDeck.Core.Scheduling;
using ScriptDeck.Core.Storage;
using ScriptDeck.Runner;

namespace ScriptDeck.Service;

/// <summary>
/// Background scheduling engine (plan §7): five-field cron in the Windows time zone, Windows
/// boot detection via a boot-time marker, user logon events (session logoff and system
/// shutdown are intentionally not handled — that requirement was waived for v1).
/// Runs are deduplicated by task+type+occurrence and reserved in SQLite before starting;
/// the queue and parallelism are bounded.
/// </summary>
public sealed class SchedulerHost : IDisposable
{
    private const int QueueCapacity = 64;
    private const int WorkerCount = 4;
    private static readonly TimeSpan TickInterval = TimeSpan.FromSeconds(15);

    private readonly DefinitionStore _definitions = new();
    private readonly Dictionary<Guid, DateTimeOffset?> _nextCron = new();
    private readonly object _gate = new();

    private Channel<WorkItem>? _channel;
    private ServiceStateStore? _state;
    private StatusPipeServer? _pipe;
    private CancellationTokenSource? _cts;
    private Task? _loop;
    private Task[] _workers = Array.Empty<Task>();
    private DateTime? _lastTickUtc;

    private sealed record WorkItem(ScriptButton Button, RunSource Source, string ReservationKey);

    public void Start()
    {
        try
        {
            DataPaths.EnsureProgram();
            Directory.CreateDirectory(DataPaths.ProgramStateDir);
        }
        catch (Exception ex)
        {
            ServiceLogger.Error("Нет доступа к каталогу ProgramData (служба установлена?)", ex);
        }

        try
        {
            _state = new ServiceStateStore();
            ServiceHostAccess.StateStore = _state;
            _state.PurgeExpiredSafe();
            var interrupted = _state.MarkInterruptedRuns();
            if (interrupted > 0)
                ServiceLogger.Info($"Отмечено прерванных запусков: {interrupted}");
        }
        catch (Exception ex)
        {
            ServiceLogger.Error("Не удалось открыть базу состояния; расписание отключено", ex);
            _state = null;
        }

        _channel = Channel.CreateBounded<WorkItem>(new BoundedChannelOptions(QueueCapacity)
        {
            FullMode = BoundedChannelFullMode.DropWrite,
        });

        _pipe = new StatusPipeServer(BuildStatusResponse, ServiceLogger.Info);
        try
        {
            _pipe.Start();
        }
        catch (Exception ex)
        {
            ServiceLogger.Error("Не удалось запустить pipe статуса", ex);
        }

        RunBootCheck();

        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        _loop = Task.Run(() => LoopAsync(ct));
        _workers = Enumerable.Range(0, WorkerCount)
            .Select(_ => Task.Run(() => WorkerAsync(ct)))
            .ToArray();

        ServiceLogger.Info("Планировщик запущен");
    }

    /// <summary>Called from ServiceBase.OnSessionChange for SessionLogon only.</summary>
    public void OnSessionLogon(int sessionId)
    {
        if (_state is null)
            return;

        var defs = _definitions.Load();
        foreach (var b in defs.Buttons.Where(b => b.Trigger == TriggerKind.Logon))
        {
            Enqueue(b, RunSource.Logon, $"logon-{sessionId}-{DateTime.UtcNow:O}");
        }
    }

    private void LoopAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            try
            {
                Tick();
            }
            catch (Exception ex)
            {
                ServiceLogger.Error("Ошибка хода планировщика", ex);
            }

            try
            {
                Task.Delay(TickInterval, ct).GetAwaiter().GetResult();
            }
            catch (OperationCanceledException)
            {
                break;
            }
        }
    }

    private void Tick()
    {
        var defs = _definitions.Load();
        var now = DateTimeOffset.Now;
        _lastTickUtc = DateTime.UtcNow;

        var scheduled = defs.Buttons.Where(b => b.Trigger == TriggerKind.Cron).ToList();

        lock (_gate)
        {
            var known = scheduled.Select(b => b.Id).ToHashSet();
            foreach (var stale in _nextCron.Keys.Where(id => !known.Contains(id)).ToList())
                _nextCron.Remove(stale);

            foreach (var button in scheduled)
            {
                if (!CronHelper.TryValidate(button.Cron, out _, out var cron) || cron is null)
                    continue;

                if (!_nextCron.TryGetValue(button.Id, out var next))
                {
                    next = cron.GetNextOccurrence(now, TimeZoneInfo.Local);
                    _nextCron[button.Id] = next;
                    _state?.SetScheduleState(button.Id, null, next?.UtcDateTime, button.DefinitionVersion);
                    continue;
                }

                if (next is null || now < next.Value)
                    continue;

                var occurrence = next.Value;
                // Missed occurrences while the machine was off/asleep are skipped by default
                // (plan §7): the next occurrence is always computed after "now".
                var after = cron.GetNextOccurrence(now.AddSeconds(1), TimeZoneInfo.Local);
                _nextCron[button.Id] = after;
                _state?.SetScheduleState(button.Id, occurrence.UtcDateTime, after?.UtcDateTime, button.DefinitionVersion);

                Enqueue(button, RunSource.Cron, occurrence.UtcDateTime.ToString("O"));
            }
        }
    }

    private void Enqueue(ScriptButton button, RunSource source, string occurrenceId)
    {
        if (_state is null || _channel is null)
            return;

        var key = $"{button.Id}:{source}:{occurrenceId}";
        if (!_state.TryReserve(key))
        {
            ServiceLogger.Info($"Дубликат пропущен: {button.Label} ({key})");
            return;
        }

        if (!_channel.Writer.TryWrite(new WorkItem(button, source, key)))
        {
            _state.MarkReservation(key, "queue-full");
            ServiceLogger.Error($"Очередь заполнена, запуск пропущен: {button.Label}");
        }
    }

    private async Task WorkerAsync(CancellationToken ct)
    {
        var reader = _channel!.Reader;
        try
        {
            while (await reader.WaitToReadAsync(ct))
            {
                while (reader.TryRead(out var item))
                {
                    await ExecuteAsync(item, ct);
                }
            }
        }
        catch (OperationCanceledException)
        {
            // shutting down
        }
    }

    private async Task ExecuteAsync(WorkItem item, CancellationToken ct)
    {
        if (_state is null)
            return;

        var runId = _state.BeginRun(item.Button, item.Source);
        ServiceLogger.Info($"Запуск: {item.Button.Label} ({item.Source})");

        try
        {
            var outcome = await ScriptRunner.RunAsync(
                item.Button,
                item.Source,
                defaultWorkingDirectory: DataPaths.ProgramRoot,
                output: null,
                cancellationToken: ct);

            _state.FinishRun(runId, outcome);
            _state.MarkReservation(item.ReservationKey, outcome.Status.ToString());
            ServiceLogger.Info($"Готово: {item.Button.Label} → {outcome.Status} за {outcome.Duration.TotalSeconds:F1} с");
        }
        catch (Exception ex)
        {
            ServiceLogger.Error($"Сбой запуска: {item.Button.Label}", ex);
            try
            {
                _state.FinishRun(runId, new RunOutcome
                {
                    Status = RunStatus.Error,
                    Error = ex.Message,
                    StartedUtc = DateTime.UtcNow,
                    FinishedUtc = DateTime.UtcNow,
                    Duration = TimeSpan.Zero,
                    Source = item.Source,
                });
                _state.MarkReservation(item.ReservationKey, "error");
            }
            catch
            {
                // last resort
            }
        }
    }

    /// <summary>
    /// Compare the OS boot time (from the tick counter) with the stored marker. A missing
    /// marker means "first start of the service" and is NOT treated as a boot (plan §7);
    /// a service restart inside the same boot matches the marker and triggers nothing.
    /// </summary>
    private void RunBootCheck()
    {
        var bootTime = DateTime.UtcNow - TimeSpan.FromMilliseconds(Environment.TickCount64);
        BootMarker? marker = null;
        try
        {
            if (File.Exists(DataPaths.BootMarkerFile))
                marker = System.Text.Json.JsonSerializer.Deserialize<BootMarker>(
                    File.ReadAllText(DataPaths.BootMarkerFile));
        }
        catch (Exception ex) when (ex is System.Text.Json.JsonException or IOException)
        {
            ServiceLogger.Error("Маркер загрузки повреждён — считаю первой установкой", ex);
        }

        if (marker is null)
        {
            SaveBootMarker(bootTime);
            ServiceLogger.Info("Первый запуск службы: маркер загрузки записан, события загрузки не отправляются");
            return;
        }

        if (Math.Abs((marker.BootTimeUtc - bootTime).TotalSeconds) < 10)
            return; // same boot — a service restart is not a reboot

        // Persist the new marker BEFORE running so a crash cannot double-fire (dedup also uses
        // the boot time as the occurrence id).
        SaveBootMarker(bootTime);
        ServiceLogger.Info("Обнаружена перезагрузка Windows — выполняю задания «При загрузке»");

        var defs = _definitions.Load();
        foreach (var b in defs.Buttons.Where(b => b.Trigger == TriggerKind.Startup))
            Enqueue(b, RunSource.Startup, bootTime.ToString("O"));
    }

    private static void SaveBootMarker(DateTime bootTimeUtc)
    {
        try
        {
            Directory.CreateDirectory(DataPaths.ProgramStateDir);
            File.WriteAllText(
                DataPaths.BootMarkerFile,
                System.Text.Json.JsonSerializer.Serialize(new BootMarker { BootTimeUtc = bootTimeUtc }));
        }
        catch (Exception ex)
        {
            ServiceLogger.Error("Не удалось записать маркер загрузки", ex);
        }
    }

    private StatusResponse BuildStatusResponse()
    {
        var defs = _definitions.Load();
        DateTime? nextUtc = null;
        foreach (var b in defs.Buttons.Where(b => b.Trigger == TriggerKind.Cron))
        {
            var n = _state?.GetNextFireUtc(b.Id);
            if (n is not null && (nextUtc is null || n < nextUtc))
                nextUtc = n;
        }

        return new StatusResponse
        {
            ServiceState = "running",
            ScheduledTasks = defs.Buttons.Count(b => b.Trigger != TriggerKind.Manual),
            LastTickUtc = _lastTickUtc,
            NextOccurrenceUtc = nextUtc,
        };
    }

    public void Stop()
    {
        _cts?.Cancel();
        _channel?.Writer.TryComplete();

        try
        {
            Task.Delay(TimeSpan.FromSeconds(1)).Wait();
            var all = new List<Task>(_workers);
            if (_loop is not null)
                all.Add(_loop);
            Task.WaitAll(all.ToArray(), TimeSpan.FromSeconds(12));
        }
        catch (AggregateException)
        {
            // workers ended via cancellation
        }

        try
        {
            var interrupted = _state?.MarkInterruptedRuns() ?? 0;
            if (interrupted > 0)
                ServiceLogger.Info($"Отмечено прерванных запусков при остановке: {interrupted}");
        }
        catch
        {
            // ignore
        }

        _pipe?.Dispose();
        ServiceHostAccess.StateStore = null;
        _state?.Dispose();
        _state = null;
        _cts?.Dispose();
        _cts = null;
        ServiceLogger.Info("Планировщик остановлен");
    }

    public void Dispose() => Stop();

    private sealed class BootMarker
    {
        public DateTime BootTimeUtc { get; set; }
    }
}

internal static class ServiceStateStoreExtensions
{
    /// <summary>Purge with a safe name; the store already has PurgeOld — this wrapper exists so
    /// SchedulerHost reads naturally and never throws out of Start().</summary>
    public static void PurgeExpiredSafe(this ServiceStateStore store)
    {
        try
        {
            store.PurgeOld();
        }
        catch (Exception ex)
        {
            ServiceLogger.Error("Не удалось очистить историю", ex);
        }
    }
}
