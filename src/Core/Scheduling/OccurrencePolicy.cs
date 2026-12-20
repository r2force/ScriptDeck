namespace ScriptDeck.Core.Scheduling;

public static class OccurrencePolicy
{
    public static bool ShouldDispatch(DateTimeOffset due, DateTimeOffset now, TimeSpan allowedLateness)
    {
        var lateness = now - due;
        return lateness >= TimeSpan.Zero && lateness < allowedLateness;
    }
}
