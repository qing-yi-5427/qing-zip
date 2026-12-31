//! The table owns only row indexes and changed names. Build the full export
//! request and compare refreshed inventories on the worker.
use super::*;
use std::collections::{BTreeSet, HashMap};

const LIMIT: usize = 4096;
const TOO_MANY: &str = "一次最多导出 4096 个数据流。";

#[derive(Clone)]
pub(super) struct Plan {
    pub inventory: Arc<file_workspace::StreamInventory>,
    pub selected: BTreeSet<usize>,
    overrides: HashMap<usize, String>,
}

impl Plan {
    pub fn new(data: file_workspace::StreamInventory) -> Self {
        Self {
            inventory: Arc::new(data),
            selected: BTreeSet::new(),
            overrides: HashMap::new(),
        }
    }

    pub fn same_inventory(&self, data: &file_workspace::StreamInventory) -> bool {
        !data.revision.is_empty()
            && self.inventory.revision == data.revision
            && self.inventory.path == data.path
            && self.inventory.streams == data.streams
    }

    pub fn has_customization(&self) -> bool {
        !self.selected.is_empty() || !self.overrides.is_empty()
    }

    pub fn count(&self) -> usize {
        self.inventory.streams.len()
    }

    pub fn all_selected(&self) -> bool {
        !self.selected.is_empty() && self.selected.len() == self.count()
    }

    pub fn select_all(&mut self, selected: bool) -> Result<(), &'static str> {
        let count = self.count();
        if !selected {
            self.selected.clear();
        } else if count > LIMIT {
            return Err(TOO_MANY);
        } else {
            self.selected.extend(0..count);
        }
        Ok(())
    }

    pub fn toggle(&mut self, index: usize) -> Result<(), &'static str> {
        if index < self.count() && !self.selected.remove(&index) {
            if self.selected.len() >= LIMIT {
                return Err(TOO_MANY);
            }
            self.selected.insert(index);
        }
        Ok(())
    }

    pub fn output_name(&self, index: usize) -> &str {
        self.overrides
            .get(&index)
            .map(String::as_str)
            .unwrap_or(&self.inventory.streams[index].export_name)
    }

    pub fn rename(&mut self, index: usize, value: String) {
        if let Some(entry) = self.inventory.streams.get(index) {
            if value == entry.export_name {
                self.overrides.remove(&index);
            } else {
                self.overrides.insert(index, value);
            }
        }
    }

    pub fn prepare(&self, folder: &str) -> Result<(Request, Vec<String>), String> {
        let maps = self
            .selected
            .iter()
            .map(|&i| (i, self.output_name(i).to_owned()))
            .collect::<Vec<_>>();
        let request = workspace::export_streams(&self.inventory, folder, &maps)?;
        Ok((request, maps.into_iter().map(|(_, name)| name).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::{LIMIT, Plan, file_workspace};

    fn inventory(count: usize) -> file_workspace::StreamInventory {
        file_workspace::StreamInventory {
            path: "memory-source".into(),
            revision: "state-one".into(),
            streams: (0..count)
                .map(|i| file_workspace::StreamInfo {
                    name: format!("chunk-{i}"),
                    size: i as u64,
                    allocated_size: i as u64 * 4096,
                    export_name: format!("note-{i}.txt"),
                })
                .collect(),
        }
    }

    #[test]
    fn partial_selection_selects_all_and_keeps_assigned_names_across_failures() {
        let mut plan = Plan::new(inventory(129));
        plan.toggle(4).unwrap();
        plan.rename(4, "NOTE-1.TXT".into());
        assert!(!plan.all_selected());
        plan.select_all(!plan.all_selected()).unwrap();
        assert!(plan.all_selected());
        assert_eq!(plan.selected.len(), 129);
        assert!(plan.prepare("memory-output").is_err());
        plan.toggle(4).unwrap();
        plan.toggle(4).unwrap();
        assert_eq!(plan.output_name(4), "NOTE-1.TXT");
        plan.rename(4, "custom".into());
        let (request, names) = plan.prepare("memory-output").unwrap();
        assert_eq!(request.stream_exports.len(), 129);
        assert_eq!(names[4], "custom");
        plan.select_all(!plan.all_selected()).unwrap();
        assert!(plan.selected.is_empty());
        assert!(plan.has_customization());
    }

    #[test]
    fn changed_or_reordered_inventory_cannot_reuse_old_row_numbers() {
        let plan = Plan::new(inventory(2));
        let mut next = inventory(2);
        assert!(plan.same_inventory(&next));
        next.streams.swap(0, 1);
        assert!(!plan.same_inventory(&next));
        next.streams.swap(0, 1);
        next.streams[0].allocated_size += 1;
        assert!(!plan.same_inventory(&next));
        let mut next = inventory(2);
        next.revision = "replacement".into();
        assert!(!plan.same_inventory(&next));
        next.revision.clear();
        assert!(!plan.same_inventory(&next));
    }

    #[test]
    fn empty_and_over_limit_tables_never_turn_into_an_invalid_selection() {
        let mut empty = Plan::new(inventory(0));
        empty.toggle(100).unwrap();
        empty.select_all(true).unwrap();
        assert!(!empty.all_selected());
        assert!(empty.prepare("memory-output").is_err());
        let mut full = Plan::new(inventory(LIMIT + 1));
        full.toggle(1).unwrap();
        assert!(full.select_all(true).is_err());
        assert_eq!(full.selected.len(), 1);
    }
}
