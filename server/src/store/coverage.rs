// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Coverages worked out on the map, kept with their images.

use super::{Store, now};
use anyhow::{Context, Result};
use meshctl_api::link::{Coverage, CoverageAsk, CoverageChange};

type Row = (i64, String, f64, f64, f64, f64, bool, i64);

fn coverage((id, ask, south, west, north, east, shown, created_at): Row) -> Result<Coverage> {
    Ok(Coverage {
        id,
        ask: serde_json::from_str(&ask).context("a coverage kept is not readable")?,
        south,
        west,
        north,
        east,
        shown,
        created_at,
    })
}

/// Where a coverage's image lies: south, west, north, east.
pub type Edges = [f64; 4];

impl Store {
    /// Every coverage kept, the newest first.
    pub async fn coverages(&self) -> Result<Vec<Coverage>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, ask, south, west, north, east, shown, created_at \
             FROM coverage ORDER BY created_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(coverage).collect()
    }

    /// Keeps a coverage worked out, shown.
    pub async fn keep_coverage(
        &self,
        ask: &CoverageAsk,
        edges: Edges,
        image: &[u8],
    ) -> Result<Coverage> {
        let [south, west, north, east] = edges;
        let created_at = now();
        let id = sqlx::query(
            "INSERT INTO coverage (ask, south, west, north, east, image, shown, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, 1, ?)",
        )
        .bind(serde_json::to_string(ask)?)
        .bind(south)
        .bind(west)
        .bind(north)
        .bind(east)
        .bind(image)
        .bind(created_at)
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        Ok(Coverage {
            id,
            ask: ask.clone(),
            south,
            west,
            north,
            east,
            shown: true,
            created_at,
        })
    }

    /// A coverage's image, as PNG, if it is kept.
    pub async fn coverage_image(&self, id: i64) -> Result<Option<Vec<u8>>> {
        Ok(
            sqlx::query_scalar("SELECT image FROM coverage WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Renames a coverage or shows it or hides it: what it is now, if it is
    /// kept.
    pub async fn change_coverage(
        &self,
        id: i64,
        change: &CoverageChange,
    ) -> Result<Option<Coverage>> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT id, ask, south, west, north, east, shown, created_at \
             FROM coverage WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(mut kept) = row.map(coverage).transpose()? else {
            return Ok(None);
        };
        if let Some(name) = &change.name {
            kept.ask.name.clone_from(name);
        }
        if let Some(shown) = change.shown {
            kept.shown = shown;
        }
        sqlx::query("UPDATE coverage SET ask = ?, shown = ? WHERE id = ?")
            .bind(serde_json::to_string(&kept.ask)?)
            .bind(kept.shown)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(Some(kept))
    }

    /// Forgets a coverage: whether it was kept.
    pub async fn forget_coverage(&self, id: i64) -> Result<bool> {
        Ok(sqlx::query("DELETE FROM coverage WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected()
            > 0)
    }
}
