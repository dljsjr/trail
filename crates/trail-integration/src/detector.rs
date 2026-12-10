use std::path::PathBuf;

use trail_op::{EntityType, OrderedRecords, Record};
use trail_opindex::{OpIndex, SaveError};
use trail_recovery::{Recover, Recovery};
use trail_schema::{LogError, Schema};
use trail_store::{MergeLog, MergeObserver, Snapshot, Store, StoredLog};

use crate::causality::TreeOrder;

/// Why a brought log can't be judged or combined.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DetectorError {
    #[error(transparent)]
    Log(#[from] trail_schema::LogError),
    #[error(transparent)]
    Index(#[from] trail_opindex::Error),
    #[error(transparent)]
    Detection(#[from] trail_conflict_detect::Error),
}

impl Recover for DetectorError {
    fn recovery(&self) -> Option<Recovery> {
        match self {
            Self::Index(error) => error.recovery(),
            Self::Detection(error) => error.recovery(),
            Self::Log(_) => None,
        }
    }
}

/// The merge observer, which loads the operation index when it first needs it.
pub(crate) struct Detector<'a, F> {
    schema: &'a Schema,
    index_dir: PathBuf,
    report: F,
    index: Option<OpIndex>,
}

impl<'a, F: Fn(&SaveError) + Clone + 'static> Detector<'a, F> {
    pub fn new(schema: &'a Schema, index_dir: PathBuf, report: F) -> Self {
        Self {
            schema,
            index_dir,
            report,
            index: None,
        }
    }

    pub fn index(&mut self, store: &Store) -> Result<&mut OpIndex, trail_opindex::Error> {
        Ok(match &mut self.index {
            Some(index) => index,
            empty => empty.insert(OpIndex::load(
                self.index_dir.clone(),
                self.report.clone(),
                store,
            )?),
        })
    }
}

impl<F: Fn(&SaveError) + Clone + 'static> MergeObserver for Detector<'_, F> {
    type Error = DetectorError;

    fn check(
        &mut self,
        _candidate: &Snapshot<'_>,
        ty: EntityType,
        log: &StoredLog,
    ) -> Result<(), DetectorError> {
        self.schema.read_log(ty, log.entity, log.records.clone())?;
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
