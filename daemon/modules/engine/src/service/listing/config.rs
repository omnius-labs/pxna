use serde::Deserialize;

use crate::prelude::*;

/// 一覧のスナップショットの期限と、保持・再帰走査の件数上限。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ListingConfig {
    pub snapshot_idle_secs: u64,
    pub snapshot_max_age_secs: u64,
    pub snapshot_capacity_entries: usize,
    pub recursive_max_entries: usize,
    pub summary_index_capacity_bytes: u64,
}

impl Default for ListingConfig {
    fn default() -> Self {
        Self {
            snapshot_idle_secs: 600,
            snapshot_max_age_secs: 300,
            snapshot_capacity_entries: 500_000,
            recursive_max_entries: 200_000,
            summary_index_capacity_bytes: 268_435_456,
        }
    }
}

impl ListingConfig {
    pub fn validate(&self) -> Result<()> {
        if self.summary_index_capacity_bytes == 0
            || self.snapshot_capacity_entries > i64::MAX as usize
            || self.snapshot_idle_secs == 0
            || self.snapshot_max_age_secs == 0
            || self.recursive_max_entries == 0
            || self.recursive_max_entries >= self.snapshot_capacity_entries
        {
            return Err(Error::new(ErrorKind::InvalidFormat).with_message("[listing] values must be positive and recursive_max_entries < snapshot_capacity_entries"));
        }
        Ok(())
    }
}
