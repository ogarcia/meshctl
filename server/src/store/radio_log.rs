// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radios that send meshctl their log, and where they sent it before.

use super::Store;
use anyhow::Result;
use meshctl_api::RadioId;

impl Store {
    /// The radios that send meshctl their log, each with where it sent it
    /// before: empty if nowhere.
    pub async fn radio_logs(&self) -> Result<Vec<(RadioId, String)>> {
        Ok(
            sqlx::query_as("SELECT radio_id, before FROM radio_log ORDER BY radio_id")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Where a radio sent its log before it sent it to meshctl: none if it
    /// does not, empty if it sent it nowhere.
    pub async fn radio_log(&self, radio: RadioId) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT before FROM radio_log WHERE radio_id = ?")
                .bind(radio)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Keeps that a radio sends meshctl its log, and where it sent it before.
    pub async fn set_radio_log(&self, radio: RadioId, before: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO radio_log (radio_id, before) VALUES (?, ?)
             ON CONFLICT (radio_id) DO UPDATE SET before = excluded.before",
        )
        .bind(radio)
        .bind(before)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets that a radio sends meshctl its log.
    pub async fn forget_radio_log(&self, radio: RadioId) -> Result<()> {
        sqlx::query("DELETE FROM radio_log WHERE radio_id = ?")
            .bind(radio)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::store::Store;
    use meshctl_api::{RadioKind, RadioSettings};

    #[tokio::test]
    async fn where_a_radio_sent_its_log_is_kept_until_forgotten() {
        let store = Store::in_memory().await;
        let radio = store
            .add_radio(&RadioSettings {
                name: "Home".into(),
                kind: RadioKind::Meshtastic,
                address: "192.168.1.10:4403".into(),
                enabled: true,
                shown: true,
                badge: Default::default(),
            })
            .await
            .unwrap()
            .id;
        assert_eq!(store.radio_log(radio).await.unwrap(), None);
        store.set_radio_log(radio, "").await.unwrap();
        assert_eq!(store.radio_log(radio).await.unwrap().as_deref(), Some(""));
        store.set_radio_log(radio, "logs.home:514").await.unwrap();
        assert_eq!(
            store.radio_logs().await.unwrap(),
            [(radio, "logs.home:514".to_owned())]
        );
        store.forget_radio_log(radio).await.unwrap();
        assert!(store.radio_logs().await.unwrap().is_empty());
    }
}
