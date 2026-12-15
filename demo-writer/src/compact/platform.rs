use std::{fs::File, io, path::Path};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::OpenOptions;
    use std::mem::{size_of, zeroed};
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Storage::FileSystem::*,
        System::{
            Ioctl::*, SystemInformation::*, WindowsProgramming::DRIVE_REMOTE, IO::DeviceIoControl,
        },
    };

    pub(super) fn memory() -> Option<u64> {
        // The API requires a zeroed output buffer with its size filled in.
        unsafe {
            let mut info: MEMORYSTATUSEX = zeroed();
            info.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            (GlobalMemoryStatusEx(&mut info) != 0).then_some(info.ullAvailPhys)
        }
    }

    pub(super) fn links(file: &File) -> io::Result<u32> {
        // The file owns the borrowed handle for the entire call.
        unsafe {
            let mut info = zeroed();
            if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(info.nNumberOfLinks)
        }
    }

    pub(super) fn storage(folder: &Path) -> Option<(&'static str, usize)> {
        use std::path::{Component, Prefix};
        let absolute = std::path::absolute(folder).ok()?;
        let Component::Prefix(prefix) = absolute.components().next()? else {
            return None;
        };
        let letter = match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter as char,
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return Some(("Network", 2)),
            _ => return None,
        };
        let root: Vec<_> = format!("{letter}:\\\0").encode_utf16().collect();
        // Drive letters can point to SMB shares too.
        if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOTE {
            return Some(("Network", 2));
        }
        let volume = OpenOptions::new()
            .access_mode(0)
            .share_mode(7)
            .open(format!(r"\\.\{letter}:"))
            .ok()?;
        let query = |property, output: *mut std::ffi::c_void, size: usize| {
            let request = STORAGE_PROPERTY_QUERY {
                PropertyId: property,
                QueryType: PropertyStandardQuery,
                AdditionalParameters: [0],
            };
            let mut returned = 0;
            // Synchronous queries into the fixed-size descriptor buffers below.
            let ok = unsafe {
                DeviceIoControl(
                    volume.as_raw_handle(),
                    IOCTL_STORAGE_QUERY_PROPERTY,
                    std::ptr::from_ref(&request).cast(),
                    size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                    output,
                    size as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            ok != 0 && returned as usize >= size
        };
        let mut device: STORAGE_DEVICE_DESCRIPTOR = unsafe { zeroed() };
        if query(
            StorageDeviceProperty,
            std::ptr::from_mut(&mut device).cast(),
            size_of::<STORAGE_DEVICE_DESCRIPTOR>(),
        ) && device.BusType == BusTypeNvme
        {
            return Some(("NVMe", 8));
        }
        let mut seek: DEVICE_SEEK_PENALTY_DESCRIPTOR = unsafe { zeroed() };
        if !query(
            StorageDeviceSeekPenaltyProperty,
            std::ptr::from_mut(&mut seek).cast(),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(),
        ) {
            return None;
        }
        Some(if seek.IncursSeekPenalty != 0 {
            ("HDD", 1)
        } else {
            ("SSD", 4)
        })
    }
}

pub(super) fn single_link(file: &File) -> io::Result<bool> {
    #[cfg(windows)]
    return Ok(windows::links(file)? == 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.nlink() == 1)
    }
    #[cfg(not(any(windows, unix)))]
    Err(io::Error::other("link checks unavailable"))
}

pub(super) fn storage(folder: &Path) -> (&'static str, usize) {
    #[cfg(windows)]
    if let Some(profile) = windows::storage(folder) {
        return profile;
    }
    let _ = folder;
    ("Unknown", 1)
}

pub(super) fn budget() -> u64 {
    // Limit buffered input separately from scratch space and the OS page cache.
    #[cfg(windows)]
    if let Some(available) = windows::memory() {
        return (available / 8).min(512 << 20);
    }
    64 << 20
}
