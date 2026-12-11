use trail_cache::Projected;
use trail_op::{EntityType, OrderedRecords, Record};
use trail_recovery::{Recover, Recovery};
use trail_schema::{LogError, Schema};
use trail_store::{MergeLog, MergeObserver, Store, StoredLog};

use crate::causality::TreeOrder;

/// Why a brought log can't be judged or combined.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DetectorError {
    #[error(transparent)]
    Log(#[from] trail_schema::LogError),
    #[error(transparent)]
    Detection(#[from] trail_conflict_detect::Error),
}

impl Recover for DetectorError {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Detection(error) => error.recovery(),
            Self::Log(_) => None,
        }
    }
}

pub(crate) struct Detector<'a> {
    pub(crate) schema: &'a Schema,
    pub(crate) hints: Vec<Projected>,
}

impl MergeObserver for Detector<'_> {
    type Error = DetectorError;

    fn check(&mut self, ty: EntityType, log: StoredLog) -> Result<(), DetectorError> {
        let projected = Projected::read(self.schema, ty, log)
            .map_err(|trail_entity::Error::Log { source, .. }| source)?;
        self.hints.push(projected);
        Ok(())
    }

    fn augment(&mut self, store: &Store, log: MergeLog<'_>) -> Result<Vec<Record>, DetectorError> {
        let ordered = OrderedRecords::new(log.records.iter().cloned()).map_err(LogError::from)?;
        let merged = self.schema.read_log(log.entity_type, log.entity, ordered)?;
        Ok(
            store.with_entity_history(log.entity_type, log.entity, |history| {
                let causality = TreeOrder::new(history, &log);
                trail_conflict_detect::detect(merged.log(), log.added, &causality)
            })?,
        )
    }
}
