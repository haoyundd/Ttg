using Microsoft.Data.Sqlite;
using Ttg.Core;
using Ttg.Data;
using Ttg.Windows;

namespace Ttg.Desktop.Services;

internal sealed record RecorderState(string? Error = null, bool DisplayUnknown = false, bool NoAdapter = false);
internal sealed record CaptureInput(Sample Point, IReadOnlyList<ProcessTraffic> Traffic, long Lost);

/// <summary>
/// 计时器独立于窗口，最小化、拖动和重绘不会暂停采样。串行化快照、暂停和本地提交。
/// </summary>
internal sealed class RecordingService : IDisposable
{
    private readonly Lock _gate = new();
    private readonly UsageStore _store;
    private readonly Func<Preferences, CaptureInput> _read;
    private readonly Action _stopNetwork;
    private readonly SampleBuffer _buffer = new();
    private readonly Timer _timer;
    private Preferences _preferences;
    private Measurements? _retry;
    private long _lastEnd;
    private int _ticks;
    private bool _disposed;
    private volatile RecorderState _state = new();
    private long _revision;

    public RecorderState State => _state;
    public long Revision => Interlocked.Read(ref _revision);

    public RecordingService(UsageStore store, Preferences preferences, Func<Preferences, CaptureInput> read,
        Action stopNetwork, bool schedule = true)
    {
        _store = store;
        _preferences = preferences;
        _read = read;
        _stopNetwork = stopNetwork;
        _lastEnd = store.LastEnd();
        _timer = new Timer(_ => Tick(), null, Timeout.Infinite, Timeout.Infinite);
        if (schedule)
        {
            _timer.Change(0, 1000);
        }
    }

    public static CaptureInput ReadNative(ScreenReader screen, TrafficClient network, Preferences prefs)
    {
        var now = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var ticks = Environment.TickCount64;
        var batch = network.Drain();
        return new(new(now, ticks, screen.Read(prefs.IdleMinutes), AdapterReader.Read(),
            batch.Status == CaptureStatus.Live), batch.Events, batch.Lost);
    }

    internal void Tick()
    {
        lock (_gate)
        {
            if (_disposed || !_preferences.Recording || _state.Error != null)
            {
                return;
            }

            try
            {
                var sample = _read(_preferences);
                var point = sample.Point;
                if (point.Second < _lastEnd)
                {
                    Flush();
                    Fail("系统时间早于上次记录，已暂停。请核对时间后重试。");
                    return;
                }

                _buffer.Observe(point, sample.Traffic, sample.Lost, _preferences);
                _lastEnd = point.Second;
                _state = new(null, point.Window.State == Presence.DisplayUnknown, point.Adapters.Count == 0);
                if (++_ticks >= 5)
                {
                    Flush();
                }
            }
            catch (Exception ex) when (IsStorageError(ex))
            {
                Fail("写入失败，采集已停。请检查磁盘空间与数据目录后重试。");
            }
            catch (Exception)
            {
                Fail("系统采样异常，采集已停。可重试或重新启动 Ttg。");
            }
        }
    }

    private void Fail(string message)
    {
        _state = new(message);
        _buffer.Disconnect();
        _stopNetwork();
    }

    /// <summary>暂停优先于写盘。写盘失败时也立即停止，未提交的批次留在内存等待重试。</summary>
    public void Configure(Preferences value)
    {
        lock (_gate)
        {
            var changeBoundary = _state.Error != null || value.Recording != _preferences.Recording ||
                HiddenChanged(_preferences, value);
            if (!value.Recording)
            {
                _preferences = value;
                _stopNetwork();
            }

            try
            {
                Flush();
                _store.SavePreferences(value);
                _preferences = value;
                if (changeBoundary)
                {
                    _buffer.Disconnect();
                    _lastEnd = _store.LastEnd();
                    _state = new();
                }
            }
            catch (Exception ex) when (IsStorageError(ex))
            {
                Fail("设置未保存，本次采集已停止。请检查磁盘后重试。");
                throw;
            }
        }
    }

    // 名称、分类、起算点和提醒等展示设置不应打断计时；隐私策略改变时要丢弃旧的进程基线。
    private static bool HiddenChanged(Preferences before, Preferences after)
    {
        if (ReferenceEquals(before.Rules, after.Rules))
        {
            return false;
        }

        return before.Rules.Keys.Concat(after.Rules.Keys).Any(key => before.Mask(key) != after.Mask(key));
    }

    public void BreakContinuity()
    {
        lock (_gate)
        {
            _buffer.Disconnect();
        }
    }

    public void SaveNow()
    {
        lock (_gate)
        {
            Flush();
        }
    }

    private void Flush()
    {
        _retry ??= _buffer.Drain();
        if (_retry.Activities.Count + _retry.Network.Count + _retry.Flows.Count > 0)
        {
            _store.Save(_retry);
            Interlocked.Increment(ref _revision);
        }

        _retry = null;
        _ticks = 0;
    }

    public void ClearPausedHistory()
    {
        lock (_gate)
        {
            if (_preferences.Recording || _retry != null)
            {
                throw new InvalidOperationException("请先暂停记录并保存数据。");
            }

            _store.ClearHistory();
            _lastEnd = 0;
            Interlocked.Increment(ref _revision);
        }
    }

    internal static bool IsStorageError(Exception ex) =>
        ex is SqliteException or IOException or UnauthorizedAccessException or InvalidDataException;

    public void Dispose()
    {
        lock (_gate)
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
            _timer.Dispose();
            _stopNetwork();
            Flush();
        }
    }
}
