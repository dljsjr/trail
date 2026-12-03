//! Clones of one entity's history that write and sync in any order, as spec
//! 11 and 12 say, with causality taken from their commits (spec 12.1, 12.2).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use proptest::prelude::*;
use trail_conflict_detect::detect;
use trail_id::{EntityId, OpId};
use trail_jcs::canonicalize;
use trail_log::Log;
use trail_op::{OpKind, Record, Source};
use trail_opindex::{Causality, NotIntroduced};
use trail_payload::{ConflictKind, Part, PartValue, Payload, Target};
use trail_projection::{OpenConflict, Projection, project};

use crate::scene::{Scene, id, operation, payload};

const HOSTS: usize = 3;
const HUBS: usize = 2;
const CLONES: usize = HOSTS + HUBS;

/// One thing that happens.
#[derive(Debug, Clone)]
pub enum Step {
    Write { host: usize, choice: u8 },
    Sync { host: usize, hub: usize },
}

pub fn writes() -> impl Strategy<Value = Step> {
    (0..HOSTS, any::<u8>()).prop_map(|(host, choice)| Step::Write { host, choice })
}

pub fn syncs() -> impl Strategy<Value = Step> {
    (0..HOSTS, 0..HUBS).prop_map(|(host, hub)| Step::Sync { host, hub })
}

pub fn history(steps: usize) -> impl Strategy<Value = Vec<Step>> {
    proptest::collection::vec(prop_oneof![2 => writes(), 1 => syncs()], 0..steps)
}

/// What values the writes of a simulation give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Values {
    /// Any of a few, so that a write often returns a part to a value that it
    /// held earlier.
    Any,
    /// Values that grow with the part's history, so that no write returns a
    /// part to a value that it held earlier, while concurrent writes still
    /// agree or differ.
    New,
}

#[derive(Clone)]
struct Commit {
    parents: Vec<usize>,
    ops: BTreeSet<OpId>,
    /// This commit and its ancestors.
    reaches: BTreeSet<usize>,
}

#[derive(Clone)]
pub struct Sim {
    values: Values,
    entity: EntityId,
    records: HashMap<OpId, Record>,
    commits: Vec<Commit>,
    /// The tips of the hosts, then of the hubs.
    tips: [usize; CLONES],
    pub seen: Seen,
}

/// What the merges of a simulation appended, to show that its checks mean
/// something.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen {
    pub conflicts: usize,
    pub with_three_sides_or_more: usize,
    pub value_resolves: usize,
    pub stale_closings: usize,
}

/// The causal order of spec 12.2 within the histories of two tips.
struct Order<'a> {
    sim: &'a Sim,
    reachable: BTreeSet<usize>,
}

impl Order<'_> {
    fn introducers(&self, record: &Record) -> Result<Vec<usize>, NotIntroduced> {
        let holds = |commit: usize| self.sim.commits[commit].ops.contains(&record.id());
        let introducers: Vec<usize> = self
            .reachable
            .iter()
            .copied()
            .filter(|&c| holds(c) && !self.sim.commits[c].parents.iter().any(|&p| holds(p)))
            .collect();
        if introducers.is_empty() {
            return Err(NotIntroduced(record.id()));
        }
        Ok(introducers)
    }
}

impl Causality for Order<'_> {
    fn precedes(&self, a: &Record, b: &Record) -> Result<bool, NotIntroduced> {
        let of_a = self.introducers(a)?;
        let log_order = |r: &Record| (r.lamport(), r.id());
        Ok(self.introducers(b)?.iter().all(|&of_b| {
            of_a.iter().any(|&of_a| {
                if of_a == of_b {
                    log_order(a) < log_order(b)
                } else {
                    self.sim.commits[of_b].reaches.contains(&of_a)
                }
            })
        }))
    }
}

impl Sim {
    pub fn new(values: Values) -> Self {
        let scene = Scene::new();
        let create = scene.records[0].clone();
        let first = Commit {
            parents: Vec::new(),
            ops: BTreeSet::from([create.id()]),
            reaches: BTreeSet::from([0]),
        };
        Sim {
            values,
            entity: scene.entity(),
            records: HashMap::from([(create.id(), create)]),
            commits: vec![first],
            tips: [0; CLONES],
            seen: Seen::default(),
        }
    }

    pub fn run(&mut self, steps: &[Step]) {
        for step in steps {
            match *step {
                Step::Write { host, choice } => self.write(host, choice),
                Step::Sync { host, hub } => self.sync(host, HOSTS + hub),
            }
        }
    }

    /// Syncs until every clone has the same commit.
    pub fn converge(&mut self) {
        for _ in 0..4 {
            for host in 0..HOSTS {
                self.sync(host, HOSTS);
            }
            for hub in HOSTS + 1..CLONES {
                self.sync(0, hub);
                self.sync(0, HOSTS);
            }
            for host in 0..HOSTS {
                self.sync(host, HOSTS);
            }
            if self.tips.iter().all(|&tip| tip == self.tips[0]) {
                return;
            }
        }
        panic!("the clones didn't converge");
    }

