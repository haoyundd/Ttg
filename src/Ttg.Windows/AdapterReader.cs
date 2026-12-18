using System.Runtime.InteropServices;
using Ttg.Core;

namespace Ttg.Windows;

/// <summary>只计算启用的硬件网卡。忽略回环、隧道、过滤器和虚拟端点，减少 VPN 重复计数。</summary>
public static class AdapterReader
{
    public static IReadOnlyList<AdapterReading> Read()
    {
        if (GetIfTable2(out var table) != 0 || table == 0)
        {
            return [];
        }

        try
        {
            var count = Marshal.ReadInt32(table);
            var result = new List<AdapterReading>();
            var at = table + 8;
            for (var i = 0; i < count; i++, at += Marshal.SizeOf<InterfaceRow>())
            {
                var row = Marshal.PtrToStructure<InterfaceRow>(at);
                if (IsIncluded(row.Flags, row.Status, row.Type) && row.Received >= 0 && row.Sent >= 0)
                {
                    result.Add(new(row.Id, new(row.Received, row.Sent)));
                }
            }

            return result;
        }
        finally
        {
            FreeMibTable(table);
        }
    }

    internal static bool IsIncluded(byte flags, uint status, uint type) =>
        (flags & 0x83) == 1 && status == 1 && type is not 24 and not 131;

    // 与 Windows SDK netioapi.h 中 MIB_IF_ROW2 的 ABI 对齐。跳过别名、MAC 等非统计字段。
    [StructLayout(LayoutKind.Explicit, Size = 1352)]
    private struct InterfaceRow
    {
        [FieldOffset(0)] public ulong Id;
        [FieldOffset(1128)] public uint Type;
        [FieldOffset(1152)] public byte Flags;
        [FieldOffset(1156)] public uint Status;
        [FieldOffset(1208)] public long Received;
        [FieldOffset(1280)] public long Sent;
    }

    [DllImport("iphlpapi.dll")]
    private static extern uint GetIfTable2(out nint table);

    [DllImport("iphlpapi.dll")]
    private static extern void FreeMibTable(nint table);
}
