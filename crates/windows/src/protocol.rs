//! 管道仅传送固定格式的端口心跳和按秒汇总的计数；拒绝路径、命令和任意长度消息。
use anyhow::{Result, ensure};
use ttg_core::{Bytes, Channels};

const SIGNATURE: [u8; 4] = *b"TTG3";
const SIZE: usize = 44;
pub const LIMIT: usize = 4096;
pub const CAPACITY: usize = 16 + LIMIT * SIZE;
pub const HEARTBEAT: usize = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub at: i64,
    pub pid: u32,
    pub traffic: Channels,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub lost: i64,
    pub rows: Vec<Record>,
}

/// 用户端只可指定至多 16 个回环代理端口，不允许向服务发起任意系统请求。
pub fn request(ports: &[u16]) -> [u8; HEARTBEAT] {
    let mut out = [0; HEARTBEAT];
    out[..4].copy_from_slice(&SIGNATURE);
    for (dst, p) in out[4..].as_chunks_mut::<2>().0.iter_mut().zip(ports) {
        dst.copy_from_slice(&p.to_le_bytes());
    }
    out
}
pub fn ports(buf: &[u8]) -> Result<Vec<u16>> {
    ensure!(
        buf.len() == HEARTBEAT && buf[..4] == SIGNATURE,
        "不兼容的采集请求"
    );
    Ok(buf[4..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .filter(|p| *p != 0)
        .collect())
}

impl Frame {
    pub fn encode(&self) -> Result<Vec<u8>> {
        ensure!(self.rows.len() <= LIMIT, "超出采集上限");
        let mut out = Vec::with_capacity(16 + self.rows.len() * SIZE);
        out.extend(SIGNATURE);
        out.extend((self.rows.len() as u32).to_le_bytes());
        out.extend(self.lost.to_le_bytes());
        for r in &self.rows {
            out.extend(r.at.to_le_bytes());
            out.extend(r.pid.to_le_bytes());
            for bytes in [r.traffic.direct, r.traffic.proxy] {
                out.extend(bytes.rx.to_le_bytes());
                out.extend(bytes.tx.to_le_bytes());
            }
        }
        Ok(out)
    }
    /// 在分配行内存前检查版本、精确长度和行数，拒绝截断、负值与异常大的流量。
    pub fn decode(buf: &[u8]) -> Result<Self> {
        ensure!(buf.len() >= 16 && buf[..4] == SIGNATURE, "无效的采集消息头");
        let count = u32::from_le_bytes(buf[4..8].try_into()?) as usize;
        let lost = i64::from_le_bytes(buf[8..16].try_into()?);
        ensure!(
            lost >= 0 && count <= LIMIT && buf.len() == 16 + count * SIZE,
            "无效的采集消息长度"
        );
        let mut rows = Vec::with_capacity(count);
        for row in buf[16..].as_chunks::<SIZE>().0 {
            let read = |at: usize| i64::from_le_bytes(row[at..at + 8].try_into().unwrap());
            let at = read(0);
            let pid = u32::from_le_bytes(row[8..12].try_into()?);
            let values = [read(12), read(20), read(28), read(36)];
            ensure!(
                at >= 0 && values.iter().all(|n| (0..=1_i64 << 44).contains(n)),
                "无效的流量记录"
            );
            rows.push(Record {
                at,
                pid,
                traffic: Channels {
                    direct: Bytes {
                        rx: values[0],
                        tx: values[1],
                    },
                    proxy: Bytes {
                        rx: values[2],
                        tx: values[3],
                    },
                },
            });
        }
        Ok(Self { lost, rows })
    }
}
