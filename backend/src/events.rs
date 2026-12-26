//! Generation-qualified, live-only delivery. Slow consumers are disconnected
//! on overflow; they do not block the WMI callback or other subscribers.
use crate::json::Json;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
const LIMIT: usize = 32;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    pub generation: u64,
    serial: u64,
}
#[derive(Debug)]
pub struct Notice {
    pub revision: u64,
    pub data: Json,
}
type Queue = Option<VecDeque<Arc<Notice>>>;
#[derive(Default)]
pub struct Events {
    pub generation: u64,
    pub suspended: bool,
    pub live: bool,
    pub revision: u64,
    pub keyboard: Option<&'static str>,
    pub touch: Option<bool>,
    pub touch_revision: u64,
    serial: u64,
    watcher: Option<Token>,
    next_client: u64,
    queues: BTreeMap<u64, Queue>,
}
fn decode(force: u32) -> Option<(&'static str, Option<&'static str>)> {
    Some(match force {
        0x20 => ("keyboardBacklight", Some("off")),
        0x21 => ("keyboardBacklight", Some("low")),
        0x22 => ("keyboardBacklight", Some("high")),
        0x30 => ("touchpad", Some("off")),
        0x31 => ("touchpad", Some("on")),
        0x41 => ("performanceMode", Some("balanced")),
        0x42 => ("performanceMode", Some("performance")),
        0x50 => ("fnLock", Some("off")),
        0x51 => ("fnLock", Some("on")),
        0xa1 => ("microphoneMute", None),
        0xa2 => ("refreshRate", None),
        _ => return None,
    })
}
impl Events {
    fn clear(&mut self) {
        self.live = false;
        self.watcher = None;
        self.keyboard = None;
        for q in self.queues.values_mut().flatten() {
            q.clear();
        }
    }
    pub fn invalidate(&mut self, suspended: bool) {
        self.generation += 1;
        self.suspended = suspended;
        self.touch = None;
        self.touch_revision += 1;
        self.clear();
    }
    pub fn start(&mut self) -> Token {
        self.clear();
        self.serial += 1;
        let token = Token {
            generation: self.generation,
            serial: self.serial,
        };
        if !self.suspended {
            self.watcher = Some(token)
        }
        token
    }
    pub fn current(&self, t: Token) -> bool {
        self.watcher == Some(t) && self.generation == t.generation && !self.suspended
    }
    pub fn ready(&mut self, t: Token) {
        if self.current(t) {
            self.live = true
        }
    }
    pub fn ended(&mut self, t: Token) -> bool {
        if !self.current(t) {
            return false;
        }
        self.clear();
        true
    }
    pub fn subscribe(&mut self) -> u64 {
        self.next_client += 1;
        self.queues.insert(self.next_client, Some(VecDeque::new()));
        self.next_client
    }
    pub fn unsubscribe(&mut self, id: u64) {
        self.queues.remove(&id);
    }
    pub fn next(&mut self, id: u64) -> Result<Option<Arc<Notice>>, ()> {
        Ok(self
            .queues
            .get_mut(&id)
            .and_then(Option::as_mut)
            .ok_or(())?
            .pop_front())
    }
    pub fn sampled_touch(&mut self, observed: u64, update: Option<Option<bool>>) {
        if observed == self.touch_revision
            && !self.suspended
            && let Some(value) = update
        {
            self.touch = value;
        }
    }
    pub fn merge(&self, row: &mut Json) {
        row.set("keyboardBacklight", self.keyboard);
        row.set("touchpadEnabled", self.touch);
    }
    pub fn indicate(&mut self, t: Token, force: u32, instance: &str, timestamp: &str) -> bool {
        if !self.current(t) {
            return false;
        }
        let Some((action, state)) = decode(force) else {
            return false;
        };
        if action == "touchpad" {
            self.touch = Some(force == 0x31);
            self.touch_revision += 1;
        }
        if action == "keyboardBacklight" {
            self.keyboard = state;
        }
        self.revision += 1;
        let notice = Arc::new(Notice {
            revision: self.revision,
            data: Json::object([
                ("id", Json::Str(format!("{instance}:{}", self.revision))),
                ("timestamp", timestamp.into()),
                ("action", action.into()),
                ("state", state.into()),
                ("code", force.into()),
            ]),
        });
        for queue in self.queues.values_mut() {
            if let Some(q) = queue {
                if q.len() >= LIMIT {
                    *queue = None;
                } else {
                    q.push_back(notice.clone());
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_force_allowlist() {
        let values: Vec<_> = (0..=0xff).filter(|&v| decode(v).is_some()).collect();
        assert_eq!(
            values,
            [
                0x20, 0x21, 0x22, 0x30, 0x31, 0x41, 0x42, 0x50, 0x51, 0xa1, 0xa2
            ]
        );
        for code in [0x120, u32::MAX] {
            assert!(decode(code).is_none());
        }
        let mut e = Events::default();
        let t = e.start();
        e.ready(t);
        let client = e.subscribe();
        let states = [
            Some("off"),
            Some("low"),
            Some("high"),
            Some("off"),
            Some("on"),
            Some("balanced"),
            Some("performance"),
            Some("off"),
            Some("on"),
            None,
            None,
        ];
        for (i, code) in values.into_iter().enumerate() {
            assert!(e.indicate(t, code, "guid", "now"));
            let n = e.next(client).unwrap().unwrap();
            assert_eq!(n.revision, i as u64 + 1);
            assert_eq!(
                n.data.get("id").text(),
                Some(format!("guid:{}", i + 1).as_str())
            );
            assert_eq!(n.data.get("state").text(), states[i]);
            assert_eq!(n.data.get("code"), &Json::from(code));
        }
    }
    #[test]
    fn slow_clients_close_without_affecting_others() {
        let mut e = Events::default();
        let t = e.start();
        let slow = e.subscribe();
        let fast = e.subscribe();
        for _ in 0..LIMIT {
            assert!(e.indicate(t, 0x21, "x", "t"));
            assert!(e.next(fast).unwrap().is_some());
        }
        let late = e.subscribe();
        assert!(e.next(late).unwrap().is_none());
        assert!(e.indicate(t, 0x20, "x", "t"));
        assert!(e.next(slow).is_err());
        assert_eq!(e.next(fast).unwrap().unwrap().revision, 33);
        assert_eq!(e.next(late).unwrap().unwrap().revision, 33);
        e.unsubscribe(late);
        assert!(e.next(late).is_err());
    }
    #[test]
    fn watcher_end_clears_backlight_without_reviving_dead_sink() {
        let mut e = Events::default();
        let old = e.start();
        e.ready(old);
        let client = e.subscribe();
        e.indicate(old, 0x22, "x", "t");
        assert_eq!(e.keyboard, Some("high"));
        assert!(e.ended(old));
        e.ready(old);
        assert!(!e.live);
        assert!(e.keyboard.is_none());
        let fresh = e.start();
        e.ready(fresh);
        assert!(e.next(client).unwrap().is_none());
        assert!(!e.ended(old));
        assert!(!e.indicate(old, 0x22, "x", "t"));
        assert!(e.live);
        assert!(e.indicate(fresh, 0x21, "x", "t"));
        assert_eq!(e.keyboard, Some("low"));
    }
    #[test]
    fn suspend_and_every_resume_invalidate_shadows_and_old_frames() {
        let mut e = Events::default();
        let t = e.start();
        e.ready(t);
        let client = e.subscribe();
        e.indicate(t, 0x31, "x", "t");
        e.indicate(t, 0x21, "x", "t");
        for (i, suspended) in [true, false, false, false].into_iter().enumerate() {
            e.invalidate(suspended);
            assert_eq!(e.generation, 1 + i as u64);
            assert!(!e.indicate(t, 0x30, "x", "t"));
            assert!(e.next(client).unwrap().is_none());
            assert_eq!(e.keyboard, None);
            assert_eq!(e.touch, None);
            assert!(!e.live);
            let token = e.start();
            e.ready(token);
            assert_eq!(e.live, !suspended);
        }
    }
    #[test]
    fn slow_touchpad_sample_cannot_undo_newer_key() {
        let mut e = Events::default();
        let t = e.start();
        let before = e.touch_revision;
        e.indicate(t, 0x30, "x", "t");
        e.sampled_touch(before, Some(Some(true)));
        let mut row = Json::object([]);
        e.merge(&mut row);
        assert_eq!(row.get("touchpadEnabled"), &Json::Bool(false));
        e.sampled_touch(e.touch_revision, Some(None));
        assert_eq!(e.touch, None);
    }
}
