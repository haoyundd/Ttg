using System.Buffers.Binary;
using System.Net;
using Ttg.Windows;

namespace Ttg.Windows.Tests;

public sealed class PlatformTests
{
    [Fact]
    public void InputClockHandlesWrappingAndOutOfOrderValues()
    {
        Assert.Equal(TimeSpan.FromMilliseconds(4), ScreenReader.ElapsedSinceInput(2, uint.MaxValue - 1));
        Assert.Null(ScreenReader.ElapsedSinceInput(80, 100));
    }

    [Theory]
    [InlineData(1, 1, 6, true)]
    [InlineData(5, 1, 71, true)]
    [InlineData(0, 1, 6, false)]
    [InlineData(3, 1, 6, false)]
    [InlineData(129, 1, 6, false)]
    [InlineData(1, 1, 24, false)]
    [InlineData(1, 1, 131, false)]
    [InlineData(1, 2, 6, false)]
    public void AdapterFilterRejectsLoopbackVirtualAndDown(byte flags, uint status, uint type, bool included) =>
        Assert.Equal(included, AdapterReader.IsIncluded(flags, status, type));

    [Fact]
    public void VerifyWin32InteropWithoutCapturingActivity()
    {
        Assert.InRange(ScreenReader.QuerySession(), -1, 1);
        var readings = AdapterReader.Read();
        Assert.Equal(readings.Count, readings.Select(r => r.Id).Distinct().Count());
        Assert.All(readings, r => Assert.True(r.Id > 0 && r.Cumulative.Received >= 0 && r.Cumulative.Sent >= 0));
        Assert.NotEqual(AppKey.Unknown, ProcessNames.Resolve(Environment.ProcessId));
        Assert.Equal(AppKey.Unknown, ProcessNames.Resolve(Environment.ProcessId, 1));
        Assert.Equal(AppKey.Unknown, ProcessNames.Resolve(-1));
    }

    [Fact]
    public async Task RoundTripMergesBytesOnlyWithinTheSameProcessAndSecond()
    {
        var counters = new TrafficAccumulator();
        counters.Add(1000, 23, 125, false, IPAddress.Parse("192.0.2.30"));
        counters.Add(1000, 23, 400, true, IPAddress.Parse("2001:db8::1"));
        counters.Add(1000, 23, 120, true, IPAddress.Parse("192.0.2.31"));
        counters.Add(1000, 23, 880, true, IPAddress.Loopback);
        counters.Add(1000, 23, 500, true, IPAddress.IPv6Loopback);
        counters.Add(1000, 23, 700, true, IPAddress.Loopback.MapToIPv6());
        counters.Add(1000, 31, 20, false, IPAddress.Parse("2001:db8::a"));
        counters.Add(1001, 23, 16, true, IPAddress.Parse("192.0.2.11"));
        var frame = counters.Drain(3);
        Assert.Empty(counters.Drain(0).Traffic);
        var bytes = TrafficProtocol.Encode(frame);
        using var stream = new MemoryStream(bytes);
        var decoded = await TrafficProtocol.ReadAsync(stream, CancellationToken.None);
        Assert.Equal(3, decoded.Lost);
        Assert.Equal(3, decoded.Traffic.Count);
        Assert.Contains(new PidTraffic(1000, 23, new(125, 520)), decoded.Traffic);
        Assert.Contains(new PidTraffic(1001, 23, new(0, 16)), decoded.Traffic);
    }

    [Fact]
    public async Task MalformedOrTruncatedFramesFailClosed()
    {
        var bytes = TrafficProtocol.Encode(new(0, [new(88, 77, new(99, 0))]));
        using var truncated = new MemoryStream(bytes[..^1]);
        await Assert.ThrowsAsync<EndOfStreamException>(() => TrafficProtocol.ReadAsync(truncated, CancellationToken.None));
        BinaryPrimitives.WriteInt32LittleEndian(bytes.AsSpan(4), int.MaxValue);
        using var invalid = new MemoryStream(bytes);
        await Assert.ThrowsAsync<InvalidDataException>(() => TrafficProtocol.ReadAsync(invalid, CancellationToken.None));
        using var negative = new MemoryStream(TrafficProtocol.Encode(new(0, [new(2, 1, new(-1, 0))])));
        await Assert.ThrowsAsync<InvalidDataException>(() => TrafficProtocol.ReadAsync(negative, CancellationToken.None));
    }

