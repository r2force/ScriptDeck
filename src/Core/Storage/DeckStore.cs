using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using ScriptDeck.Core.Model;

namespace ScriptDeck.Core.Storage;

public enum DeckLoadStatus
{
    Loaded,
    NotFound,
    /// <summary>The file exists but is not valid JSON. It must not be overwritten silently.</summary>
    Corrupted,
    Unavailable,
    UnsupportedVersion,
}

public sealed record DeckLoadResult(DeckDocument Document, DeckLoadStatus Status, string? Error = null);

/// <summary>
/// Loads and saves %LOCALAPPDATA%\ScriptDeck\deck.json.
/// Save is atomic (temp file + File.Replace) and keeps a .bak copy; a corrupted file is never
/// overwritten in place — the first save after a corruption moves it aside to *.corrupt-*
/// so the user's data survives (plan §3).
/// </summary>
public sealed class DeckStore
{
    private readonly string _path;
    private bool _corruptPreserved;

    public DeckStore(string? path = null)
    {
        _path = path ?? DataPaths.DeckFile;
    }

    public string Path_ => _path;

    public static JsonSerializerOptions JsonOptions { get; } = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true,
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        Converters = { new JsonStringEnumConverter(JsonNamingPolicy.CamelCase) },
    };

    public bool IsReadOnly { get; private set; }

    public DeckLoadResult Load()
    {
        IsReadOnly = false;
        _corruptPreserved = false;

        try
        {
            var json = File.ReadAllText(_path, Encoding.UTF8);
            var doc = JsonSerializer.Deserialize<DeckDocument>(json, JsonOptions);
            if (doc is null)
            {
                _corruptPreserved = true;
                return new DeckLoadResult(new DeckDocument(), DeckLoadStatus.Corrupted, "Пустой файл конфигурации.");
            }

            if (doc.Version > DeckDocument.CurrentVersion)
            {
                IsReadOnly = true;
                return new DeckLoadResult(new DeckDocument(), DeckLoadStatus.UnsupportedVersion);
            }

            Normalize(doc);
            return new DeckLoadResult(doc, DeckLoadStatus.Loaded);
        }
        catch (JsonException ex)
        {
            _corruptPreserved = true;
            return new DeckLoadResult(new DeckDocument(), DeckLoadStatus.Corrupted, ex.Message);
        }
        catch (Exception ex) when (ex is FileNotFoundException or DirectoryNotFoundException)
        {
            return new DeckLoadResult(new DeckDocument(), DeckLoadStatus.NotFound);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            IsReadOnly = true;
            return new DeckLoadResult(new DeckDocument(), DeckLoadStatus.Unavailable, ex.Message);
        }
    }

    public void Save(DeckDocument doc)
    {
        if (IsReadOnly)
            throw new InvalidOperationException("Файл панели открыт только для чтения.");
        var dir = Path.GetDirectoryName(_path);
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);

        var json = JsonSerializer.Serialize(doc, JsonOptions);
        var tmp = _path + $".{Guid.NewGuid():N}.tmp";
        try
        {
            File.WriteAllText(tmp, json, new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
            if (File.Exists(_path))
            {
                var backup = _corruptPreserved
                    ? $"{_path}.corrupt-{DateTime.UtcNow:yyyyMMddHHmmssfff}-{Guid.NewGuid():N}"
                    : _path + ".bak";
                File.Replace(tmp, _path, backup, ignoreMetadataErrors: true);
                _corruptPreserved = false;
            }
            else
            {
                File.Move(tmp, _path);
            }
        }
        finally
        {
            try { File.Delete(tmp); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    private static void Normalize(DeckDocument doc)
    {
        doc.Version = doc.Version <= 0 ? DeckDocument.CurrentVersion : doc.Version;
        doc.Columns = Math.Clamp(doc.Columns, DeckOps.MinColumns, DeckOps.MaxColumns);
        doc.Rows = Math.Clamp(doc.Rows, DeckOps.MinRows, DeckOps.MaxRows);
        doc.Settings ??= new DeckSettings();
        doc.Buttons ??= new List<ScriptButton>();
        foreach (var b in doc.Buttons)
        {
            if (b.Id == Guid.Empty)
                b.Id = Guid.NewGuid();
            if (b.TimeoutSeconds <= 0)
                b.TimeoutSeconds = 300;
            if (b.DefinitionVersion <= 0)
                b.DefinitionVersion = 1;
            b.Label ??= string.Empty;
            b.Script ??= string.Empty;
            b.Icon ??= "Terminal";
        }

        // Keep positions unique: two buttons may not share a cell (last one wins, first is nudged).
        var taken = new HashSet<(int, int)>();
        foreach (var b in doc.Buttons)
        {
            if (!taken.Add((b.Row, b.Column)))
            {
                var spot = FindFreeSpot(doc, b);
                b.Row = spot.row;
                b.Column = spot.col;
                taken.Add((b.Row, b.Column));
            }
        }
    }

    private static (int row, int col) FindFreeSpot(DeckDocument doc, ScriptButton self)
    {
        for (var r = 0; r < doc.Rows; r++)
        for (var c = 0; c < doc.Columns; c++)
        {
            if ((r, c) == (self.Row, self.Column))
                continue;
            if (doc.Buttons.Any(x => !ReferenceEquals(x, self) && x.Row == r && x.Column == c))
                continue;
            return (r, c);
        }
        return (-1, -1); // stays hidden; never deleted
    }
}
