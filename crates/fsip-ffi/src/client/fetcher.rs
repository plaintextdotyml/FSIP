//! Callback fetcher: the library asks, the caller supplies bytes (file, HTTP …).

use std::ffi::{CString, c_char, c_void};
use std::future::Future;

use fsip_delivery::{FetchError, Fetcher};

use crate::handle::{self, impl_handle};
use crate::mem;
use crate::status::{self, FfiError, FsipStatus};

/// Holds the result of a fetch (valid only inside the callback).
pub struct FsipFetchResult {
    data: Option<Vec<u8>>,
    max_bytes: usize,
}

/// Callback: loads `url` (UTF-8) with at most `max_bytes` bytes and passes them via
/// `fsip_fetch_result_set(result, …)`. Returns `FSIP_STATUS_OK`,
/// `FSIP_STATUS_ERR_NOT_FOUND` (404 – e.g. ends the root chain) or another
/// error (network). Called only on the thread of the triggering call.
pub type FsipFetchFn = Option<
    unsafe extern "C" fn(
        user: *mut c_void,
        url: *const c_char,
        max_bytes: usize,
        result: *mut FsipFetchResult,
    ) -> FsipStatus,
>;

pub(crate) struct CallbackFetcher {
    f: unsafe extern "C" fn(*mut c_void, *const c_char, usize, *mut FsipFetchResult) -> FsipStatus,
    user: *mut c_void,
}

// SAFETY: The callback is only used synchronously on the calling thread; `user` belongs
// to the caller, who per the docs ensures thread safety of its context.
unsafe impl Send for CallbackFetcher {}
// SAFETY: as above.
unsafe impl Sync for CallbackFetcher {}

impl CallbackFetcher {
    fn call(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
        let c = CString::new(url).map_err(|_| FetchError::Forbidden(url.to_owned()))?;
        let mut res = FsipFetchResult {
            data: None,
            max_bytes,
        };
        // SAFETY: caller's callback with pointers valid for the duration of the call.
        let st = unsafe { (self.f)(self.user, c.as_ptr(), max_bytes, &raw mut res) };
        match (st, res.data) {
            (FsipStatus::Ok, Some(d)) => Ok(d),
            (FsipStatus::Ok, None) => Err(FetchError::Network(format!(
                "{url}: callback returned no data (fsip_fetch_result_set missing)"
            ))),
            (FsipStatus::ErrNotFound, _) => Err(FetchError::NotFound(url.to_owned())),
            (FsipStatus::ErrTooLarge, _) => Err(FetchError::TooLarge {
                limit: max_bytes,
                url: url.to_owned(),
            }),
            (other, _) => Err(FetchError::Network(format!(
                "{url}: callback reports {}",
                other.code_name()
            ))),
        }
    }
}

impl Fetcher for CallbackFetcher {
    fn fetch(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Vec<u8>, FetchError>> + Send {
        std::future::ready(self.call(url, max_bytes))
    }
}

/// Callback fetcher (opaque). Thread-safe as far as the callback is.
pub struct FsipFetcher {
    magic: u64,
    pub(crate) inner: CallbackFetcher,
}

impl_handle!(FsipFetcher, CallbackFetcher, 0x4653_4950_4645_5443);

/// Creates a fetcher. `user` is passed to the callback unchanged.
/// Free with `fsip_fetcher_free`.
///
/// # Safety
/// `out` is valid; `fetch` stays valid as long as the fetcher lives.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_fetcher_new(
    fetch: FsipFetchFn,
    user: *mut c_void,
    out: *mut *mut FsipFetcher,
) -> FsipStatus {
    // SAFETY: see function docs.
    unsafe { mem::reset(out, std::ptr::null_mut()) };
    status::run(|| {
        let f = fetch.ok_or_else(|| FfiError::new(FsipStatus::ErrNull, "fetch is NULL"))?;
        let h = FsipFetcher::new_handle(CallbackFetcher { f, user });
        // SAFETY: see function docs.
        unsafe { handle::write(out, h) }
    })
}

/// Frees a fetcher and sets `*fetcher` to NULL.
///
/// # Safety
/// `fetcher` is NULL or points to NULL or a valid handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_fetcher_free(fetcher: *mut *mut FsipFetcher) {
    // SAFETY: see function docs.
    status::run_void(|| unsafe { handle::free(fetcher) });
}

/// Passes the loaded bytes (they are copied). Call only inside the callback.
/// `FSIP_STATUS_ERR_TOO_LARGE` if `len > max_bytes`.
///
/// # Safety
/// `result` comes from the running callback; `data` points to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsip_fetch_result_set(
    result: *mut FsipFetchResult,
    data: *const u8,
    len: usize,
) -> FsipStatus {
    status::run(|| {
        if result.is_null() {
            return Err(FfiError::new(FsipStatus::ErrNull, "result is NULL"));
        }
        // SAFETY: see function docs.
        let r = unsafe { &mut *result };
        if len > r.max_bytes {
            return Err(FfiError::new(
                FsipStatus::ErrTooLarge,
                format!("{len} bytes > limit {}", r.max_bytes),
            ));
        }
        // SAFETY: see function docs.
        let d = unsafe { mem::bytes(data, len, "data") }?;
        r.data = Some(d.to_vec());
        Ok(())
    })
}

/// Fetcher of a handle (NULL allowed if `optional`).
///
/// # Safety
/// As for [`handle::get`].
pub(crate) unsafe fn fetcher<'a>(
    p: *const FsipFetcher,
) -> crate::status::FfiResult<&'a CallbackFetcher> {
    // SAFETY: guaranteed by the caller.
    Ok(&unsafe { handle::get(p) }?.inner)
}
