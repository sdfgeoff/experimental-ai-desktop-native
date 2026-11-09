use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;

const CAPACITY: usize = 256;
const MESSAGE_LIMIT: usize = 8192;

#[derive(Clone, Serialize)]
pub struct ConsoleEntry {
    pub id: u64,
    pub timestamp: u64,
    pub level: String,
    pub message: String,
    pub message_truncated: bool,
}
#[derive(Serialize)]
pub struct ConsolePage {
    pub entries: Vec<ConsoleEntry>,
    pub next_id: u64,
    pub latest_id: u64,
    pub oldest_id: u64,
    pub history_truncated: bool,
}
#[derive(Default)]
pub struct Console {
    entries: VecDeque<ConsoleEntry>,
    serial: u64,
}
impl Console {
    pub fn record(&mut self, level: &str, message: &str) {
        self.serial += 1;
        let end = message
            .char_indices()
            .nth(MESSAGE_LIMIT)
            .map(|(i, _)| i)
            .unwrap_or(message.len());
        self.entries.push_back(ConsoleEntry {
            id: self.serial,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            level: level.into(),
            message: message[..end].into(),
            message_truncated: end < message.len(),
        });
        if self.entries.len() > CAPACITY {
            self.entries.pop_front();
        }
    }
    pub fn read(&self, after_id: u64, limit: usize) -> Value {
        serde_json::to_value(self.page(after_id, limit))
            .expect("Console contains only JSON-serializable data")
    }
    pub fn page(&self, after_id: u64, limit: usize) -> ConsolePage {
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.id > after_id)
            .take(limit.clamp(1, CAPACITY))
            .cloned()
            .collect();
        let oldest_id = self
            .entries
            .front()
            .map(|e| e.id)
            .unwrap_or(self.serial + 1);
        let next_id = entries.last().map(|e| e.id).unwrap_or(after_id);
        ConsolePage {
            entries,
            next_id,
            latest_id: self.serial,
            oldest_id,
            history_truncated: after_id.saturating_add(1) < oldest_id,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_preserves_repeats_and_reads_without_draining() {
        let mut c = Console::default();
        c.record("error", "oops");
        c.record("error", "oops");
        let first = c.read(0, 1);
        assert_eq!(first["entries"].as_array().unwrap().len(), 1);
        assert_eq!(first["next_id"], 1);
        assert_eq!(c.read(0, 1), first);
        assert_eq!(c.read(1, 10)["entries"][0]["id"], 2);
        for _ in 0..CAPACITY {
            c.record("warn", "next");
        }
        let page = c.read(0, usize::MAX);
        assert_eq!(page["entries"].as_array().unwrap().len(), CAPACITY);
        assert_eq!(page["history_truncated"], true);
        c.record("log", &"é".repeat(MESSAGE_LIMIT + 1));
        let page = c.read(CAPACITY as u64 + 2, 1);
        assert_eq!(page["entries"][0]["message_truncated"], true);
        assert_eq!(
            page["entries"][0]["message"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            MESSAGE_LIMIT
        );
    }
}
