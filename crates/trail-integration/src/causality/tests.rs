use trail_backend_gix::{CommitMeta, Swap};
use trail_op::{
    Author, CanonicalObject, EntityType, OpKind, Operation, OperationData, Origin, Subject,
};
use trail_store::Store;
use trail_testkit::{GixFixture, append_records, merge_commit};

use super::*;

const TY: EntityType = EntityType::Task;
const ZERO: &str = "0000000000000000000000000000000000000000000000000000";
const META: CommitMeta<'static> = CommitMeta {
    name: "Test User",
    email: "test@example.com",
    seconds: 0,
    message: "Start fixture",
};

struct Commit {
    id: ObjectId,
    parents: Vec<usize>,
    holds: u16,
}

fn encoded(kind: OpKind, subject: Subject, time: u64, payload: &str) -> Record {
    Operation::new(
        TY,
        kind,
        subject,
        Origin::Command {
            nonce: "00000000000000000000000000".parse().unwrap(),
            author: Author::Identity(ZERO.parse().unwrap()),
        },
        OperationData {
            lamport: time.try_into().unwrap(),
            ts: time.try_into().unwrap(),
            resolves: BTreeSet::new(),
            payload: CanonicalObject::from_bytes(payload.as_bytes()).unwrap(),
        },
    )
    .unwrap()
    .encode()
    .unwrap()
}

fn append(
    repo: &GixFixture,
    graph: &mut Vec<Commit>,
    bank: &[Record],
    parents: &[usize],
    more: u16,
) {
    let git = repo.open();
    let [local, others @ ..] = parents else {
        panic!("expected a local parent");
    };
    {
        let guard = git.lock(|_| {}).unwrap();
        let old = git.tip().unwrap();
        assert_eq!(
            git.compare_and_swap(&guard, old, graph[*local].id).unwrap(),
            Swap::Moved
        );
    }
    let mut holds = more;
    for &parent in parents {
        holds |= graph[parent].holds;
    }
    let appended: Vec<_> = bank
        .iter()
        .enumerate()
        .filter(|(i, _)| more & (1 << i) != 0)
        .map(|(_, record)| record.clone())
        .collect();
    let id = if let [other] = others {
        merge_commit(|| repo.open(), graph[*other].id, &appended)
    } else {
        append_records(|| repo.open(), &appended);
        git.tip().unwrap().unwrap()
    };
    if !graph.iter().any(|commit| commit.id == id) {
        graph.push(Commit {
            id,
            parents: parents.to_vec(),
            holds,
        });
    }
}

fn reachable(graph: &[Commit], tips: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
    let mut pending: Vec<_> = tips.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        if seen.insert(node) {
            pending.extend(&graph[node].parents);
        }
    }
    seen
}

// Independent reference: enumerate introducing commits in the entire DAG,
// then test strict commit ancestry, or operation order in the same commit.
fn brute(graph: &[Commit], within: &BTreeSet<usize>, a: usize, b: usize) -> bool {
    let intro = |op: usize| {
        within.iter().copied().filter(move |&i| {
            let bit = 1_u16 << op;
            graph[i].holds & bit != 0 && graph[i].parents.iter().all(|&p| graph[p].holds & bit == 0)
        })
    };
    intro(b).all(|later| {
        let ancestors = reachable(graph, graph[later].parents.iter().copied());
        intro(a).any(|earlier| ancestors.contains(&earlier) || (earlier == later && a < b))
    })
}

fn compare(store: &Store, graph: &[Commit], bank: &[Record], tips: [usize; 2]) {
    let [left, right] = tips.map(|node| graph[node].holds);
    let added = [left & !right, right & !left].map(|bits| {
        bank.iter()
            .enumerate()
            .filter(|(i, _)| bits & (1 << i) != 0)
            .map(|(_, record)| record.id())
            .collect()
    });
    let entity = bank[0].entity();
    let inputs = tips.map(|tip| {
        store
            .snapshot_at(graph[tip].id)
            .unwrap()
            .log(TY, entity)
            .unwrap()
            .unwrap()
    });
    let merge = MergeLog {
        entity_type: TY,
        entity,
        tips: tips.map(|node| graph[node].id),
        inputs: [&inputs[0], &inputs[1]],
        records: bank,
        added: [&added[0], &added[1]],
    };
    let within = reachable(graph, tips);
    store.with_entity_history(TY, entity, |history| {
        let order = TreeOrder::new(history, &merge);
        let included: Vec<_> = bank
            .iter()
            .enumerate()
            .filter(|(i, _)| (left | right) & (1 << i) != 0)
            .collect();
        for &(a, earlier) in &included {
            for &(b, later) in &included {
                assert_eq!(
                    order.precedes(earlier, later).unwrap(),
                    brute(graph, &within, a, b),
                    "tips {tips:?}: {a} before {b}"
                );
            }
        }
    });
}

#[test]
fn the_walk_agrees_with_ancestry_across_real_commit_dags() {
    let repo = GixFixture::new();
    let store = Store::init(repo.open(), &META, |_| {}).unwrap();
    let create = encoded(
        OpKind::Create,
        Subject::Create,
        1,
        &format!(
            r#"{{"fields":{{"title":"Task"}},"placement":{{"kind":"task","project":"{ZERO}"}}}}"#
        ),
    );
    let subject = Subject::Change(create.entity());
    let mut bank = vec![create];
    for i in 1..12 {
        bank.push(encoded(
            OpKind::SetBody,
            subject,
            i + 1,
            &format!(r#"{{"body":"{i}"}}"#),
        ));
    }
    let mut graph = vec![Commit {
        id: store.tip().unwrap(),
        parents: vec![],
        holds: 0,
    }];
    append(&repo, &mut graph, &bank, &[0], 0b11);
    // Two introductions of op 3; op 2 precedes only one of them. The last
    // fork brings op 2 into the other tip without changing what op 3 saw.
    append(&repo, &mut graph, &bank, &[1], (1 << 2) | (1 << 3));
    append(&repo, &mut graph, &bank, &[1], (1 << 3) | (1 << 4));
    append(&repo, &mut graph, &bank, &[1], 1 << 2);
    append(&repo, &mut graph, &bank, &[3, 4], 0);
    // A merge can introduce a record even if one parent lacks the whole log.
    append(&repo, &mut graph, &bank, &[1, 0], 1 << 5);
    for tips in [[2, 3], [2, 5], [4, 5], [2, 6]] {
        compare(&store, &graph, &bank, tips);
    }

    for seed in 1..=12_u32 {
        graph.truncate(7);
        let mut rng = seed;
        let mut choose = |bound: usize| {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((rng >> 16) as usize) % bound
        };
        for _ in 0..20 {
            let n = graph.len() - 1;
            let left = 1 + choose(n);
            let right = choose(n + 1);
            if left != right && choose(3) == 0 {
                append(&repo, &mut graph, &bank, &[left, right], 0);
            } else {
                let highest = (u16::BITS - graph[left].holds.leading_zeros()) as usize;
                if highest < bank.len() {
                    let more = 1 << (highest + choose(bank.len() - highest));
                    append(&repo, &mut graph, &bank, &[left], more);
                }
            }
        }
        let n = graph.len() - 1;
        for _ in 0..3 {
            compare(&store, &graph, &bank, [1 + choose(n), 1 + choose(n)]);
        }
    }
}
