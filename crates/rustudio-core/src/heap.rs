//! Giving freed memory back to the system.
//!
//! glibc keeps what a program frees: after a place load the thousands of
//! small blocks behind it (the file's property tables before they are shared,
//! decoded images, asset bytes) stayed in the process for good. On Linux the
//! editor held the same 1.8 GB with the compact property store as without
//! it, where Windows fell by 1 GB. `malloc_trim` returns the free pages; it
//! is called at the two moments a lot was just freed.

/// Returns free heap pages to the system (glibc, and bionic on Android;
/// nothing elsewhere, where the allocator does it by itself).
pub fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: malloc_trim only releases memory the allocator holds free.
        unsafe {
            libc::malloc_trim(0);
        }
    }
    #[cfg(target_os = "android")]
    {
        // bionic's allocators (scudo, jemalloc) keep freed pages for a
        // while too; `mallopt(M_PURGE, 0)` (malloc.h, API 28+) returns
        // them now, as malloc_trim does on glibc. What the process holds
        // is what `lmkd` judges it by, so a place closed or a Play session
        // ended should show in the resident size at once.
        const M_PURGE: libc::c_int = -101;
        extern "C" {
            // (bionic's; the libc crate doesn't declare it for Android)
            fn mallopt(param: libc::c_int, value: libc::c_int) -> libc::c_int;
        }
        // SAFETY: mallopt with M_PURGE only releases memory the allocator
        // holds free; an unknown option (an older bionic) returns 0.
        unsafe {
            mallopt(M_PURGE, 0);
        }
    }
}

/// Outcome of Android's post-session allocator purge.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeepTrim {
    pub api_level: libc::c_int,
    /// `M_PURGE_ALL` (-104) or the `M_PURGE` (-101) fallback actually used.
    pub option: libc::c_int,
    /// bionic's `mallopt` return value: 1 on success, 0 when unsupported.
    pub status: libc::c_int,
}

#[cfg(any(target_os = "android", test))]
fn deep_purge_option(api_level: libc::c_int) -> libc::c_int {
    const M_PURGE: libc::c_int = -101;
    const M_PURGE_ALL: libc::c_int = -104;
    if api_level >= 34 { M_PURGE_ALL } else { M_PURGE }
}

/// Full post-session purge for a background thread, after the session's
/// owners have been dropped. `M_PURGE_ALL` examines every allocator region
/// and can take over twice as long as `M_PURGE` (bionic malloc.h, API 34+),
/// so ordinary UI/load cleanup keeps using [`trim`].
#[cfg(target_os = "android")]
pub fn trim_deep() -> DeepTrim {
    const M_PURGE: libc::c_int = -101;
    const M_PURGE_ALL: libc::c_int = -104;
    unsafe extern "C" {
        // bionic symbols; the libc crate does not declare either for Android.
        // android_get_device_api_level is API 24+ (the app's minSdk is 26).
        fn mallopt(param: libc::c_int, value: libc::c_int) -> libc::c_int;
        fn android_get_device_api_level() -> libc::c_int;
    }
    // SAFETY: both functions take plain values and have no pointer
    // preconditions. mallopt dispatches through bionic's allocator lock.
    let api_level = unsafe { android_get_device_api_level() };
    let mut option = deep_purge_option(api_level);
    // SAFETY: these options only release unused allocator pages.
    let mut status = unsafe { mallopt(option, 0) };
    if option == M_PURGE_ALL && status != 1 {
        option = M_PURGE;
        // SAFETY: supported since API 28; older bionic safely returns 0.
        status = unsafe { mallopt(option, 0) };
    }
    DeepTrim { api_level, option, status }
}

/// Called every frame with whether assets are still loading: trims once,
/// a second after a burst of loading ends.
pub fn settle(busy: bool) {
    use std::sync::Mutex;
    use std::time::Instant;
    static STATE: Mutex<(bool, Option<Instant>)> = Mutex::new((false, None));
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if busy {
        *s = (true, None);
    } else if s.0 {
        match s.1 {
            None => s.1 = Some(Instant::now()),
            Some(t) if t.elapsed().as_secs_f32() >= 1.0 => {
                *s = (false, None);
                drop(s);
                trim();
            }
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_purge_is_gated_by_bionics_api_level() {
        assert_eq!(deep_purge_option(26), -101);
        assert_eq!(deep_purge_option(28), -101);
        assert_eq!(deep_purge_option(33), -101);
        assert_eq!(deep_purge_option(34), -104);
        assert_eq!(deep_purge_option(36), -104);
    }
}
