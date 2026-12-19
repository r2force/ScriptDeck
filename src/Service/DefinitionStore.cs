using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;

namespace ScriptDeck.Service;

/// <summary>
/// Read-only view of the approved definitions in ProgramData\ScriptDeck. The service never
/// executes anything from the user-writable panel file (plan §6): only this published copy.
/// </summary>
public sealed class DefinitionStore
{
    private readonly object _gate = new();
    private DeckDocument _cache = new();
    private DateTime _cacheStamp = DateTime.MinValue;

    public string Path_ => DataPaths.DefinitionsFile;

    public DeckDocument Load()
    {
        lock (_gate)
        {
            var file = DataPaths.DefinitionsFile;
            DateTime stamp;
            try
            {
                stamp = File.Exists(file) ? File.GetLastWriteTimeUtc(file) : DateTime.MinValue;
            }
            catch (IOException)
            {
                return _cache;
            }

            if (stamp != _cacheStamp)
            {
                try
                {
                    if (File.Exists(file))
                    {
                        var doc = System.Text.Json.JsonSerializer.Deserialize<DeckDocument>(
                            File.ReadAllText(file), DeckStore.JsonOptions);
                        _cache = doc ?? new DeckDocument();
                    }
                    else
                    {
                        _cache = new DeckDocument();
                    }
                }
                catch (Exception ex) when (ex is System.Text.Json.JsonException or IOException)
                {
                    // Corrupted published file: keep the previous good cache, log, keep serving.
                    ServiceLogger.Error("Файл опубликованных заданий повреждён", ex);
                    return _cache;
                }

                _cacheStamp = stamp;
            }

            return _cache;
        }
    }

    public DateTime? LastWriteUtc
    {
        get
        {
            try
            {
                return File.Exists(Path_) ? File.GetLastWriteTimeUtc(Path_) : null;
            }
            catch (IOException)
            {
                return null;
            }
        }
    }
}
