#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Json(#[from] trail_jcs::Error),
    #[error("The change record isn't a JSON object")]
    NotAnObject,
    #[error(transparent)]
    NewerOperation(#[from] NewerData),
    #[error("The change record is missing key `{0}`")]
    MissingMember(&'static str),
    #[error("The change record has key `{0}`, which isn't allowed")]
    ForbiddenMember(&'static str),
    #[error("The change record has key `entity`, which isn't allowed")]
    CreateHasEntity(trail_id::EntityId),
    #[error("The change record is missing key `entity`")]
    ChangeHasNoEntity(crate::OpKind),
    #[error("An import change must create a task or project")]
    ImportRequiresCreate,
    #[error("Only a merge can close a conflict without setting a value")]
    ResolveRequiresMerge,
    #[error("Key `{member}` in the change record isn't {expected}")]
    WrongForm {
        member: &'static str,
        expected: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("Trail data was written by a newer version of Trail")]
pub struct NewerData;
