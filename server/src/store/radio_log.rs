// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The radios that send meshctl their log, how, and what they had before.

use super::Store;
use anyhow::Result;
use meshctl_api::RadioId;

/// How a radio sends meshctl its log, and what it had before meshctl took
/// it: by `syslog`, where it sent it, empty if nowhere; by its `api`,
/// whether its debug logs were on, `true` or `false`. By syslog, where
/// meshctl had it send it, `host:port`: empty if not known.
#[derive(Debug, Clone, PartialEq, Eq, Default, sqlx::FromRow)]
pub struct KeptLog {
    pub way: String,
    pub before: String,
    pub ours: String,
}

impl Store {
    /// The radios that send meshctl their log, each with how.
    pub async fn radio_logs(&self) -> Result<Vec<(RadioId, KeptLog)>> {
        let rows: Vec<(RadioId, String, String, String)> =
            sqlx::query_as("SELECT radio_id, way, before, ours FROM radio_log ORDER BY radio_id")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|(radio, way, before, ours)| (radio, KeptLog { way, before, ours }))
            .collect())
    }

    /// How a radio sends meshctl its log: none if it does not.
    pub async fn radio_log(&self, radio: RadioId) -> Result<Option<KeptLog>> {
        Ok(
            sqlx::query_as("SELECT way, before, ours FROM radio_log WHERE radio_id = ?")
                .bind(radio)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Keeps that a radio sends meshctl its log, how, and what it had before.
    pub async fn set_radio_log(&self, radio: RadioId, kept: &KeptLog) -> Result<()> {
        sqlx::query(
            "INSERT INTO radio_log (radio_id, way, before, ours) VALUES (?, ?, ?, ?)
             ON CONFLICT (radio_id) DO UPDATE
             SET way = excluded.way, before = excluded.before, ours = excluded.ours",
        )
        .bind(radio)
        .bind(&kept.way)
        .bind(&kept.before)
        .bind(&kept.ours)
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
    use super::KeptLog;
    use crate::store::Store;
    use meshctl_api::{RadioKind, RadioSettings};

    #[tokio::test]
    async fn how_a_radio_sends_its_log_is_kept_until_forgotten() {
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
        let syslog = KeptLog {
            way: "syslog".into(),
            before: "logs.home:514".into(),
            ours: "192.168.1.66:5514".into(),
        };
        store.set_radio_log(radio, &syslog).await.unwrap();
        assert_eq!(store.radio_log(radio).await.unwrap(), Some(syslog));
        let api = KeptLog {
            way: "api".into(),
            before: "false".into(),
            ours: String::new(),
        };
        store.set_radio_log(radio, &api).await.unwrap();
        assert_eq!(store.radio_logs().await.unwrap(), [(radio, api)]);
        store.forget_radio_log(radio).await.unwrap();
        assert!(store.radio_logs().await.unwrap().is_empty());
    }
}
