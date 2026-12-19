using System.Globalization;
using Cronos;

namespace ScriptDeck.Core.Scheduling;

/// <summary>Five-field cron helpers on top of Cronos: validation, next occurrences in the
/// Windows time zone, and a human-readable Russian description (plan §7).</summary>
public static class CronHelper
{
    /// <summary>Exactly five fields: minute hour day-of-month month day-of-week.</summary>
    public const int FieldCount = 5;

    public static bool TryValidate(string? expression, out string error, out CronExpression? cron)
    {
        error = string.Empty;
        cron = null;

        if (string.IsNullOrWhiteSpace(expression))
        {
            error = "Пустое cron-выражение.";
            return false;
        }

        var fields = expression.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        if (fields.Length != FieldCount)
        {
            error = $"Ожидается 5 полей (минута час день месяц день недели), получено {fields.Length}.";
            return false;
        }

        try
        {
            cron = CronExpression.Parse(expression.Trim());
            return true;
        }
        catch (CronFormatException ex)
        {
            error = ex.Message;
            return false;
        }
    }

    /// <summary>Next <paramref name="count"/> occurrences computed for the local Windows time zone.
    /// Returns an empty list for unreachable expressions (e.g. 30 February).</summary>
    public static IReadOnlyList<DateTimeOffset> GetNextOccurrences(string expression, int count, DateTimeOffset? from = null)
    {
        if (!TryValidate(expression, out _, out var cron) || cron is null)
            return Array.Empty<DateTimeOffset>();

        var results = new List<DateTimeOffset>(count);
        var cursor = from ?? DateTimeOffset.Now;
        for (var i = 0; i < count; i++)
        {
            var next = cron.GetNextOccurrence(cursor, TimeZoneInfo.Local);
            if (next is null)
                break;
            results.Add(next.Value);
            cursor = next.Value.AddTicks(1);
        }
        return results;
    }

    public static DateTimeOffset? GetNextOccurrence(string expression, DateTimeOffset? from = null) =>
        GetNextOccurrences(expression, 1, from).FirstOrDefault();

    /// <summary>Short Russian description shown under the cron field before saving (plan §7).</summary>
    public static string Describe(string? expression)
    {
        if (!TryValidate(expression, out _, out _))
            return string.Empty;

        var f = expression!.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        var (minute, hour, dom, month, dow) = (f[0], f[1], f[2], f[3], f[4]);

        // Every-N-minutes style: */N * * * *
        if (minute.StartsWith("*/", StringComparison.Ordinal) && hour == "*" && dom == "*" && month == "*" && dow == "*"
            && int.TryParse(minute[2..], out var step) && step > 0)
        {
            return step == 1 ? "каждую минуту" : $"каждые {step} мин";
        }

        if (minute == "*" && hour == "*")
            return "каждую минуту";

        var day = DescribeDay(dom, dow);
        var time = DescribeTime(minute, hour);
        var monthPart = month == "*" ? string.Empty : $", месяц {month}";
        return $"{day} в {time}{monthPart}";
    }

    private static string DescribeDay(string dom, string dow)
    {
        if (dom == "*" && dow == "*")
            return "каждый день";

        if (dom != "*")
            return $"день месяца {dom}";

        var days = ParseDowField(dow);
        if (days is null || days.Count == 0)
            return $"по дням недели ({dow})";

        var weekdays = new HashSet<int> { 1, 2, 3, 4, 5 };
        var weekend = new HashSet<int> { 0, 6 }; // 0/7 = Sunday, 6 = Saturday

        if (days.SetEquals(weekdays))
            return "по будням";
        if (days.IsSubsetOf(weekend))
            return "по выходным";
        return $"по дням недели ({dow})";
    }

    /// <summary>Expand a day-of-week field ("1-5", "0,6", "1,2,3,4,5", "*/2") into a set of
    /// 0..7 values (7 normalized to 0 = Sunday). Returns null when the field is not parseable.</summary>
    private static HashSet<int>? ParseDowField(string dow)
    {
        var set = new HashSet<int>();
        foreach (var token in dow.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            var range = token.Split('-');
            if (range.Length == 2 &&
                int.TryParse(range[0], out var from) &&
                int.TryParse(range[1], out var to))
            {
                if (from < 0 || to > 7 || from > to)
                    return null;
                for (var v = from; v <= to; v++)
                    set.Add(v == 7 ? 0 : v);
                continue;
            }

            if (!int.TryParse(token, out var single) || single < 0 || single > 7)
                return null;
            set.Add(single == 7 ? 0 : single);
        }
        return set;
    }

    private static string DescribeTime(string minute, string hour)
    {
        if (minute.Contains('/') || minute.Contains('-') || minute.Contains(','))
            return $"{hour}:{minute}";

        if (!int.TryParse(minute, out var m))
            return $"{hour}:{minute}";

        var mm = m.ToString("00", CultureInfo.InvariantCulture);

        if (hour.Contains('-') && int.TryParse(hour.Split('-')[0], out var h1) && int.TryParse(hour.Split('-')[^1], out var h2))
            return $"с {h1:00}:{mm} до {h2:00}:{mm}";

        if (hour.Contains(','))
            return $"{hour}:{mm}";

        if (!int.TryParse(hour, out var h))
            return $"{hour}:{mm}";

        return $"{h:00}:{mm}";
    }
}
