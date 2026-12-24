//! How this process gets memory from the system and gives it back.

/// Keep glibc from holding on to memory the program has freed. Call before
/// anything else allocates.
///
/// Left alone, glibc raises its mmap and trim thresholds to the largest
/// buffer it has seen freed, up to 32 and 64 MB. From then on the buffers for
/// a compressed list or a photo come out of an arena and stay there, in each
/// of up to eight arenas per core. Setting the thresholds turns that off.
///
/// Private memory after 8,000 mixed requests on a small database, and CPU time
/// per 1,000 of them: 84 MB and 1.12 s with glibc's defaults, 36 MB and 1.06 s
/// with these numbers, 31 MB and 1.17 s with four arenas and 128 kB.
///
/// Other systems keep their own allocator's behavior.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    for (option, value, variable) in [
        (libc::M_ARENA_MAX, 8, "MALLOC_ARENA_MAX"),
        (
            libc::M_MMAP_THRESHOLD,
            1024 * 1024,
            "MALLOC_MMAP_THRESHOLD_",
        ),
        (
            libc::M_TRIM_THRESHOLD,
            1024 * 1024,
            "MALLOC_TRIM_THRESHOLD_",
        ),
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
        const CHILD: &str = "LIFIC_TEST_ALLOCATOR_CHILD";
        // In a process of its own: this one's arenas may hold enough free
        // space from other tests to serve any size without a mapping.
        if std::env::var_os(CHILD).is_none() {
            let name = "memory::tests::a_large_buffer_does_not_change_how_later_ones_are_kept";
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let output = String::from_utf8_lossy(&child.stdout);
            assert!(output.contains("1 passed"), "{output}");
            return;
        }
        super::tune_allocator();
        for size in [8_000_000, 5_000_001, 2_000_001] {
            assert!(has_its_own_mapping(size), "{size} bytes");
        }
    }
}
