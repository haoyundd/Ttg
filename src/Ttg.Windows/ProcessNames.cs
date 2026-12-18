using System.ComponentModel;
using System.Diagnostics;
using Ttg.Core;

namespace Ttg.Windows;

internal static class ProcessNames
{
    private static readonly int SessionId = CurrentSession();

    private static int CurrentSession()
    {
        using var current = Process.GetCurrentProcess();
        return current.SessionId;
    }

    /// <summary>只解析当前登录会话的应用。进程快速退出、跨会话和 PID 复用都不能归给新进程。</summary>
    internal static string Resolve(int pid, long? eventSecond = null)
    {
        if (pid <= 0)
        {
            return AppKey.Unknown;
        }

        try
        {
            using var process = Process.GetProcessById(pid);
            if (process.SessionId != SessionId)
            {
                return AppKey.System;
            }

            if (eventSecond.HasValue && new DateTimeOffset(process.StartTime).ToUnixTimeSeconds() > eventSecond)
            {
                return AppKey.Unknown;
            }

            return AppKey.Normalize(process.ProcessName);
        }
        catch (Exception e) when (e is Win32Exception or InvalidOperationException or ArgumentException or NotSupportedException)
        {
            return AppKey.Unknown;
        }
    }
}
