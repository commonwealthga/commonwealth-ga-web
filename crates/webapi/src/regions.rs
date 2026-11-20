//! Game regions: which part of the world a match was played in.
//!
//! A region is a `ga_sites` row — the retail client's own region list, the one
//! its settings screen offers as "preferred region". The game server stores
//! which region a mission ran in only indirectly: `ga_instances.node_id` names
//! the node that hosted it and `ga_nodes.site` names that node's region.
//!
//! `node_id = 0` means the instance ran on the master itself, and a node that
//! was never given a site is placed on the master's site too — the control
//! server resolves both cases to `master_site` (`InstanceRegistry::SiteOfInstance`).
//! That site lives in the server's config file rather than the database, so it
//! is resolved here the way the server resolves a client that expressed no
//! preference: the first enabled site in preference order. Which site that is
//! is data (`ga_sites.sort_order`), so moving the master region stays a database
//! edit rather than a change here.
//!
//! `enabled` is honoured for the *list* of regions the site offers — turning a
//! volunteer's server off removes it from the filter and from the copy without
//! a deploy — but never for naming a match that was already played: history
//! keeps saying "NA West" after the node is gone.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Mutex;

use crate::snapshot::StatsSource;

/// One region the site currently offers games in.
#[derive(Debug, Clone, Serialize)]
pub struct Region {
    pub id: i64,
    /// The region's own name, e.g. `Europe` or `NA West`.
    pub label: String,
    /// Games land here unless the player picks otherwise in the game's settings:
    /// the master's region.
    pub default: bool,
}

/// The region id an instance row was played in, as SQL over the row aliased
/// `alias`.
///
/// Correlated on `ga_instances.node_id`, so it is only usable where the instance
/// row is in scope. Both fallbacks are the master's site: `node_id = 0` is the
/// master, and a node with `site = 0` never declared one.
pub fn site_of(alias: &str) -> String {
    format!(
        "COALESCE(
             NULLIF((SELECT nd.site FROM ga_nodes nd WHERE nd.id = {alias}.node_id), 0),
             (SELECT st.id FROM ga_sites st WHERE st.enabled = 1
               ORDER BY st.sort_order, st.id LIMIT 1)
         )"
    )
}

/// `region_id` / `region_label` for a match row. Requires [`region_join`].
///
/// A blank label is returned as NULL so callers can treat "unnamed region" the
/// same as "no region": the frontend draws nothing rather than an empty badge.
pub fn region_columns() -> &'static str {
    "r.id AS region_id, NULLIF(TRIM(r.label), '') AS region_label"
}

/// The join that puts the region next to an instance row. `LEFT`, because a
/// site id that no longer exists must not drop the match from the archive.
pub fn region_join(alias: &str) -> String {
    format!(
        "LEFT JOIN ga_sites r ON r.id = {}",
        site_of(alias).replace('\n', " ")
    )
}

/// `AND <region = ?` as SQL, or nothing when every region is wanted.
///
/// `region` is a parsed integer, never text, so inlining it as a literal cannot
/// carry SQL — and it keeps the bind order of the statements that use it intact.
pub fn region_predicate(alias: &str, region: Option<i64>) -> String {
    match region {
        Some(id) => format!(" AND {} = {id}", site_of(alias).replace('\n', " ")),
        None => String::new(),
    }
}

/// The regions the site offers, cached: the list changes when an operator adds
/// or retires a node, which is not a per-request question.
pub struct RegionService {
    stats: StatsSource,
    ttl: Duration,
    cache: Mutex<Option<(Instant, Arc<Vec<Region>>)>>,
}

impl RegionService {
    pub fn new(stats: impl Into<StatsSource>, ttl: Duration) -> Self {
        Self {
            stats: stats.into(),
            ttl,
            cache: Mutex::new(None),
        }
    }

    /// Enabled regions in preference order. The first one is the default, which
    /// is also where the master's own instances are played.
    ///
    /// No database at all is not an error here: a deployment without one still
    /// serves its pages, just without a region filter.
    pub async fn list(&self) -> Result<Arc<Vec<Region>>, sqlx::Error> {
        if let Some((at, regions)) = self.cache.lock().await.as_ref()
            && at.elapsed() < self.ttl
        {
            return Ok(Arc::clone(regions));
        }

        let Some(pool) = self.stats.pool().await else {
            return Ok(Arc::new(Vec::new()));
        };

        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, label FROM ga_sites WHERE enabled = 1 ORDER BY sort_order, id",
        )
        .fetch_all(&pool)
        .await?;

        let regions: Vec<Region> = rows
            .into_iter()
            .enumerate()
            .map(|(index, (id, label))| Region {
                id,
                label: display_label(id, &label),
                default: index == 0,
            })
            .collect();

        let regions = Arc::new(regions);
        *self.cache.lock().await = Some((Instant::now(), Arc::clone(&regions)));
        Ok(regions)
    }
}

/// `ga_sites.label` is a log-only name and may be blank. A region with no name
/// still has to be filterable, so it is named after its id.
fn display_label(id: i64, label: &str) -> String {
    let label = label.trim();
    if label.is_empty() {
        format!("Region {id}")
    } else {
        label.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_region_predicate_is_empty_unless_a_region_is_asked_for() {
        assert!(region_predicate("i", None).is_empty());

        let predicate = region_predicate("i", Some(3));
        assert!(predicate.starts_with(" AND "));
        assert!(predicate.contains("= 3"), "{predicate}");
        // The master fallback must be in the predicate too, or filtering by the
        // default region would only match node-hosted games.
        assert!(predicate.contains("ga_nodes"), "{predicate}");
        assert!(predicate.contains("ga_sites"), "{predicate}");
    }

    #[test]
    fn the_master_falls_back_to_the_first_enabled_site() {
        let site = site_of("i");
        assert!(site.contains("i.node_id"), "{site}");
        assert!(site.contains("enabled = 1"), "{site}");
        assert!(site.contains("sort_order"), "{site}");
    }

    #[test]
    fn a_blank_site_label_is_named_after_its_id() {
        assert_eq!(display_label(3, "NA West"), "NA West");
        assert_eq!(display_label(3, "  NA West  "), "NA West");
        assert_eq!(display_label(7, "   "), "Region 7");
    }
}
