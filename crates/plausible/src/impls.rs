//! `ArbitraryIn` for the types of the standard library.

use crate::{ArbitraryIn, Result, Unstructured, UnstructuredExt};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};
use std::ffi::{CString, OsString};
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::num::*;
use std::ops::{Bound, Range, RangeFrom, RangeInclusive, RangeTo, RangeToInclusive};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

/// Types that hold no other value: they ignore the context.
macro_rules! leaves {
    ($($ty:ty),* $(,)?) => {$(
        impl<'a, C: ?Sized> ArbitraryIn<'a, C> for $ty {
            fn arbitrary_in(u: &mut Unstructured<'a>, _: &mut C) -> Result<Self> {
                u.arbitrary()
            }
        }
    )*};
}

leaves!(
    (),
    bool,
    char,
    f32,
    f64,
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
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    AtomicBool,
    AtomicUsize,
    AtomicIsize,
    String,
    CString,
    OsString,
    PathBuf,
    Box<str>,
    Rc<str>,
    Arc<str>,
    Duration,
    IpAddr,
    Ipv4Addr,
    Ipv6Addr,
    SocketAddr,
    SocketAddrV4,
    SocketAddrV6,
);

// The bytes may live longer than the borrow, so a derived type can have a lifetime of its own.
impl<'a: 'b, 'b, C: ?Sized> ArbitraryIn<'a, C> for &'b str {
    fn arbitrary_in(u: &mut Unstructured<'a>, _: &mut C) -> Result<Self> {
        u.arbitrary::<&'a str>()
    }
}

impl<'a: 'b, 'b, C: ?Sized> ArbitraryIn<'a, C> for &'b [u8] {
    fn arbitrary_in(u: &mut Unstructured<'a>, _: &mut C) -> Result<Self> {
        u.arbitrary::<&'a [u8]>()
    }
}

/// Types that wrap one value.
macro_rules! wrappers {
    ($($ty:ident = $new:expr),* $(,)?) => {$(
        impl<'a, C: ?Sized, T: ArbitraryIn<'a, C>> ArbitraryIn<'a, C> for $ty<T> {
            fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
                T::arbitrary_in(u, cx).map($new)
            }
        }
    )*};
}

wrappers!(
    Box = Box::new,
    Rc = Rc::new,
    Arc = Arc::new,
    Cell = Cell::new,
    RefCell = RefCell::new,
    Mutex = Mutex::new,
    RwLock = RwLock::new,
    Reverse = Reverse,
    Wrapping = Wrapping,
    RangeFrom = |start| start..,
    RangeTo = |end| ..end,
    RangeToInclusive = |end| ..=end,
);

impl<'a, C, B> ArbitraryIn<'a, C> for Cow<'_, B>
where
    C: ?Sized,
    B: ToOwned + ?Sized,
    B::Owned: ArbitraryIn<'a, C>,
{
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        u.arbitrary_in(cx).map(Cow::Owned)
    }
}

impl<C: ?Sized, T: ?Sized> ArbitraryIn<'_, C> for PhantomData<T> {
    fn arbitrary_in(_: &mut Unstructured<'_>, _: &mut C) -> Result<Self> {
        Ok(PhantomData)
    }
}

impl<'a, C: ?Sized, T: ArbitraryIn<'a, C>> ArbitraryIn<'a, C> for Option<T> {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        u.arbitrary::<bool>()?.then(|| u.arbitrary_in(cx)).transpose()
    }
}

impl<'a, C, T, E> ArbitraryIn<'a, C> for std::result::Result<T, E>
where
    C: ?Sized,
    T: ArbitraryIn<'a, C>,
    E: ArbitraryIn<'a, C>,
{
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        Ok(if u.arbitrary()? { Ok(u.arbitrary_in(cx)?) } else { Err(u.arbitrary_in(cx)?) })
    }
}

