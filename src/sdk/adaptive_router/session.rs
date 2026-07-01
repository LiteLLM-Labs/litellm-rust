use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

use super::classifier::RequestType;

const MAX_SESSIONS: usize = 10_000;
const SESSION_TTL: Duration = Duration::from_secs(2 * 60 * 60);

/// Which model answered a given conversation prefix, and what type the
/// adaptive router classified it as — looked up when a later turn carries a
/// satisfaction signal, so the learning update credits the right cell.
#[derive(Debug, Clone)]
pub struct SessionEntry {
    pub router_name: String,
    pub model: String,
    pub request_type: RequestType,
}

#[derive(Debug)]
struct StoredSession {
    entry: SessionEntry,
    recorded_at: Instant,
}

/// Bounded, in-memory conversation correlation cache. Deliberately not
/// persisted: it's short-lived turn-to-turn bookkeeping, not the "learned"
/// state the adaptive router promises to remember across restarts (that's
/// the quality cells, persisted separately in Postgres).
#[derive(Debug, Default)]
pub struct SessionStore {
    sessions: Mutex<HashMap<u64, StoredSession>>,
}

impl SessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hashes the *first* message of a conversation into a stable
    /// correlation key. Both Claude Code and Codex resend the full
    /// conversation (starting from the same first message) on every turn,
    /// so this recurs across turns of one conversation without needing an
    /// explicit session id (neither client reliably sends one to this
    /// gateway). A prefix of "everything but the newest turn" would NOT
    /// work here, since the assistant's reply is inserted into the history
    /// by the client before the next request — it doesn't exist yet at the
    /// time this key would need to be looked up.
    pub fn conversation_key(first_message_bytes: &[u8]) -> u64 {
        let digest = Sha256::digest(first_message_bytes);
        u64::from_be_bytes(
            digest[0..8]
                .try_into()
                .expect("sha256 digest is at least 8 bytes"),
        )
    }

    pub fn record(&self, key: u64, entry: SessionEntry) {
        let mut sessions = self.sessions.lock().expect("session store mutex poisoned");
        sessions.retain(|_, stored| stored.recorded_at.elapsed() < SESSION_TTL);
        if sessions.len() >= MAX_SESSIONS {
            if let Some(oldest_key) = sessions
                .iter()
                .min_by_key(|(_, stored)| stored.recorded_at)
                .map(|(key, _)| *key)
            {
                sessions.remove(&oldest_key);
            }
        }
        sessions.insert(
            key,
            StoredSession {
                entry,
                recorded_at: Instant::now(),
            },
        );
    }

    pub fn lookup(&self, key: u64) -> Option<SessionEntry> {
        let sessions = self.sessions.lock().expect("session store mutex poisoned");
        sessions
            .get(&key)
            .filter(|stored| stored.recorded_at.elapsed() < SESSION_TTL)
            .map(|stored| stored.entry.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_key_is_stable_and_content_sensitive() {
        let a = SessionStore::conversation_key(b"hello");
        let b = SessionStore::conversation_key(b"hello");
        let c = SessionStore::conversation_key(b"world");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn records_and_looks_up_session() {
        let store = SessionStore::new();
        let key = SessionStore::conversation_key(b"first-message");
        store.record(
            key,
            SessionEntry {
                router_name: "my-router".to_owned(),
                model: "gpt-4o".to_owned(),
                request_type: RequestType::CodeGeneration,
            },
        );

        let found = store.lookup(key).expect("session should be recorded");
        assert_eq!(found.router_name, "my-router");
        assert_eq!(found.model, "gpt-4o");
        assert_eq!(found.request_type, RequestType::CodeGeneration);
    }

    #[test]
    fn lookup_misses_for_unknown_key() {
        let store = SessionStore::new();
        assert!(store.lookup(12345).is_none());
    }
}
