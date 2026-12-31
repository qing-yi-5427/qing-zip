//! Count decoded BGRA data, long member names and a per-entry allowance.
//! A busy viewport may fill the entire cache. Decide which images can fit
//! *before* decoding, so an evicted row cannot keep triggering more work.
use super::{Arc, ImageUse, RenderImage};
use std::collections::HashMap;

pub(super) const LIMIT: usize = 96;
const BYTES: usize = 12 * 1024 * 1024;
const OVERHEAD: usize = 512;

pub(super) type Tile = Result<Arc<RenderImage>, String>;

pub(super) fn fit(names: &mut Vec<String>, pixels: f32, cursor: Option<&str>) -> ImageUse {
    let dense = pixels <= 176. || names.len() > 80;
    let side = if dense { 176 } else { 192 };
    names.truncate(LIMIT);
    let bytes = |name: &str| side * side * 4 + OVERHEAD + name.len();
    // A deeply nested member can exhaust the byte budget before the tile
    // count reaches LIMIT. Reserve one slot without changing display order.
    let mut reserved = cursor.filter(|n| bytes(n) <= BYTES && names.iter().any(|s| s == *n));
    let mut space = BYTES - reserved.map_or(0, bytes);
    names.retain(|name| {
        if reserved == Some(name.as_str()) {
            reserved = None;
            return true;
        }
        let cost = bytes(name);
        if cost > space {
            return false;
        }
        space -= cost;
        true
    });
    if dense {
        ImageUse::DenseGrid
    } else {
        ImageUse::Grid
    }
}

struct Stored {
    tile: Tile,
    visit: u64,
    cost: usize,
}

