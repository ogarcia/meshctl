// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What web addresses in messages show of their pages, kept a while: what
//! a page told for a week, that it told nothing for a day.

use super::{Store, now};
use anyhow::Result;

/// How long what a page told is kept, in seconds: a week.
const FOUND_FOR: i64 = 7 * 24 * 3600;

/// How long a page that told nothing, or could not be had, is kept as
/// such, in seconds: a day.
const NOTHING_FOR: i64 = 24 * 3600;

/// What a page told of itself, as kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    pub title: Option<String>,
    pub description: Option<String>,
    pub site_name: Option<String>,
    /// Its image, and the image's type.
    pub image: Option<(Vec<u8>, String)>,
}

type Row = (
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Vec<u8>>,
    Option<String>,
);

impl Store {
    /// What a page told of itself, if it was asked recently enough: none if
    /// it was not, `Some(None)` if it told nothing.
    pub async fn link_preview(&self, url: &str) -> Result<Option<Option<Kept>>> {
        let at = now();
        let row: Option<Row> = sqlx::query_as(
            "SELECT found, title, description, site_name, image, image_type \
             FROM link_preview WHERE url = ? \
             AND fetched_at > CASE WHEN found THEN ? ELSE ? END",
        )
        .bind(url)
        .bind(at - FOUND_FOR)
        .bind(at - NOTHING_FOR)
        .fetch_optional(&self.pool)
        .await?;
        Ok(
            row.map(|(found, title, description, site_name, image, kind)| {
                found.then(|| Kept {
                    title,
                    description,
                    site_name,
                    image: image.zip(kind),
                })
            }),
        )
    }

    /// Keeps what a page told of itself, or that it told nothing; and lets
    /// go of what was kept too long ago.
    pub async fn keep_link_preview(&self, url: &str, kept: Option<&Kept>) -> Result<()> {
        let at = now();
        sqlx::query(
            "DELETE FROM link_preview \
             WHERE fetched_at <= CASE WHEN found THEN ? ELSE ? END",
        )
        .bind(at - FOUND_FOR)
        .bind(at - NOTHING_FOR)
        .execute(&self.pool)
        .await?;
        let image = kept.and_then(|k| k.image.as_ref());
        sqlx::query(
            "INSERT INTO link_preview \
             (url, fetched_at, found, title, description, site_name, image, image_type) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT (url) DO UPDATE SET fetched_at = excluded.fetched_at, \
             found = excluded.found, title = excluded.title, \
             description = excluded.description, site_name = excluded.site_name, \
             image = excluded.image, image_type = excluded.image_type",
        )
        .bind(url)
        .bind(at)
        .bind(kept.is_some())
        .bind(kept.and_then(|k| k.title.as_deref()))
        .bind(kept.and_then(|k| k.description.as_deref()))
        .bind(kept.and_then(|k| k.site_name.as_deref()))
        .bind(image.map(|(bytes, _)| bytes.as_slice()))
        .bind(image.map(|(_, kind)| kind.as_str()))
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_a_page_told_is_kept_and_so_is_that_it_told_nothing() {
        let store = Store::in_memory().await;
        assert_eq!(store.link_preview("https://a.org").await.unwrap(), None);
        let told = Kept {
            title: Some("A".into()),
            image: Some((vec![1, 2, 3], "image/png".into())),
            ..Kept::default()
        };
        store
            .keep_link_preview("https://a.org", Some(&told))
            .await
            .unwrap();
        store
            .keep_link_preview("https://b.org", None)
            .await
            .unwrap();
        assert_eq!(
            store.link_preview("https://a.org").await.unwrap(),
            Some(Some(told))
        );
        assert_eq!(
            store.link_preview("https://b.org").await.unwrap(),
            Some(None)
        );
        // Kept too long ago, it is asked again; and goes with the next.
        sqlx::query("UPDATE link_preview SET fetched_at = fetched_at - ?")
            .bind(NOTHING_FOR)
            .execute(&store.pool)
            .await
            .unwrap();
        assert!(store.link_preview("https://a.org").await.unwrap().is_some());
        assert_eq!(store.link_preview("https://b.org").await.unwrap(), None);
        store
            .keep_link_preview("https://c.org", None)
            .await
            .unwrap();
        let left: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM link_preview")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(left.0, 2);
    }
}
