use std::path::Path;

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::OpenOptions;
    use std::mem::{size_of, zeroed};
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Storage::FileSystem::*,
        System::{Ioctl::*, WindowsProgramming::DRIVE_REMOTE, IO::DeviceIoControl},
    };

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

pub(super) fn storage(folder: &Path) -> (&'static str, usize) {
    #[cfg(windows)]
    if let Some(profile) = windows::storage(folder) {
        return profile;
    }
    let _ = folder;
    ("Unknown", 1)
}
