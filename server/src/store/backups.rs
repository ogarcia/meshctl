// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! How often each radio's own settings are copied on their own: the copies
//! themselves are files, in the data directory.

use super::Store;
use anyhow::Result;
use meshctl_api::RadioId;

impl Store {
    /// How often a radio is copied on its own, in seconds, and how many of
    /// those copies are kept: none if never.
    pub async fn backup_schedule(&self, radio: RadioId) -> Result<Option<(i64, u32)>> {
        Ok(
            sqlx::query_as("SELECT every, keep FROM backup_schedule WHERE radio_id = ?")
                .bind(radio)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Every radio copied on its own, how often and how many kept.
    pub async fn backup_schedules(&self) -> Result<Vec<(RadioId, i64, u32)>> {
        Ok(
            sqlx::query_as("SELECT radio_id, every, keep FROM backup_schedule ORDER BY radio_id")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Has a radio copied on its own so, or never with none.
    pub async fn set_backup_schedule(
        &self,
        radio: RadioId,
        schedule: Option<(i64, u32)>,
    ) -> Result<()> {
        match schedule {
            Some((every, keep)) => {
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
            }
            None => {
                sqlx::query("DELETE FROM backup_schedule WHERE radio_id = ?")
                    .bind(radio)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }
}
