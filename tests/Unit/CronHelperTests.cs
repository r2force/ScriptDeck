using ScriptDeck.Core.Scheduling;
using Xunit;

namespace ScriptDeck.UnitTests;

public class CronHelperTests
{
    [Theory]
    [InlineData("0 9 * * 1-5", true)]
    [InlineData("*/30 * * * *", true)]
    [InlineData("0 9 * * *", true)]
    [InlineData("15 14 1 1 *", true)]
    [InlineData("", false)]
    [InlineData(null, false)]
    [InlineData("* * *", false)] // only 3 fields
    [InlineData("99 99 * * *", false)]
    [InlineData("0 9 * * * *", false)] // 6 fields — seconds are not part of the v1 format
    public void Validate_Requires_Exactly_Five_Fields(string? expr, bool expected)
    {
        Assert.Equal(expected, CronHelper.TryValidate(expr, out _, out _));
    }

    [Fact]
    public void Next_Occurrences_Are_Increasing_And_In_The_Future()
    {
        var from = DateTimeOffset.Now;
        var list = CronHelper.GetNextOccurrences("0 9 * * 1-5", 5, from);

        Assert.Equal(5, list.Count);
        for (var i = 1; i < list.Count; i++)
            Assert.True(list[i] > list[i - 1], "occurrences must be strictly increasing");
        Assert.All(list, d => Assert.True(d > from.AddSeconds(-1)));
    }

    [Fact]
    public void Weekday_Cron_Only_Produces_Monday_To_Friday()
    {
        var list = CronHelper.GetNextOccurrences("0 9 * * 1-5", 8, DateTimeOffset.Now);
        Assert.All(list, d =>
        {
            var local = d.ToLocalTime();
            Assert.InRange(local.DayOfWeek, DayOfWeek.Monday, DayOfWeek.Friday);
            Assert.Equal(9, local.Hour);
            Assert.Equal(0, local.Minute);
        });
    }

    [Fact]
    public void Describe_Reads_Common_Expressions()
    {
        var weekdays = CronHelper.Describe("0 9 * * 1-5");
        Assert.Contains("будн", weekdays);
        Assert.Contains("09:00", weekdays);

        Assert.Equal("каждый день в 09:00", CronHelper.Describe("0 9 * * *"));
        Assert.Contains("каждые 30", CronHelper.Describe("*/30 * * * *"));
        Assert.Contains("каждую минуту", CronHelper.Describe("* * * * *"));
        Assert.Contains("выходн", CronHelper.Describe("0 10 * * 0,6"));
    }

    [Fact]
    public void Describe_Is_Empty_For_Invalid_Expressions()
    {
        Assert.Equal(string.Empty, CronHelper.Describe("not a cron"));
        Assert.Equal(string.Empty, CronHelper.Describe(null));
    }

    [Fact]
    public void Unreachable_Expression_Returns_No_Occurrences()
    {
        // February 30 never happens.
        var list = CronHelper.GetNextOccurrences("0 0 30 2 *", 3, DateTimeOffset.Now);
        Assert.Empty(list);
    }
}
