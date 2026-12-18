using System.Runtime.InteropServices;
using Ttg.Core;

namespace Ttg.Windows;

/// <summary>
/// 只读取会话亮屏状态、距上次输入的时间和前台进程。既不安装键盘钩子，也不读取窗口标题。
/// </summary>
public sealed class ScreenReader : IDisposable
{
    private const int WmPowerBroadcast = 0x0218;
    private const int PowerSettingChange = 0x8013;
    private const int Suspend = 4;
    private const int ResumeAutomatic = 18;
    private const int WmSessionChange = 0x02B1;
    private const int WtsSessionLock = 7;
    private const int WtsSessionUnlock = 8;
    private static readonly Guid DisplayStatus = new("2B84C20E-AD23-4DDF-93DB-05FFBD7EFCA5");
    private readonly nint _handle;
    private readonly nint _notification;
    private readonly bool _sessions;
    private int _display = -1;
    private int _session = -1;
    private long _lastQuery;

    public ScreenReader(nint handle)
    {
        _handle = handle;
        var guid = DisplayStatus;
        _notification = RegisterPowerSettingNotification(handle, ref guid, 0);
        _sessions = WTSRegisterSessionNotification(handle, 0);
    }

    /// <summary>在窗口线程接收亮灭屏、锁屏、断连和挂起事件，挂起与唤醒各自切断一次基线。</summary>
    public bool HandleMessage(int message, nint wParam, nint lParam)
    {
        if (message == WmPowerBroadcast)
        {
            if (wParam == PowerSettingChange && lParam != 0 &&
                Marshal.PtrToStructure<Guid>(lParam) == DisplayStatus && Marshal.ReadInt32(lParam, 16) >= 4)
            {
                var value = Marshal.ReadInt32(lParam, 20);
                Volatile.Write(ref _display, value switch { 0 => 0, 1 or 2 => 1, _ => -1 });
            }

            if (wParam is Suspend or ResumeAutomatic)
            {
                Interlocked.Exchange(ref _lastQuery, 0);
                return true;
            }
        }

        if (message == WmSessionChange)
        {
            var state = (int)wParam switch
            {
                WtsSessionLock or 2 or 4 => 0,
                WtsSessionUnlock => 1,
                _ => -1
            };
            Volatile.Write(ref _session, state);
            Interlocked.Exchange(ref _lastQuery, 0);
        }

        return false;
    }

    public Observation Read(int idleMinutes)
    {
        var ticks = Environment.TickCount64;
        if (!_sessions || Interlocked.Read(ref _lastQuery) == 0 || ticks - Interlocked.Read(ref _lastQuery) > 5000)
        {
            Interlocked.Exchange(ref _lastQuery, ticks);
            Volatile.Write(ref _session, QuerySession());
        }

        var display = Volatile.Read(ref _display);
        var session = Volatile.Read(ref _session);
        if (display == 0 || session == 0)
        {
            return Observation.Create(false, null, idleMinutes, "");
        }

        if (display != 1 || session != 1)
        {
            return Observation.Create(null, null, idleMinutes, "");
        }

        var input = new LastInput { Size = (uint)Marshal.SizeOf<LastInput>() };
        var idle = GetLastInputInfo(ref input) ? ElapsedSinceInput(unchecked((uint)Environment.TickCount), input.Tick) : null;
        var window = GetForegroundWindow();
        var key = AppKey.Unknown;
        if (window != 0 && GetWindowThreadProcessId(window, out var pid) != 0 && pid > 0)
        {
            key = ProcessNames.Resolve(pid);
        }

        return Observation.Create(true, idle, idleMinutes, key);
    }

    // GetLastInputInfo 只给出 32 位毫秒计数，允许约 49.7 天一次的正常回绕。
    internal static TimeSpan? ElapsedSinceInput(uint now, uint lastInput)
    {
        var elapsed = unchecked(now - lastInput);
        return elapsed > int.MaxValue ? null : TimeSpan.FromMilliseconds(elapsed);
    }

    /// <summary>读取 WTSINFOEXW 的级别、连接状态和锁标志；不处理同一结构中的账户名等字段。</summary>
    internal static int QuerySession()
    {
        const int WtsInfoEx = 25;
        if (!WTSQuerySessionInformationW(0, -1, WtsInfoEx, out var data, out var bytes))
        {
            return -1;
        }

        try
        {
            if (bytes < 20 || Marshal.ReadInt32(data) != 1)
            {
                return -1;
            }

            // Windows SDK 的 WTSINFOEX_LEVEL_W 联合体按 8 字节对齐。
            var connection = Marshal.ReadInt32(data, 12);
            return connection == 0 ? Marshal.ReadInt32(data, 16) : 0;
        }
        finally
        {
            WTSFreeMemory(data);
        }
    }

    public void Dispose()
    {
        if (_notification != 0)
        {
            UnregisterPowerSettingNotification(_notification);
        }

        if (_sessions)
        {
            WTSUnRegisterSessionNotification(_handle);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct LastInput
    {
        public uint Size;
        public uint Tick;
    }

    [DllImport("user32.dll")]
    private static extern nint RegisterPowerSettingNotification(nint window, ref Guid setting, uint flags);

    [DllImport("user32.dll")]
    private static extern bool UnregisterPowerSettingNotification(nint notification);

    [DllImport("user32.dll")]
    private static extern nint GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(nint window, out int pid);

    [DllImport("user32.dll")]
    private static extern bool GetLastInputInfo(ref LastInput input);

    [DllImport("wtsapi32.dll")]
    private static extern bool WTSRegisterSessionNotification(nint handle, int flags);

    [DllImport("wtsapi32.dll")]
    private static extern bool WTSUnRegisterSessionNotification(nint handle);

    [DllImport("wtsapi32.dll", ExactSpelling = true)]
    private static extern bool WTSQuerySessionInformationW(nint server, int session, int infoClass, out nint data, out int bytes);

    [DllImport("wtsapi32.dll")]
    private static extern void WTSFreeMemory(nint data);
}
