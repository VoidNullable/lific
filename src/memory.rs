//! How this process gets memory from the system and gives it back.

/// Keep glibc from holding on to memory the program has freed. Call before
/// anything else allocates.
///
/// Left alone, glibc raises its mmap and trim thresholds to the largest
/// buffer it has seen freed, up to 32 and 64 MB. From then on the buffers for
/// a compressed list or a photo come out of an arena and stay there, in each
/// of up to eight arenas per core. Setting the thresholds turns that off.
/// After four bursts of mixed requests on a 310 MB database this held 73 MB
/// of private memory where the defaults held 188.
///
/// Other systems keep their own allocator's behavior.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    for (option, value, variable) in [
        (libc::M_ARENA_MAX, 2, "MALLOC_ARENA_MAX"),
        (libc::M_MMAP_THRESHOLD, 128 * 1024, "MALLOC_MMAP_THRESHOLD_"),
        (libc::M_TRIM_THRESHOLD, 128 * 1024, "MALLOC_TRIM_THRESHOLD_"),
    ] {
        // Whoever sets glibc's own variables means it.
        if std::env::var_os(variable).is_none() {
            // SAFETY: mallopt only takes two integers, and no other thread
            // exists yet.
            unsafe {
                libc::mallopt(option, value);
            }
        }
    }
}

/// Return freed memory the allocator still holds to the system. Takes a few
/// milliseconds and blocks other allocations, so only when nothing is going on.
pub fn return_freed() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim has no preconditions.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    /// Whether glibc gave `size` bytes a mapping of their own, which goes back
    /// to the system the moment it is freed. Such a block fills whole pages,
    /// less a header of 16 or 24 bytes.
    fn has_its_own_mapping(size: usize) -> bool {
        // SAFETY: the pointer comes from malloc and is freed once, after use.
        unsafe {
            let block = libc::malloc(size);
            assert!(!block.is_null());
            let usable = libc::malloc_usable_size(block);
            libc::free(block);
            usable % 4096 >= 4096 - 32
        }
    }

    #[test]
    fn a_large_buffer_does_not_change_how_later_ones_are_kept() {
        super::tune_allocator();
        for size in [8_000_000, 5_000_001, 2_000_001] {
            assert!(has_its_own_mapping(size), "{size} bytes");
        }
    }
}
