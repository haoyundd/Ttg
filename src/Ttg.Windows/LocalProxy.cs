using System.Net;
using System.Security;
using Microsoft.Win32;

namespace Ttg.Windows;

/// <summary>只解析 Windows 已启用的显式本机代理端口。不会访问代理、执行 PAC、解析域名或修改网络设置。</summary>
internal static class LocalProxy
{
    internal static HashSet<int> ReadPorts()
    {
        try
        {
            using var internet = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
            return internet?.GetValue("ProxyEnable") is 1
                ? Parse(internet.GetValue("ProxyServer") as string)
                : [];
        }
        catch (Exception ex) when (ex is SecurityException or IOException or UnauthorizedAccessException)
        {
            return [];
        }
    }

    internal static HashSet<int> Parse(string? settings)
    {
        var ports = new HashSet<int>();
        foreach (var entry in (settings ?? "").Split(';', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries))
        {
            var value = entry[(entry.IndexOf('=') + 1)..].Trim();
            if (!value.Contains("://", StringComparison.Ordinal))
            {
                value = "http://" + value;
            }

            if (!Uri.TryCreate(value, UriKind.Absolute, out var uri) || uri.Port is <= 0 or > 65535 || uri.UserInfo != "")
            {
                continue;
            }

            var host = uri.Host.Trim('[', ']');
            if (host.Equals("localhost", StringComparison.OrdinalIgnoreCase) ||
                IPAddress.TryParse(host, out var ip) && IsLoopback(ip))
            {
                ports.Add(uri.Port);
            }
        }

        return ports;
    }

    internal static bool IsLoopback(IPAddress address) =>
        IPAddress.IsLoopback(address.IsIPv4MappedToIPv6 ? address.MapToIPv4() : address);
}