impl Stored {
    fn new(name: &str, tile: Tile, visit: u64) -> Self {
        let bytes = match &tile {
            Ok(image) => image.as_bytes(0).map_or(0, |b| b.len()),
            Err(error) => error.len(),
        };
        Self {
            tile,
            visit,
            cost: name.len() + OVERHEAD + bytes,
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    policy: Option<String>,
    visit: u64,
    bytes: usize,
    rows: HashMap<String, Stored>,
}

impl Cache {
    pub(super) fn clear(&mut self, mut discard: impl FnMut(Arc<RenderImage>)) {
        for (_, entry) in self.rows.drain() {
            if let Ok(pixels) = entry.tile {
                discard(pixels);
            }
        }
        self.bytes = 0;
        self.policy = None;
    }

    pub(super) fn hide(&mut self) {
        self.visit = self.visit.wrapping_add(1);
    }

    /// Previously offscreen rows are not painted until they have passed a
    /// fresh review of the source and machine policy.
    pub(super) fn painted(&self, name: &str) -> Option<&Tile> {
        let entry = self.rows.get(name)?;
        (entry.visit == self.visit).then_some(&entry.tile)
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.rows.contains_key(name)
    }

    fn insert(
        &mut self,
        name: String,
        entry: Stored,
        discard: &mut impl FnMut(Arc<RenderImage>),
    ) -> Result<(), String> {
        if self.contains(&name) {
            return Ok(());
        }
        while self.rows.len() >= LIMIT || self.bytes.saturating_add(entry.cost) > BYTES {
            let oldest = self
                .rows
                .iter()
                .filter(|(_, tile)| tile.visit != self.visit)
                .min_by_key(|(_, tile)| tile.visit)
                .map(|(name, _)| name.clone())
                .ok_or("当前视口的缩略图超过缓存上限。")?;
            let removed = self.rows.remove(&oldest).unwrap();
            self.bytes -= removed.cost;
            if let Ok(pixels) = removed.tile {
                discard(pixels);
            }
        }
        self.bytes += entry.cost;
        self.rows.insert(name, entry);
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        policy: String,
        visible: &[String],
        tiles: Vec<(String, Tile)>,
        mut discard: impl FnMut(Arc<RenderImage>),
    ) -> Result<(), String> {
        if self.policy.as_deref() != Some(policy.as_str()) {
            self.clear(&mut discard);
            self.policy = Some(policy);
        }
        self.hide();
        for name in visible {
            if let Some(entry) = self.rows.get_mut(name) {
                entry.visit = self.visit;
            }
        }
        for (name, tile) in tiles {
            if visible.contains(&name) {
                let entry = Stored::new(&name, tile, self.visit);
                self.insert(name, entry, &mut discard)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(range: std::ops::Range<usize>) -> Vec<String> {
        range.map(|index| format!("image-{index}.png")).collect()
    }

    fn placeholders(names: &[String]) -> Vec<(String, Tile)> {
        names
            .iter()
            .map(|name| (name.clone(), Err("invalid image".into())))
            .collect()
    }

    #[test]
    fn dimensions_and_long_paths_fit_before_starting_work() {
        let mut items = names(0..120);
        assert!(fit(&mut items, 240., None) == ImageUse::DenseGrid);
        assert_eq!(items.len(), 96);
        let mut larger = names(0..80);
        assert!(fit(&mut larger, 240., None) == ImageUse::Grid);
        assert_eq!(larger.len(), 80);
        let mut long = vec!["路径".repeat(10_000); 96];
        fit(&mut long, 176., None);
        assert!(long.len() < LIMIT);
        assert!(
            long.iter()
                .map(|n| n.len() + OVERHEAD + 176 * 176 * 4)
                .sum::<usize>()
                <= BYTES
        );
    }

    #[test]
    fn byte_limit_reserves_the_cursor_without_reordering_other_names() {
        let mut paths = (0..96)
            .map(|i| format!("{}/img-{i}.png", "目录".repeat(2500)))
            .collect::<Vec<_>>();
        let focus = paths.last().unwrap().clone();
        let mut ordinary = paths.clone();
        fit(&mut ordinary, 176., None);
        assert!(!ordinary.contains(&focus));
        fit(&mut paths, 176., Some(&focus));
        assert_eq!(paths.last(), Some(&focus));
        assert_eq!(&paths[..paths.len() - 1], &ordinary[..paths.len() - 1]);
        assert!(
            paths
                .iter()
                .map(|n| n.len() + OVERHEAD + 176 * 176 * 4)
                .sum::<usize>()
                <= BYTES
        );
    }

    #[test]
    fn dense_grid_accepts_exactly_96_tiles_and_12_mib_then_stops() {
        assert_eq!((LIMIT, BYTES), (96, 12 * 1024 * 1024));
        // Account for the full decoded frame using its byte count, without
        // allocating image buffers or requiring a GPU in this test.
        let pixels = 176 * 176 * 4;
        let prefix = "x".repeat(BYTES / LIMIT - pixels - OVERHEAD - "00.png".len());
        let mut items: Vec<_> = (0..LIMIT).map(|i| format!("{prefix}{i:02}.png")).collect();
        let mut cache = Cache::default();
        for name in &items {
            let entry = Stored {
                tile: Err("fixture".into()),
                visit: cache.visit,
                cost: pixels + OVERHEAD + name.len(),
            };
            cache.insert(name.clone(), entry, &mut drop).unwrap();
        }
        assert_eq!((cache.rows.len(), cache.bytes), (LIMIT, BYTES));
        let extra = Stored::new("extra.png", Err("fixture".into()), cache.visit);
        assert!(cache.insert("extra.png".into(), extra, &mut drop).is_err());
        assert!(items.iter().all(|name| cache.painted(name).is_some()));

        items.push("extra.png".into());
        fit(&mut items, 176., None);
        assert_eq!(items.len(), LIMIT);
        assert_ne!(items.last().unwrap(), "extra.png");
        items.last_mut().unwrap().push('x');
        fit(&mut items, 176., None);
        assert_eq!(items.len(), LIMIT - 1);
    }

    #[test]
    fn rechecking_interrupts_an_inflight_gallery_and_covers_cached_rows() {
        use super::super::Gallery;
        use std::sync::atomic::{AtomicBool, Ordering};

        let stop = Arc::new(AtomicBool::new(false));
        let items = names(0..2);
        let mut gallery = Gallery {
            enabled: true,
            pending: true,
            cancel: Some(stop.clone()),
            visible: items.clone(),
            ..Default::default()
        };
        gallery
            .cache
            .publish("before".into(), &items, placeholders(&items), drop)
            .unwrap();
        assert_eq!(gallery.error(&items[0]), Some("invalid image"));
        let pending_epoch = gallery.epoch;
        gallery.recheck();
        assert!(stop.load(Ordering::Acquire));
        assert_ne!(pending_epoch, gallery.epoch);
        assert!(gallery.cancel.is_none() && gallery.accepted.is_none() && gallery.verify);
        assert!(gallery.cache.contains(&items[0]));
        assert!(items.iter().all(|name| gallery.error(name).is_none()));
        gallery
            .cache
            .publish("after".into(), &items, Vec::new(), drop)
            .unwrap();
        assert!(gallery.cache.rows.is_empty());
        assert_eq!(gallery.cache.bytes, 0);
    }

    #[test]
    fn old_policy_and_unreviewed_rows_are_not_painted() {
        let mut cache = Cache::default();
        let items = names(0..3);
        cache
            .publish("one".into(), &items, placeholders(&items), drop)
            .unwrap();
        assert!(cache.painted(&items[0]).is_some());
        cache
            .publish("one".into(), &items[1..], vec![], drop)
            .unwrap();
        assert!(cache.contains(&items[0]));
        assert!(cache.painted(&items[0]).is_none());
        cache.hide();
        assert!(cache.painted(&items[1]).is_none());
        cache.publish("two".into(), &items, vec![], drop).unwrap();
        assert!(cache.rows.is_empty());
        assert_eq!(cache.bytes, 0);
    }

    #[test]
    fn overlapping_ranges_keep_the_current_view_and_evict_old_images() {
        let mut cache = Cache::default();
        for start in [0, 12, 80, 240] {
            let items = names(start..start + LIMIT);
            cache
                .publish("one".into(), &items, placeholders(&items), drop)
                .unwrap();
            assert_eq!(cache.rows.len(), LIMIT);
            assert!(items.iter().all(|name| cache.painted(name).is_some()));
        }
    }

    #[test]
    fn pixel_budget_evicts_old_rows_before_count_limit() {
        let mut cache = Cache::default();
        for name in names(0..90) {
            cache.hide();
            let entry = Stored {
                tile: Err("fixture".into()),
                visit: cache.visit,
                cost: 192 * 192 * 4 + OVERHEAD,
            };
            cache.insert(name, entry, &mut drop).unwrap();
            assert!(cache.bytes <= BYTES);
        }
        assert!(cache.rows.len() < 90);
        assert!(cache.contains("image-89.png"));
        assert!(!cache.contains("image-0.png"));
    }
}
