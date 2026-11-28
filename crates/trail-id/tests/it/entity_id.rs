use trail_id::{EntityId, OpId};

#[test]
fn the_id_of_an_entity_is_the_id_of_its_create_operation() {
    let create = OpId::of(br#"{"op":"create"}"#);

    assert_eq!(EntityId::from(create).to_string(), create.to_string());
}

#[test]
fn parsing_the_text_form_gives_back_the_entity_id() {
    let id = EntityId::from(OpId::of(b"{}"));

    assert_eq!(id.to_string().parse::<EntityId>().unwrap(), id);
}

#[test]
fn parsing_rejects_a_text_that_is_not_a_stored_id() {
    assert!("k3x9".parse::<EntityId>().is_err());
}