    [Theory]
    [InlineData("127.0.0.1:7890", "7890")]
    [InlineData("http=localhost:80;https=[::1]:7891;socks=localhost:8080", "80,7891,8080")]
    [InlineData("https=192.0.2.12:7890;http=example.com:80", "")]
    [InlineData("http://127.0.0.1:99000", "")]
    [InlineData(" ; =; localhost:0", "")]
    public void DetectOnlyConfiguredLocalEndpoints(string value, string expected) =>
        Assert.Equal(expected, string.Join(",", LocalProxy.Parse(value).Order()));

    [Fact]
    public async Task LocalProxyTracksOnlyTheClientLegAndStaysOutOfNetworkTotals()
    {
        var collector = new TrafficAccumulator();
        collector.UpdatePorts([7890]);
        collector.Add(240, 11, 10, true, IPAddress.Loopback, 7890);
        collector.Add(240, 11, 55, false, IPAddress.IPv6Loopback, 7890);
        collector.Add(240, 11, 999, false, IPAddress.Loopback, 6564);
        collector.Add(240, 12, 55, true, IPAddress.Loopback, 50221);
        collector.Add(240, 12, 10, false, IPAddress.Loopback, 50221);
        collector.Add(240, 12, 22, true, IPAddress.Parse("192.0.2.5"), 443);
        collector.Add(240, 12, 68, false, IPAddress.Parse("192.0.2.5"), 443);
        using var stream = new MemoryStream(TrafficProtocol.Encode(collector.Drain(0)));
        var decoded = await TrafficProtocol.ReadAsync(stream, CancellationToken.None);
        Assert.Equal(2, decoded.Traffic.Count);
        Assert.Contains(new PidTraffic(240, 11, default, new(55, 10)), decoded.Traffic);
        Assert.Contains(new PidTraffic(240, 12, new(68, 22)), decoded.Traffic);
    }

    [Theory]
    [InlineData("127.0.0.1", true)]
    [InlineData("::1", false)]
    [InlineData("::ffff:127.0.0.1", true)]
    [InlineData("127.0.0.1", false)]
    public void LoopbackBothDirectionsUseRemotePortAndIgnoreLocalEphemeralPort(string host, bool sent)
    {
        var collector = new TrafficAccumulator();
        collector.UpdatePorts([7890]);
        var endpoint = IPAddress.Parse(host);
        // Windows 内核记录中的 dport 始终是对端，无论数据方向如何。
        collector.Add(120, 9, 731, sent, endpoint, remotePort: 7890);
        collector.Add(120, 8, 731, !sent, endpoint, remotePort: 56535);
        var row = Assert.Single(collector.Drain(0).Traffic);
        Assert.Equal(9, row.Pid);
        Assert.Equal(default, row.Bytes);
        Assert.Equal(sent ? new Traffic(0, 731) : new Traffic(731, 0), row.ViaProxy);
    }

    [Fact]
    public void WorkerRejectsUnexpectedInputsAndClientStartsDisabled()
    {
        using var traffic = new TrafficClient();
        Assert.Equal(CaptureStatus.Off, traffic.Status);
        Assert.Empty(traffic.Drain().Events);
        Assert.Equal(1, CaptureWorker.Run([]));
        Assert.Equal(1, CaptureWorker.Run([CaptureWorker.Argument, "x", "4"]));
        Assert.Equal(1, CaptureWorker.Run([CaptureWorker.Argument, Guid.NewGuid().ToString("N"), "-8"]));
        traffic.Stop();
        Assert.Equal(CaptureStatus.Off, traffic.Status);
    }
}
