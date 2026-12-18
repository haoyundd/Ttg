using System.Buffers.Binary;
using System.Net;
using Ttg.Core;

namespace Ttg.Windows;

internal readonly record struct PidTraffic(long Second, int Pid, Traffic Bytes, Traffic ViaProxy = default);
internal sealed record TrafficFrame(long Lost, IReadOnlyList<PidTraffic> Traffic);

/// <summary>按秒和 PID 在内存里聚合。地址只用于区分本机代理与普通网络，永不写入消息和存储。</summary>
internal sealed class TrafficAccumulator
{
    private readonly Lock _gate = new();
    private readonly Dictionary<(long Second, int Pid), (Traffic Direct, Traffic Proxy)> _pending = [];
    private long _discarded;

    private volatile HashSet<int> _proxyPorts = [];

    // 每次整体替换只读快照，不在每个网络事件上访问注册表。
    internal void UpdatePorts(HashSet<int> ports) => _proxyPorts = ports;

    internal void Add(long second, int pid, int size, bool sent, IPAddress remote, int remotePort = 0)
    {
        var local = LocalProxy.IsLoopback(remote);
        if (size <= 0 || local && !_proxyPorts.Contains(remotePort))
        {
            return;
        }

        lock (_gate)
        {
            var key = (second, Math.Max(0, pid));
            if (_pending.Count >= TrafficProtocol.MaxRows && !_pending.ContainsKey(key))
            {
                _discarded++;
                return;
            }

            var delta = sent ? new Traffic(0, size) : new Traffic(size, 0);
            var previous = _pending.GetValueOrDefault(key);
            _pending[key] = local ? (previous.Direct, previous.Proxy + delta) : (previous.Direct + delta, previous.Proxy);
        }
    }

    internal TrafficFrame Drain(long lost)
    {
        lock (_gate)
        {
            var rows = _pending.Select(p => new PidTraffic(p.Key.Second, p.Key.Pid, p.Value.Direct, p.Value.Proxy)).ToArray();
            var frame = new TrafficFrame(lost + _discarded, rows);
            _discarded = 0;
            _pending.Clear();
            return frame;
        }
    }
}

/// <summary>单向、定长、限长的进程间数据。高权限端不接受命令、路径或对象反序列化。</summary>
internal static class TrafficProtocol
{
    internal const int MaxRows = 4096;
    private const int Magic = 0x32544754;
    private const int HeaderSize = 16;
    private const int RowSize = 44;

    internal static byte[] Encode(TrafficFrame frame)
    {
        var packet = new byte[HeaderSize + RowSize * frame.Traffic.Count];
        BinaryPrimitives.WriteInt32LittleEndian(packet, Magic);
        BinaryPrimitives.WriteInt32LittleEndian(packet.AsSpan(4), frame.Traffic.Count);
        BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(8), frame.Lost);
        var offset = HeaderSize;
        foreach (var record in frame.Traffic)
        {
            BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(offset), record.Second);
            BinaryPrimitives.WriteInt32LittleEndian(packet.AsSpan(offset + 8), record.Pid);
            BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(offset + 12), record.Bytes.Received);
            BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(offset + 20), record.Bytes.Sent);
            BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(offset + 28), record.ViaProxy.Received);
            BinaryPrimitives.WriteInt64LittleEndian(packet.AsSpan(offset + 36), record.ViaProxy.Sent);
            offset += RowSize;
        }

        return packet;
    }

    internal static async Task<TrafficFrame> ReadAsync(Stream stream, CancellationToken token)
    {
        var header = new byte[HeaderSize];
        await stream.ReadExactlyAsync(header, token).ConfigureAwait(false);
        var count = BinaryPrimitives.ReadInt32LittleEndian(header.AsSpan(4));
        var lost = BinaryPrimitives.ReadInt64LittleEndian(header.AsSpan(8));
        if (BinaryPrimitives.ReadInt32LittleEndian(header) != Magic || count is < 0 or > MaxRows || lost < 0)
        {
            throw new InvalidDataException("无效的采集消息头。");
        }

        var payload = new byte[RowSize * count];
        await stream.ReadExactlyAsync(payload, token).ConfigureAwait(false);
        var rows = new List<PidTraffic>(count);
        for (var i = 0; i < payload.Length; i += RowSize)
        {
            var second = BinaryPrimitives.ReadInt64LittleEndian(payload.AsSpan(i));
            var pid = BinaryPrimitives.ReadInt32LittleEndian(payload.AsSpan(i + 8));
            var rx = BinaryPrimitives.ReadInt64LittleEndian(payload.AsSpan(i + 12));
            var tx = BinaryPrimitives.ReadInt64LittleEndian(payload.AsSpan(i + 20));
            var proxyRx = BinaryPrimitives.ReadInt64LittleEndian(payload.AsSpan(i + 28));
            var proxyTx = BinaryPrimitives.ReadInt64LittleEndian(payload.AsSpan(i + 36));
            static bool Invalid(long bytes) => bytes is < 0 or > (1L << 52);
            if (second < 0 || pid < 0 || Invalid(rx) || Invalid(tx) || Invalid(proxyRx) || Invalid(proxyTx))
            {
                throw new InvalidDataException("无效的采集消息。");
            }

            rows.Add(new(second, pid, new(rx, tx), new(proxyRx, proxyTx)));
        }

        return new(lost, rows);
    }
}
