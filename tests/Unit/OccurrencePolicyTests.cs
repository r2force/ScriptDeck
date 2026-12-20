using ScriptDeck.Core.Scheduling;
using Xunit;

namespace ScriptDeck.UnitTests;

public sealed class OccurrencePolicyTests
{
    [Theory]
    [InlineData(-1, false)]
    [InlineData(0, true)]
    [InlineData(8, true)]
    [InlineData(30, false)]
    [InlineData(10800, false)]
    public void DispatchesOnlyDueOccurrencesWithinPollingGrace(int elapsedSeconds, bool dispatch)
    {
        var occurrence = new DateTimeOffset(2026, 12, 20, 9, 0, 0, TimeSpan.Zero);
        Assert.Equal(dispatch, OccurrencePolicy.ShouldDispatch(occurrence,
            occurrence.AddSeconds(elapsedSeconds), TimeSpan.FromSeconds(30)));
    }
}
