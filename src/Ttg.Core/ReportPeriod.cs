using System.Globalization;

namespace Ttg.Core;

public readonly record struct Slot(long Start, long End, string Label);

/// <summary>以用户选择的本地日期为最后一天。按本地零点划分日期，不能假定每天都是 24 小时。</summary>
public sealed class ReportPeriod
{
    public DateOnly LastDay { get; }
    public int Days { get; }
    public int DayStart { get; }
    public TimeZoneInfo Zone { get; }
    public DateOnly FirstDay => LastDay.AddDays(1 - Days);
    public long Start { get; }
    public long End { get; }
    public IReadOnlyList<Slot> Slots { get; }

    public ReportPeriod(DateOnly lastDay, int days, int dayStart, TimeZoneInfo zone)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(days, 1);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(days, 366);
        ArgumentOutOfRangeException.ThrowIfNegative(dayStart);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(dayStart, 23);
        LastDay = lastDay;
        Days = days;
        DayStart = dayStart;
        Zone = zone;
        Start = Boundary(FirstDay);
        End = Boundary(LastDay.AddDays(1));
        Slots = MakeSlots();
    }

    public ReportPeriod Previous() => new(LastDay.AddDays(-Days), Days, DayStart, Zone);

    public static DateOnly Today(DateTimeOffset now, int dayStart, TimeZoneInfo zone)
    {
        var local = TimeZoneInfo.ConvertTime(now, zone);
        return DateOnly.FromDateTime(local.DateTime.AddHours(-dayStart));
    }

    public DateTimeOffset Local(long timestamp) =>
        TimeZoneInfo.ConvertTime(DateTimeOffset.FromUnixTimeSeconds(timestamp), Zone);

    // 夏令时跳过指定整点时顺延到第一个有效分钟，重复时选较早的那个瞬间。
    private long Boundary(DateOnly day)
    {
        var time = day.ToDateTime(new TimeOnly(DayStart, 0));
        while (Zone.IsInvalidTime(time))
        {
            time = time.AddMinutes(1);
        }

        var offset = Zone.IsAmbiguousTime(time) ? Zone.GetAmbiguousTimeOffsets(time).Max() : Zone.GetUtcOffset(time);
        return new DateTimeOffset(time, offset).ToUnixTimeSeconds();
    }

    private List<Slot> MakeSlots()
    {
        var slots = new List<Slot>();
        if (Days == 1)
        {
            for (var at = Start; at < End; at += 3600)
            {
                slots.Add(new(at, Math.Min(at + 3600, End), Local(at).ToString("HH:mm", CultureInfo.InvariantCulture)));
            }
        }
        else
        {
            for (var day = FirstDay; day <= LastDay; day = day.AddDays(1))
            {
                slots.Add(new(Boundary(day), Boundary(day.AddDays(1)), day.ToString("M/d", CultureInfo.InvariantCulture)));
            }
        }

        return slots;
    }
}
