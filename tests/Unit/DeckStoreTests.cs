using ScriptDeck.Core.Model;
using ScriptDeck.Core.Storage;
using Xunit;

namespace ScriptDeck.UnitTests;

public class DeckStoreTests : IDisposable
{
    private readonly string _dir = Path.Combine(Path.GetTempPath(), "sd-tests", Guid.NewGuid().ToString("N"));

    private string DeckPath => Path.Combine(_dir, "deck.json");

    [Fact]
    public void LockedFileIsNotTreatedAsCorruptedOrOverwritten()
    {
        if (!OperatingSystem.IsWindows())
            return;
        var store = new DeckStore(DeckPath);
        store.Save(new DeckDocument());
        var original = File.ReadAllText(DeckPath);
        using (File.Open(DeckPath, FileMode.Open, FileAccess.Read, FileShare.None))
        {
            Assert.Equal(DeckLoadStatus.Unavailable, store.Load().Status);
            Assert.Throws<InvalidOperationException>(() => store.Save(SampleDeck.Create()));
        }
        Assert.Equal(original, File.ReadAllText(DeckPath));
    }

    [Fact]
    public void FutureVersionPreservesUnknownFieldsAndRefusesWrites()
    {
        Directory.CreateDirectory(_dir);
        var original = $$"""{"version":{{DeckDocument.CurrentVersion + 1}},"future":true}""";
        File.WriteAllText(DeckPath, original);
        var store = new DeckStore(DeckPath);
        Assert.Equal(DeckLoadStatus.UnsupportedVersion, store.Load().Status);
        Assert.Throws<InvalidOperationException>(() => store.Save(new DeckDocument()));
        Assert.Equal(original, File.ReadAllText(DeckPath));
    }

    [Fact]
    public void Save_Then_Load_RoundTrips_Cyrillic_And_Images()
    {
        var store = new DeckStore(DeckPath);
        var doc = SampleDeck.Create();
        doc.Columns = 6;
        doc.Rows = 5;
        doc.Settings.ConfirmManualRuns = true;
        doc.Buttons[0].Label = "Кнопка с кириллицей";
        doc.Buttons[0].ImageFile = "abc.png";
        doc.Buttons[0].WorkingDirectory = @"C:\Users\Тест";

        store.Save(doc);
        var loaded = store.Load();

        Assert.Equal(DeckLoadStatus.Loaded, loaded.Status);
        Assert.Equal(6, loaded.Document.Columns);
        Assert.Equal(5, loaded.Document.Rows);
        Assert.True(loaded.Document.Settings.ConfirmManualRuns);
        Assert.Equal("Кнопка с кириллицей", loaded.Document.Buttons[0].Label);
        Assert.Equal("abc.png", loaded.Document.Buttons[0].ImageFile);
        Assert.Equal(doc.Buttons.Count, loaded.Document.Buttons.Count);
    }

    [Fact]
    public void Save_Creates_Backup_On_Second_Save()
    {
        var store = new DeckStore(DeckPath);
        store.Save(SampleDeck.Create());
        store.Save(SampleDeck.Create());

        Assert.True(File.Exists(DeckPath + ".bak"));
    }

    [Fact]
    public void Missing_File_Loads_As_NotFound()
    {
        var store = new DeckStore(DeckPath);
        var loaded = store.Load();
        Assert.Equal(DeckLoadStatus.NotFound, loaded.Status);
        Assert.Empty(loaded.Document.Buttons);
    }

    [Fact]
    public void Corrupted_File_Is_Preserved_And_Quarantined_On_First_Save()
    {
        Directory.CreateDirectory(_dir);
        File.WriteAllText(DeckPath, "{ this is not json !!");

        var store = new DeckStore(DeckPath);
        var loaded = store.Load();
        Assert.Equal(DeckLoadStatus.Corrupted, loaded.Status);

        // The broken file must still be there — nothing overwrote it yet.
        Assert.Equal("{ this is not json !!", File.ReadAllText(DeckPath));

        store.Save(SampleDeck.Create());

        Assert.True(File.Exists(DeckPath));
        var quarantined = Directory.GetFiles(_dir, "deck.json.corrupt-*");
        Assert.Single(quarantined);
        Assert.Equal("{ this is not json !!", File.ReadAllText(quarantined[0]));
        Assert.Equal(DeckLoadStatus.Loaded, store.Load().Status);
    }

    [Fact]
    public void Duplicate_Positions_Are_Resolved_On_Load()
    {
        Directory.CreateDirectory(_dir);
        var json =
            """
            {"version":1,"columns":4,"rows":3,"settings":{"confirmManualRuns":false},
             "buttons":[
               {"id":"11111111-1111-1111-1111-111111111111","row":0,"column":0,"label":"A","icon":"Terminal","colorIndex":0,"interpreter":"powerShell","script":"x","timeoutSeconds":300,"confirmRun":false,"trigger":"manual","definitionVersion":1},
               {"id":"22222222-2222-2222-2222-222222222222","row":0,"column":0,"label":"B","icon":"Terminal","colorIndex":0,"interpreter":"powerShell","script":"y","timeoutSeconds":300,"confirmRun":false,"trigger":"manual","definitionVersion":1}]}
            """;
        File.WriteAllText(DeckPath, json);

        var loaded = new DeckStore(DeckPath).Load();
        Assert.Equal(DeckLoadStatus.Loaded, loaded.Status);
        Assert.Equal(2, loaded.Document.Buttons.Count);
        Assert.Single(loaded.Document.Buttons, b => b.Row == 0 && b.Column == 0);
        Assert.Single(loaded.Document.Buttons, b => b.Row == 0 && b.Column == 1);
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_dir))
                Directory.Delete(_dir, recursive: true);
        }
        catch (IOException)
        {
        }
    }
}
