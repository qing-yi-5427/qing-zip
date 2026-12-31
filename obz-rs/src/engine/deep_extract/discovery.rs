//! Bounded child discovery. Keep one cursor per interrupted, already decoded
//! tree. The session's verified recovery snapshot covers these paths. No live
//! directory enumeration or decoder invocation is needed to resume a cursor.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Deferred(VecDeque<Scan>);

struct Scan {
    parent: usize,
    tree: PathBuf,
    paths: Vec<PathBuf>,
    offset: usize,
    companions: HashSet<PathBuf>,
    wrapper: bool,
}

impl Scan {
    fn remaining(&self) -> u64 {
        (self.paths.len() - self.offset) as u64
    }

    fn name(&self, path: &Path) -> Result<String, String> {
        Ok(path
            .strip_prefix(&self.tree)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned())
    }
}

impl Session {
    pub(super) fn discover(
        &mut self,
        parent: usize,
        tree: PathBuf,
        entries: &[Entry],
        selected: &Selection<'_>,
        ctl: &JobControl,
    ) -> Result<(), String> {
        let mut paths = Vec::new();
        for entry in entries {
            ctl.check()?;
            if !entry.is_dir && selected.contains(&entry.name) {
                paths.push(tree.join(validate_name(&entry.name)?));
            }
        }
        paths.sort_by_key(|path| !crate::deep_volume_plan::first_probe(&ordinary_name(path)));
        // A sole file can be an archive-only wrapper only when every explicit
        // directory contains that file. A separate empty directory must survive.
        let mut wrapper = paths.len() == 1;
        if wrapper {
            for entry in entries
                .iter()
                .filter(|e| e.is_dir && selected.contains(&e.name))
            {
                ctl.check()?;
                if !paths[0].starts_with(tree.join(validate_name(&entry.name)?)) {
                    wrapper = false;
                    break;
                }
            }
        }
        let mut scan = Scan {
            parent,
            tree,
            paths,
            wrapper,
            offset: 0,
            companions: HashSet::new(),
        };
        self.scan_page(&mut scan, ctl)?;
        if scan.remaining() != 0 {
            self.deferred.0.push_back(scan);
        }
        Ok(())
    }

    // Commit the next group only after it has been inspected successfully.
    // A cancelled page cannot strand a missing-volume key or duplicate nodes.
    fn scan_page(&mut self, scan: &mut Scan, ctl: &JobControl) -> Result<(), String> {
        let tree = string(&scan.tree)?;
        let mut found = Vec::<(Candidate, Source)>::new();
        let mut companions = HashSet::new();
        let mut missing = HashSet::new();
        let mut retained = Vec::new();
        let mut next = scan.offset;
        while let Some(path) = scan.paths.get(next) {
            ctl.check()?;
            // Permit one real pending node that explains the overflow. Leave
            // every subsequent file untouched until the user raises the cap.
            if self.plan.nodes.len() + found.len() > self.plan.limits.archives {
                break;
            }
            next += 1;
            let mut companion = scan.companions.contains(path) || companions.contains(path);
            if let crate::deep_volume_plan::Member::Later {
                family,
                expected,
                first,
            } = volume_member(path, &scan.paths)
            {
                if first.is_none() {
                    let key = missing_volume_key(path, &family);
                    if !self.sources.contains_key(&key) && missing.insert(key.clone()) {
                        found.push((
                            Candidate {
                                source: key,
                                name: scan.name(path)?,
                            },
                            Source {
                                path: path.clone(),
                                parts: vec![],
                                kind: Kind::MissingFirst(expected),
                            },
                        ));
                    }
                    continue;
                }
                companion = true;
            }
            // Each committed page permanently advances its cursor. Do not
            // also keep a session-wide copy of every ordinary file path.
            let kind = sniff(path)?;
            if companion {
                // A parent's selection, review token and credential never
                // apply to a sibling during initial or resumed discovery.
                let opts = EngineOptions {
                    control: Some(ctl.clone()),
                    codepage: self.options.codepage,
                    ..Default::default()
                };
                if kind.is_none() || !standalone_archive(path, &opts) {
                    retained.push(format!(
                        "{} → {}",
                        self.locator(scan.parent).join(" → "),
                        scan.name(path)?
                    ));
                    continue;
                }
            }
            if let Some(kind) = kind {
                companions.extend(family(path, &scan.paths).into_iter().filter(|p| p != path));
                // Only this exact file has been identified. Inferred siblings
                // cannot authorize pruning or collapsing a wrapper.
                found.push((
                    Candidate {
                        source: source_key(path),
                        name: scan.name(path)?,
                    },
                    Source {
                        path: path.clone(),
                        parts: vec![path.clone()],
                        kind,
                    },
                ));
            }
        }
        ctl.check()?;
        let pure = scan.wrapper
            && found.len() == 1
            && crate::deep_volume_plan::contains_only_confirmed(&scan.paths, |p| {
                found[0].1.parts.contains(p)
            });
        let candidates = found
            .into_iter()
            .map(|(candidate, source)| {
                self.sources.insert(candidate.source.clone(), source);
                candidate
            })
            .collect();
        self.retained_matching_files.extend(retained);
        scan.companions.extend(companions);
        scan.offset = next;
        self.plan.decoded(scan.parent, tree, candidates, pure);
        if scan.remaining() != 0 {
            self.plan.nodes[scan.parent].state = State::Discovering;
        }
        Ok(())
    }

    pub(super) fn deferred_files(&self) -> u64 {
        self.deferred.0.iter().map(Scan::remaining).sum()
    }

    pub(super) fn resume_discovery(&mut self, ctl: &JobControl) -> Result<bool, String> {
        let mut advanced = false;
        while !self.deferred.0.is_empty() {
            ctl.check()?;
            if self.plan.nodes.len() > self.plan.limits.archives {
                // Other pending siblings must not release the held parents.
                // A caller may explicitly keep the overflow member and move
                // on without increasing the limit. Keep every tail intact.
                if self
                    .plan
                    .nodes
                    .iter()
                    .skip(self.plan.limits.archives)
                    .any(|n| matches!(n.state, State::Pending(_)))
                {
                    return Ok(advanced);
                }
                for scan in self.deferred.0.drain(..) {
                    self.plan.undiscovered_sources += scan.remaining();
                    let node = &mut self.plan.nodes[scan.parent];
                    node.unscanned = true;
                    node.state = State::Waiting;
                }
                return Ok(true);
            }
            let mut scan = self.deferred.0.pop_front().unwrap();
            let result = self.scan_page(&mut scan, ctl);
            if scan.remaining() != 0 {
                self.deferred.0.push_front(scan);
            }
            result?;
            advanced = true;
        }
        Ok(advanced)
    }
}
