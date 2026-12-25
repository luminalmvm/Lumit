use super::*;

#[test]
fn frames_asked_for_as_several_ranges_are_all_in_the_span() {
    let mut answer = PropertySet::new();
    answer.set(
        "frames",
        PropValue::Double(vec![7.0, 7.0, 3.0, 5.0, 9.0, 9.0]),
    );
    assert_eq!(span_of(&answer, "frames"), Some((3.0, 9.0)));
    assert_eq!(span_of(&answer, "other"), None);
}
