use super::*;
use std::collections::HashMap;

pub type Adapters = HashMap<u64, Bytes>;

/// 仅比较连续两次都存在的硬件接口；重连、计数清零时跳过该接口。
pub fn delta(before: &Adapters, after: &Adapters) -> Option<Bytes> {
    let mut result = None;
    for (id, b) in after {
        if let Some(a) = before.get(id)
            && b.rx >= a.rx
            && b.tx >= a.tx
        {
            *result.get_or_insert(Bytes::default()) += Bytes {
                rx: b.rx - a.rx,
                tx: b.tx - a.tx,
            };
        }
    }
    result
}

#[derive(Clone)]
pub struct Sample {
    pub at: i64,
    pub tick: i64,
    pub window: Window,
    pub adapters: Adapters,
    pub live: bool,
}

pub struct Flow {
    pub at: i64,
    pub app: String,
    pub bytes: Channels,
}

#[derive(Default)]
pub struct Sampler {
    pub pending: Batch,
    last: Option<Sample>,
    last_page: Option<WebPage>,
    recent: BTreeMap<i64, Window>,
    network_start: Option<i64>,
}

impl Sampler {
    /// 切断采集基线，已经形成的批次保留到事务提交成功。
    pub fn reset(&mut self) {
        self.last = None;
        self.last_page = None;
        self.recent.clear();
        self.network_start = None;
    }

    /// 切换网页授权或删除记录时丢弃上一秒的网页，其他统计保持连续。
    pub fn reset_page(&mut self) {
        self.last_page = None;
    }

    /// 用单调时钟检测睡眠和校时，避免跨断点补算。返回归一到每秒的网速。
    pub fn observe(
        &mut self,
        now: Sample,
        events: Vec<Flow>,
        lost: i64,
        prefs: &Settings,
    ) -> Option<Bytes> {
        self.observe_page(now, events, lost, prefs, None)
    }

    /// 网页仅细分前台浏览器已经覆盖的同一秒。迟到、暂停、升降隐私级别都不能复用上次网页。
    pub fn observe_page(
        &mut self,
        now: Sample,
        events: Vec<Flow>,
        lost: i64,
        prefs: &Settings,
        page: Option<WebPage>,
    ) -> Option<Bytes> {
        let previous_page = self.last_page.take();
        let mut speed = None;
        let prev = self.last.take();
        let gap = prev.as_ref().map_or(-1, |p| now.at - p.at);
        if !(0..=4).contains(&gap)
            || prev
                .as_ref()
                .is_some_and(|p| (now.tick - p.tick - gap * 1000).abs() > 1500)
        {
            self.reset();
        } else if let Some(prev) = prev {
            if gap == 0 {
                self.recent.insert(now.at, now.window.clone());
                self.last = Some(Sample {
                    window: now.window.clone(),
                    live: now.live,
                    ..prev
                });
            } else {
                if let Some(page) = previous_page
                    && prefs.web.records(prev.window.state)
                    && can_read_browser(prefs, &prev.window.app)
                    && prefs.web.permits(&page.host)
                    && (prefs.web.mode == WebMode::Pages
                        || (page.page_id.is_empty() && page.title.is_empty()))
                {
                    let visit = WebVisit {
                        start: prev.at,
                        end: now.at,
                        browser: prev.window.app.clone(),
                        state: prev.window.state,
                        page,
                    };
                    if let Some(tail) = self.pending.visits.last_mut()
                        && tail.consecutive(&visit)
                    {
                        tail.end = visit.end;
                        if !visit.page.title.is_empty() {
                            tail.page.title = visit.page.title;
                        }
                    } else {
                        self.pending.visits.push(visit);
                    }
                }
                let mut display = prev.window.clone();
                display.app = prefs.mask(&display.app);
                append(
                    &mut self.pending.activities,
                    Activity {
                        start: prev.at,
                        end: now.at,
                        window: display,
                    },
                );
                let bytes = delta(&prev.adapters, &now.adapters);
                speed = bytes.map(|v| v.share(0, gap));
                for at in prev.at..now.at {
                    self.recent.insert(at, prev.window.clone());
                    let record = self.pending.minutes.entry(at / 60 * 60).or_default();
                    record.observed += 1;
                    record.perapp += i64::from(prev.live && now.live);
                    if let Some(b) = bytes {
                        record.bytes += b.share(at - prev.at, gap);
                        record.device += 1;
                    }
                }
            }
        }
        if now.live {
            self.network_start.get_or_insert(now.at);
        }
        self.recent.insert(now.at, now.window.clone());
        self.recent.retain(|k, _| *k >= now.at - 30);
        // ETW 的缓冲区存在延迟，按事件时间匹配前台，绝不追溯到启动之前。
        if let Some(start) = self.network_start {
            for event in events {
                if event.at < start || event.at > now.at || event.bytes == Channels::default() {
                    continue;
                }
                let context = self
                    .recent
                    .get(&event.at)
                    .map_or(Context::Unknown, |w| w.classify(&event.app));
                *self
                    .pending
                    .flows
                    .entry((event.at / 60 * 60, prefs.mask(&event.app), context))
                    .or_default() += event.bytes;
            }
            if lost > 0 {
                self.pending
                    .minutes
                    .entry((now.at - 1) / 60 * 60)
                    .or_default()
                    .lost += lost;
            }
        }
        if !now.live {
            self.network_start = None;
        }
        if prefs.web.records(now.window.state) && can_read_browser(prefs, &now.window.app) {
            self.last_page = page;
        }
        self.last.get_or_insert(now);
        speed
    }
}
