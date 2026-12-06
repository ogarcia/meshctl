// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! How often each radio's own settings are copied on their own: the copies
//! themselves are files, in the data directory.

use super::Store;
use anyhow::Result;
use meshctl_api::RadioId;

// A row's `every` is 0 for never and its `keep` 0 for as many as the
// frequency keeps by default: a count chosen stays while copies stop, or
// change how often they are made.

impl Store {
    /// How often a radio is copied on its own, in seconds (0, never), and
    /// how many of those copies are kept (0, as many as by default): none
    /// if never set.
    pub async fn backup_schedule(&self, radio: RadioId) -> Result<Option<(i64, u32)>> {
        Ok(
            sqlx::query_as("SELECT every, keep FROM backup_schedule WHERE radio_id = ?")
                .bind(radio)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Every radio copied on its own, how often and how many kept (0, as
    /// many as by default).
    pub async fn backup_schedules(&self) -> Result<Vec<(RadioId, i64, u32)>> {
        Ok(sqlx::query_as(
            "SELECT radio_id, every, keep FROM backup_schedule WHERE every > 0
             ORDER BY radio_id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Has a radio copied on its own every so many seconds (0, never),
    /// keeping so many (0, as many as by default).
    pub async fn set_backup_schedule(&self, radio: RadioId, every: i64, keep: u32) -> Result<()> {
        sqlx::query(
            "INSERT INTO backup_schedule (radio_id, every, keep) VALUES (?, ?, ?)
             ON CONFLICT (radio_id) DO UPDATE SET every = excluded.every,
             keep = excluded.keep",
        )
        .bind(radio)
        .bind(every)
        .bind(keep)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
