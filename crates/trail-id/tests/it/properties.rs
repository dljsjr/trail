use proptest::prelude::*;
use trail_id::{EntityId, OpId};

proptest! {
    #[test]
    fn an_id_depends_only_on_the_bytes_and_survives_its_text_form(bytes in any::<Vec<u8>>()) {
        let id = OpId::of(&bytes);

        prop_assert_eq!(OpId::of(&bytes), id);
        prop_assert_eq!(id.to_string().parse::<OpId>().unwrap(), id);
        prop_assert_eq!(id.to_string().parse::<EntityId>().unwrap(), EntityId::from(id));
    }

    #[test]
    fn different_bytes_give_different_ids(a in any::<Vec<u8>>(), b in any::<Vec<u8>>()) {
        prop_assume!(a != b);

        prop_assert_ne!(OpId::of(&a), OpId::of(&b));
    }
}
