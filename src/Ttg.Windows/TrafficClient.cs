using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using Ttg.Core;

namespace Ttg.Windows;

public enum CaptureStatus
{
    Off,
    Connecting,
    Live,
    Cancelled,
    Unavailable,
    Interrupted
}

public sealed record TrafficBatch(CaptureStatus Status, IReadOnlyList<ProcessTraffic> Events, long Lost);

/// <summary>
/// 普通权限端建立限当前用户的只读管道，独立进程只有本次授权。取消时销毁队列，杜绝跨越隐私边界。
/// </summary>
public sealed class TrafficClient : IDisposable
{
    private readonly Lock _gate = new();
    private readonly List<ProcessTraffic> _pending = [];
    private CancellationTokenSource? _current;
    private CaptureStatus _state;
    private long _lost;

    public CaptureStatus Status
    {
        get { lock (_gate) { return _state; } }
    }

    /// <summary>只能从显式用户操作调用本方法，拒绝提权后不自动重试。</summary>
    public void Start()
    {
        lock (_gate)
        {
            if (_current != null)
            {
                return;
            }

            var lifetime = new CancellationTokenSource();
            _current = lifetime;
            _state = CaptureStatus.Connecting;
            _ = Task.Run(() => RunAsync(lifetime));
        }
    }

    public void Stop()
    {
        lock (_gate)
        {
            _current?.Cancel();
            _current = null;
            _pending.Clear();
            _lost = 0;
            _state = CaptureStatus.Off;
        }
    }

    public TrafficBatch Drain()
    {
        lock (_gate)
        {
            var result = new TrafficBatch(_state, _pending.ToArray(), _lost);
            _pending.Clear();
            _lost = 0;
            return result;
        }
    }

    private async Task RunAsync(CancellationTokenSource lifetime)
    {
        var terminal = CaptureStatus.Unavailable;
        try
        {
            var id = Guid.NewGuid();
            var token = lifetime.Token;
            using var pipe = new NamedPipeServerStream(CaptureWorker.PipeName(id), PipeDirection.In, 1,
                PipeTransmissionMode.Byte, PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
            token.ThrowIfCancellationRequested();
            using var child = Launch(id);
            using (var handshake = CancellationTokenSource.CreateLinkedTokenSource(token))
            {
                handshake.CancelAfter(TimeSpan.FromSeconds(8));
                await pipe.WaitForConnectionAsync(handshake.Token).ConfigureAwait(false);
            }

            if (!GetNamedPipeClientProcessId(pipe.SafePipeHandle, out var clientId) || child.Id != clientId)
            {
                return;
            }

            while (!token.IsCancellationRequested)
            {
                using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
                timeout.CancelAfter(TimeSpan.FromSeconds(6));
                var frame = await TrafficProtocol.ReadAsync(pipe, timeout.Token).ConfigureAwait(false);
                var events = frame.Traffic.Select(r => new ProcessTraffic(r.Second,
                    ProcessNames.Resolve(r.Pid, r.Second), r.Bytes, r.ViaProxy)).ToArray();
                lock (_gate)
                {
                    if (_current != lifetime)
                    {
                        return;
                    }

                    terminal = CaptureStatus.Interrupted;
                    _state = CaptureStatus.Live;
                    _lost += frame.Lost;
                    if (_pending.Count + events.Length <= TrafficProtocol.MaxRows * 4)
                    {
                        _pending.AddRange(events);
                    }
                    else
                    {
                        _lost += events.Length;
                    }
                }
            }
        }
        catch (Win32Exception ex) when (ex.NativeErrorCode == 1223)
        {
            terminal = CaptureStatus.Cancelled;
        }
        catch (Exception ex) when (ex is OperationCanceledException or IOException or Win32Exception
            or UnauthorizedAccessException or InvalidOperationException or InvalidDataException or NotSupportedException)
        {
            // 首次握手失败与已经开始后失联分开显示；独立的整机计数仍然继续。
        }
        finally
        {
            lock (_gate)
            {
                if (_current == lifetime)
                {
                    _state = terminal;
                    _current = null;
                }
            }

            lifetime.Dispose();
        }
    }

    private static Process Launch(Guid id)
    {
        var path = Environment.ProcessPath ?? throw new InvalidOperationException("未找到程序入口。");
        var start = new ProcessStartInfo(path)
        {
            WorkingDirectory = AppContext.BaseDirectory,
            UseShellExecute = true,
            Verb = "runas"
        };
        start.ArgumentList.Add(CaptureWorker.Argument);
        start.ArgumentList.Add(id.ToString("N"));
        start.ArgumentList.Add(Environment.ProcessId.ToString(CultureInfo.InvariantCulture));
        return Process.Start(start) ?? throw new InvalidOperationException("无法启动采集进程。");
    }

    public void Dispose() => Stop();

    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeClientProcessId(SafePipeHandle pipe, out int pid);
}