impl<'a, C: ?Sized, T: ArbitraryIn<'a, C>> ArbitraryIn<'a, C> for Bound<T> {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        Ok(match u.int_in_range(0..=2)? {
            0 => Bound::Unbounded,
            1 => Bound::Included(u.arbitrary_in(cx)?),
            _ => Bound::Excluded(u.arbitrary_in(cx)?),
        })
    }
}

/// The lower value first, as `Arbitrary` does.
fn ordered<'a, C, T>(u: &mut Unstructured<'a>, cx: &mut C) -> Result<(T, T)>
where
    C: ?Sized,
    T: ArbitraryIn<'a, C> + PartialOrd,
{
    let (a, b) = u.arbitrary_in::<(T, T), _>(cx)?;
    Ok(if b < a { (b, a) } else { (a, b) })
}

impl<'a, C: ?Sized, T: ArbitraryIn<'a, C> + PartialOrd> ArbitraryIn<'a, C> for Range<T> {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        ordered(u, cx).map(|(start, end)| start..end)
    }
}

impl<'a, C: ?Sized, T: ArbitraryIn<'a, C> + PartialOrd> ArbitraryIn<'a, C> for RangeInclusive<T> {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        ordered(u, cx).map(|(start, end)| start..=end)
    }
}

impl<'a, C: ?Sized, T: ArbitraryIn<'a, C>, const N: usize> ArbitraryIn<'a, C> for [T; N] {
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        let items = (0..N).map(|_| u.arbitrary_in(cx)).collect::<Result<Vec<T>>>()?;
        match items.try_into() {
            Ok(array) => Ok(array),
            Err(_) => unreachable!("the Vec has N items"),
        }
    }
}

/// Collections of one element type, with the bound that the collection puts on it.
macro_rules! collections {
    ($($ty:ty: $bound:path),* $(,)?) => {$(
        impl<'a, C: ?Sized, T: ArbitraryIn<'a, C> + $bound> ArbitraryIn<'a, C> for $ty {
            fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
                u.arbitrary_collection_in::<T, _, _>(cx)
            }
        }
    )*};
}

collections!(
    Vec<T>: Sized,
    VecDeque<T>: Sized,
    LinkedList<T>: Sized,
    Box<[T]>: Sized,
    Rc<[T]>: Sized,
    Arc<[T]>: Sized,
    BTreeSet<T>: Ord,
    BinaryHeap<T>: Ord,
);

impl<'a, C, T, S> ArbitraryIn<'a, C> for HashSet<T, S>
where
    C: ?Sized,
    T: ArbitraryIn<'a, C> + Eq + Hash,
    S: BuildHasher + Default,
{
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        u.arbitrary_collection_in::<T, _, _>(cx)
    }
}

impl<'a, C, K, V, S> ArbitraryIn<'a, C> for HashMap<K, V, S>
where
    C: ?Sized,
    K: ArbitraryIn<'a, C> + Eq + Hash,
    V: ArbitraryIn<'a, C>,
    S: BuildHasher + Default,
{
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        u.arbitrary_collection_in::<(K, V), _, _>(cx)
    }
}

impl<'a, C, K, V> ArbitraryIn<'a, C> for BTreeMap<K, V>
where
    C: ?Sized,
    K: ArbitraryIn<'a, C> + Ord,
    V: ArbitraryIn<'a, C>,
{
    fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut C) -> Result<Self> {
        u.arbitrary_collection_in::<(K, V), _, _>(cx)
    }
}

/// Tuples generate their items from left to right.
macro_rules! tuples {
    () => {};
    ($head:ident $($tail:ident)*) => {
        impl<'a, Cx: ?Sized, $head: ArbitraryIn<'a, Cx>, $($tail: ArbitraryIn<'a, Cx>),*>
            ArbitraryIn<'a, Cx> for ($head, $($tail,)*)
        {
            fn arbitrary_in(u: &mut Unstructured<'a>, cx: &mut Cx) -> Result<Self> {
                Ok(($head::arbitrary_in(u, cx)?, $($tail::arbitrary_in(u, cx)?,)*))
            }
        }
        tuples!($($tail)*);
    };
}

tuples!(A B C D E F G H I J K L);
