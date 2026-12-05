use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[cfg(test)]
use anyhow::{anyhow, bail};
#[cfg(test)]
use jsonschema::{Draft, Validator};

/// `schema_version` of the stats this code writes (docs/stats_schema.json).
pub const SCHEMA_VERSION: i32 = 3;

#[derive(Debug, Deserialize, Serialize)]
pub struct Stats {
    pub schema_version: i32,
    pub scope: Scope,
    pub generated_at: String,
    pub account: Account,
    pub coverage: Coverage,
    pub summary: Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Rooms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reactions: Option<Reactions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_rooms: Option<CreatedRooms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<Threads>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fun: Option<Fun>,
}

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScopeKind {
    Year,
    Month,
    Week,
    Day,
    Life,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Scope {
    #[serde(rename = "type")]
    pub kind: ScopeKind,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Account {
    pub user_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    pub rooms_total: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Coverage {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_active: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Summary {
    pub messages_sent: i32,
    pub active_rooms: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_rooms: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_rooms: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_rooms: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peaks: Option<Peaks>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessagesByRoomType {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Peaks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<PeakYear>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month: Option<PeakMonth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<PeakWeek>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<PeakDay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hour: Option<PeakHour>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PeakMonth {
    pub month: String,
    pub messages: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PeakYear {
    pub year: String,
    pub messages: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PeakWeek {
    pub week: String,
    pub messages: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PeakDay {
    pub day: String,
    pub messages: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PeakHour {
    pub hour: String,
    pub messages: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Activity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_month: Option<HashMap<String, i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_week: Option<HashMap<String, i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_weekday: Option<HashMap<String, i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_hour: Option<HashMap<String, i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_day: Option<HashMap<String, i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_year: Option<HashMap<String, i32>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Rooms {
    pub total: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<Vec<RoomEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messages_by_room_type: Option<MessagesByRoomType>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RoomEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub messages: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percentage: Option<f64>,
    pub permalink: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Reactions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_emojis: Option<Vec<EmojiEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_messages: Option<Vec<MessageReactionEntry>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EmojiEntry {
    pub emoji: String,
    pub count: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageReactionEntry {
    pub permalink: String,
    pub reaction_count: i32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CreatedRooms {
    pub total: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_rooms: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_rooms: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_rooms: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Threads {
    /// User messages sent in threads.
    pub messages: i32,
    /// Share of the user's messages sent in threads, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
    /// Threads rooted at one of the user's messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<i32>,
    /// Threads the user sent at least one message in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replied_in: Option<i32>,
    /// Replies from others in threads the user started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replies_received: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busiest_thread: Option<BusiestThread>,
    /// Rooms ranked by the user's thread messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_rooms: Option<Vec<RoomEntry>>,
}

/// Thread with the most replies among those the user started or replied in.
#[derive(Debug, Deserialize, Serialize)]
pub struct BusiestThread {
    pub permalink: String,
    pub replies: i32,
}

#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Fun {
    /// Most consecutive days with at least one message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longest_streak_days: Option<i32>,
    /// Most consecutive days without a message, between two active days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longest_break_days: Option<i32>,
    /// Weekday with the most messages, in English.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite_weekday: Option<String>,
    /// Share of messages sent on Saturday or Sunday, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weekend_share: Option<f64>,
    /// Share of messages sent between 00:00 and 05:59, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub night_owl_share: Option<f64>,
    /// Longest decrypted text message, in characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longest_message_chars: Option<i32>,
    /// Average decrypted text message length, in characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average_message_chars: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replies_sent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edits: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images_sent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub videos_sent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_sent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_sent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reactions_given: Option<i32>,
    /// Emoji the user reacted with most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite_reaction: Option<String>,
    /// Rooms with messages from others in the window but none from the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lurking_rooms: Option<i32>,
    /// Share of the user's messages that were encrypted, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encrypted_share: Option<f64>,
}

impl Stats {
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read stats file: {}", path.display()))?;

        let stats: Stats = serde_json::from_str(&content)
            .with_context(|| format!("Failed to parse JSON from: {}", path.display()))?;

        Ok(stats)
    }

    #[cfg(test)]
    /// Validate stats JSON against the JSON schema
    pub fn validate_with_schema(stats_json: &serde_json::Value, schema: &Validator) -> Result<()> {
        let error_messages: Vec<String> = schema
            .iter_errors(stats_json)
            .map(|e| format!("  - {}: {}", e.instance_path(), e))
            .collect();
        if error_messages.is_empty() {
            return Ok(());
        }
        bail!("Stats validation failed:\n{}", error_messages.join("\n"))
    }

    #[cfg(test)]
    /// Load and compile the JSON schema
    pub fn load_schema(schema_path: &Path) -> Result<Validator> {
        let schema_content = std::fs::read_to_string(schema_path)
            .with_context(|| format!("Failed to read schema file: {}", schema_path.display()))?;

        let schema_json: serde_json::Value =
            serde_json::from_str(&schema_content).with_context(|| {
                format!(
                    "Failed to parse schema JSON from: {}",
                    schema_path.display()
                )
            })?;

        jsonschema::options()
            .with_draft(Draft::Draft7)
            .build(&schema_json)
            .map_err(|e| anyhow!("Failed to compile JSON schema: {}", e))
    }

    #[cfg(test)]
    /// Load stats from file and validate against schema
    pub fn load_and_validate(stats_path: &Path, schema_path: &Path) -> Result<Self> {
        // Load stats JSON
        let stats_content = std::fs::read_to_string(stats_path)
            .with_context(|| format!("Failed to read stats file: {}", stats_path.display()))?;

        let stats_json: serde_json::Value =
            serde_json::from_str(&stats_content).with_context(|| {
                format!("Failed to parse stats JSON from: {}", stats_path.display())
            })?;

        // Load and compile schema
        let schema = Self::load_schema(schema_path)?;

        // Validate
        Self::validate_with_schema(&stats_json, &schema)?;

        // Deserialize to Stats struct
        let stats: Stats = serde_json::from_value(stats_json).with_context(|| {
            format!("Failed to deserialize stats from: {}", stats_path.display())
        })?;

        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn get_schema_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/stats_schema.json")
    }

    fn get_example_stats_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/stats/example-stats.json")
    }

    #[test]
    fn test_load_schema() {
        let schema_path = get_schema_path();
        let result = Stats::load_schema(&schema_path);
        assert!(result.is_ok(), "Failed to load schema: {:?}", result.err());
    }

    #[test]
    fn test_validate_example_stats() {
        let schema_path = get_schema_path();
        let stats_path = get_example_stats_path();

        // Load and validate
        let result = Stats::load_and_validate(&stats_path, &schema_path);
        assert!(
            result.is_ok(),
            "Example stats validation failed: {:?}",
            result.err()
        );

        // Verify the loaded stats
        let stats = result.unwrap();
        assert_eq!(stats.schema_version, 3);
        assert_eq!(stats.scope.kind, ScopeKind::Year);
        assert_eq!(stats.scope.key, "2026");
    }

    #[test]
    fn test_validate_missing_required_field() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Missing 'scope' field
        let invalid_stats = json!({
            "schema_version": 3,
            "generated_at": "2025-12-31",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": 100,
                "active_rooms": 5
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(
            result.is_err(),
            "Should fail validation for missing 'scope'"
        );
        let err_msg = format!("{:?}", result.err().unwrap());
        assert!(
            err_msg.contains("scope"),
            "Error should mention missing field"
        );
    }

    #[test]
    fn test_validate_invalid_date_format() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Invalid date format
        let invalid_stats = json!({
            "schema_version": 3,
            "scope": {"type": "year", "key": "2025"},
            "generated_at": "not-a-date",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": 100,
                "active_rooms": 5
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(
            result.is_err(),
            "Should fail validation for invalid date format"
        );
    }

    #[test]
    fn test_validate_negative_count() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Negative messages_sent
        let invalid_stats = json!({
            "schema_version": 3,
            "scope": {"type": "year", "key": "2025"},
            "generated_at": "2025-12-31",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": -100,
                "active_rooms": 5
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(result.is_err(), "Should fail validation for negative count");
    }

    #[test]
    fn test_validate_additional_properties() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Extra field in account object
        let invalid_stats = json!({
            "schema_version": 3,
            "scope": {"type": "year", "key": "2025"},
            "generated_at": "2025-12-31",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10,
                "unexpected_field": "should fail"
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": 100,
                "active_rooms": 5
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(
            result.is_err(),
            "Should fail validation for additional properties"
        );
    }

    #[test]
    fn test_validate_percentage_range() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Percentage > 100
        let invalid_stats = json!({
            "schema_version": 3,
            "scope": {"type": "year", "key": "2025"},
            "generated_at": "2025-12-31",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": 100,
                "active_rooms": 5
            },
            "rooms": {
                "total": 3,
                "top": [
                    {
                        "messages": 50,
                        "percentage": 150.0,
                        "permalink": "https://matrix.to/#/!room:test/$evt"
                    }
                ]
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(
            result.is_err(),
            "Should fail validation for percentage > 100"
        );
    }

    #[test]
    fn test_validate_scope_types() {
        let schema_path = get_schema_path();
        let schema = Stats::load_schema(&schema_path).expect("Failed to load schema");

        // Invalid scope type
        let invalid_stats = json!({
            "schema_version": 3,
            "scope": {"type": "invalid", "key": "2025"},
            "generated_at": "2025-12-31",
            "account": {
                "user_id": "@test:example.org",
                "rooms_total": 10
            },
            "coverage": {
                "from": "2025-01-01",
                "to": "2025-12-31"
            },
            "summary": {
                "messages_sent": 100,
                "active_rooms": 5
            }
        });

        let result = Stats::validate_with_schema(&invalid_stats, &schema);
        assert!(
            result.is_err(),
            "Should fail validation for invalid scope type"
        );
    }
}