    fn log(&self, ops: &BTreeSet<OpId>) -> Log {
        let records = ops.iter().map(|id| self.records[id].clone());
        Log::new(&"task".parse().unwrap(), records).unwrap()
    }

    fn commit(&mut self, parents: Vec<usize>, ops: BTreeSet<OpId>) -> usize {
        let new = self.commits.len();
        let mut reaches = BTreeSet::from([new]);
        for &parent in &parents {
            reaches.extend(&self.commits[parent].reaches);
        }
        self.commits.push(Commit {
            parents,
            ops,
            reaches,
        });
        new
    }

    /// A write that names the open conflicts on the part it sets (spec 12.7
    /// rule 1), or closes those of one part without a value (rule 4).
    fn write(&mut self, host: usize, choice: u8) {
        let tip = self.tips[host];
        let log = self.log(&self.commits[tip].ops);
        let open = project(&log).open_conflicts;
        let (kind, chosen) = (choice % 8, choice / 16);
        let relation = format!("relation:related:{}", id(7));
        let part = match kind {
            // A relation is held or not, so it can only return to a value.
            5 if self.values == Values::Any => relation,
            0..=2 | 5 => "field:status".to_owned(),
            3 => "field:estimate".to_owned(),
            4 => "body".to_owned(),
            6 => "placement".to_owned(),
            _ => match open.first() {
                Some(first) => first.conflict.targets[0].part.to_string(),
                None => return,
            },
        };
        let target = Target {
            entity: self.entity,
            part: part.parse().unwrap(),
        };
        // How often the writer has seen the part set: it only grows.
        let depth = log
            .entries()
            .iter()
            .filter(|entry| {
                entry
                    .understood()
                    .is_some_and(|(_, payload)| payload.value_for(&target.part).is_some())
            })
            .count();
        let text = |values: &[&str]| match self.values {
            Values::Any => values[usize::from(chosen) % values.len()].to_owned(),
            Values::New => format!("v{depth}-{}", chosen % 2),
        };
        let (kind, json) = match kind {
            _ if part.starts_with("relation:") => {
                let kinds = [OpKind::AddRelation, OpKind::RemoveRelation];
                let json = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(7));
                (kinds[usize::from(chosen % 2)].clone(), json)
            }
            0..=2 | 5 => {
                let value = text(&["todo", "doing", "done"]);
                let json = format!(r#"{{"field":"status","value":"{value}"}}"#);
                (OpKind::SetField, json)
            }
            3 => {
                let value = match self.values {
                    Values::Any => ["null", "1", "1.0", "2"][usize::from(chosen % 4)].to_owned(),
                    Values::New => (depth * 2 + usize::from(chosen % 2)).to_string(),
                };
                let json = format!(r#"{{"field":"estimate","value":{value}}}"#);
                (OpKind::SetField, json)
            }
            4 => {
                let json = format!(r#"{{"body":"{}"}}"#, text(&["", "a", "b"]));
                (OpKind::SetBody, json)
            }
            6 => {
                let json = format!(
                    r#"{{"placement":{{"kind":"{}","parent":null,"project":"{}"}}}}"#,
                    text(&["TASK", "BUG", "SPIKE"]),
                    id(1)
                );
                (OpKind::Move, json)
            }
            _ => {
                let json = format!(
                    r#"{{"parents":[],"targets":[{{"entity":"{}","part":"{part}"}}]}}"#,
                    self.entity
                );
                (OpKind::Resolve, json)
            }
        };
        let target = Target {
            entity: self.entity,
            part: part.parse().unwrap(),
        };
        let lamport = log.entries().last().unwrap().record().lamport() + 1;
        let mut operation = operation(Some(self.entity), kind, lamport, &json);
        operation.resolves = open
            .iter()
            .filter(|open| open.conflict.targets == [target.clone()])
            .map(|open| open.id)
            .collect();
        operation.resolves.sort();
        let record = operation.encode().unwrap();
        let mut ops = self.commits[tip].ops.clone();
        ops.insert(record.id());
        self.records.insert(record.id(), record);
        self.tips[host] = self.commit(vec![tip], ops);
    }

    /// A sync: `host` integrates the tip of `hub` (spec 11.1) and pushes.
    fn sync(&mut self, host: usize, hub: usize) {
        let (ours, theirs) = (self.tips[host], self.tips[hub]);
        let new = if self.commits[ours].reaches.contains(&theirs) {
            ours
        } else if self.commits[theirs].reaches.contains(&ours) {
            theirs
        } else {
            self.merge(ours, theirs)
        };
        self.tips[host] = new;
        self.tips[hub] = new;
    }

    fn merge(&mut self, ours: usize, theirs: usize) -> usize {
        let (a, b) = (&self.commits[ours].ops, &self.commits[theirs].ops);
        let mut united: BTreeSet<OpId> = a | b;
        let added = [a - b, b - a];
        let log = self.log(&united);
        let order = Order {
            sim: self,
            reachable: &self.commits[ours].reaches | &self.commits[theirs].reaches,
        };
        let appended = detect(&log, [&added[0], &added[1]], &order).unwrap();
        let swapped = detect(&log, [&added[1], &added[0]], &order).unwrap();
        assert_eq!(appended, swapped, "the sides of a merge have no order");
        for record in appended {
            self.count(&record);
            united.insert(record.id());
            self.records.insert(record.id(), record);
        }
        self.commit(vec![ours, theirs], united)
    }

    fn count(&mut self, record: &Record) {
        match payload(record) {
            Payload::Conflict(conflict) => {
                self.seen.conflicts += 1;
                self.seen.with_three_sides_or_more += usize::from(conflict.parents.len() > 2);
            }
            Payload::Resolve(_) => {
                self.seen.stale_closings += usize::from(!record.resolves().is_empty());
                let sets = payload(record).assignment().is_some();
                self.seen.value_resolves += usize::from(sets);
            }
            other => panic!("a merge doesn't append {other:?}"),
        }
    }

    /// The projection of the commit that every clone holds.
    pub fn converged(&self) -> Projection {
        project(&self.log(&self.commits[self.tips[0]].ops))
    }

    /// What spec 12.4 says of each part that some operation sets, worked out
    /// from the whole converged history.
    pub fn judged(&self) -> BTreeMap<Part, Judged> {
        let tip = self.tips[0];
        let log = self.log(&self.commits[tip].ops);
        let order = Order {
            sim: self,
            reachable: self.commits[tip].reaches.clone(),
        };
        let precedes = |a: &Record, b: &Record| order.precedes(a, b).unwrap();
        let parts: BTreeSet<Part> = log
            .entries()
            .iter()
            .filter_map(|entry| Some(entry.understood()?.1.assignment()?.part()))
            .collect();
        parts
            .into_iter()
            .map(|part| {
                let on: Vec<(&Record, PartValue)> = log
                    .entries()
                    .iter()
                    .filter_map(|entry| {
                        let value = entry.understood()?.1.value_for(&part)?;
                        Some((entry.record(), value))
                    })
                    .collect();
                let heads: Vec<&(&Record, PartValue)> = on
                    .iter()
                    .filter(|(a, _)| !on.iter().any(|(b, _)| precedes(a, b)))
                    .collect();
                let clean = |value: &PartValue| Judged::Clean {
                    value: value.clone(),
                };
                let judged = if let [(_, value)] = heads.as_slice() {
                    clean(value)
                } else {
                    let (base_record, base) = on
                        .iter()
                        .rev()
                        .find(|(x, _)| heads.iter().all(|(head, _)| precedes(x, head)))
                        .expect("the create precedes every head");
                    let mut sides = Vec::new();
                    for (_, value) in &heads {
                        if value != base && !sides.contains(value) {
                            sides.push(value.clone());
                        }
                    }
                    match sides.as_slice() {
                        [] => clean(base),
                        [side] => clean(side),
                        _ => Judged::Conflicted {
                            heads: heads.iter().map(|(r, _)| r.id()).collect(),
                            base: base_record.id(),
                        },
                    }
                };
                (part, judged)
            })
            .collect()
    }

    /// Whether a writer closed the observation of `heads` without setting
    /// the part (spec 12.7 rule 4).
    pub fn closed_by_a_writer(&self, heads: &BTreeSet<OpId>) -> bool {
        let log = self.log(&self.commits[self.tips[0]].ops);
        let observed: BTreeSet<OpId> = log
            .entries()
            .iter()
            .filter(|entry| match entry.understood() {
                Some((_, Payload::Conflict(conflict))) => {
                    conflict.parents.iter().copied().collect::<BTreeSet<_>>() == *heads
                }
                _ => false,
            })
            .map(|entry| entry.record().id())
            .collect();
        log.entries().iter().any(|entry| {
            entry.understood().is_some_and(|(operation, _)| {
                operation.source != Source::Merge
                    && operation.resolves.iter().any(|id| observed.contains(id))
            })
        })
    }

    /// The value that the operation `of` gives `part`, as its canonical text.
    pub fn text_of(&self, of: OpId, part: &Part) -> String {
        let log = self.log(&self.commits[self.tips[0]].ops);
        let entry = log
            .entries()
            .iter()
            .find(|entry| entry.record().id() == of)
            .unwrap();
        let value = entry.understood().unwrap().1.value_for(part).unwrap();
        let bytes = canonicalize(&value.into()).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    /// The open concurrent conflicts of the converged log on `part`.
    pub fn open_on(&self, part: &Part) -> Vec<OpenConflict> {
        let target = Target {
            entity: self.entity,
            part: part.clone(),
        };
        self.converged()
            .open_conflicts
            .into_iter()
            .filter(|open| {
                matches!(open.conflict.kind, ConflictKind::Concurrent { .. })
                    && open.conflict.targets == [target.clone()]
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum Judged {
    Clean { value: PartValue },
    Conflicted { heads: BTreeSet<OpId>, base: OpId },
}
