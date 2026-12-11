use trail_id::EntityId;
use trail_payload::RelationType;

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    OpenSubtask {
        parent: EntityId,
        subtask: EntityId,
    },
    ClosedParent {
        parent: EntityId,
        subtask: EntityId,
    },
    NewSubtask {
        parent: EntityId,
    },
    OpenBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    ReopenedBlocker {
        task: EntityId,
        blocker: EntityId,
    },
    Cycle {
        task: EntityId,
        peer: EntityId,
        relation: RelationType,
    },
}
