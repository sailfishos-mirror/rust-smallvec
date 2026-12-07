//! Methods and impls with no direct test (smallvec#944).
//!
//! `try_*` and `shrink_to` are in `tests/allocator.rs`; `from_elem`,
//! `inline_with_length` and the panic behaviour of `retain_mut` / `dedup_by`
//! are in `tests/panic_safety.rs`.
mod common;

use {
    common::{
        DropLog,
        Tracked
    },
    smallvec::{
        SmallVec,
        SmallVecError
    },
    std::{
        alloc::Layout,
        mem::MaybeUninit,
        panic::{
            AssertUnwindSafe,
            catch_unwind
        }
    }
};

// ---------------------------------------------------------------- pop_if

#[test]
fn pop_if() {
    let mut v: SmallVec<i32, 2> = SmallVec::from([1, 2, 3]);

    assert_eq!(v.pop_if(|last| *last == 3), Some(3));
    assert_eq!(v.as_ref(), [1, 2]);

    assert_eq!(v.pop_if(|last| *last == 99), None);
    assert_eq!(v.as_ref(), [1, 2]);

    // the predicate may change the item before deciding, and the change stays
    assert_eq!(
        v.pop_if(|last| {
            *last += 10;
            false
        }),
        None
    );
    assert_eq!(v.as_ref(), [1, 12]);

    // empty: the predicate is not called
    let mut empty: SmallVec<i32, 2> = SmallVec::new();
    assert_eq!(empty.pop_if(|_| panic!("called on an empty vec")), None);
}

// ------------------------------------------------------------ resize_with

#[test]
fn resize_with_calls_the_closure_only_for_added_items_in_order() {
    for items in [&[1, 2][..], &[1, 2, 3, 4][..]] {
        let mut v: SmallVec<i32, 3> = items.iter().copied().collect();
        let first_new = v.len() as i32;

        let mut calls = 0;
        v.resize_with(7, || {
            calls += 1;
            calls * 100
        });
        assert_eq!(calls, 7 - first_new);
        assert_eq!(
            &v[first_new as usize..],
            (1..=calls).map(|call| call * 100).collect::<Vec<_>>()
        );

        // shrinking and the same length never call it
        v.resize_with(3, || panic!("called while shrinking"));
        assert_eq!(v.len(), 3);
        v.resize_with(3, || panic!("called at the same length"));
        assert_eq!(v.len(), 3);
    }
}

// ----------------------------------------- dedup_by_key / dedup_by /
// retain_mut

#[test]
fn dedup_by_key_with_a_non_trivial_key() {
    let mut v: SmallVec<i32, 2> = SmallVec::from([11, 12, 21, 22, 23, 11, 19]);
    v.dedup_by_key(|item| *item / 10);
    assert_eq!(v.as_ref(), [11, 21, 11]);
}

#[test]
fn dedup_by_passes_the_later_element_first() {
    let mut v: SmallVec<i32, 2> = SmallVec::from([1, 2, 2, 3]);
    let mut calls = Vec::new();
    v.dedup_by(|later, earlier| {
        calls.push((*later, *earlier));
        later == earlier
    });
    // The second argument is the last element that was kept.
    assert_eq!(calls, [(2, 1), (2, 2), (3, 2)]);
    assert_eq!(v.as_ref(), [1, 2, 3]);
}

#[test]
fn retain_mut_can_mutate_before_deciding() {
    let mut v: SmallVec<i32, 2> = SmallVec::from([1, 2, 3, 4, 5, 6]);
    v.retain_mut(|item| {
        *item *= 2;
        *item % 3 != 0
    });
    assert_eq!(v.as_ref(), [2, 4, 8, 10]);
}

// ----------------------------------------------------- the *_copy methods

#[test]
fn extend_from_slice_copy() {
    let mut v: SmallVec<u32, 4> = SmallVec::from([1, 2, 3]);
    v.extend_from_slice_copy(&[]);
    assert_eq!(v.as_ref(), [1, 2, 3]);
    assert!(!v.spilled());

    // spills during the call
    v.extend_from_slice_copy(&[4, 5]);
    assert!(v.spilled());
    assert_eq!(v.as_ref(), [1, 2, 3, 4, 5]);

    let mut empty: SmallVec<u32, 0> = SmallVec::new();
    empty.extend_from_slice_copy(&[7, 8]);
    assert_eq!(empty.as_ref(), [7, 8]);
}

