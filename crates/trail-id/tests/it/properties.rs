use hegel::{TestCase, generators as gs};
use trail_id::{EntityId, OpId};

#[hegel::test]
fn an_id_depends_only_on_the_bytes_and_survives_its_text_form(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(99));
    let id = OpId::of(&bytes);

    assert_eq!(OpId::of(&bytes), id);
    assert_eq!(id.to_string().parse::<OpId>().unwrap(), id);
    assert_eq!(
        id.to_string().parse::<EntityId>().unwrap(),
        EntityId::from(id)
    );
}

#[hegel::test]
fn different_bytes_give_different_ids(tc: TestCase) {
    let a = tc.draw(gs::binary().max_size(99));
    let b = tc.draw(gs::binary().max_size(99));
    tc.assume(a != b);

    assert_ne!(OpId::of(&a), OpId::of(&b));
}
