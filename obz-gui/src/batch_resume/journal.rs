use super::*;

pub(super) fn has_marker(bytes: &[u8]) -> bool {
    bytes.starts_with(br#"{"version":2,"#) || bytes.starts_with(br#"{"version":6,"#)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub status: Status,
    pub has_output: bool,
}

#[derive(Deserialize, Serialize)]
pub struct Admission {
    pub index: usize,
    pub previous: Option<Finished>,
}

pub(super) struct Journal {
    root: PathBuf,
    writer: Option<File>,
    _lease: File,
    revision: String,
    plan: BatchPlan,
    last: Option<usize>,
}

fn next_pending(plan: &BatchPlan, last: Option<usize>) -> Option<usize> {
    plan.entries
        .iter()
        .enumerate()
        .skip(last.map_or(0, |last| last + 1))
        .find_map(|(index, entry)| (entry.status == Status::Pending).then_some(index))
}

fn validate(plan: &BatchPlan, last: Option<usize>, admission: &Admission) -> bool {
    next_pending(plan, last) == Some(admission.index)
        && match (last, admission.previous) {
            (Some(_), Some(finished)) => finished.status != Status::Pending,
            (None, None) => true,
            _ => false,
        }
}

fn apply(plan: &mut BatchPlan, last: &mut Option<usize>, admission: Admission) {
    if let (Some(previous), Some(finished)) = (*last, admission.previous) {
        plan.entries[previous].status = finished.status;
        plan.entries[previous].has_output = finished.has_output;
    }
    // Admission proves the archive may have reached the engine. Until a later
    // record establishes an outcome it must never be presented as unstarted.
    plan.entries[admission.index].status = Status::Interrupted;
    *last = Some(admission.index);
}

// One deep engine session owns all source roots, including later parts of
// a volume set. The entire group must be admitted durably in a single step.
const ALL_DEEP: &[u8] = br#"{"allDeep":true}"#;

fn can_admit_deep(plan: &BatchPlan, last: Option<usize>) -> bool {
    plan.mode == BatchMode::Deep && last.is_none() && next_pending(plan, None).is_some()
}

fn apply_deep(plan: &mut BatchPlan, last: &mut Option<usize>) {
    for (index, entry) in plan.entries.iter_mut().enumerate() {
        if entry.status == Status::Pending {
            entry.status = Status::Interrupted;
            *last = Some(index);
        }
    }
}

pub(super) fn decode(bytes: &[u8]) -> Option<SavedBatch> {
    let mut lines = bytes.strip_suffix(b"\n")?.split(|byte| *byte == b'\n');
    let mut record: SavedBatch = serde_json::from_slice(lines.next()?).ok()?;
    if record.version != record.plan.mode.version(true)
        || record.revision.is_empty()
        || next_pending(&record.plan, None).is_none()
        || !Path::new(&record.plan.destination).is_absolute()
        || record.plan.entries.iter().any(|entry| {
            !Path::new(&entry.path).is_absolute() || !Path::new(&entry.dest).is_absolute()
        })
    {
        return None;
    }
    let mut last = None;
    for line in lines {
        if line == ALL_DEEP {
            if !can_admit_deep(&record.plan, last) {
                return None;
            }
            apply_deep(&mut record.plan, &mut last);
            continue;
        }
        let admission = serde_json::from_slice(line).ok()?;
        if !validate(&record.plan, last, &admission) {
            return None;
        }
        apply(&mut record.plan, &mut last, admission);
    }
    Some(record)
}

impl Journal {
    pub(super) fn begin(
        root: &Path,
        plan: Option<BatchPlan>,
        revision: Option<&str>,
    ) -> Result<Option<(Self, SavedBatch)>, String> {
        let lease = lock(root)?;
        let plan = match (plan, revision, read(root)?) {
            (Some(plan), None, Record::Missing) => plan.normalize()?,
            (None, Some(revision), Record::Ready(record) | Record::Running(record))
                if record.revision == revision && next_pending(&record.plan, None).is_some() =>
            {
                record.plan
            }
            (None, Some(_), Record::Missing | Record::Ready(_) | Record::Running(_)) => {
                return Ok(None)
            }
            _ => return Err("当前待继续记录已存在或无法使用。".into()),
        };
        let record = SavedBatch {
            version: plan.mode.version(true),
            revision: new_revision()?,
            plan,
        };
        let writer = persist(root, &record, true)?;
        let active = Self {
            root: root.to_path_buf(),
            _lease: lease,
            writer: Some(writer),
            revision: record.revision.clone(),
            plan: record.plan.clone(),
            last: None,
        };
        Ok(Some((active, record)))
    }

    pub(super) fn owns(&self, revision: Option<&str>) -> bool {
        revision == Some(self.revision.as_str())
    }

    pub(super) fn admit(&mut self, admission: Admission) -> Result<(), String> {
        if !validate(&self.plan, self.last, &admission) {
            return Err("批量项目顺序与续跑记录不一致。".into());
        }
        let mut encoded = serde_json::to_vec(&admission).map_err(|e| e.to_string())?;
        encoded.push(b'\n');
        let writer = self.writer.as_mut().ok_or("当前批量续跑记录已停止。")?;
        writer
            .write_all(&encoded)
            .and_then(|_| writer.sync_data())
            .map_err(|e| e.to_string())?;
        apply(&mut self.plan, &mut self.last, admission);
        Ok(())
    }

    pub(super) fn admit_deep(&mut self) -> Result<(), String> {
        if !can_admit_deep(&self.plan, self.last) {
            return Err("这条记录不能作为整组深度解压开始。".into());
        }
        let writer = self.writer.as_mut().ok_or("当前批量续跑记录已停止。")?;
        writer
            .write_all(ALL_DEEP)
            .and_then(|_| writer.write_all(b"\n"))
            .and_then(|_| writer.sync_data())
            .map_err(|e| e.to_string())?;
        apply_deep(&mut self.plan, &mut self.last);
        Ok(())
    }

    pub(super) fn seal(&mut self, plan: BatchPlan) -> Result<SavedBatch, String> {
        if plan.mode != self.plan.mode
            || plan.destination != self.plan.destination
            || plan.overwrite != self.plan.overwrite
            || plan.entries.len() != self.plan.entries.len()
            || plan
                .entries
                .iter()
                .zip(&self.plan.entries)
                .any(|(left, right)| left.path != right.path || left.dest != right.dest)
        {
            return Err("当前批量项目与续跑记录的来源或目标不一致。".into());
        }
        // Windows replacement requires releasing this file handle, but the
        // record lease still excludes another instance until the swap ends.
        self.writer.take();
        save_stopped(&self.root, plan)
    }

    pub(super) fn finish(mut self) -> Result<(), String> {
        // A seal attempt releases the writer even if replacing the old log
        // fails. Never treat that old log as an acknowledged completion.
        if self.writer.take().is_none() {
            return Err("续跑记录已经停止，请重新读取。".into());
        }
        // Keep the cross-process lease through the final read and removal.
        check_completion(&self.plan, &self.revision, read(&self.root)?)?;
        fs::remove_file(self.root.join(RECORD)).map_err(|e| e.to_string())
    }
}

fn check_completion(plan: &BatchPlan, revision: &str, current: Record) -> Result<(), String> {
    if next_pending(plan, None).is_some() {
        return Err("仍有未开始的批量项目。".into());
    }
    match current {
        Record::Running(record) if record.revision == revision && record.plan == *plan => Ok(()),
        _ => Err("续跑记录已变化，请重新读取。".into()),
    }
}

#[cfg(test)]
mod retention;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_admission_write_preserves_the_unstarted_entries() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let plan: BatchPlan = serde_json::from_value(serde_json::json!({
            "destination": "out",
            "overwrite": "overwrite",
            "entries": [
                {"path":"first.zip","dest":"out/1-first","status":"pending","hasOutput":false},
                {"path":"second.zip","dest":"out/2-second","status":"pending","hasOutput":false},
            ],
        }))
        .unwrap();
        let (mut journal, _) = Journal::begin(root, Some(plan), None).unwrap().unwrap();
        let path = root.join(RECORD);
        let before = fs::read(&path).unwrap();
        journal.writer = Some(File::open(&path).unwrap());
        assert!(journal
            .admit(Admission {
                index: 0,
                previous: None
            })
            .is_err());
        assert!(journal
            .plan
            .entries
            .iter()
            .all(|entry| entry.status == Status::Pending));
        drop(journal);
        assert_eq!(fs::read(&path).unwrap(), before);
        let BatchResumeState::Ready { record } = load(root).unwrap() else {
            panic!("missing log");
        };
        assert!(record
            .plan
            .entries
            .iter()
            .all(|entry| entry.status == Status::Pending));
    }
}
