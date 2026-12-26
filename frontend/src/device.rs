use crate::{clock, protocol::*};
use serde_json::Value;
use std::time::{Duration, SystemTime};

pub trait Rpc {
    fn call(&mut self, call: Call) -> Result<Value>;
}
pub fn refresh(pipe: &mut impl Rpc) -> Result<(Snapshot, Caps)> {
    let s = Snapshot::parse(pipe.call(Call::Snapshot)?)?;
    let caps = capabilities(pipe.call(Call::Capabilities)?)?;
    Ok((s, caps))
}
/// Caller holds ControlWrite.<key> from preflight through postflight on this handle.
/// No loop, reconnect or replay is allowed, even for Busy or a lost success response.
pub fn write(
    pipe: &mut impl Rpc,
    expected: &Snapshot,
    control: Control,
    valid: impl Fn() -> bool,
) -> Result<Snapshot> {
    if !valid() {
        return Err("操作已撤销".into());
    }
    let caps = capabilities(pipe.call(Call::Capabilities)?)?;
    let before = Snapshot::parse(pipe.call(Call::Snapshot)?)?;
    if !before.same_controls(expected) || before.revision < expected.revision || !valid() {
        return Err("设备或控制状态已改变，请刷新后重新选择".into());
    }
    if !control.permits(&before, &caps) {
        return Err("当前能力不允许此操作".into());
    }
    let ack = pipe.call(Call::Write(control))?;
    if !valid() {
        return Err("连接已改变，写入结果未知".into());
    }
    if !control.confirmed(&ack) {
        return Err("ReadbackMismatch · 写入回复与请求不符".into());
    }
    let after = Snapshot::parse(pipe.call(Call::Snapshot)?)?;
    if !valid()
        || !after.same_device(&before)
        || after.revision < before.revision
        || (after.revision == before.revision && !after.same_controls(&before))
        || !control.read_back(&before, &after, &ack)
    {
        return Err("ReadbackMismatch · 未确认目标状态，请核对实态".into());
    }
    Ok(after)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Update {
    Ignore,
    Apply,
    Refresh,
}
#[derive(Default, Debug)]
pub struct RevisionTracker {
    instance: String,
    generation: Option<u64>,
    status: u64,
    hotkey: u64,
}
impl RevisionTracker {
    /// Only an explicit snapshot RPC may adopt an unfamiliar process. Late frames
    /// from the old subscriptions must never switch the UI back to the old process.
    pub fn status(&mut self, s: &Snapshot, authoritative: bool) -> Update {
        let changed = s.instance_id != self.instance;
        if changed && !authoritative {
            return Update::Refresh;
        }
        if !changed
            && (s.device_generation < self.generation
                || (s.device_generation == self.generation && s.revision <= self.status))
        {
            return Update::Ignore;
        }
        let refresh = changed
            || s.device_generation != self.generation
            || s.revision > self.status.saturating_add(1);
        if changed {
            self.hotkey = 0;
        }
        self.instance.clone_from(&s.instance_id);
        self.generation = s.device_generation;
        self.status = s.revision;
        if refresh {
            Update::Refresh
        } else {
            Update::Apply
        }
    }
    pub fn key(&mut self, id: &str, rev: u64) -> Update {
        if id != self.instance {
            return Update::Refresh;
        }
        if rev <= self.hotkey {
            return Update::Ignore;
        }
        let gap = self.hotkey != 0 && rev - self.hotkey > 1;
        self.hotkey = rev;
        if gap { Update::Refresh } else { Update::Apply }
    }
    pub fn heartbeat(&self, id: &str) -> Update {
        // Heartbeats can legally carry the revision of the next in-flight key.
        if id == self.instance {
            Update::Apply
        } else {
            Update::Refresh
        }
    }
}
#[derive(Default, Debug)]
pub struct Device {
    pub snapshot: Option<Snapshot>,
    pub caps: Caps,
    pub stale: Option<String>,
    pub hotkeys: bool,
    pub last_key: Option<Hotkey>,
    pub feedback: String,
    pub failed: bool,
    pub pending: bool,
    pub diagnostic: bool,
    tracker: RevisionTracker,
    awaiting_caps: bool,
}
impl Device {
    pub fn online(&self) -> bool {
        self.snapshot.is_some() && self.stale.is_none()
    }
    pub fn can_write(&self, c: Control) -> bool {
        self.online()
            && !self.diagnostic
            && !self.pending
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| c.permits(s, &self.caps))
    }
    fn invalidate_caps(&mut self) {
        self.caps.clear();
        self.awaiting_caps = true;
    }
    pub fn disconnected(&mut self, reason: String) {
        self.hotkeys = false;
        if !self.failed {
            self.feedback.clear();
        }
        self.stale = Some(reason);
        self.invalidate_caps()
    }
    /// A disconnect, resume or independent control change can race UI delivery.
    pub fn complete_write(&mut self, result: Result<Box<Snapshot>>, current: bool) {
        self.pending = false;
        let checked = result.and_then(|s| {
            if !current
                || !self.online()
                || self.snapshot.as_ref().is_none_or(|latest| {
                    !s.same_device(latest)
                        || (s.revision <= latest.revision && !s.same_controls(latest))
                })
            {
                return Err("连接或设备状态已改变，请核对实态".into());
            }
            self.observe(*s);
            Ok(())
        });
        self.failed = checked.is_err();
        self.feedback = match checked {
            Ok(()) => "已完成 · 控制状态已读回确认".into(),
            Err(reason) => {
                self.invalidate_caps();
                format!("未确认 · {reason} · 未重试")
            }
        };
    }
    pub fn confirm(&mut self, s: Snapshot, caps: Caps) -> bool {
        let fresh = self.tracker.status(&s, true) != Update::Ignore;
        if fresh {
            if self
                .snapshot
                .as_ref()
                .is_none_or(|old| !old.same_device(&s))
            {
                self.last_key = None;
                self.hotkeys = false;
            }
            self.snapshot = Some(s);
        } else {
            let Some(old) = self.snapshot.as_ref() else {
                return false;
            };
            if !old.same_device(&s) || old.revision != s.revision {
                // A late RPC must not unlock a newer, unconfirmed snapshot.
                return false;
            }
            if !old.same_controls(&s) {
                self.disconnected("同一修订的控制状态冲突，等待重新确认".into());
                return false;
            }
        }
        self.caps = caps;
        self.awaiting_caps = false;
        self.stale = None;
        fresh
    }
    pub fn observe(&mut self, s: Snapshot) -> Update {
        let result = self.tracker.status(&s, false);
        if result == Update::Ignore {
            if self.snapshot.as_ref().is_some_and(|old| {
                old.same_device(&s) && old.revision == s.revision && !old.same_controls(&s)
            }) {
                self.disconnected("同一修订的控制状态冲突，等待重新确认".into());
                return Update::Refresh;
            }
            return result;
        }
        if self
            .snapshot
            .as_ref()
            .is_none_or(|old| old.instance_id != s.instance_id)
        {
            self.disconnected("服务实例已改变，等待重新确认".into());
            return Update::Refresh;
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|old| !old.same_device(&s))
        {
            self.last_key = None;
            self.hotkeys = false;
        }
        if !self.failed
            && self
                .snapshot
                .as_ref()
                .is_some_and(|old| !old.same_controls(&s))
        {
            self.feedback.clear();
        }
        // If a status frame overtakes the requested snapshot, ask Live to
        // coalesce one fresh read after the in-flight pair. Even an empty
        // capability map is authoritative once confirm accepts it.
        let refresh = result == Update::Refresh
            || self.awaiting_caps
            || self.stale.is_some()
            || self
                .snapshot
                .as_ref()
                .is_some_and(|old| !s.same_capabilities(old));
        self.snapshot = Some(s);
        if refresh {
            self.invalidate_caps();
            return Update::Refresh;
        }
        result
    }
    pub fn key(&mut self, id: &str, rev: u64, key: Hotkey, now: SystemTime) -> Update {
        if !self.online() {
            return Update::Ignore;
        }
        let result = self.tracker.key(id, rev);
        if result == Update::Ignore || id != self.tracker.instance {
            return result;
        }
        let Some(t) = clock::parse(&key.timestamp) else {
            return Update::Ignore;
        };
        if !now
            .duration_since(t)
            .is_ok_and(|age| age <= Duration::from_secs(10))
            || self
                .snapshot
                .as_ref()
                .and_then(|s| clock::parse(&s.timestamp))
                .is_some_and(|sample| t < sample)
        {
            return Update::Refresh;
        }
        self.last_key = Some(key);
        self.hotkeys = true;
        result
    }
    pub fn heartbeat(&mut self, id: &str, available: bool) -> Update {
        let result = self.tracker.heartbeat(id);
        let previous = self.hotkeys;
        self.hotkeys = available && result == Update::Apply && self.online();
        if self.hotkeys != previous {
            Update::Refresh
        } else {
            result
        }
    }
}
