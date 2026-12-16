//! Proptests for object serialization using an independent parser.

mod support;

use ed_pdf::Object;
use proptest::prelude::*;
use support::{Parsed, parse_object};

/// Builds an object strategy without streams; `depth` bounds nesting.
fn object_strategy(depth: u32) -> BoxedStrategy<Object> {
    let leaf = prop_oneof![
        Just(Object::Null),
        any::<bool>().prop_map(Object::Bool),
        any::<i64>().prop_map(Object::Int),
        (-1_000_000.0f64..1_000_000.0).prop_map(Object::Real),
        "[!-~]{0,12}".prop_map(Object::Name),
        prop::collection::vec(any::<u8>(), 0..16).prop_map(Object::String),
        prop::collection::vec(any::<u8>(), 0..16).prop_map(Object::HexString),
        (1u32..1000).prop_map(Object::Reference),
    ];
    if depth == 0 {
        return leaf.boxed();
    }
    let nested = prop::collection::vec(object_strategy(depth - 1), 0..4);
    prop_oneof![
        leaf,
        nested.clone().prop_map(Object::Array),
        (nested, prop::collection::vec("[!-~]{1,8}", 0..4))
            .prop_map(|(values, keys)| { Object::Dict(keys.into_iter().zip(values).collect()) }),
    ]
    .boxed()
}

fn expected_parsed(object: &Object) -> Parsed {
    match object {
        Object::Null => Parsed::Null,
        Object::Bool(value) => Parsed::Bool(*value),
        Object::Int(value) => Parsed::Int(*value),
        Object::Real(value) => Parsed::Real(*value),
        Object::Name(name) => Parsed::Name(name.clone()),
        Object::String(bytes) => Parsed::String(bytes.clone()),
        Object::HexString(bytes) => Parsed::HexString(bytes.clone()),
        Object::Array(items) => Parsed::Array(items.iter().map(expected_parsed).collect()),
        Object::Dict(entries) => Parsed::Dict(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), expected_parsed(value)))
                .collect(),
        ),
        Object::Reference(number) => Parsed::Reference(*number),
        Object::Stream(_) => unreachable!("streams are not generated"),
    }
}

/// Compares dictionaries including their keys.
fn matches_object(parsed: &Parsed, expected: &Parsed) -> bool {
    match (parsed, expected) {
        (Parsed::Dict(actual), Parsed::Dict(want)) => {
            actual.len() == want.len()
                && actual.iter().zip(want).all(
                    |((actual_key, actual_value), (want_key, want_value))| {
                        actual_key == want_key && matches_object(actual_value, want_value)
                    },
                )
        }
        (Parsed::Array(actual), Parsed::Array(want)) => {
            actual.len() == want.len()
                && actual
                    .iter()
                    .zip(want)
                    .all(|(actual, want)| matches_object(actual, want))
        }
        (Parsed::Int(actual), Parsed::Real(want)) => *actual as f64 == *want,
        (Parsed::Real(actual), Parsed::Real(want)) => {
            (actual - want).abs() <= 5.0e-7 || (actual.abs() < 1.0e-6 && want.abs() < 1.0e-6)
        }
        _ => parsed == expected,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn arbitrary_objects_roundtrip_through_independent_parser(object in object_strategy(3)) {
        let encoded = ed_pdf::object::encode_object(&object).expect("object must encode");
        // No real number may use exponent notation; the parser only accepts digits.
        let (parsed, consumed) = parse_object(&encoded);
        prop_assert_eq!(consumed, encoded.len());
        let expected = expected_parsed(&object);
        prop_assert!(matches_object(&parsed, &expected), "{}", String::from_utf8_lossy(&encoded));
    }

    #[test]
    fn real_numbers_never_use_exponents(value in -1.0e300f64..1.0e300) {
        prop_assume!(value.is_finite());
        let encoded = ed_pdf::object::encode_object(&Object::Real(value)).unwrap();
        let text = String::from_utf8(encoded.clone()).unwrap();
        prop_assert!(!text.contains('e') && !text.contains('E'), "{text}");
        let (parsed, consumed) = parse_object(&encoded);
        prop_assert_eq!(consumed, encoded.len());
        let back = match parsed {
            Parsed::Real(back) => back,
            // PDF allows a whole real to be written without a decimal point.
            Parsed::Int(back) => back as f64,
            other => {
                prop_assert!(false, "not a real: {text} ({other:?})");
                return Ok(());
            }
        };
        let scale = value.abs().max(1.0);
        prop_assert!((back - value).abs() <= 5.0e-7 * scale || value.abs() < 1.0e-6);
    }

    #[test]
    fn names_survive_arbitrary_bytes(name in ".*") {
        let encoded = ed_pdf::object::encode_object(&Object::Name(name.clone())).unwrap();
        let (parsed, consumed) = parse_object(&encoded);
        prop_assert_eq!(consumed, encoded.len());
        prop_assert_eq!(parsed, Parsed::Name(name));
    }

    #[test]
    fn strings_survive_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        let encoded = ed_pdf::object::encode_object(&Object::String(bytes.clone())).unwrap();
        let (parsed, consumed) = parse_object(&encoded);
        prop_assert_eq!(consumed, encoded.len());
        prop_assert_eq!(parsed, Parsed::String(bytes));
    }
}

#[test]
fn non_finite_reals_are_rejected() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            ed_pdf::object::encode_object(&Object::Real(value)),
            Err(ed_pdf::Error::NonFiniteNumber)
        );
    }
}