#[test]
fn extend_from_within_copy() {
    let mut v: SmallVec<u32, 4> = SmallVec::from([1, 2, 3]);
    v.extend_from_within_copy(1..1);
    assert_eq!(v.as_ref(), [1, 2, 3]);

    // fits inline
    v.extend_from_within_copy(..1);
    assert_eq!(v.as_ref(), [1, 2, 3, 1]);
    assert!(!v.spilled());

    // the reserve moves the buffer, so the source must be read after it
    v.extend_from_within_copy(1..);
    assert!(v.spilled());
    assert_eq!(v.as_ref(), [1, 2, 3, 1, 2, 3, 1]);

    let mut full: SmallVec<u32, 2> = SmallVec::with_capacity(3);
    full.extend_from_slice_copy(&[1, 2, 3]);
    assert_eq!(full.len(), full.capacity());
    full.extend_from_within_copy(..);
    assert_eq!(full.as_ref(), [1, 2, 3, 1, 2, 3]);
}

#[test]
fn insert_from_slice_copy() {
    let mut v: SmallVec<u32, 4> = SmallVec::from([1, 2]);
    v.insert_from_slice_copy(0, &[]);
    assert_eq!(v.as_ref(), [1, 2]);

    v.insert_from_slice_copy(0, &[7]);
    assert_eq!(v.as_ref(), [7, 1, 2]);
    assert!(!v.spilled());

    // middle, spilling during the call
    v.insert_from_slice_copy(2, &[8, 9]);
    assert_eq!(v.as_ref(), [7, 1, 8, 9, 2]);
    assert!(v.spilled());

    // end
    v.insert_from_slice_copy(5, &[3, 4]);
    assert_eq!(v.as_ref(), [7, 1, 8, 9, 2, 3, 4]);

    let mut empty: SmallVec<u32, 2> = SmallVec::new();
    empty.insert_from_slice_copy(0, &[1, 2, 3]);
    assert_eq!(empty.as_ref(), [1, 2, 3]);
}

// ------------------------------------------------------------- raw access

#[test]
fn raw_access() {
    let mut v: SmallVec<u8, 4> = SmallVec::new();
    // SAFETY: `as_mut_ptr` is valid for the capacity (4); both slots are
    // initialized before `set_len`.
    unsafe {
        v.as_mut_ptr().write(1);
        v.as_mut_ptr().add(1).write(2);
        v.set_len(2);
    }
    assert_eq!(v.as_ref(), [1, 2]);
    assert_eq!(v.as_ptr(), v.as_mut_ptr().cast_const());

    // SAFETY: the first three slots are initialized.
    let from_buffer = unsafe {
        SmallVec::<u8, 4>::inline_with_length_unchecked(
            [
                MaybeUninit::new(7),
                MaybeUninit::new(8),
                MaybeUninit::new(9),
                MaybeUninit::uninit()
            ],
            3
        )
    };
    assert_eq!(from_buffer.as_ref(), [7, 8, 9]);
    assert!(!from_buffer.spilled());

    // SAFETY: no slot needs to be initialized for length 0.
    let empty =
        unsafe { SmallVec::<u8, 4>::inline_with_length_unchecked([MaybeUninit::uninit(); 4], 0) };
    assert!(empty.is_empty());
}

// ------------------------------------------------------------ Box<[T]>

#[test]
fn box_conversions_drop_every_item_once() {
    for (count, spilled) in [(3, false), (6, true)] {
        let log = DropLog::new();
        let boxed: Box<[Tracked]> = log.items(0..count).into_boxed_slice();

        let small: SmallVec<Tracked, 4> = boxed.into();
        assert_eq!(small.spilled(), spilled, "{count} items");
        assert_eq!(small.len(), count);
        assert_eq!(log.count(), 0);

        let boxed: Box<[Tracked]> = small.into();
        assert_eq!(boxed.len(), count);
        assert_eq!(log.count(), 0);

        drop(boxed);
        log.assert_dropped_once(0..count);
    }
}

// ------------------------------------------------------- SmallVecError

