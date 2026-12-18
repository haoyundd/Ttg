using System.Globalization;
using System.Text;

namespace Ttg.Desktop.Presentation;

/// <summary>CSV 用 UTF-8 BOM 兼容 Excel。缺少采集的数值留空，用户可编辑的文本按纯文本输出。</summary>
internal static class ReportExport
{
    public static void Save(string path, DashboardData data)
    {
        using var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        using var writer = new StreamWriter(stream, new UTF8Encoding(true));
        Write(writer, data);
    }

    internal static void Write(TextWriter writer, DashboardData data)
    {
        writer.WriteLine("开始日期,结束日期,日起算小时,应用,进程,类别,前台秒,活跃秒,空闲秒,网络下载字节,网络上传字节,本机代理下载字节,本机代理上传字节,前台流量字节,后台流量字节,离开流量字节,未知状态字节,应用采集覆盖秒,丢失事件数");
        foreach (var row in data.Apps)
        {
            var v = row.Values;
            var coverage = data.Total.Coverage;
            string Bytes(long count) => row.HasTraffic ? count.ToString(CultureInfo.InvariantCulture) : "";
            writer.WriteLine(string.Join(",", data.Period.FirstDay.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture),
                data.Period.LastDay.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture), data.Period.DayStart,
                Cell(row.Name), Cell(row.File), Cell(row.Category), v.Screen, v.Active, v.Idle,
                Bytes(v.PerApp.Received), Bytes(v.PerApp.Sent), v.ViaProxy.Total > 0 ? Bytes(v.ViaProxy.Received) : "",
                v.ViaProxy.Total > 0 ? Bytes(v.ViaProxy.Sent) : "", Bytes(v.Foreground.Total),
                Bytes(v.Background.Total), Bytes(v.Away.Total), Bytes(v.Unclassified.Total), coverage.PerApp, coverage.LostEvents));
        }
    }

    private static string Cell(string text)
    {
        var value = text.Replace('\r', ' ').Replace('\n', ' ').Replace('\t', ' ').Trim();
        if (value.Length > 0 && "=+-@＝＋－＠".Contains(value[0]))
        {
            value = "'" + value;
        }

        return "\"" + value.Replace("\"", "\"\"") + "\"";
    }
}
