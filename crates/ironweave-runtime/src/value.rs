//! Field values accepted by the graph executor.

mod sealed {
    pub trait Sealed {}
}

/// A value whose contents cannot change through a shared reference.
///
/// State maps share these values across sibling nodes and retained snapshots.
/// Use scalars, owned strings, JSON values, or collections of supported values.
/// A structured application type can be converted to and from `serde_json::Value`
/// at the graph boundary. Capture clients and other mutable capabilities in node closures.
///
/// A shared mutable cell would let a failed node change an already committed revision.
///
/// ```compile_fail
/// use ironweave_runtime::GraphBuilder;
/// use std::sync::{Arc, atomic::AtomicUsize};
/// let graph = GraphBuilder::<Arc<AtomicUsize>>::new("graph-v1", "state-v1");
/// ```
pub trait StateValue: sealed::Sealed + Clone + Send + Sync + 'static {}

impl<T> StateValue for T where T: sealed::Sealed + Clone + Send + Sync + 'static {}

macro_rules! scalar_values {
    ($($value:ty),+ $(,)?) => {
        $(impl sealed::Sealed for $value {})+
    };
}

scalar_values!(
    (),
    bool,
    char,
    String,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    f32,
    f64,
    serde_json::Value,
);

impl<V: StateValue> sealed::Sealed for Vec<V> {}
impl<V: StateValue> sealed::Sealed for Option<V> {}
impl<V: StateValue> sealed::Sealed for std::collections::BTreeMap<String, V> {}
