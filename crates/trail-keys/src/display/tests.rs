#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn resolving_a_unique_legacy_key_never_probes_the_prefix() {
    let id = EntityId::from_bytes([1; 32]);
    let reference: TaskRef = "APP-1".parse().unwrap();
    let mut requests = Vec::new();

    let selected = resolve_with(&reference, |query| {
        requests.push(matches!(query, TaskQuery::Legacy("APP-1")));
        Ok::<_, ResolveError>(vec![(id, id)])
    })
    .unwrap();

    assert_eq!(selected, id);
    assert_eq!(requests, [true]);
}

#[test]
fn neighboring_ids_set_the_minimum_before_probing_legacy_claims() {
    let id = format!("{:0<52}", "abcdx1").parse().unwrap();
    let neighbor = format!("{:0<52}", "abcdy1").parse().unwrap();
    let project = "APP".parse().unwrap();
    let mut requests = Vec::new();

    let key = key_with(id, Some(&project), [neighbor], |spelling| {
        requests.push(spelling.to_owned());
        Ok::<_, ResolveError>(spelling != "APP-abcdx")
    })
    .unwrap();

    assert_eq!(key, "APP-abcdx1");
    assert_eq!(requests, ["APP-abcdx", "APP-abcdx1"]);
}
