//! Time-ordered 64-bit snowflake identifiers.
//!
//! IDs are stored as `BIGINT` in PostgreSQL and serialized as strings in JSON
//! APIs so browser clients never lose precision on 64-bit values.

use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serializer};

pub type Snowflake = i64;

/// Custom epoch: 2024-01-01T00:00:00Z.
const EPOCH_MS: i64 = 1_704_067_200_000;
const WORKER_BITS: u32 = 10;
const SEQUENCE_BITS: u32 = 12;
const MAX_WORKER_ID: i64 = (1 << WORKER_BITS) - 1;
const MAX_SEQUENCE: i64 = (1 << SEQUENCE_BITS) - 1;

#[derive(Debug)]
struct State {
    last_ms: i64,
    sequence: i64,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static WORKER_ID: OnceLock<i64> = OnceLock::new();

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn worker_id() -> i64 {
    *WORKER_ID.get_or_init(|| {
        std::env::var("MANAGEZ_WORKER_ID")
            .ok()
            .and_then(|raw| raw.parse::<i64>().ok())
            .unwrap_or(0)
            .clamp(0, MAX_WORKER_ID)
    })
}

/// Generate the next unique, time-ordered snowflake ID.
pub fn next_id() -> Snowflake {
    let state = STATE.get_or_init(|| {
        Mutex::new(State {
            last_ms: 0,
            sequence: 0,
        })
    });
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let mut timestamp = now_ms().max(state.last_ms);

    if timestamp == state.last_ms {
        state.sequence = (state.sequence + 1) & MAX_SEQUENCE;
        if state.sequence == 0 {
            // Sequence exhausted for this millisecond: spin until the clock advances.
            while timestamp <= state.last_ms {
                std::thread::sleep(std::time::Duration::from_micros(200));
                timestamp = now_ms().max(state.last_ms + 1);
            }
        }
    } else {
        state.sequence = 0;
    }
    state.last_ms = timestamp;

    let elapsed = (timestamp - EPOCH_MS).max(0);
    (elapsed << (WORKER_BITS + SEQUENCE_BITS)) | (worker_id() << SEQUENCE_BITS) | state.sequence
}

/// Short lowercase suffix derived from a fresh ID (used for slug/name collisions).
pub fn short_suffix(len: usize) -> String {
    let digits = next_id().to_string();
    let start = digits.len().saturating_sub(len);
    digits[start..].to_owned()
}

/// Serialize an ID as a JSON string.
pub mod as_string {
    use super::*;

    pub fn serialize<S>(value: &Snowflake, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Snowflake, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            String(String),
            Number(i64),
        }

        match Repr::deserialize(deserializer)? {
            Repr::String(raw) => raw.parse::<Snowflake>().map_err(serde::de::Error::custom),
            Repr::Number(value) => Ok(value),
        }
    }
}

/// Serialize an optional ID as a JSON string (or null).
pub mod as_optional_string {
    use super::*;

    pub fn serialize<S>(value: &Option<Snowflake>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(id) => serializer.serialize_some(&id.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Snowflake>, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            String(String),
            Number(i64),
        }

        match Option::<Repr>::deserialize(deserializer)? {
            Some(Repr::String(raw)) => raw
                .parse::<Snowflake>()
                .map(Some)
                .map_err(serde::de::Error::custom),
            Some(Repr::Number(value)) => Ok(Some(value)),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_unique_increasing_ids() {
        let mut previous = 0;
        for _ in 0..2000 {
            let id = next_id();
            assert!(id > previous, "id {id} should be greater than {previous}");
            assert!(id > 0);
            previous = id;
        }
    }

    #[test]
    fn serializes_ids_as_strings() {
        #[derive(serde::Serialize, Deserialize, PartialEq, Debug)]
        struct Sample {
            #[serde(with = "as_string")]
            id: Snowflake,
            #[serde(with = "as_optional_string")]
            parent_id: Option<Snowflake>,
        }

        let sample = Sample {
            id: 1234567890123456789,
            parent_id: Some(42),
        };
        let json = serde_json::to_value(&sample).unwrap();
        assert_eq!(json["id"], "1234567890123456789");
        assert_eq!(json["parent_id"], "42");
        let parsed: Sample = serde_json::from_value(json).unwrap();
        assert_eq!(parsed, sample);
    }
}
