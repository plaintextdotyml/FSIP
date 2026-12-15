//! Opaque handles: a `Box` with a tag (type check) behind a pointer.
//!
//! * Create: `fsip_<type>_new…(…, &out)` writes a new handle to `out`.
//! * Free: `fsip_<type>_free(&handle)` frees **and sets the pointer to NULL**;
//!   a second call with the same variable is therefore harmless.
//! * Every access checks for NULL and the type tag (`FSIP_STATUS_ERR_HANDLE`).
//! * Mutable state is behind a lock: handles may be used from several
//!   threads, but not freed and used at the same time.

use crate::status::{FfiError, FfiResult, FsipStatus};

/// Type with a tag.
pub(crate) trait HandleType {
    /// Tag (arbitrary, distinct per type).
    const MAGIC: u64;
    /// Name for error messages.
    const NAME: &'static str;
    /// Tag of the value.
    fn magic(&self) -> u64;
}

/// Ties a handle type (`struct $name { magic: u64, inner: $inner }`) to
/// its tag. The struct is spelled out in the source so cbindgen emits it
/// as an opaque type in the header.
macro_rules! impl_handle {
    ($name:ident, $inner:ty, $magic:expr) => {
        impl $crate::handle::HandleType for $name {
            const MAGIC: u64 = $magic;
            const NAME: &'static str = stringify!($name);
            fn magic(&self) -> u64 {
                self.magic
            }
        }

        impl $name {
            #[allow(dead_code)]
            pub(crate) fn new_handle(inner: $inner) -> *mut $name {
                Box::into_raw(Box::new($name {
                    magic: <$name as $crate::handle::HandleType>::MAGIC,
                    inner,
                }))
            }
        }
    };
}
pub(crate) use impl_handle;

/// Borrows a handle.
///
/// # Safety
/// `p` is NULL or a live handle created by this library.
pub(crate) unsafe fn get<'a, T: HandleType>(p: *const T) -> FfiResult<&'a T> {
    if p.is_null() {
        return Err(FfiError::new(
            FsipStatus::ErrHandle,
            format!("{} is NULL", T::NAME),
        ));
    }
    // SAFETY: guaranteed by the caller.
    let r = unsafe { &*p };
    if r.magic() != T::MAGIC {
        return Err(FfiError::new(
            FsipStatus::ErrHandle,
            format!("{}: invalid or freed handle", T::NAME),
        ));
    }
    Ok(r)
}

/// Frees a handle and sets `*pp` to NULL. NULL and `*pp == NULL` are allowed.
///
/// # Safety
/// `pp` is NULL or points to a pointer that is NULL or a valid handle.
pub(crate) unsafe fn free<T: HandleType>(pp: *mut *mut T) {
    if pp.is_null() {
        return;
    }
    // SAFETY: guaranteed by the caller.
    let p = unsafe { pp.replace(std::ptr::null_mut()) };
    if p.is_null() {
        return;
    }
    // SAFETY: valid handle (caller guarantee); check the tag before freeing.
    if unsafe { (*p).magic() } != T::MAGIC {
        return;
    }
    // SAFETY: comes from `Box::into_raw` in `new_handle`.
    drop(unsafe { Box::from_raw(p) });
}

/// Writes a new handle to `out`.
///
/// # Safety
/// `out` is NULL or valid.
pub(crate) unsafe fn write<T>(out: *mut *mut T, h: *mut T) -> FfiResult<()> {
    if out.is_null() {
        // Otherwise the handle would leak.
        // SAFETY: `h` comes from `Box::into_raw`.
        drop(unsafe { Box::from_raw(h) });
        return Err(FfiError::new(FsipStatus::ErrNull, "output handle is NULL"));
    }
    // SAFETY: valid per caller.
    unsafe { out.write(h) };
    Ok(())
}
