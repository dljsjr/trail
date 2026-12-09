//! Clones of one entity's history that write and sync in any order, with
//! causality taken from the commits that introduced each operation.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hegel::{Generator, PrintableGenerator, TestCase, generators as gs};
use trail_conflict_detect::detect;
use trail_conflict_detect::{Causality, NotIntroduced};
use trail_id::{EntityId, OpId};
use trail_jcs::{Value, canonicalize};
use trail_log::{ConflictValues, Log, ObservedConflict};
use trail_nonce::Nonce;
use trail_op::{EntityType, OpKind, Record, Source};
use trail_payload::{Part, PartValue, Payload, Target};
use trail_projection::{Projection, project};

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

#[hegel::composite]
fn step(tc: &TestCase) -> Step {
    if tc.draw(gs::weighted_booleans(2.0 / 3.0)) {
        Step::Write {
            host: tc.draw(gs::integers::<usize>().max_value(HOSTS - 1)),
            choice: tc.draw(gs::integers::<u8>()),
        }
    } else {
        tc.draw(syncs())
    }
}

pub fn syncs() -> impl PrintableGenerator<Step> {
    hegel::tuples!(
        gs::integers::<usize>().max_value(HOSTS - 1),
        gs::integers::<usize>().max_value(HUBS - 1),
    )
    .map(|(host, hub)| Step::Sync { host, hub })
}

#[hegel::composite]
pub fn history(tc: &TestCase, max_steps: usize) -> Vec<Step> {
    // Draw length independently so long histories have a chance to exercise rare merges.
    let length = tc.draw(gs::integers::<usize>().max_value(max_steps));
    tc.draw(gs::vecs(step()).min_size(length).max_size(length))
}

/// A history in which no writer closes a conflict without setting the part.
pub fn setting_history(max_steps: usize) -> impl PrintableGenerator<Vec<Step>> {
    history(max_steps).map(|steps| {
        steps
            .into_iter()
            .map(|step| match step {
                Step::Write { host, choice } if choice % 8 == CLOSES => Step::Write {
                    host,
                    choice: choice - CLOSES,
                },
                step => step,
            })
            .collect()
    })
}

/// The kind of write that closes a conflict without a value.
const CLOSES: u8 = 7;

#[derive(Clone)]
struct Commit {
    parents: Vec<usize>,
    ops: BTreeSet<OpId>,
    /// This commit and its ancestors.
    reaches: BTreeSet<usize>,
}

#[derive(Clone)]
pub struct Sim {
    entity: EntityId,
    nonce_seed: u128,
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
    pub set_fields: usize,
    pub unset_fields: usize,
    pub stale_closings: usize,
}

/// The causal order within the histories of two tips: `a` precedes `b` if,
/// wherever `b` was introduced, `a` was already there.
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

// A unique nonce per commit, without OS randomness that would change IDs on replay.
fn nonce(seed: u128, commit: usize) -> Nonce {
    trail_base32::encode(&(seed ^ commit as u128).to_be_bytes())
        .parse()
        .unwrap()
}

