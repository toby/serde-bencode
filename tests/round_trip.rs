//! Property-based round-trip tests.
//!
//! Every property generates random typed values, serializes them and deserializes the result
//! back into the same type. The value that comes back must equal the original, so these tests
//! catch silent wrong results (for example a `Vec` that comes back shorter) and not only errors
//! and panics.
//!
//! There are two kinds of property per shape:
//!
//! - `value_round_trips!`: the value on its own, through `to_bytes`/`from_bytes` and, when the
//!   encoding is valid UTF-8, through `to_string`/`from_str`.
//! - `nested_round_trips!`: the value inside other containers (`Vec`, `Option`, tuples, arrays,
//!   structs, maps and enum variants). It also checks that deserializing the value on its own
//!   reads the whole input. Most deserializer bugs are a list or dictionary terminator (`e`)
//!   left unread, which is invisible at the top level and corrupts whatever comes next.
//!
//! Properties that fail on the current code are kept and marked `#[ignore]` with the smallest
//! failing case found. Run them with `cargo test --test round_trip -- --ignored`.
//!
//! Bencode only has integers, byte strings, lists and dictionaries. `bool` is the integer 0 or
//! 1 and `char` is a UTF-8 string. Shapes with no faithful representation are left out of the
//! strategies on purpose:
//!
//! - `f32`/`f64`: the serializer rejects them.
//! - `None` and `()`: they serialize to nothing, so they only round-trip as struct fields
//!   (where the key is omitted). `vec![None, Some(1)]` comes back as `vec![Some(1)]`.
//! - Maps with keys that are not strings or bytes: the serializer rejects them.

use std::collections::BTreeMap;
use std::fmt::Debug;

use proptest::collection::{btree_map, hash_map, vec};
use proptest::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_bencode::value::Value;
use serde_bencode::Deserializer;
use serde_bytes::ByteBuf;
use serde_derive::{Deserialize, Serialize};

// Checks

fn config() -> ProptestConfig {
    ProptestConfig {
        // Do not write `proptest-regressions` files: the failing properties are documented here.
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn show(bencode: &[u8]) -> String {
    String::from_utf8_lossy(bencode).into_owned()
}

/// Serializes `value`, deserializes it back into the same type and compares.
fn typed_round_trip<T>(value: &T) -> Result<(), String>
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let bytes =
        serde_bencode::to_bytes(value).map_err(|e| format!("cannot serialize {value:?}: {e}"))?;

    let decoded: T = serde_bencode::from_bytes(&bytes)
        .map_err(|e| format!("cannot deserialize `{}`: {e}", show(&bytes)))?;
    if decoded != *value {
        return Err(format!(
            "`{}` deserialized as {decoded:?}, expected {value:?}",
            show(&bytes)
        ));
    }

    // The string API must agree with the bytes API whenever the encoding is valid UTF-8.
    if let Ok(string) = serde_bencode::to_string(value) {
        if string.as_bytes() != bytes.as_slice() {
            return Err(format!(
                "`to_string` returned `{string}`, `to_bytes` returned `{}`",
                show(&bytes)
            ));
        }
        let decoded: T = serde_bencode::from_str(&string)
            .map_err(|e| format!("cannot deserialize the string `{string}`: {e}"))?;
        if decoded != *value {
            return Err(format!(
                "the string `{string}` deserialized as {decoded:?}, expected {value:?}"
            ));
        }
    }

    Ok(())
}

/// A typed round-trip, plus a round-trip of the encoding through the generic `Value`.
fn round_trip<T>(value: &T) -> Result<(), String>
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    typed_round_trip(value)?;

    let bytes =
        serde_bencode::to_bytes(value).map_err(|e| format!("cannot serialize {value:?}: {e}"))?;

    // Whatever the serializer writes must be bencode that `Value` reads and writes back as is.
    let generic: Value = serde_bencode::from_bytes(&bytes)
        .map_err(|e| format!("cannot deserialize `{}` as a `Value`: {e}", show(&bytes)))?;
    let encoded_again = serde_bencode::to_bytes(&generic)
        .map_err(|e| format!("cannot serialize {generic:?}: {e}"))?;
    if encoded_again != bytes {
        return Err(format!(
            "`{}` became `{}` after going through `Value`",
            show(&bytes),
            show(&encoded_again)
        ));
    }

    Ok(())
}

