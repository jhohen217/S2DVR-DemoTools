#[cfg(windows)]
use windows::Win32::Foundation::GetLastError;
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationProcessorCore,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};

#[derive(Debug, Clone)]
pub struct ProcessorTopology {
    pub p_cores: Vec<usize>,
    pub e_cores: Vec<usize>,
}

pub fn get_processor_topology() -> ProcessorTopology {
    #[cfg(windows)]
    {
        get_windows_topology()
    }
    #[cfg(not(windows))]
    {
        ProcessorTopology {
            p_cores: Vec::new(),
            e_cores: Vec::new(),
        }
    }
}

#[cfg(windows)]
fn get_windows_topology() -> ProcessorTopology {
    let mut buffer_size: u32 = 0;

    // First call to get buffer size
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut buffer_size);
    }

    let last_error = unsafe { GetLastError() };
    if buffer_size == 0 {
        eprintln!(
            "Failed to get processor info buffer size. Error: {:?}",
            last_error
        );
        return ProcessorTopology {
            p_cores: Vec::new(),
            e_cores: Vec::new(),
        };
    }

    let mut buffer: Vec<u8> = vec![0; buffer_size as usize];

    let result = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(buffer.as_mut_ptr() as *mut SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX),
            &mut buffer_size,
        )
    };

    if result.is_err() {
        eprintln!("Failed to get processor info. Error: {:?}", unsafe {
            GetLastError()
        });
        return ProcessorTopology {
            p_cores: Vec::new(),
            e_cores: Vec::new(),
        };
    }

    let mut cores = Vec::new();
    let mut offset = 0;
    while offset < buffer_size as usize {
        let entry = unsafe {
            &*(buffer.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)
        };

        if entry.Relationship == RelationProcessorCore {
            let core_info = unsafe { &entry.Anonymous.Processor };
            let efficiency_class = core_info.EfficiencyClass;

            for i in 0..core_info.GroupCount {
                let group_mask = unsafe { core_info.GroupMask.get_unchecked(i as usize) };
                cores.push((efficiency_class, group_mask.Mask));
            }
        }
        offset += entry.Size as usize;
    }

    order_logical_processors(&cores)
}

// The parser takes a prefix of this list for a manual thread limit. Give
// each physical core a worker before assigning any SMT siblings.
#[cfg(any(windows, test))]
fn order_logical_processors(cores: &[(u8, usize)]) -> ProcessorTopology {
    let highest = cores.iter().map(|&(class, _)| class).max().unwrap_or(0);
    let mut p_cores = Vec::new();
    let mut e_cores = Vec::new();
    for siblings in [false, true] {
        for &(class, mask) in cores {
            let pool = if class == highest {
                &mut p_cores
            } else {
                &mut e_cores
            };
            let first = mask & mask.wrapping_neg();
            let mut remaining = if siblings { mask ^ first } else { first };
            while remaining != 0 {
                pool.push(remaining & remaining.wrapping_neg());
                remaining &= remaining - 1;
            }
        }
    }
    ProcessorTopology { p_cores, e_cores }
}

#[test]
fn physical_cores_precede_siblings_within_each_pool() {
    let uniform = order_logical_processors(&[(0, 3), (0, 12), (0, 48), (0, 192)]);
    assert_eq!(uniform.p_cores, [1, 4, 16, 64, 2, 8, 32, 128]);
    assert!(uniform.e_cores.is_empty());
    let hybrid = order_logical_processors(&[(1, 5), (0, 2), (1, 40), (0, 16)]);
    assert_eq!(hybrid.p_cores, [1, 8, 4, 32]);
    assert_eq!(hybrid.e_cores, [2, 16]);
}

pub fn bind_thread_to_core(mask: usize) {
    #[cfg(windows)]
    unsafe {
        let _ = SetThreadAffinityMask(GetCurrentThread(), mask);
    }
}

/// Physical memory currently available to this process, in bytes.
///
/// Returns `None` when it cannot be determined, in which case callers must fall back to a
/// CPU-only decision rather than guessing a number.
#[cfg(windows)]
pub fn available_memory_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    Some(status.ullAvailPhys)
}

#[cfg(not(windows))]
pub fn available_memory_bytes() -> Option<u64> {
    // Linux/macOS detection not implemented; callers fall back to a CPU-only decision.
    None
}

/// Total physical memory, in bytes. `None` when it cannot be determined.
#[cfg(windows)]
pub fn total_memory_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    Some(status.ullTotalPhys)
}

#[cfg(not(windows))]
pub fn total_memory_bytes() -> Option<u64> {
    None
}
