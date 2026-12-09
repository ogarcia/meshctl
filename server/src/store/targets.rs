// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where notifications go besides the apps and the panel, kept with their
//! secrets: hidden as they are told, by whoever tells them.

use super::Store;
use anyhow::Result;
use meshctl_api::RadioId;
use meshctl_api::targets::{Service, Target, TargetId};

/// A destination as kept: its id, name, whether on, its service, its kinds
/// of news, whether what messages say, and whether every radio.
type Row = (TargetId, String, bool, String, bool, bool, bool, bool, bool);

impl Store {
    /// Every destination, as kept, its secrets with it.
    pub async fn targets(&self) -> Result<Vec<Target>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, name, enabled, service, messages, waypoints, system, show_text,
                    every_radio
                FROM notification_target ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await?;
        let picked: Vec<(TargetId, RadioId)> = sqlx::query_as(
            "SELECT target_id, radio_id FROM notification_target_radio
                ORDER BY target_id, radio_id",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut targets = Vec::with_capacity(rows.len());
        for (id, name, enabled, service, messages, waypoints, system, show_text, every) in rows {
            let service: Service = match serde_json::from_str(&service) {
                Ok(service) => service,
                Err(err) => {
                    tracing::warn!(target = id, error = %err, "a destination not understood");
                    continue;
                }
            };
            let radios = (!every).then(|| {
                picked
                    .iter()
                    .filter(|(target, _)| *target == id)
                    .map(|(_, radio)| *radio)
                    .collect()
            });
            targets.push(Target {
                id,
                name,
                enabled,
                service,
                messages,
                waypoints,
                system,
                show_text,
                radios,
                failed: None,
            });
        }
        Ok(targets)
    }

    pub async fn target(&self, id: TargetId) -> Result<Option<Target>> {
        Ok(self.targets().await?.into_iter().find(|t| t.id == id))
    }

    /// Keeps a destination new; its id. Its radios are those there are.
    pub async fn add_target(&self, target: &Target) -> Result<TargetId> {
        let mut tx = self.pool.begin().await?;
        let (id,): (TargetId,) = sqlx::query_as(
            "INSERT INTO notification_target
                (name, enabled, service, messages, waypoints, system, show_text, every_radio)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(&target.name)
        .bind(target.enabled)
        .bind(serde_json::to_string(&target.service)?)
        .bind(target.messages)
        .bind(target.waypoints)
        .bind(target.system)
        .bind(target.show_text)
        .bind(target.radios.is_none())
        .fetch_one(&mut *tx)
        .await?;
        radios(&mut tx, id, target.radios.as_deref()).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Changes a destination; `false` if there is none such.
    pub async fn set_target(&self, id: TargetId, target: &Target) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE notification_target SET name = ?, enabled = ?, service = ?, messages = ?,
                waypoints = ?, system = ?, show_text = ?, every_radio = ?
                WHERE id = ?",
        )
        .bind(&target.name)
        .bind(target.enabled)
        .bind(serde_json::to_string(&target.service)?)
        .bind(target.messages)
        .bind(target.waypoints)
        .bind(target.system)
        .bind(target.show_text)
        .bind(target.radios.is_none())
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            > 0;
        if !changed {
            return Ok(false);
        }
        sqlx::query("DELETE FROM notification_target_radio WHERE target_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        radios(&mut tx, id, target.radios.as_deref()).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Forgets a destination; `false` if there was none such.
    pub async fn remove_target(&self, id: TargetId) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM notification_target WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            > 0)
    }
}

/// A destination's radios, those of them there are.
async fn radios(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: TargetId,
    radios: Option<&[RadioId]>,
) -> Result<()> {
    for radio in radios.unwrap_or_default() {
        sqlx::query(
            "INSERT OR IGNORE INTO notification_target_radio (target_id, radio_id)
                SELECT ?, id FROM radio WHERE id = ?",
        )
        .bind(id)
        .bind(radio)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshctl_api::targets::{NTFY_SH, Secret};

    #[tokio::test]
    async fn destinations_are_kept_with_their_radios() {
        let store = Store::in_memory().await;
        let mut target = Target {
            id: 0,
            name: "ntfy".into(),
            enabled: true,
            service: Service::Ntfy {
                server: NTFY_SH.into(),
                topic: "mesh".into(),
                token: Secret::new("tk_x"),
            },
            messages: true,
            waypoints: false,
            system: true,
            show_text: false,
            radios: None,
            failed: None,
        };
        let id = store.add_target(&target).await.unwrap();
        target.id = id;
        assert_eq!(store.targets().await.unwrap(), vec![target.clone()]);
        // Radios there are not, left out.
        target.radios = Some(vec![41]);
        assert!(store.set_target(id, &target).await.unwrap());
        assert_eq!(
            store.target(id).await.unwrap().unwrap().radios,
            Some(Vec::new())
        );
        assert!(!store.set_target(id + 1, &target).await.unwrap());
        assert!(store.remove_target(id).await.unwrap());
        assert!(store.targets().await.unwrap().is_empty());
    }
}