impl Sim {
    pub fn new(nonce_seed: u128) -> Self {
        let scene = Scene::with_nonce(nonce(nonce_seed, 0));
        let create = scene.records[0].clone();
        let first = Commit {
            parents: Vec::new(),
            ops: BTreeSet::from([create.id()]),
            reaches: BTreeSet::from([0]),
        };
        Sim {
            entity: scene.entity(),
            nonce_seed,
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
        Log::new(EntityType::Task, records).unwrap()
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

    /// A write that names the open conflicts on the part it sets, or closes
    /// those of one part without a value.
    fn write(&mut self, host: usize, choice: u8) {
        let tip = self.tips[host];
        let log = self.log(&self.commits[tip].ops);
        let open = project(&log).open_conflicts;
        let (kind, chosen) = (choice % 8, choice / 16);
        let relation = format!("relation:related:{}", id(7));
        let part = match kind {
            0..=2 => "field:status".to_owned(),
            5 => relation,
            3 => "field:estimate".to_owned(),
            4 => "body".to_owned(),
            6 => "field:severity".to_owned(),
            _ => match open.first() {
                Some(first) => match &first.values {
                    ConflictValues::Field { name, .. } => format!("field:{name}"),
                    ConflictValues::Body(_) => "body".to_owned(),
                },
                None => return,
            },
        };
        // A few values, so that writes often agree, or return a part to a
        // value that it held before.
        let text = |values: &[&str]| values[usize::from(chosen) % values.len()].to_owned();
        let (kind, json) = match kind {
            5 => {
                let kinds = [OpKind::AddRelation, OpKind::RemoveRelation];
                let json = format!(r#"{{"relation":"related","peer":"{}"}}"#, id(7));
                (kinds[usize::from(chosen % 2)].clone(), json)
            }
            0..=2 => {
                let value = text(&["todo", "doing", "done"]);
                let json = format!(r#"{{"field":"status","value":"{value}"}}"#);
                (OpKind::SetField, json)
            }
            3 => match chosen % 4 {
                0 => (OpKind::UnsetField, r#"{"field":"estimate"}"#.to_owned()),
                _ => {
                    let value = text(&["0", "1", "1.0", "2"]);
                    let json = format!(r#"{{"field":"estimate","value":{value}}}"#);
                    (OpKind::SetField, json)
                }
            },
            4 => {
                let json = format!(r#"{{"body":"{}"}}"#, text(&["", "a", "b"]));
                (OpKind::SetBody, json)
            }
            6 => {
                let value = text(&["low", "medium", "high"]);
                (
                    OpKind::SetField,
                    format!(r#"{{"field":"severity","value":"{value}"}}"#),
                )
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
        self.append(host, kind, &target, &json);
    }

    /// A write of `value` to the status.
    pub fn set_status(&mut self, host: usize, value: &str) {
        let target = Target {
            entity: self.entity,
            part: "field:status".parse().unwrap(),
        };
        let json = format!(r#"{{"field":"status","value":"{value}"}}"#);
        self.append(host, OpKind::SetField, &target, &json);
    }

    fn append(&mut self, host: usize, kind: OpKind, target: &Target, json: &str) {
        let tip = self.tips[host];
        let log = self.log(&self.commits[tip].ops);
        let lamport = log.entries().last().unwrap().record().lamport() + 1;
        let resolves = project(&log)
            .open_conflicts
            .iter()
            .filter(|open| open.targets(&target.part))
            .map(|open| open.id)
            .collect();
        let nonce = nonce(self.nonce_seed, self.commits.len());
        let operation = operation(Some(self.entity), kind, lamport, json, nonce, resolves);
        let record = operation.encode().unwrap();
        let mut ops = self.commits[tip].ops.clone();
        ops.insert(record.id());
        self.records.insert(record.id(), record);
        self.tips[host] = self.commit(vec![tip], ops);
    }

    /// A sync with the first hub.
    pub fn share(&mut self, host: usize) {
        self.sync(host, HOSTS);
    }

    /// A sync: `host` integrates the tip of `hub` and pushes.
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
        // Every merged log reads back.
        self.log(&united);
        self.commit(vec![ours, theirs], united)
    }

    fn count(&mut self, record: &Record) {
        self.seen.stale_closings += usize::from(!record.resolves().is_empty());
        match payload(record) {
            Payload::Conflict(conflict) => {
                self.seen.conflicts += 1;
                self.seen.with_three_sides_or_more += usize::from(conflict.parents.len() > 2);
            }
            Payload::SetField { .. } => self.seen.set_fields += 1,
            Payload::UnsetField { .. } => self.seen.unset_fields += 1,
            Payload::Resolve(_)
            | Payload::SetBody(_)
            | Payload::AddRelation(_)
            | Payload::RemoveRelation(_) => {}
            other => panic!("a merge doesn't append {other:?}"),
        }
    }

    /// The projection of the commit that every clone holds.
    pub fn converged(&self) -> Projection {
        project(&self.log(&self.commits[self.tips[0]].ops))
    }

    /// What the merge rule says of each part that some operation sets, worked
    /// out from the whole converged history.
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
            .filter_map(|entry| Some(entry.payload().assignment()?.part()))
            .collect();
        parts
            .into_iter()
            .map(|part| {
                let on: Vec<(&Record, PartValue)> = log
                    .entries()
                    .iter()
                    .filter(|entry| entry.record().operation().origin().source() != Source::Merge)
                    .filter_map(|entry| {
                        let value = entry.payload().value_for(&part)?;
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
    /// the part.
    pub fn closed_by_a_writer(&self, heads: &BTreeSet<OpId>) -> bool {
        let log = self.log(&self.commits[self.tips[0]].ops);
        let observed: BTreeSet<OpId> = log
            .entries()
            .iter()
            .filter(|entry| match entry.payload() {
                Payload::Conflict(conflict) => {
                    conflict.parents.iter().copied().collect::<BTreeSet<_>>() == *heads
                }
                _ => false,
            })
            .map(|entry| entry.record().id())
            .collect();
        log.entries().iter().any(|entry| {
            let operation = entry.record().operation();
            operation.origin().source() != Source::Merge
                && operation.resolves().iter().any(|id| observed.contains(id))
        })
    }

    /// The value that the operation `of` gives `part`, as its canonical text.
    pub fn text_of(&self, of: OpId, part: &Part) -> Option<String> {
        let log = self.log(&self.commits[self.tips[0]].ops);
        let entry = log
            .entries()
            .iter()
            .find(|entry| entry.record().id() == of)
            .unwrap();
        let value = match entry.payload().value_for(part).unwrap() {
            PartValue::Field(value) => value?,
            PartValue::Body(body) => Value::String(body),
            PartValue::Relation(held) => Value::Bool(held),
        };
        let bytes = canonicalize(&value).unwrap();
        Some(String::from_utf8(bytes).unwrap())
    }

    /// The open concurrent conflicts of the converged log on `part`.
    pub fn open_on(&self, part: &Part) -> Vec<ObservedConflict> {
        self.converged()
            .open_conflicts
            .into_iter()
            .filter(|open| open.targets(part))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum Judged {
    Clean { value: PartValue },
    Conflicted { heads: BTreeSet<OpId>, base: OpId },
}
