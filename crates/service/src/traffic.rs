use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};
use ttg_core::{Bytes, Channels};
use ttg_windows::protocol::{Frame, LIMIT, Record};

#[derive(Default)]
pub struct Tally {
    pub ports: Vec<u16>,
    data: HashMap<(i64, u32), Channels>,
    discarded: i64,
}

impl Tally {
    pub fn new(ports: Vec<u16>) -> Self {
        Self {
            ports,
            ..Default::default()
        }
    }

    /// Windows 内核 TCP/UDP v1/v2 的收发事件使用负载内的 PID。
    /// 两个方向均根据对端 daddr/dport 判断本机代理，端口采用网络字节序。
    /// 解析后仅保留秒、PID 和分方向的字节数，立即丢弃原始地址。
    pub fn add(&mut self, at: i64, version: u8, op: u8, data: &[u8]) {
        let (sent, v6) = match op {
            10 => (true, false),
            11 => (false, false),
            26 => (true, true),
            27 => (false, true),
            _ => return,
        };
        let port_offset = if v6 { 40 } else { 16 };
        if !(1..=2).contains(&version) || data.len() < port_offset + 4 || at < 0 {
            self.discarded += 1;
            return;
        }
        let pid = u32::from_le_bytes(data[..4].try_into().unwrap());
        let size = u32::from_le_bytes(data[4..8].try_into().unwrap()) as i64;
        if size == 0 {
            return;
        }
        let addr: IpAddr = if v6 {
            Ipv6Addr::from(<[u8; 16]>::try_from(&data[8..24]).unwrap()).into()
        } else {
            Ipv4Addr::new(data[8], data[9], data[10], data[11]).into()
        };
        let local = addr.to_canonical().is_loopback();
        let port = u16::from_be_bytes([data[port_offset], data[port_offset + 1]]);
        if local && !self.ports.contains(&port) {
            return;
        }
        let key = (at, pid);
        if self.data.len() >= LIMIT && !self.data.contains_key(&key) {
            self.discarded += 1;
            return;
        }
        let channel = self.data.entry(key).or_default();
        let delta = if sent {
            Bytes { rx: 0, tx: size }
        } else {
            Bytes { rx: size, tx: 0 }
        };
        if local {
            channel.proxy += delta;
        } else {
            channel.direct += delta;
        }
    }

    pub fn take(&mut self, lost: i64, ports: Vec<u16>) -> Frame {
        self.ports = ports;
        let rows = self
            .data
            .drain()
            .map(|((at, pid), traffic)| Record { at, pid, traffic })
            .collect();
        Frame {
            lost: lost + std::mem::take(&mut self.discarded),
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet(v6: bool, local: bool, remote: u16) -> Vec<u8> {
        let mut v = vec![0; 48];
        v[0] = 42;
        v[4..8].copy_from_slice(&18862u32.to_le_bytes());
        let offset = if v6 {
            v[23] = 1;
            if !local {
                v[8] = 32;
            }
            40
        } else {
            v[8] = if local { 127 } else { 1 };
            16
        };
        v[offset..offset + 2].copy_from_slice(&remote.to_be_bytes());
        v[offset + 2..offset + 4].copy_from_slice(&49876u16.to_be_bytes());
        v
    }
    #[test]
    fn direct_ipv4() {
        let mut t = Tally::default();
        for op in [10, 11] {
            t.add(123, 2, op, &packet(false, false, 443));
        }
        let f = t.take(0, vec![]);
        assert_eq!(f.rows.len(), 1);
        assert_eq!(f.rows[0].pid, 42);
        assert_eq!(
            f.rows[0].traffic.direct,
            Bytes {
                rx: 18862,
                tx: 18862
            }
        );
    }
    #[test]
    fn direct_ipv6() {
        let mut t = Tally::default();
        t.add(123, 2, 27, &packet(true, false, 443));
        assert_eq!(t.take(0, vec![]).rows[0].traffic.direct.rx, 18862);
    }
    #[test]
    fn proxy_both_directions() {
        let mut t = Tally::new(vec![7890]);
        for op in [10, 11, 26, 27] {
            t.add(1, 2, op, &packet(op > 20, true, 7890));
        }
        let r = t.take(0, vec![]).rows[0];
        assert_eq!(
            r.traffic.proxy,
            Bytes {
                rx: 37724,
                tx: 37724
            }
        );
        assert_eq!(r.traffic.direct.total(), 0);
    }
    #[test]
    fn never_uses_local_ephemeral_port() {
        let mut t = Tally::new(vec![49876]);
        t.add(1, 2, 11, &packet(false, true, 7890));
        assert!(t.take(0, vec![]).rows.is_empty());
    }
    #[test]
    fn unrelated_loopback_and_retransmits_ignored() {
        let mut t = Tally::default();
        t.add(1, 2, 10, &packet(false, true, 8888));
        t.add(1, 2, 14, &packet(false, false, 443));
        assert!(t.take(0, vec![]).rows.is_empty());
    }
    #[test]
    fn malformed_payload_is_counted_as_lost() {
        let mut t = Tally::default();
        t.add(1, 2, 11, &[]);
        t.add(1, 9, 26, &packet(true, false, 80));
        assert_eq!(t.take(3, vec![]).lost, 5);
    }
    #[test]
    fn bounded_memory() {
        let mut t = Tally::default();
        for i in 0..LIMIT + 3 {
            t.add(i as i64, 1, 10, &packet(false, false, 443));
        }
        let f = t.take(0, vec![]);
        assert_eq!(f.rows.len(), LIMIT);
        assert_eq!(f.lost, 3);
    }
}