/// Checks that deserializing `value` on its own reads its whole encoding.
fn consumes_all_input<T>(value: &T) -> Result<(), String>
where
    T: Serialize + DeserializeOwned + Debug,
{
    let bytes =
        serde_bencode::to_bytes(value).map_err(|e| format!("cannot serialize {value:?}: {e}"))?;

    let mut unread = bytes.as_slice();
    T::deserialize(&mut Deserializer::new(&mut unread))
        .map_err(|e| format!("cannot deserialize `{}`: {e}", show(&bytes)))?;
    if unread.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "`{}` was left unread after deserializing `{}`",
            show(unread),
            show(&bytes)
        ))
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct Newtype<T>(T);

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct Fields<T> {
    first: T,
    last: i64,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct OptionalField<T> {
    maybe: Option<T>,
    last: i64,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
enum Variants<T> {
    Newtype(T),
    Tuple(T, i64),
    Struct { first: T, last: i64 },
}

fn value_round_trips<T>(a: &T) -> Result<(), TestCaseError>
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    round_trip(a).map_err(TestCaseError::fail)
}

/// Round-trips `a` and `b` inside every kind of container and reports all the failing ones.
fn nested_round_trips<T>(a: &T, b: &T) -> Result<(), TestCaseError>
where
    T: Serialize + DeserializeOwned + PartialEq + Debug + Clone,
{
    let (a, b) = (|| a.clone(), || b.clone());

    let checks = [
        ("whole input read", consumes_all_input(&a())),
        ("Vec<T>", round_trip(&vec![a(), b()])),
        (
            "Vec<Vec<T>>",
            round_trip(&vec![vec![a()], vec![], vec![b()]]),
        ),
        ("Vec<Option<T>>", round_trip(&vec![Some(a()), Some(b())])),
        (
            "Vec<Newtype<T>>",
            round_trip(&vec![Newtype(a()), Newtype(b())]),
        ),
        ("[T; 2]", round_trip(&[a(), b()])),
        ("(T, i64)", round_trip(&(a(), 1_i64))),
        ("(i64, T)", round_trip(&(1_i64, a()))),
        ("(T, T)", round_trip(&(a(), b()))),
        (
            "struct field",
            round_trip(&Fields {
                first: a(),
                last: 1,
            }),
        ),
        (
            "Vec of structs",
            round_trip(&vec![
                Fields {
                    first: a(),
                    last: 1,
                },
                Fields {
                    first: b(),
                    last: 2,
                },
            ]),
        ),
        (
            "optional struct field",
            round_trip(&OptionalField {
                maybe: Some(a()),
                last: 1,
            }),
        ),
        (
            "map value",
            round_trip(&BTreeMap::from([
                ("a".to_string(), a()),
                ("b".to_string(), b()),
            ])),
        ),
        (
            "newtype variant",
            round_trip(&vec![Variants::Newtype(a()), Variants::Newtype(b())]),
        ),
        (
            "tuple variant",
            round_trip(&vec![Variants::Tuple(a(), 1), Variants::Tuple(b(), 2)]),
        ),
        (
            "struct variant",
            round_trip(&vec![
                Variants::Struct {
                    first: a(),
                    last: 1,
                },
                Variants::Struct {
                    first: b(),
                    last: 2,
                },
            ]),
        ),
    ];

    let failures: Vec<String> = checks
        .iter()
        .filter_map(|(container, result)| {
            result
                .as_ref()
                .err()
                .map(|error| format!("\n  in {container}: {error}"))
        })
        .collect();

    prop_assert!(failures.is_empty(), "{}", failures.concat());
    Ok(())
}

/// Generates a module per shape with two properties: `alone` and `nested`.
///
/// ```text
/// name: strategy;                             // both properties run
/// name: strategy, ignore_nested = "reason";   // `nested` is a known failure
/// name: strategy, ignore = "reason";          // both are known failures
/// ```
macro_rules! round_trip_tests {
    () => {};
    ($name:ident: $strategy:expr; $($rest:tt)*) => {
        round_trip_tests!(@shape $name, $strategy, [], []);
        round_trip_tests!($($rest)*);
    };
    ($name:ident: $strategy:expr, ignore_nested = $reason:literal; $($rest:tt)*) => {
        round_trip_tests!(@shape $name, $strategy, [], [#[ignore = $reason]]);
        round_trip_tests!($($rest)*);
    };
    ($name:ident: $strategy:expr, ignore = $reason:literal; $($rest:tt)*) => {
        round_trip_tests!(@shape $name, $strategy, [#[ignore = $reason]], [#[ignore = $reason]]);
        round_trip_tests!($($rest)*);
    };
    (@shape $name:ident, $strategy:expr, [$($alone:tt)*], [$($nested:tt)*]) => {
        mod $name {
            use super::*;

            proptest! {
                #![proptest_config(config())]

                $($alone)*
                #[test]
                fn alone(a in $strategy) {
                    value_round_trips(&a)?;
                }

                $($nested)*
                #[test]
                fn nested(a in $strategy, b in $strategy) {
                    nested_round_trips(&a, &b)?;
                }
            }
        }
    };
}

// Types and strategies

fn bytes() -> impl Strategy<Value = ByteBuf> {
    vec(any::<u8>(), 0..16).prop_map(ByteBuf::from)
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct Empty();

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct Wrapper(i64);

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct Pair(String, i64);

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct PairOfPairs(Pair, Pair);

fn pair() -> impl Strategy<Value = Pair> {
    (any::<String>(), any::<i64>()).prop_map(|(s, i)| Pair(s, i))
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct NoFields {}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct Inner {
    x: i64,
    label: String,
}

fn inner() -> impl Strategy<Value = Inner> {
    (any::<i64>(), any::<String>()).prop_map(|(x, label)| Inner { x, label })
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
struct Named {
    id: u32,
    name: String,
    tags: Vec<String>,
    #[serde(with = "serde_bytes")]
    raw: Vec<u8>,
    pair: (i64, String),
    inner: Inner,
    maybe: Option<i64>,
    maybe_inner: Option<Inner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skipped: Option<String>,
    #[serde(default)]
    count: i64,
    #[serde(default)]
    items: Vec<i64>,
}

fn named() -> impl Strategy<Value = Named> {
    (
        (any::<u32>(), any::<String>(), vec(any::<String>(), 0..4)),
        (
            vec(any::<u8>(), 0..16),
            (any::<i64>(), any::<String>()),
            inner(),
        ),
        (
            proptest::option::of(any::<i64>()),
            proptest::option::of(inner()),
            proptest::option::of(any::<String>()),
        ),
        (any::<i64>(), vec(any::<i64>(), 0..4)),
    )
        .prop_map(
            |(
                (id, name, tags),
                (raw, pair, inner),
                (maybe, maybe_inner, skipped),
                (count, items),
            )| {
                Named {
                    id,
                    name,
                    tags,
                    raw,
                    pair,
                    inner,
                    maybe,
                    maybe_inner,
                    skipped,
                    count,
                    items,
                }
            },
        )
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
enum Unit {
    A,
    B,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
enum Mixed {
    Unit,
    Newtype(i64),
    Bytes(ByteBuf),
    List(Vec<String>),
    Tuple(i64, String),
    Struct { id: i64, name: String },
    EmptyStruct {},
}

fn mixed() -> impl Strategy<Value = Mixed> {
    prop_oneof![
        Just(Mixed::Unit),
        any::<i64>().prop_map(Mixed::Newtype),
        bytes().prop_map(Mixed::Bytes),
        vec(any::<String>(), 0..4).prop_map(Mixed::List),
        (any::<i64>(), any::<String>()).prop_map(|(i, s)| Mixed::Tuple(i, s)),
        (any::<i64>(), any::<String>()).prop_map(|(id, name)| Mixed::Struct { id, name }),
        Just(Mixed::EmptyStruct {}),
    ]
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
enum EmptyTuple {
    V(),
}

fn bencode_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        any::<i64>().prop_map(Value::Int),
        vec(any::<u8>(), 0..8).prop_map(Value::Bytes),
    ];
    // Nesting stays far below `serde_bencode::de::MAX_DEPTH`.
    leaf.prop_recursive(4, 32, 4, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::List),
            hash_map(vec(any::<u8>(), 0..4), inner, 0..4).prop_map(Value::Dict),
        ]
    })
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
#[serde(tag = "type")]
enum InternallyTagged {
    Unit,
    Newtype(Inner),
    Struct { id: i64, name: String },
}

fn internally_tagged() -> impl Strategy<Value = InternallyTagged> {
    prop_oneof![
        Just(InternallyTagged::Unit),
        inner().prop_map(InternallyTagged::Newtype),
        (any::<i64>(), any::<String>())
            .prop_map(|(id, name)| InternallyTagged::Struct { id, name }),
    ]
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
#[serde(tag = "t", content = "c")]
enum AdjacentlyTagged {
    Unit,
    Newtype(i64),
    Tuple(i64, String),
    EmptyTuple(),
    Struct { id: i64, name: String },
}

fn adjacently_tagged() -> impl Strategy<Value = AdjacentlyTagged> {
    prop_oneof![
        Just(AdjacentlyTagged::Unit),
        any::<i64>().prop_map(AdjacentlyTagged::Newtype),
        (any::<i64>(), any::<String>()).prop_map(|(i, s)| AdjacentlyTagged::Tuple(i, s)),
        Just(AdjacentlyTagged::EmptyTuple()),
        (any::<i64>(), any::<String>())
            .prop_map(|(id, name)| AdjacentlyTagged::Struct { id, name }),
    ]
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone)]
#[serde(untagged)]
enum Untagged {
    Int(i64),
    Text(String),
    List(Vec<i64>),
    Struct { id: i64 },
}

fn untagged() -> impl Strategy<Value = Untagged> {
    prop_oneof![
        any::<i64>().prop_map(Untagged::Int),
        any::<String>().prop_map(Untagged::Text),
        vec(any::<i64>(), 0..4).prop_map(Untagged::List),
        any::<i64>().prop_map(|id| Untagged::Struct { id }),
    ]
}

// Round-trip properties

// Integers. The ranges stop at `i64::MAX`, which is what `Value::Int` can hold. Larger values
// have their own property: `integers_above_i64_max_round_trip_into_unsigned_types`.
round_trip_tests! {
    int_i8: any::<i8>();
    int_i16: any::<i16>();
    int_i32: any::<i32>();
    int_i64: any::<i64>();
    int_isize: any::<isize>();
    int_u8: any::<u8>();
    int_u16: any::<u16>();
    int_u32: any::<u32>();
    int_u64: 0..=i64::MAX.unsigned_abs();
    int_usize: 0..=isize::MAX.unsigned_abs();
}

// Scalars bencode does not have: `bool` is the integer 0 or 1, `char` is a UTF-8 string.
round_trip_tests! {
    boolean: any::<bool>();
    character: any::<char>();
}

// Strings, byte strings and lists.
round_trip_tests! {
    text: any::<String>();
    byte_string: bytes();
    list_of_u8: vec(any::<u8>(), 0..8);
    list_of_i64: vec(any::<i64>(), 0..8);
    list_of_strings: vec(any::<String>(), 0..8);
    list_of_byte_strings: vec(bytes(), 0..8);
    list_of_lists: vec(vec(any::<i64>(), 0..4), 0..4);
}

// Tuples and arrays.
round_trip_tests! {
    tuple_1: (any::<i64>(),);
    tuple_2: (any::<i64>(), any::<String>());
    tuple_3: (any::<String>(), bytes(), any::<u8>());
    tuple_of_tuples: ((any::<i64>(), any::<i64>()), (any::<String>(),));
    tuple_of_lists: (vec(any::<i64>(), 0..4), vec(any::<String>(), 0..4));
    array_1: any::<[i64; 1]>();
    array_3: any::<[i64; 3]>();
    array_of_strings: any::<[String; 2]>();

    // cspell:disable-next-line
    // Minimal case: `vec![[0_i64; 0]; 2]` serializes as `llelee` and deserializes as `[[]]`.
    // `deserialize_tuple` with size 0 never reads the closing `e` of the empty list, because
    // `BencodeAccess::next_element_seed` only reads it after the last element.
    array_0: Just([0_i64; 0]),
        ignore_nested = "zero-length arrays leave the closing `e` unread, same symptom as https://github.com/toby/serde-bencode/issues/37";
}

// Tuple structs.
round_trip_tests! {
    newtype_struct: any::<i64>().prop_map(Wrapper);

    // Minimal case: `vec![Pair(String::new(), 0); 2]` serializes as `ll0:i0eel0:i0eee` and
    // deserializes as `[Pair("", 0)]`. `deserialize_tuple_struct` is forwarded to
    // `deserialize_any`, which does not read the closing `e` of the list once the visitor has
    // taken all the fields, so the outer list ends early.
    tuple_struct: pair(),
        ignore_nested = "tuple structs leave the closing `e` unread, see https://github.com/toby/serde-bencode/issues/37";

    // Minimal case: `PairOfPairs(Pair("", 0), Pair("", 0))` serializes as `ll0:i0eel0:i0eee`
    // and fails to deserialize with "Invalid Length: 1": the `e` the first `Pair` leaves
    // unread ends the outer list.
    tuple_struct_of_tuple_structs: (pair(), pair()).prop_map(|(a, b)| PairOfPairs(a, b)),
        ignore = "tuple structs leave the closing `e` unread, see https://github.com/toby/serde-bencode/issues/37";

    // cspell:disable-next-line
    // Minimal case: `vec![Empty(), Empty()]` serializes as `llelee` and deserializes as
    // `[Empty]`.
    empty_tuple_struct: Just(Empty()),
        ignore_nested = "tuple structs leave the closing `e` unread, see https://github.com/toby/serde-bencode/issues/37";
}

// Structs with named fields.
round_trip_tests! {
    struct_without_fields: Just(NoFields {});
    small_struct: inner();
    big_struct: named();
    list_of_structs: vec(inner(), 0..4);
    optional_struct: proptest::option::of(inner()).prop_map(|maybe| OptionalField { maybe, last: 1 });
}

// Enums.
round_trip_tests! {
    unit_variants: prop_oneof![Just(Unit::A), Just(Unit::B)];
    mixed_variants: mixed();
    internally_tagged_enum: internally_tagged();
    adjacently_tagged_enum: adjacently_tagged();
    untagged_enum: untagged();

    // cspell:disable-next-line
    // Minimal case: `vec![EmptyTuple::V(), EmptyTuple::V()]` serializes as `ld1:Vleed1:Vleee`
    // and deserializes as `[V]`. `BencodeAccess::tuple_variant` relies on `next_element_seed`
    // to read the closing `e` of the list, which never runs without elements. The `e` of the
    // list is then taken for the `e` of the dictionary, which is left unread.
    empty_tuple_variant: Just(EmptyTuple::V()),
        ignore_nested = "tuple variants without fields leave a closing `e` unread";
}

// Maps and `Value`.
round_trip_tests! {
    map_btree: btree_map(any::<String>(), any::<i64>(), 0..4);
    map_hash: hash_map(any::<String>(), vec(any::<String>(), 0..4), 0..4);
    map_with_bytes_keys: btree_map(bytes(), any::<i64>(), 0..4);
    map_with_char_keys: btree_map(any::<char>(), any::<i64>(), 0..4);
    map_of_structs: btree_map(any::<String>(), inner(), 0..4);
    map_of_maps: btree_map(any::<String>(), btree_map(any::<String>(), any::<i64>(), 0..4), 0..4);
    map_of_enums: btree_map(any::<String>(), mixed(), 0..4);
    value: bencode_value();
}

// Other properties

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct NamedSubset {
    id: u32,
    name: String,
    #[serde(default)]
    count: i64,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct Two(i64, i64);

/// The outcome of reading a list of `len` integers as a type that has exactly two of them.
fn expect_two<T: Debug>(items: &[i64], result: &serde_bencode::Result<T>) -> Result<(), String> {
    match (items.len() == 2, result) {
        (true, Ok(_)) | (false, Err(_)) => Ok(()),
        _ => Err(format!(
            "a list of {} items was read as {result:?}",
            items.len()
        )),
    }
}

proptest! {
    #![proptest_config(config())]

    /// Fields the target type does not know are skipped, whatever they contain.
    #[test]
    fn unknown_fields_are_skipped(a in named(), b in named()) {
        let bytes = serde_bencode::to_bytes(&vec![&a, &b]).unwrap();
        let decoded: Vec<NamedSubset> = serde_bencode::from_bytes(&bytes).unwrap();

        let subset = |n: &Named| NamedSubset { id: n.id, name: n.name.clone(), count: n.count };
        prop_assert_eq!(decoded, vec![subset(&a), subset(&b)]);
    }

    /// A list with the wrong number of items is an error for tuples and arrays, not a panic or
    /// a truncated value.
    #[test]
    fn tuples_and_arrays_reject_lists_of_the_wrong_length(items in vec(any::<i64>(), 0..5)) {
        let bytes = serde_bencode::to_bytes(&items).unwrap();
        let nested = serde_bencode::to_bytes(&vec![&items, &items]).unwrap();

        let results = [
            expect_two(&items, &serde_bencode::from_bytes::<(i64, i64)>(&bytes)),
            expect_two(&items, &serde_bencode::from_bytes::<[i64; 2]>(&bytes)),
            expect_two(&items, &serde_bencode::from_bytes::<Vec<(i64, i64)>>(&nested)),
            expect_two(&items, &serde_bencode::from_bytes::<Vec<[i64; 2]>>(&nested)),
        ];
        for result in results {
            result.map_err(TestCaseError::fail)?;
        }
    }

    // Minimal case: `li0ei0ei0ee` deserializes as `Two(0, 0)`, the third item is dropped.
    // Same cause as the `tuple_struct` round-trip failure: the closing `e` is not required.
    #[test]
    #[ignore = "tuple structs accept lists that are too long, see https://github.com/toby/serde-bencode/issues/37"]
    fn tuple_structs_reject_lists_of_the_wrong_length(items in vec(any::<i64>(), 0..5)) {
        let bytes = serde_bencode::to_bytes(&items).unwrap();

        expect_two(&items, &serde_bencode::from_bytes::<Two>(&bytes)).map_err(TestCaseError::fail)?;
    }

    /// Bencode integers have no size limit. Unsigned types read values above `i64::MAX`, `i64`
    /// and `Value` (which holds an `i64`) return an error instead of a wrapped number.
    #[test]
    fn integers_above_i64_max_round_trip_into_unsigned_types(
        a in (i64::MAX.unsigned_abs() + 1)..=u64::MAX,
        b in any::<u64>(),
    ) {
        let checks = [
            typed_round_trip(&a),
            typed_round_trip(&vec![a, b]),
            typed_round_trip(&(a, b)),
            typed_round_trip(&Fields { first: a, last: 1 }),
            typed_round_trip(&BTreeMap::from([("a".to_string(), a), ("b".to_string(), b)])),
            typed_round_trip(&vec![Variants::Newtype(a), Variants::Tuple(b, 1)]),
            typed_round_trip(&Untagged64::Unsigned(a)),
        ];
        for check in checks {
            check.map_err(TestCaseError::fail)?;
        }

        let bytes = serde_bencode::to_bytes(&a).unwrap();
        prop_assert!(serde_bencode::from_bytes::<i64>(&bytes).is_err());
        prop_assert!(serde_bencode::from_bytes::<Value>(&bytes).is_err());
    }

    /// Only the integers 0 and 1 are booleans.
    #[test]
    fn booleans_reject_other_integers(n in any::<i64>()) {
        let bytes = serde_bencode::to_bytes(&n).unwrap();

        match serde_bencode::from_bytes::<bool>(&bytes) {
            Ok(decoded) => prop_assert_eq!(i64::from(decoded), n),
            Err(_) => prop_assert!(n != 0 && n != 1),
        }
    }

    /// Only strings with exactly one character are characters.
    #[test]
    fn characters_reject_other_strings(s in "\\PC{0,3}") {
        let bytes = serde_bencode::to_bytes(&s).unwrap();

        let mut chars = s.chars();
        let expected = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        };
        prop_assert_eq!(serde_bencode::from_bytes::<char>(&bytes).ok(), expected);
    }
}

/// Untagged enums are deserialized through `deserialize_any`.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(untagged)]
enum Untagged64 {
    Unsigned(u64),
    Text(String),
}
