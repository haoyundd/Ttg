using System.Diagnostics;
using System.Globalization;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Principal;
using Microsoft.Diagnostics.Tracing;
using Microsoft.Diagnostics.Tracing.Parsers;
using Microsoft.Diagnostics.Tracing.Session;
using Microsoft.Win32.SafeHandles;

namespace Ttg.Windows;

/// <summary>仅由用户点击授权后在独立进程运行。不打开数据库，也不修改系统服务或其他 ETW 会话。</summary>
public static class CaptureWorker
{
    public const string Argument = "--network-worker";

    internal static string PipeName(Guid id) => $"Ttg.Traffic.{id:N}";

    public static int Run(string[] args)
    {
        if (args.Length != 3 || args[0] != Argument || !Guid.TryParseExact(args[1], "N", out var id) ||
            !int.TryParse(args[2], NumberStyles.None, CultureInfo.InvariantCulture, out var parentId) || parentId <= 0)
        {
            return 1;
        }

        try
        {
            using var pipe = new NamedPipeClientStream(".", PipeName(id), PipeDirection.Out,
                PipeOptions.Asynchronous, TokenImpersonationLevel.Anonymous);
            pipe.Connect(5000);
            if (!IsExpectedParent(pipe, parentId))
            {
                return 2;
            }

            return Capture(pipe, id);
        }
        catch (Exception ex) when (ex is IOException or ObjectDisposedException or OperationCanceledException)
        {
            return 0; // 用户暂停、退出或父进程意外终止，写管道失败即释放会话。
        }
        catch (Exception)
        {
            // 权限、系统跟踪资源不足等错误由主进程以“不可用”呈现，不能弹出崩溃对话框。
            return 3;
        }
    }

    private static bool IsExpectedParent(NamedPipeClientStream pipe, int parentId)
    {
        if (!GetNamedPipeServerProcessId(pipe.SafePipeHandle, out var actual) || actual != parentId)
        {
            return false;
        }

        using var parent = Process.GetProcessById(parentId);
        using var self = Process.GetCurrentProcess();
        return parent.SessionId == self.SessionId && Environment.ProcessPath != null &&
            string.Equals(parent.MainModule?.FileName, Environment.ProcessPath, StringComparison.OrdinalIgnoreCase);
    }

    private static int Capture(NamedPipeClientStream pipe, Guid id)
    {
        using var session = new TraceEventSession(PipeName(id), TraceEventSessionOptions.NoRestartOnCreate)
        {
            StopOnDispose = true,
            BufferSizeMB = 16
        };
        // 每次都创建唯一的实时会话，只订阅网络事件，避免抢占已有的内核记录器。
        session.EnableKernelProvider(KernelTraceEventParser.Keywords.NetworkTCPIP);
        var source = session.Source;
        var collector = new TrafficAccumulator();
        collector.UpdatePorts(LocalProxy.ReadPorts());
        var events = source.Kernel;
        static long At(TraceEvent e) => new DateTimeOffset(e.TimeStamp).ToUnixTimeSeconds();
        // PerfView 的 kerneltraceeventparser.mof 将收发两端的 daddr/dport 都定义为对端。
        // 收到数据时改用 sport 会命中本地临时端口，导致客户端只能看到代理上传。
        events.TcpIpRecv += e => collector.Add(At(e), e.ProcessID, e.size, false, e.daddr, e.dport);
        events.TcpIpRecvIPV6 += e => collector.Add(At(e), e.ProcessID, e.size, false, e.daddr, e.dport);
        events.UdpIpRecv += e => collector.Add(At(e), e.ProcessID, e.size, false, e.daddr, e.dport);
        events.UdpIpRecvIPV6 += e => collector.Add(At(e), e.ProcessID, e.size, false, e.daddr, e.dport);
        events.TcpIpSend += e => collector.Add(At(e), e.ProcessID, e.size, true, e.daddr, e.dport);
        events.TcpIpSendIPV6 += e => collector.Add(At(e), e.ProcessID, e.size, true, e.daddr, e.dport);
        events.UdpIpSend += e => collector.Add(At(e), e.ProcessID, e.size, true, e.daddr, e.dport);
        events.UdpIpSendIPV6 += e => collector.Add(At(e), e.ProcessID, e.size, true, e.daddr, e.dport);

        var reading = Task.Factory.StartNew(source.Process, TaskCreationOptions.LongRunning);
        try
        {
            var priorLoss = 0;
            var ticks = 0;
            while (!reading.IsCompleted)
            {
                if (++ticks % 15 == 0)
                {
                    collector.UpdatePorts(LocalProxy.ReadPorts());
                }

                var currentLoss = session.EventsLost;
                var frame = collector.Drain(Math.Max(0, currentLoss - priorLoss));
                priorLoss = currentLoss;
                // 没有网络活动也给主进程发送心跳。主进程异常时最多阻塞一个超时周期。
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(4));
                pipe.WriteAsync(TrafficProtocol.Encode(frame), timeout.Token).AsTask().GetAwaiter().GetResult();
                if (reading.Wait(1000))
                {
                    break;
                }
            }
        }
        finally
        {
            session.Stop();
            reading.Wait(TimeSpan.FromSeconds(3));
        }

        return 3;
    }

    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out int pid);
}