#[test]
fn error_formatting() {
    let overflow = SmallVecError::CapacityOverflow;
    assert_eq!(format!("{overflow:?}"), "CapacityOverflow");
    assert_eq!(overflow.to_string(), "Allocation error: CapacityOverflow");

    let layout = Layout::new::<u64>();
    let failed = SmallVecError::AllocationError(layout);
    assert!(format!("{failed:?}").starts_with("AllocationError("));
    assert!(
        failed
            .to_string()
            .starts_with("Allocation error: AllocationError(")
    );

    fn assert_error<Type: std::error::Error>(_: &Type) {}
    assert_error(&overflow);
}

#[test]
fn capacity_overflow_panic_message() {
    let payload = catch_unwind(AssertUnwindSafe(|| {
        SmallVec::<u32, 2>::new().reserve(usize::MAX);
    }))
    .unwrap_err();
    let message = payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .expect("panic payload is not a string");
    assert_eq!(message, "capacity overflow");
}

// ------------------------------------------------------------ into_inner

#[test]
#[allow(deprecated)]
fn into_inner_returns_the_array_or_the_vec() {
    // wrong length: the vec comes back
    let v: SmallVec<i32, 4> = SmallVec::from([1, 2, 3]);
    let back = v.into_inner().unwrap_err();
    assert_eq!(back.as_ref(), [1, 2, 3]);

    // inline, exact length
    let v: SmallVec<i32, 3> = SmallVec::from([1, 2, 3]);
    assert_eq!(v.into_inner().unwrap(), [1, 2, 3]);

    // spilled and then shrunk to exactly INLINE items
    let log = DropLog::new();
    let mut v: SmallVec<Tracked, 3> = log.items(0..6).into_iter().collect();
    assert!(v.spilled());
    drop(v.drain(3..));
    assert!(v.spilled());
    assert_eq!(v.len(), 3);
    log.clear();

    let array = v.into_inner().ok().unwrap();
    assert_eq!(log.count(), 0, "the items moved, they were not dropped");
    drop(array);
    log.assert_dropped_once(0..3);
}

// ------------------------------------------------------------------ Debug

#[test]
fn debug_output() {
    for items in [&[1, 2, 3][..], &[1, 2, 3, 4, 5][..]] {
        let small: SmallVec<i32, 4> = items.iter().copied().collect();
        let vec = items.to_vec();
        assert_eq!(format!("{small:?}"), format!("{vec:?}"));
        assert_eq!(format!("{small:#?}"), format!("{vec:#?}"));
    }

    let small: SmallVec<i32, 4> = SmallVec::from([1, 2, 3]);
    let mut iterator = small.clone().into_iter();
    iterator.next();
    assert_eq!(format!("{iterator:?}"), "IntoIter([2, 3])");

    let mut small: SmallVec<i32, 2> = SmallVec::from([1, 2, 3, 4]);
    let mut vec = vec![1, 2, 3, 4];
    assert_eq!(
        format!("{:?}", small.drain(1..3)),
        format!("{:?}", vec.drain(1..3))
    );
    let mut small: SmallVec<i32, 2> = SmallVec::from([1, 2, 3, 4]);
    assert_eq!(format!("{:?}", small.drain(1..3)), "Drain([2, 3])");
}

// `Splice` and `ExtractIf` have hand-written formats, so they get exact
// expected strings.
#[test]
fn debug_output_of_splice() {
    let mut small: SmallVec<i32, 2> = SmallVec::from([1, 2, 3, 4]);
    let mut splice = small.splice(1..3, [9]);
    assert_eq!(format!("{splice:?}"), "Splice(Drain([2, 3]))");
    splice.next();
    assert_eq!(format!("{splice:?}"), "Splice(Drain([3]))");
}

#[test]
fn debug_output_of_extract_if() {
    // Today `extract_if` has already set the length to 0, so the format
    // always prints an empty list: `ExtractIf([])`. This test expects the
    // useful behaviour instead, printing the items that have not been
    // visited. Decide first which of the two is intended, and adjust.
    //
    // FAILS on current main.
    let mut small: SmallVec<i32, 2> = SmallVec::from([1, 2, 3, 4]);
    let mut iterator = small.extract_if(.., |item| *item % 2 == 1);
    assert_eq!(format!("{iterator:?}"), "ExtractIf([1, 2, 3, 4])");
    assert_eq!(iterator.next(), Some(1));
    assert_eq!(format!("{iterator:?}"), "ExtractIf([2, 3, 4])");
}
